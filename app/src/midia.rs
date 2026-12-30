//! "Tocando agora": o que o Windows mostra nos controles de mídia (Chrome, Spotify e outros), e os botões dele.
//! Vive numa thread própria, que dorme até um app avisar que algo mudou.
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Sessao, GlobalSystemMediaTransportControlsSessionManager as Gerente,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Situacao,
};
use windows::Win32::System::Com::*;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Faixa { pub titulo: String, pub artista: String, pub app: String, pub tocando: bool, pub pode_voltar: bool, pub pode_pular: bool }

pub enum Pedido {
    Alterna, Proxima, Anterior,
    /// Uso interno: os avisos do Windows chegam pela mesma fila, para a thread dormir num lugar só.
    Mudou(Mudanca),
}
/// O campo é privado: só este módulo consegue criar uma.
pub struct Mudanca { lista: bool }

/// Chama `avisa`, na thread deste módulo, quando muda o que está tocando (None = nada com título).
pub fn inicia(avisa: impl Fn(Option<Faixa>) + Send + Sync + 'static) -> Sender<Pedido> {
    let (tx, rx) = channel();
    let fila = tx.clone();
    let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(move || laco(rx, fila, avisa));
    tx
}

fn laco(rx: Receiver<Pedido>, fila: Sender<Pedido>, avisa: impl Fn(Option<Faixa>)) {
    unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
    // Logo que o Windows liga, o serviço de mídia pode ainda não responder.
    let Some(g) = (0..6).find_map(|n| {
        if n > 0 { std::thread::sleep(Duration::from_secs(10)) }
        espera(|tx| Gerente::RequestAsync()?.when(move |r| { let _ = tx.send(r); }))
    }) else { return };
    let f = fila.clone();
    let _ = g.SessionsChanged(&TypedEventHandler::new(move |_, _| { let _ = f.send(Pedido::Mudou(Mudanca { lista: true })); Ok(()) }));
    let f = fila.clone();
    let _ = g.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| { let _ = f.send(Pedido::Mudou(Mudanca { lista: false })); Ok(()) }));

    let mut escutas = escuta_todas(&g, &fila);
    let mut ultima = None;
    loop {
        let atual = escolhe(&g, &escutas);
        let faixa = atual.as_ref().and_then(le);
        if faixa != ultima { ultima = faixa.clone(); avisa(faixa) }

        // Uma troca de música gera vários avisos seguidos: junta todos antes de reler.
        let (mut lista, mut ate) = (false, None::<Instant>);
        loop {
            let p = match ate {
                None => match rx.recv() { Ok(p) => p, Err(_) => return },
                Some(t) => match rx.recv_timeout(t.saturating_duration_since(Instant::now())) { Ok(p) => p, Err(_) => break },
            };
            match p {
                Pedido::Mudou(m) => { lista |= m.lista; ate = ate.or_else(|| Some(Instant::now() + Duration::from_millis(80))) }
                p => if let Some(s) = &atual { manda(s, p) },
            }
        }
        if lista { escutas = escuta_todas(&g, &fila) }
    }
}

/// Espera uma resposta do Windows, mas não para sempre: um app travado não pode prender a thread.
fn espera<T: Send + 'static>(pede: impl FnOnce(Sender<Result<T>>) -> Result<()>) -> Option<T> {
    let (tx, rx) = channel();
    pede(tx).ok()?;
    rx.recv_timeout(Duration::from_secs(2)).ok()?.ok()
}

/// Uma sessão com os avisos ligados. Ao sair de cena, desliga os dois.
struct Escuta { s: Sessao, midia: Option<i64>, estado: Option<i64> }

impl Escuta {
    fn nova(s: Sessao, fila: &Sender<Pedido>) -> Self {
        let (a, b) = (fila.clone(), fila.clone());
        let midia = s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| { let _ = a.send(Pedido::Mudou(Mudanca { lista: false })); Ok(()) })).ok();
        let estado = s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| { let _ = b.send(Pedido::Mudou(Mudanca { lista: false })); Ok(()) })).ok();
        Escuta { s, midia, estado }
    }
}
impl Drop for Escuta {
    fn drop(&mut self) {
        if let Some(t) = self.midia { let _ = self.s.RemoveMediaPropertiesChanged(t); }
        if let Some(t) = self.estado { let _ = self.s.RemovePlaybackInfoChanged(t); }
    }
}

/// Escuta todas, e não só a atual: é assim que se descobre que outra começou a tocar.
fn escuta_todas(g: &Gerente, fila: &Sender<Pedido>) -> Vec<Escuta> {
    let Ok(l) = g.GetSessions() else { return Vec::new() };
    (0..l.Size().unwrap_or(0)).filter_map(|i| l.GetAt(i).ok()).map(|s| Escuta::nova(s, fila)).collect()
}

fn toca(s: &Sessao) -> bool { s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|e| e == Situacao::Playing) }

/// A sessão atual do Windows, a menos que ela esteja parada e outra tocando.
fn escolhe(g: &Gerente, escutas: &[Escuta]) -> Option<Sessao> {
    let atual = g.GetCurrentSession().ok();
    if atual.as_ref().is_some_and(toca) { return atual }
    escutas.iter().map(|e| &e.s).find(|s| toca(s)).cloned().or(atual)
}

fn le(s: &Sessao) -> Option<Faixa> {
    let m = espera(|tx| s.TryGetMediaPropertiesAsync()?.when(move |r| { let _ = tx.send(r); }))?;
    let titulo = limpa_titulo(&m.Title().ok()?.to_string_lossy());
    if titulo.is_empty() { return None }
    let c = s.GetPlaybackInfo().and_then(|i| i.Controls()).ok();
    Some(Faixa {
        titulo,
        artista: m.Artist().map(|a| limpa(&a.to_string_lossy())).unwrap_or_default(),
        app: s.SourceAppUserModelId().map(|a| nome_da_origem(&a.to_string_lossy())).unwrap_or_default(),
        tocando: toca(s),
        pode_voltar: c.as_ref().is_some_and(|c| c.IsPreviousEnabled().unwrap_or(false)),
        pode_pular: c.as_ref().is_some_and(|c| c.IsNextEnabled().unwrap_or(false)),
    })
}

/// Não espera a resposta: se o app obedecer, a mudança chega como aviso.
fn manda(s: &Sessao, p: Pedido) {
    let _ = match p {
        Pedido::Alterna => s.TryTogglePlayPauseAsync(),
        Pedido::Proxima => s.TrySkipNextAsync(),
        Pedido::Anterior => s.TrySkipPreviousAsync(),
        Pedido::Mudou(_) => return,
    };
}

/// Uma linha só, sem caracteres de controle nem marcas invisíveis de direção, com até 120 caracteres.
fn limpa(s: &str) -> String {
    let invisivel = |c: &char| matches!(c, '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}');
    let s: String = s.chars().filter(|c| !invisivel(c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect();
    s.trim_end().to_string()
}

/// O YouTube põe o número de notificações na frente do título: "(3344) Nome do vídeo".
fn limpa_titulo(s: &str) -> String {
    // Limita o tamanho só depois de tirar o número, por isso corta o texto original.
    let t = s.trim_start_matches(|c: char| c.is_whitespace() || c.is_control());
    let sem = t.strip_prefix('(').and_then(|r| r.split_once(") ")).filter(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).map(|(_, r)| limpa(r));
    sem.filter(|r| !r.is_empty()).unwrap_or_else(|| limpa(s))
}

/// Pedaços do identificador que entregam o app. Os mais específicos vêm antes.
const APPS: [(&str, &str); 30] = [
    ("youtube-music", "YouTube Music"), ("youtubemusic", "YouTube Music"), ("spotify", "Spotify"), ("applemusic", "Apple Music"), ("itunes", "iTunes"),
    ("amazonmusic", "Amazon Music"), ("tidal", "TIDAL"), ("deezer", "Deezer"), ("foobar2000", "foobar2000"), ("musicbee", "MusicBee"),
    ("winamp", "Winamp"), ("aimp", "AIMP"), ("videolan", "VLC"), ("vlc", "VLC"), ("mpc-hc", "MPC-HC"),
    ("zunemusic", "Media Player"), ("zunevideo", "Filmes e TV"), ("wmplayer", "Media Player"), ("netflix", "Netflix"), ("discord", "Discord"),
    ("msteams", "Teams"), ("msedge", "Edge"), ("microsoftedge", "Edge"), ("brave", "Brave"), ("vivaldi", "Vivaldi"),
    ("operasoftware", "Opera"), ("chromium", "Chromium"), ("chrome", "Chrome"), ("firefox", "Firefox"),
    // O Firefox instalado na pasta padrão se identifica por este número.
    ("308046b0af4a39cb", "Firefox"),
];

/// Nome amigável a partir do identificador do app, ou vazio se só houver um código feio.
fn nome_da_origem(id: &str) -> String {
    // De um caminho, vale só o arquivo: as pastas podem ter o nome de outro app.
    let id = id.rsplit(['\\', '/']).next().unwrap_or(id).trim();
    let min = id.to_ascii_lowercase();
    if let Some((_, n)) = APPS.iter().find(|(p, _)| min.contains(p)) { return n.to_string() }
    // "Editora.App_código!Entrada", "com.editora.app", "App.UserData.Perfil" ou "app.exe".
    let base = min.strip_suffix(".exe").map(str::len).or_else(|| min.find(".userdata")).or_else(|| id.find(['_', '!'])).and_then(|i| id.get(..i)).unwrap_or(id);
    let generico = |p: &str| ["app", "desktop", "client", "player", "stable", "windows"].contains(&p.to_lowercase().as_str());
    let Some(p) = base.rsplit('.').find(|p| !generico(p)) else { return String::new() };
    let codigo = p.len() >= 8 && p.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    let feio = codigo || !(2..=24).contains(&p.chars().count()) || !p.starts_with(char::is_alphabetic)
        || p.chars().any(|c| !c.is_alphanumeric() && !" -+".contains(c)) || p.chars().filter(char::is_ascii_digit).count() > 4;
    if feio { return String::new() }
    let mut c = p.chars();
    c.next().map(|i| i.to_uppercase().chain(c).collect()).unwrap_or_default()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn textos_limpos() {
        assert_eq!(limpa("  Um\r\n\ttítulo \u{0}com\u{7} lixo\u{200e} "), "Um título com lixo");
        assert_eq!(limpa(" \n\u{200b} "), "");
        assert_eq!(limpa(&"é".repeat(300)).chars().count(), 120);
        assert_eq!(limpa(&format!("{} fim", "a".repeat(119))), "a".repeat(119));
    }

    #[test]
    fn titulo_sem_o_numero_de_notificacoes() {
        assert_eq!(limpa_titulo("(3344) Nome do vídeo"), "Nome do vídeo");
        assert_eq!(limpa_titulo(" (1) (2) x"), "(2) x");
        for t in ["(Ao vivo) Show", "(12)", "() x", "(12)x", "Música (2024) ao vivo", "(", ""] { assert_eq!(limpa_titulo(t), t) }
        assert_eq!(limpa_titulo("(7)  "), "(7)");
        assert_eq!(limpa_titulo(&format!("(3344) {}", "a".repeat(200))).len(), 120);
    }

    #[test]
    fn nomes_de_apps() {
        for (id, nome) in [
            ("Chrome", "Chrome"), ("Chrome.UserData.Profile1", "Chrome"), ("Chrome._crx_abcdefghijklmnop", "Chrome"), ("MSEdge", "Edge"),
            ("Microsoft.MicrosoftEdge.Stable_8wekyb3d8bbwe!App", "Edge"), ("308046B0AF4A39CB", "Firefox"), ("OperaSoftware.OperaWebBrowser.1700000000", "Opera"),
            ("Spotify.exe", "Spotify"), ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Spotify"), ("com.squirrel.Discord.Discord", "Discord"),
            ("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic", "Media Player"), ("com.github.th-ch.youtube-music", "YouTube Music"),
            ("C:\\Program Files\\Chrome Tools\\plexamp.exe", "Plexamp"), ("{6D809377-6AF0-444B-8957-A3773F02200E}\\Foo\\foo.exe", "Foo"),
            ("12345Editora.Radio_abc123!App", "Radio"), ("com.exemplo.desktop", "Exemplo"), ("Exemplo.UserData.Default", "Exemplo"), ("Ímpar.exe", "Ímpar"),
            ("", ""), ("F0DC299D809B9700", ""), ("1527c705-839a-4832-9118-54d4Bd6a0c89_cw5n1h2txyewy!App", ""), ("...", ""), ("App", ""), ("!", ""), ("x", ""),
        ] { assert_eq!(nome_da_origem(id), nome, "{id}") }
    }

    /// Só lê: mostra por 5 segundos o que está tocando neste PC. Não roda sozinho.
    #[test]
    #[ignore]
    fn mostra_o_que_toca() {
        let t = Instant::now();
        let _tx = inicia(move |f| println!("{:>5} ms  {f:?}", t.elapsed().as_millis()));
        std::thread::sleep(Duration::from_secs(5));
    }

    /// Só lê: os avisos guardam a fila; se ela fechar, todos foram mesmo desligados. Não roda sozinho.
    #[test]
    #[ignore]
    fn desliga_os_avisos() {
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        let g = espera(|tx| Gerente::RequestAsync()?.when(move |r| { let _ = tx.send(r); })).expect("sem controles de mídia");
        let (tx, rx) = channel();
        let e = escuta_todas(&g, &tx);
        println!("{} sessões", e.len());
        assert!(!e.is_empty() && e.iter().all(|e| e.midia.is_some() && e.estado.is_some()), "precisa de um app com mídia aberto");
        drop((e, tx));
        let fim = Instant::now() + Duration::from_secs(2);
        while Instant::now() < fim {
            if let Err(std::sync::mpsc::RecvTimeoutError::Disconnected) = rx.recv_timeout(Duration::from_millis(100)) { return }
        }
        panic!("algum aviso continuou ligado");
    }
}
