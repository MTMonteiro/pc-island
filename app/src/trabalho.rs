//! Tudo que pode demorar roda fora da interface: lista de apps, encerrar processos e WSL.
use crate::leitura::GB;
use crate::picos::CULPA;
use crate::processos::*;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_EVENTO: u32 = WM_APP + 1;
/// Nos testes o build troca o `wsl.exe` por um programa que só registra os argumentos.
const WSL: &str = match option_env!("PC_ISLAND_WSL_TESTE") { Some(s) => s, None => "wsl.exe" };

#[derive(Clone, Copy, PartialEq)]
pub enum Por { Cpu, Mem, Gpu(LUID) }

#[derive(Clone)]
pub struct Linha { pub nome: String, pub exes: Vec<String>, pub n: usize, pub mem: f32, pub cpu: f32, pub gpu: f32, pub protegido: bool }

impl Linha {
    pub fn valor(&self, por: Por) -> f32 { match por { Por::Cpu => self.cpu, Por::Mem => self.mem, Por::Gpu(_) => self.gpu } }
}

pub enum Pedido {
    Lista(Por), Alerta(Por), Wsl, Solta,
    /// Mede os programas durante um pico, esquece a medida anterior quando ele acaba, e guarda a lista no disco.
    Picos,
    SoltaPicos,
    GravaPicos(String),
    /// O que mais pesa dentro do WSL, durante um pico dele.
    Projetos(Por),
    /// As sessões do Claude, para a ilha continuar de onde parou.
    GravaSessoes(String),
}

pub enum Evento {
    /// `wsl` traz a memória dele em GB e a parte do processador em %.
    Lista { por: Por, linhas: Vec<Linha>, procs: usize, wsl: Option<(f32, f32)> },
    /// Quem mais pesa agora: nome, e % do PC inteiro ou GB. Nada quando ninguém se destaca.
    /// `dentro`: se for o WSL, o mesmo que em `Projetos`.
    Alerta { por: Por, culpado: Option<(String, f32)>, dentro: Vec<(String, f32)> },
    Wsl(Option<f32>),
    /// Os programas mais pesados desde a medida anterior: nome, % do PC inteiro e GB.
    Picos(Vec<(String, f32, f32)>),
    /// Fim de uma ação no WSL: estado final e o que dizer.
    WslFim(Option<f32>, String),
    Aviso(String),
    Som(crate::som::Estado),
    /// A lista de abas de algum navegador mudou.
    Abas,
    /// Quantos programas tiveram a memória recolhida, e se o WSL devolveu cache; `None` se ele não respondeu.
    /// `ini` diz de qual pedido é a resposta: uma atrasada não pode contar para o seguinte.
    Liberou { ini: Instant, apps: usize, wsl: Option<bool> },
    /// O microfone está mudo? E se é a resposta a um pedido, ou só uma leitura.
    Mic(bool, bool),
    /// Um microfone que chegou com a ilha muda, e que ela calou também.
    MicNovo(String),
    Midia(Option<crate::midia::Faixa>),
    /// Os avisos do Claude Code foram ligados ou desligados, ou não deu.
    ClaudeMudou { liga: bool, ok: bool, texto: String },
    Servicos(crate::servicos::Lido),
    /// Uma placa de vídeo com problema. `caiu`: o Windows acabou de tirá-la por falha, e o PC pode travar em minutos; senão,
    /// ela está ali parada, com um problema que não muda.
    PlacaParada { nome: String, caiu: bool },
    /// As placas de vídeo de agora; `None` se o Windows não respondeu.
    Placas(Option<Vec<crate::leitura::Gpu>>),
    Limites(crate::limites::Lido),
    /// A janela de login do Claude Code fechou, tenha dado certo ou não.
    Entrou,
    /// Resposta do GitHub: `None` se não deu para perguntar; dentro, a versão nova, se houver.
    Versao { achou: Option<Option<crate::atualiza::Nova>>, pediu: bool },
    Trocou(std::result::Result<(), &'static str>),
    Uso(crate::sensores::Uso),
    /// Os projetos que mais pesam no processador dentro do WSL, e a parte de cada um no que o WSL usa (%). Na memória, quanto
    /// dela é cache (GB).
    Projetos(Por, Vec<(String, f32)>),
    Disco(crate::disco::Noticia),
    Brilho(crate::brilho::Noticia),
}

#[derive(Clone)]
pub struct Saida { tx: Sender<Evento>, hwnd: isize }
impl Saida {
    pub fn manda(&self, e: Evento) {
        if self.tx.send(e).is_ok() { unsafe { let _ = PostMessageW(Some(HWND(self.hwnd as _)), WM_EVENTO, WPARAM(0), LPARAM(0)); } }
    }
}

pub fn inicia(hwnd: HWND) -> (Sender<Pedido>, Receiver<Evento>, Saida) {
    let (tx, rx) = channel();
    let (tp, rp) = channel();
    let s = Saida { tx, hwnd: hwnd.0 as isize };
    let fora = s.clone();
    let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(move || laco(rp, fora));
    (tp, rx, s)
}

fn uso_wsl(g: &[Grupo]) -> Option<(f32, f32)> { g.iter().find(|g| eh_wsl(&g.exe)).map(|g| (g.mem as f32 / GB, g.cpu)) }
fn mem_wsl(g: &[Grupo]) -> Option<f32> { uso_wsl(g).map(|w| w.0) }

fn laco(rp: Receiver<Pedido>, s: Saida) {
    let mut p = Processos::default();
    let mut marca = Marca::default();
    while let Ok(ped) = rp.recv() {
        match ped {
            Pedido::Solta => p.solta(),
            Pedido::Picos => s.manda(Evento::Picos(amostra(&mut p, &mut marca))),
            Pedido::SoltaPicos => marca = Marca::default(),
            Pedido::GravaPicos(t) => crate::picos::grava(&t),
            Pedido::GravaSessoes(t) => crate::guarda::grava(&t, false),
            Pedido::Wsl => { let w = mem_wsl(&p.le()); p.solta(); s.manda(Evento::Wsl(w)) }
            Pedido::Lista(por) => { let (linhas, procs, wsl) = lista(&mut p, por); s.manda(Evento::Lista { por, linhas, procs, wsl }) }
            Pedido::Alerta(por) => {
                // Uma medida só dela: a dos picos pode ser de minutos atrás, e a CPU é a diferença entre duas leituras.
                let mut m = Marca::default();
                p.le_desde(&mut m);
                std::thread::sleep(Duration::from_millis(250));
                let culpado = culpado(&amostra(&mut p, &mut m), por);
                if culpado.as_ref().is_none_or(|c| c.0 != "WSL") { s.manda(Evento::Alerta { por, culpado, dentro: Vec::new() }); continue }
                // O aviso não atrasa mais que isto. E com pressa, meio segundo entre as leituras já diz quem é.
                let s = s.clone();
                std::thread::spawn(move || { let dentro = dentro_do_wsl(por, "0.5", Duration::from_secs(2)); s.manda(Evento::Alerta { por, culpado, dentro }) });
            }
            Pedido::Projetos(por) => { let s = s.clone(); std::thread::spawn(move || { let v = dentro_do_wsl(por, "1", Duration::from_secs(5)); s.manda(Evento::Projetos(por, v)) }); }
        }
    }
}

fn lista(p: &mut Processos, por: Por) -> (Vec<Linha>, usize, Option<(f32, f32)>) {
    let mut v = if p.nova() && por != Por::Mem {
        // CPU e GPU são diferenças entre duas leituras; a primeira vez precisa das duas.
        p.le();
        if let Por::Gpu(l) = por { p.le_gpu(&mut [], l) }
        std::thread::sleep(Duration::from_millis(250));
        p.le()
    } else { p.le() };
    match por { Por::Gpu(l) => p.le_gpu(&mut v, l), _ => p.fecha_gpu() }
    let (procs, wsl) = (v.iter().map(|g| g.pids.len()).sum(), uso_wsl(&v));
    v.retain(|g| !eh_wsl(&g.exe) && g.exe != "pc-island.exe");
    (agrupa(v, por, |g| p.rotulo(g)), procs, wsl)
}

/// As cinco linhas da tela Uso, da mais pesada para a mais leve.
fn agrupa(mut v: Vec<Grupo>, por: Por, mut rotulo: impl FnMut(&Grupo) -> Rotulo) -> Vec<Linha> {
    let chave = |g: &Grupo| match por { Por::Mem => g.mem as f32, Por::Cpu => g.cpu, Por::Gpu(_) => g.gpu };
    v.sort_by(|a, b| chave(b).total_cmp(&chave(a)));
    // Executáveis com o mesmo nome amigável viram um app só (os três do League of Legends, por exemplo).
    // O que dá para encerrar só se junta pelo nome do próprio arquivo: o nosso nome serve a programas diferentes, e
    // encerrar um não pode levar o outro.
    let mut l: Vec<(String, Linha)> = Vec::new();
    for g in v.iter().take(14).filter(|g| chave(g) > 0.0) {
        let r = rotulo(g);
        let nome = conhecido(&g.exe).map_or_else(|| r.nome.clone(), String::from);
        let junta = if r.protegido { nome.clone() } else { r.nome };
        let (mem, n) = (g.mem as f32 / GB, g.pids.len());
        match l.iter_mut().find(|x| x.0 == junta && x.1.protegido == r.protegido) {
            Some((_, x)) => { x.exes.push(g.exe.clone()); x.n += n; x.mem += mem; x.cpu += g.cpu; x.gpu = (x.gpu + g.gpu).min(100.0) }
            None => l.push((junta, Linha { nome, exes: vec![g.exe.clone()], n, mem, cpu: g.cpu, gpu: g.gpu, protegido: r.protegido })),
        }
    }
    let mut l: Vec<Linha> = l.into_iter().map(|x| x.1).collect();
    l.sort_by(|a, b| b.valor(por).total_cmp(&a.valor(por)));
    l.truncate(5);
    l
}

/// O mais pesado de uma amostra, se pesar o bastante para levar a culpa.
fn culpado(v: &[(String, f32, f32)], por: Por) -> Option<(String, f32)> {
    let (valor, minimo): (fn(&(String, f32, f32)) -> f32, f32) = if por == Por::Mem { (|x| x.2, CULPA[1]) } else { (|x| x.1, CULPA[0]) };
    v.iter().max_by(|a, b| valor(a).total_cmp(&valor(b))).filter(|x| valor(x) >= minimo).map(|x| (x.0.clone(), valor(x)))
}

/// "WSL usa 54%" ou "WSL usa 12,7 GB"; vazio sem culpado.
pub fn frase_culpado(c: Option<(String, f32)>, por: Por) -> String {
    c.map_or(String::new(), |(n, v)| {
        let usa = if n.starts_with("Serviços") { "usam" } else { "usa" };
        if por == Por::Mem { format!("{n} {usa} {} GB", crate::num(v, 1)) } else { format!("{n} {usa} {v:.0}%") }
    })
}

/// ", mais em loja" ou ", 9 são cache", para o fim da frase do culpado.
pub fn frase_dentro(c: &Option<(String, f32)>, por: Por, dentro: &[(String, f32)]) -> String {
    let (Some(c), Some(d)) = (c, dentro.first()) else { return String::new() };
    if por != Por::Mem { return format!(", mais em {}", crate::claude::corta(&d.0, 24)) }
    crate::picos::cache(d.1, c.1).map_or(String::new(), |n| format!(", {n} {} cache", if n == 1 { "é" } else { "são" }))
}

/// O que pesa dentro do WSL (veja `Evento::Projetos`), ou nada se ele não responder a tempo. Nunca liga o WSL.
fn dentro_do_wsl(por: Por, entre: &'static str, prazo: Duration) -> Vec<(String, f32)> {
    // As capturas da ilha de teste podem ser publicadas: nada de projetos de verdade.
    if cfg!(test) || crate::som::SO.is_some() { return if por == Por::Mem { vec![("cache".into(), 9.1)] } else { vec![("loja".into(), 61.0), ("painel".into(), 32.0)] } }
    // Com o WSL travado, nem ler um arquivo dele volta: quem espera é outra thread.
    let (t, r) = channel();
    std::thread::spawn(move || { let _ = t.send(le_dentro(por, entre, prazo)); });
    r.recv_timeout(prazo).ok().flatten().unwrap_or_default()
}

fn le_dentro(por: Por, entre: &str, prazo: Duration) -> Option<Vec<(String, f32)>> {
    let fim = Instant::now() + prazo;
    let nome = padrao_ligada(prazo)?;
    if por == Por::Mem { return cache_de(&std::fs::read_to_string(format!(r"\\wsl.localhost\{nome}\proc\meminfo")).ok()?).map(|c| vec![("cache".into(), c)]) }
    crate::servicos::projetos(entre, fim.saturating_duration_since(Instant::now()))
}

/// O nome da distribuição padrão, se ela está ligada. O WSL pode estar ligado só com outra, e perguntar algo à padrão a ligaria.
pub fn padrao_ligada(prazo: Duration) -> Option<String> {
    let nome = distro()?;
    let (_, ligadas) = wsl_ate(&["--list", "--running", "--quiet"], b"", prazo)?;
    tem_distro(&ligadas, &nome).then_some(nome)
}

/// A resposta vem em UTF-16 ou, conforme o PC, em UTF-8.
fn tem_distro(lista: &[u8], nome: &str) -> bool {
    let b: Vec<u8> = lista.iter().copied().filter(|b| *b != 0).collect();
    let t = if b.len() < lista.len() { String::from_utf16_lossy(&lista.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()) } else { String::from_utf8_lossy(&b).into_owned() };
    t.lines().any(|l| l.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}').eq_ignore_ascii_case(nome))
}

/// Do `meminfo`, o que o Linux devolveria se alguém pedisse, em GB. O que é compartilhado entra em `Cached`, mas não sai.
fn cache_de(t: &str) -> Option<f32> {
    let kb = |n: &str| t.lines().find_map(|l| l.strip_prefix(n)?.trim().strip_suffix("kB")?.trim().parse::<f32>().ok());
    Some((kb("Cached:")? + kb("Buffers:").unwrap_or(0.0) + kb("SReclaimable:").unwrap_or(0.0) - kb("Shmem:").unwrap_or(0.0)).max(0.0) * 1024.0 / GB)
}

/// "Ubuntu, 3,8 GB, 54% do processador", ou só a memória. Se não couber, quem encolhe é o nome, e não os números.
pub fn frase_wsl(distro: &str, gb: f32, cpu: Option<f32>, cabe: impl Fn(&str) -> bool) -> String {
    let fim = cpu.map_or_else(|| format!(", {} GB de memória", crate::num(gb, 1)), |c| format!(", {} GB, {c:.0}% do processador", crate::num(gb, 1)));
    let (mut s, mut n) = (format!("{distro}{fim}"), distro.chars().count());
    while n > 1 && !cabe(&s) { n -= 1; s = format!("{}…{fim}", distro.chars().take(n).collect::<String>().trim_end()) }
    s
}

/// A linha do WSL com o que resta no disco, se couber inteira.
pub fn com_disco(s: String, resta: Option<String>, cabe: impl Fn(&str) -> bool) -> String { resta.map(|r| format!("{s}, {r}")).filter(|x| cabe(x)).unwrap_or(s) }

/// O que para junto com o WSL: conversas do Claude trabalhando e serviços abertos. Nada, se a ilha não conhece nenhum.
pub fn o_que_cai(conversas: usize, servicos: usize) -> Option<String> {
    let s = |n: usize| if n == 1 { "" } else { "s" };
    let c = format!("{conversas} conversa{} do Claude", s(conversas));
    let v = format!("{servicos} serviço{}", s(servicos));
    Some(match (conversas, servicos) {
        (0, 0) => return None,
        (n, 0) => format!("{c} {} parar no meio", if n == 1 { "vai" } else { "vão" }),
        (0, n) => format!("{v} {} cair", if n == 1 { "vai" } else { "vão" }),
        _ => format!("{c} e {v} vão cair"),
    })
}

/// Os mais pesados em processador e em memória. Na primeira vez não há com o que comparar, e a CPU vem zerada.
fn amostra(p: &mut Processos, m: &mut Marca) -> Vec<(String, f32, f32)> {
    let mut v = p.le_desde(m);
    v.retain(|g| g.exe != "pc-island.exe");
    // A memória comprimida é o Windows se virando com a falta dela, e não a causa.
    for g in v.iter_mut().filter(|g| g.exe == "Memory Compression") { g.mem = 0 }
    v.sort_by(|a, b| b.mem.cmp(&a.mem));
    let leve = v.get(5).map_or(0, |g| g.mem);
    v.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
    let mut l: Vec<(String, f32, f32)> = Vec::new();
    for (_, g) in v.iter().enumerate().filter(|(i, g)| (*i < 6 && g.cpu > 0.0) || g.mem > leve) {
        let nome = conhecido(&g.exe).map_or_else(|| p.rotulo(g).nome, String::from);
        let gb = g.mem as f32 / GB;
        match l.iter_mut().find(|x| x.0 == nome) { Some(x) => { x.1 += g.cpu; x.2 += gb } None => l.push((nome, g.cpu, gb)) }
    }
    // Com a ilha fechada ninguém mais usa o espaço da leitura.
    if p.nova() { p.solta() }
    l
}

/// Os do Windows que costumam pesar e cujo nome não diz nada, ou que não deixam nem perguntar.
fn conhecido(exe: &str) -> Option<&'static str> {
    Some(match exe {
        e if eh_wsl(e) => "WSL",
        "MsMpEng.exe" | "MpDefenderCoreService.exe" | "MpCmdRun.exe" => "Antivírus do Windows",
        "svchost.exe" => "Serviços do Windows",
        "TiWorker.exe" | "TrustedInstaller.exe" | "MoUsoCoreWorker.exe" => "Atualização do Windows",
        "SearchIndexer.exe" | "SearchProtocolHost.exe" | "SearchFilterHost.exe" => "Busca do Windows",
        "vgc.exe" => "Antitrapaça da Riot",
        "System" | "Registry" | "Memory Compression" | "Secure System" => "Sistema do Windows",
        _ => return None,
    })
}

/// A ilha de teste mostra os programas de verdade de quem está usando o PC: nela, encerrar e parar só fingem. Meio segundo,
/// para a tela mostrar o andamento.
pub fn finge() -> bool { let f = cfg!(test) || crate::som::SO.is_some(); if f { std::thread::sleep(Duration::from_millis(500)) } f }
/// Com um `wsl.exe` de mentira no lugar do verdadeiro, as ações do WSL podem ir até o fim.
fn finge_wsl() -> bool { WSL == "wsl.exe" && finge() }

/// Pede para as janelas fecharem, espera até 3 segundos e só então força o que sobrou.
pub fn encerra(s: &Saida, l: Linha) {
    let s = s.clone();
    std::thread::spawn(move || {
        if finge() { return s.manda(Evento::Aviso(format!("{} encerrado", l.nome))) }
        let g = Processos::default().le();
        if !g.iter().any(|g| l.exes.contains(&g.exe)) { return s.manda(Evento::Aviso(format!("{} já estava fechado", l.nome))) }
        let alvo: Vec<_> = g.iter().filter(|g| l.exes.contains(&g.exe)).flat_map(|g| abre_para_encerrar(&g.exe, &g.pids)).collect();
        if alvo.is_empty() { return s.manda(Evento::Aviso(format!("O Windows não deixou encerrar {}", l.nome))) }
        let mut j = Janelas { pids: alvo.iter().map(|a| a.0).collect(), achou: false };
        unsafe { let _ = EnumWindows(Some(fecha_janela), LPARAM(&raw mut j as isize)); }
        let fim = Instant::now() + Duration::from_millis(if j.achou { 3000 } else { 0 });
        let mut sobrou = 0;
        for (_, h) in &alvo {
            let ms = fim.saturating_duration_since(Instant::now()).as_millis() as u32;
            unsafe {
                if WaitForSingleObject(**h, ms) == WAIT_OBJECT_0 { continue }
                let _ = TerminateProcess(**h, 1);
                if WaitForSingleObject(**h, 1500) != WAIT_OBJECT_0 { sobrou += 1 }
            }
        }
        s.manda(Evento::Aviso(if sobrou == 0 { if l.mem >= 0.1 { format!("{} encerrado, usava {} GB", l.nome, crate::num(l.mem, 1)) } else { format!("{} encerrado", l.nome) } } else { format!("Parte de {} continua aberta", l.nome) }));
    });
}

struct Janelas { pids: Vec<u32>, achou: bool }
unsafe extern "system" fn fecha_janela(h: HWND, p: LPARAM) -> BOOL {
    let j = &mut *(p.0 as *mut Janelas);
    let mut pid = 0;
    GetWindowThreadProcessId(h, Some(&mut pid));
    if j.pids.contains(&pid) && IsWindowVisible(h).as_bool() {
        j.achou = true;
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    true.into()
}

/// Copia um texto para a área de transferência.
pub fn copia(s: &str) {
    if crate::som::SO.is_some() { let _ = std::fs::write(std::env::temp_dir().join("pc-island-copiado.txt"), s); return }
    let _ = copia_mesmo(s);
}

fn copia_mesmo(s: &str) -> Result<()> {
    use windows::Win32::System::{DataExchange::*, Memory::*};
    const TEXTO: u32 = 13; // CF_UNICODETEXT
    let u: Vec<u16> = s.encode_utf16().chain([0]).collect();
    unsafe {
        // Outro programa pode estar com ela aberta por um instante.
        let mut n = 0;
        while let Err(e) = OpenClipboard(None) { n += 1; if n == 10 { return Err(e) } std::thread::sleep(Duration::from_millis(20)) }
        let r = (|| {
            EmptyClipboard()?;
            let h = GlobalAlloc(GMEM_MOVEABLE, u.len() * 2)?;
            let p = GlobalLock(h) as *mut u16;
            if p.is_null() { let _ = GlobalFree(Some(h)); return Err(Error::from_thread()) }
            std::ptr::copy_nonoverlapping(u.as_ptr(), p, u.len());
            let _ = GlobalUnlock(h);
            // Se der certo, a memória passa a ser do Windows.
            if let Err(e) = SetClipboardData(TEXTO, Some(HANDLE(h.0))) { let _ = GlobalFree(Some(h)); return Err(e) }
            Ok(())
        })();
        let _ = CloseClipboard();
        r
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn o_wsl_e_o_do_windows() { let p = do_windows("wsl.exe"); assert!(p.is_absolute() && p.to_string_lossy().to_lowercase().ends_with("\\system32\\wsl.exe"), "{p:?}") }
    #[test]
    fn nomes_que_a_pessoa_entende() {
        for (e, n) in [("vmmemWSL", Some("WSL")), ("MsMpEng.exe", Some("Antivírus do Windows")), ("vgc.exe", Some("Antitrapaça da Riot")), ("chrome.exe", None)] { assert_eq!(conhecido(e), n) }
    }

    fn am(v: &[(&str, f32, f32)]) -> Vec<(String, f32, f32)> { v.iter().map(|x| (x.0.into(), x.1, x.2)).collect() }

    #[test]
    fn o_alerta_culpa_o_mais_pesado() {
        let v = am(&[("WSL", 54.2, 3.0), ("Google Chrome", 8.0, 12.74), ("Antivírus do Windows", 20.0, 0.3)]);
        let f = |v: &[(String, f32, f32)], por| frase_culpado(culpado(v, por), por);
        assert_eq!([f(&v, Por::Cpu), f(&v, Por::Mem)], ["WSL usa 54%", "Google Chrome usa 12,7 GB"]);
        // O mesmo mínimo dos picos.
        assert_eq!([f(&am(&[("A", 9.9, 0.29)]), Por::Cpu), f(&am(&[("A", 9.9, 0.29)]), Por::Mem), f(&[], Por::Cpu)], ["", "", ""]);
        assert_eq!([f(&am(&[("A", 10.0, 0.3)]), Por::Cpu), f(&am(&[("A", 10.0, 0.3)]), Por::Mem)], ["A usa 10%", "A usa 0,3 GB"]);
        let s = am(&[(conhecido("svchost.exe").unwrap(), 35.2, 1.2)]);
        assert_eq!([f(&s, Por::Cpu), f(&s, Por::Mem)], ["Serviços do Windows usam 35%", "Serviços do Windows usam 1,2 GB"]);
    }

    #[test]
    fn o_alerta_diz_o_que_pesa_no_wsl() {
        let c = |v| Some(("WSL".to_string(), v));
        let f = |v, por, d: &[(&str, f32)]| { let d: Vec<_> = d.iter().map(|x| (x.0.to_string(), x.1)).collect(); frase_culpado(c(v), por) + &frase_dentro(&c(v), por, &d) };
        assert_eq!([f(54.2, Por::Cpu, &[("loja", 60.0), ("painel", 31.0)]), f(54.2, Por::Cpu, &[])], ["WSL usa 54%, mais em loja", "WSL usa 54%"]);
        assert_eq!(f(54.2, Por::Cpu, &[("um-projeto-de-nome-comprido-demais", 60.0)]), "WSL usa 54%, mais em um-projeto-de-nome-comp…");
        assert_eq!([f(12.6, Por::Mem, &[("cache", 9.1)]), f(5.0, Por::Mem, &[("cache", 1.2)]), f(5.0, Por::Mem, &[("cache", 0.99)])], ["WSL usa 12,6 GB, 9 são cache", "WSL usa 5,0 GB, 1 é cache", "WSL usa 5,0 GB"]);
        assert_eq!(frase_dentro(&None, Por::Cpu, &[("loja".into(), 60.0)]), "", "sem culpado, sem complemento");

        let m = "MemTotal:       16000000 kB\nMemFree:          500000 kB\nBuffers:          524288 kB\nCached:          9437184 kB\nSwapCached:       999999 kB\nShmem:           1048576 kB\nSReclaimable:     524288 kB\n";
        assert_eq!((cache_de(m), cache_de("Cached: 2097152 kB"), cache_de(""), cache_de("Cached: x kB")), (Some(9.0), Some(2.0), None, None));
        let u = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        assert!(tem_distro(&u("docker-desktop\r\nUbuntu\r\n"), "Ubuntu") && tem_distro(b"Ubuntu\r\n", "Ubuntu") && tem_distro(&u("São João\r\n"), "São João"));
        assert!(!tem_distro(&u("Ubuntu-24.04\r\n"), "Ubuntu") && !tem_distro(b"", "Ubuntu"));
    }

    /// Pergunta ao WSL de verdade, só lendo, e mostra quanto demora. Dos projetos, só o tamanho do nome. Não roda sozinho.
    #[test]
    #[ignore]
    fn dentro_do_wsl_agora() {
        for (por, entre, prazo) in [(Por::Mem, "", 2000), (Por::Mem, "", 2000), (Por::Cpu, "0.5", 2000), (Por::Cpu, "0.5", 2000), (Por::Cpu, "1", 5000)] {
            let t = Instant::now();
            let v = le_dentro(por, entre, Duration::from_millis(prazo));
            println!("DENTRO {} em {:?}: {:?}", if por == Por::Mem { "memória" } else { "processador" }, t.elapsed(), v.as_ref().map(|v| v.iter().map(|x| (x.0.chars().count(), x.1)).collect::<Vec<_>>()));
            assert!(v.is_some());
        }
    }

    #[test]
    fn a_lista_nao_junta_o_que_da_para_encerrar() {
        let g = |exe: &str, cpu| Grupo { exe: exe.into(), pids: vec![1], mem: 1 << 30, cpu, gpu: 0.0 };
        let linhas = |protege: &[&str]| agrupa(["MsMpEng.exe", "MpCmdRun.exe", "jogo.exe", "ajuda.exe", "vgc.exe"].iter().zip([9.0, 8.0, 7.0, 6.0, 5.0]).map(|(e, c)| g(e, c)).collect(), Por::Cpu,
            |g| Rotulo { nome: if ["jogo.exe", "ajuda.exe"].contains(&g.exe.as_str()) { "Jogo".into() } else { g.exe.replace(".exe", "") }, protegido: protege.contains(&g.exe.as_str()) })
            .into_iter().map(|l| (l.nome, l.exes.join("+"), l.cpu, l.protegido)).collect::<Vec<_>>();
        let l = |n: &str, e: &str, c, p| (n.to_string(), e.to_string(), c, p);
        assert_eq!(linhas(&["MsMpEng.exe", "MpCmdRun.exe", "vgc.exe"]), [l("Antivírus do Windows", "MsMpEng.exe+MpCmdRun.exe", 17.0, true), l("Jogo", "jogo.exe+ajuda.exe", 13.0, false), l("Antitrapaça da Riot", "vgc.exe", 5.0, true)]);
        // Os que dão para encerrar ficam separados, como antes, mesmo com o mesmo nome na tela.
        assert_eq!(linhas(&[]), [l("Jogo", "jogo.exe+ajuda.exe", 13.0, false), l("Antivírus do Windows", "MsMpEng.exe", 9.0, false), l("Antivírus do Windows", "MpCmdRun.exe", 8.0, false), l("Antitrapaça da Riot", "vgc.exe", 5.0, false)]);
        assert_eq!(linhas(&["MsMpEng.exe"]).iter().filter(|l| l.0 == "Antivírus do Windows").map(|l| l.3).collect::<Vec<_>>(), [true, false]);
    }

    #[test]
    fn linha_do_wsl() {
        let g = |exe: &str, cpu| Grupo { exe: exe.into(), pids: vec![1], mem: 4 << 30, cpu, gpu: 0.0 };
        assert_eq!((uso_wsl(&[g("a.exe", 1.0), g("vmmemWSL", 54.0)]), uso_wsl(&[g("a.exe", 1.0)])), (Some((4.0, 54.0)), None));
        let f = |d: &str, c| frase_wsl(d, 3.84, c, |s| s.chars().count() <= 40);
        assert_eq!([f("Ubuntu", Some(54.4)), f("Ubuntu", None)], ["Ubuntu, 3,8 GB, 54% do processador", "Ubuntu, 3,8 GB de memória"]);
        assert_eq!(f("SUSE-Linux-Enterprise-15-SP5", Some(100.0)), "SUSE-Linux…, 3,8 GB, 100% do processador");
        assert_eq!(frase_wsl("Ubuntu", 3.8, None, |_| false), "U…, 3,8 GB de memória", "sem espaço nenhum também termina");
    }

    #[test]
    fn o_disco_so_entra_se_couber() {
        let f = |d: &str, max| { let cabe = |s: &str| s.chars().count() <= max; com_disco(frase_wsl(d, 3.84, None, cabe), Some("restam 120 GB no C:".into()), cabe) };
        assert_eq!(f("Ubuntu", 60), "Ubuntu, 3,8 GB de memória, restam 120 GB no C:");
        assert_eq!([f("Ubuntu", 40), f("SUSE-Linux-Enterprise-15-SP5", 40)], ["Ubuntu, 3,8 GB de memória", "SUSE-Linux-Enterpris…, 3,8 GB de memória"]);
        assert_eq!(com_disco("Ubuntu, sem usar memória".into(), None, |_| true), "Ubuntu, sem usar memória");
    }

    #[test]
    fn o_que_para_junto_com_o_wsl() {
        let f = |c, s| o_que_cai(c, s).unwrap_or_default();
        assert_eq!([f(0, 0), f(1, 0), f(2, 0), f(0, 1), f(0, 3)], ["", "1 conversa do Claude vai parar no meio", "2 conversas do Claude vão parar no meio", "1 serviço vai cair", "3 serviços vão cair"]);
        assert_eq!([f(2, 3), f(1, 1)], ["2 conversas do Claude e 3 serviços vão cair", "1 conversa do Claude e 1 serviço vão cair"]);
    }

    /// Mede os textos novos com as fontes deste PC, sem abrir janela. Não roda sozinho.
    #[test]
    #[ignore]
    fn os_textos_cabem() {
        use crate::desenho::{Desenho, F, LARG};
        let d = Desenho::novo(1.0).unwrap();
        let botao = |s: &str| d.larg(s, F::T12) + 21.0 + 8.0;
        let (aviso, linha) = (LARG - 8.0 - botao("Ver picos") - 14.0, LARG - 8.0 - botao("Parar") - botao("Liberar cache") - 14.0);
        println!("AVISO {:.0} de {aviso:.0}", d.larg(TRAVADO, F::T12));
        assert!(d.larg(TRAVADO, F::T12) <= aviso);
        let liberou = d.larg("12,4 GB liberados: 23 abas, 14 apps parados, o WSL não respondeu", F::T12);
        println!("LIBEROU {liberou:.0} de {aviso:.0}");
        assert!(liberou <= aviso);
        let longo = "um-projeto-de-nome-comprido-demais".to_string();
        let pico = |tipo, quem: &[(&str, f32)], dentro: &[(String, f32)]| crate::picos::Pico { inicio: 1, segundos: 20, tipo, maximo: 99.0, quem: quem.iter().map(|q| (q.0.into(), q.1)).collect(), dentro: dentro.to_vec() }.detalhe();
        for s in [pico(crate::picos::Tipo::Cpu, &[("WSL", 100.0)], &[(longo.clone(), 60.0), (longo.clone(), 40.0)]), pico(crate::picos::Tipo::Cpu, &[("WSL", 50.0), ("Antivírus do Windows", 40.0)], &[(longo.clone(), 60.0)]), pico(crate::picos::Tipo::Memoria, &[("WSL", 12.7), ("Antivírus do Windows", 10.4)], &[("cache".into(), 10.0)])] {
            println!("PICO {:.0} de {:.0}: {s}", d.larg(&s, F::T12), LARG - 122.0);
            assert!(d.larg(&s, F::T12) <= LARG - 122.0);
        }
        for n in ["Ubuntu", "Ubuntu-24.04", "docker-desktop", "SUSE-Linux-Enterprise-15-SP5"] {
            let s = frase_wsl(n, 13.8, Some(100.0), |s| d.larg(s, F::T12) <= linha);
            println!("LINHA {:.0} de {linha:.0}: {s}", d.larg(&s, F::T12));
            assert!(d.larg(&s, F::T12) <= linha);
        }
    }

    /// `ping` para o próprio PC no lugar do `wsl.exe`: demora uns 4 segundos e não mexe em nada.
    #[test]
    fn wsl_travado_tem_prazo() {
        let abre = |p: &str, a: &[&str]| Command::new(p).args(a).creation_flags(CREATE_NO_WINDOW.0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        let demora = || abre("ping.exe", &["-n", "5", "127.0.0.1"]);
        let sai = |c: &str| abre("cmd.exe", &["/c", "exit", c]);
        let (pouco, muito) = (Duration::from_millis(300), Duration::from_secs(20));
        let t = Instant::now();
        let mut c = demora().unwrap();
        assert!(termina(&mut c, pouco).is_none());
        assert_eq!(c.wait().unwrap().code(), Some(1), "encerrado por nós");
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
        assert_eq!(termina(&mut sai("3").unwrap(), muito).and_then(|f| f.code()), Some(3));

        assert_eq!([fim_da_parada(demora(), pouco, |ate| !ate.is_zero()), fim_da_parada(demora(), pouco, |_| true)], [TRAVADO, "WSL parado"], "só diz que travou se ele continua lá");
        assert_eq!([fim_da_parada(sai("0"), muito, |_| true), fim_da_parada(sai("0"), muito, |_| false), fim_da_parada(abre("nao-existe-mesmo.exe", &[]), muito, |_| true)], ["WSL parado", "O WSL não parou", "O WSL não parou"]);
        assert_eq!((fim_do_cache(demora(), pouco), fim_do_cache(sai("0"), muito)), (Err(TRAVADO), Ok(())));
        assert!(fim_do_cache(sai("1"), muito).is_err_and(|m| m != TRAVADO));
    }

    /// O que o alerta diria agora, sem mexer em nada. Não roda sozinho.
    #[test]
    #[ignore]
    fn culpado_agora() {
        let mut p = Processos::default();
        for _ in 0..3 {
            let (mut m, t) = (Marca::default(), Instant::now());
            p.le_desde(&mut m);
            std::thread::sleep(Duration::from_millis(250));
            let v = amostra(&mut p, &mut m);
            println!("CULPADO em {:?}: {:?} / {:?} de {v:.1?}", t.elapsed(), culpado(&v, Por::Cpu), culpado(&v, Por::Mem));
            assert!(p.nova(), "devolve a memória");
        }
        let (l, _, w) = lista(&mut p, Por::Cpu);
        println!("LISTA wsl {w:.1?}: {:?}", l.iter().map(|l| (&l.nome, l.cpu, l.protegido)).collect::<Vec<_>>());
    }

    /// Mede de verdade, sem mexer em nada, e mostra quanto custa. Não roda sozinho.
    #[test]
    #[ignore]
    fn amostra_agora() {
        let (mut p, mut m) = (Processos::default(), Marca::default());
        for n in 0..6 {
            let t = Instant::now();
            let v = amostra(&mut p, &mut m);
            println!("AMOSTRA {n} em {:?}: soma {:.1}% {v:.1?}", t.elapsed(), v.iter().map(|x| x.1).sum::<f32>());
            assert!(p.nova() && v.iter().all(|x| x.0 != "pc-island" && (n > 0 || x.1 == 0.0)));
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    /// Usa a área de transferência de verdade e devolve o texto que estava nela. Não roda sozinho.
    #[test]
    #[ignore]
    fn copia_exatamente_o_texto() {
        let le = || { let o = Command::new("powershell.exe").args(["-NoProfile", "-Command", "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-Clipboard -Raw | % { [Console]::Write($_) }"]).output().unwrap(); String::from_utf8(o.stdout).unwrap() };
        let antes = le();
        let texto = "C:\\Usuários\\João ção\\extensao";
        copia_mesmo(texto).unwrap();
        let durante = le();
        copia_mesmo(&antes).unwrap();
        assert_eq!(durante, texto);
    }
}

/// Nome da distribuição padrão, ou nada se o WSL não estiver instalado.
pub fn distro() -> Option<String> {
    let le = |chave: &str, valor: PCWSTR| unsafe {
        let mut b = [0u16; 256];
        let mut n = size_of_val(&b) as u32;
        RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(chave), valor, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)).ok().ok()?;
        Some(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
    };
    let raiz = "Software\\Microsoft\\Windows\\CurrentVersion\\Lxss";
    let id = le(raiz, w!("DefaultDistribution"))?;
    le(&format!("{raiz}\\{id}"), w!("DistributionName"))
}

/// Um programa do próprio Windows, pelo caminho inteiro. Só pelo nome, o Windows procuraria primeiro na pasta da ilha, que
/// pode ser a de Downloads: um arquivo falso com esse nome rodaria no lugar do verdadeiro.
pub fn do_windows(nome: &str) -> std::path::PathBuf {
    let mut b = [0u16; 260];
    let n = unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut b)) } as usize;
    std::path::PathBuf::from(String::from_utf16_lossy(&b[..n.min(b.len())])).join(nome)
}

fn wsl(args: &[&str]) -> std::io::Result<Child> {
    Command::new(if WSL == "wsl.exe" { do_windows(WSL) } else { WSL.into() }).args(args).creation_flags(CREATE_NO_WINDOW.0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
}
/// Roda algo no WSL com uma entrada, e devolve o código de saída e o que foi escrito. Desiste depois de 20 segundos.
pub fn wsl_com(args: &[&str], entrada: &[u8]) -> Option<(i32, Vec<u8>)> { wsl_ate(args, entrada, Duration::from_secs(20)) }
/// O mesmo, com outro prazo.
pub fn wsl_ate(args: &[&str], entrada: &[u8], prazo: Duration) -> Option<(i32, Vec<u8>)> {
    use std::io::{Read, Write};
    let mut f = Command::new(do_windows("wsl.exe")).args(args).creation_flags(CREATE_NO_WINDOW.0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let (mut i, mut o, dados) = (f.stdin.take()?, f.stdout.take()?, entrada.to_vec());
    std::thread::spawn(move || { let _ = i.write_all(&dados); });
    let le = std::thread::spawn(move || { let mut v = Vec::new(); o.read_to_end(&mut v).map(|_| v).ok() });
    if unsafe { WaitForSingleObject(HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&f)), prazo.as_millis() as u32) } != WAIT_OBJECT_0 { let _ = f.kill(); return None }
    Some((f.wait().ok()?.code()?, le.join().ok()??))
}
pub fn agora() -> Option<f32> { mem_wsl(&Processos::default().le()) }

fn espera(ate: Duration, mut pronto: impl FnMut() -> bool) -> bool {
    let fim = Instant::now() + ate;
    loop {
        if pronto() { return true }
        if Instant::now() > fim { return false }
        std::thread::sleep(Duration::from_millis(400));
    }
}

/// Com o WSL travado o `wsl.exe` não volta nunca, e nos relatos só reiniciar o PC resolve.
pub const TRAVADO: &str = "O WSL não respondeu. Reinicie o PC se continuar assim";

/// Espera o programa sair. Se passar do prazo, encerra o programa e devolve nada.
fn termina(c: &mut Child, prazo: Duration) -> Option<ExitStatus> {
    let mut saiu = None;
    espera(prazo, || match c.try_wait() { Ok(None) => false, r => { saiu = r.ok().flatten(); true } });
    // Sem esperar por ele depois: preso no Windows, seguraria esta thread também.
    if saiu.is_none() { let _ = c.kill(); }
    saiu
}

/// `parou` diz se o WSL já não existe, esperando por isso até o tempo dado.
fn fim_da_parada(c: std::io::Result<Child>, prazo: Duration, parou: impl FnOnce(Duration) -> bool) -> &'static str {
    match c.map(|mut c| termina(&mut c, prazo)) {
        Err(_) => "O WSL não parou",
        // O WSL pode ter parado e só o `wsl.exe` não ter voltado. O prazo já passou: olha uma vez.
        Ok(None) => if parou(Duration::ZERO) { "WSL parado" } else { TRAVADO },
        Ok(Some(_)) => if parou(Duration::from_secs(15)) { "WSL parado" } else { "O WSL não parou" },
    }
}

pub fn wsl_para(s: &Saida) {
    let s = s.clone();
    std::thread::spawn(move || {
        if finge_wsl() { return s.manda(Evento::WslFim(None, "WSL parado".into())) }
        let r = fim_da_parada(wsl(&["--shutdown"]), Duration::from_secs(30), |ate| espera(ate, || agora().is_none()));
        s.manda(Evento::WslFim(agora(), r.into()));
    });
}

pub fn wsl_inicia(s: &Saida) {
    let s = s.clone();
    std::thread::spawn(move || {
        if finge_wsl() { return s.manda(Evento::WslFim(Some(1.2), "WSL ligado".into())) }
        // Sem nada rodando o WSL desliga sozinho em segundos; este `sleep` o mantém ligado até você parar.
        let mut filho = wsl(&["--exec", "sleep", "infinity"]).ok();
        let ok = espera(Duration::from_secs(30), || agora().is_some() || !matches!(filho.as_mut().map(|c| c.try_wait()), Some(Ok(None))));
        let w = agora();
        s.manda(Evento::WslFim(w, if ok && w.is_some() { "WSL ligado".into() } else { "O WSL não iniciou".into() }));
    });
}

fn fim_do_cache(c: std::io::Result<Child>, prazo: Duration) -> std::result::Result<(), &'static str> {
    match c.map(|mut c| termina(&mut c, prazo)) { Ok(None) => Err(TRAVADO), Ok(Some(f)) if f.success() => Ok(()), _ => Err("Não foi possível liberar o cache do WSL") }
}

/// Devolve o cache do Linux ao Windows: a memória do WSL antes e depois, ou por que não deu. `prazo` é o do Linux
/// responder, e `total` o de tudo, com a espera pela memória.
fn cache_wsl(prazo: Duration, total: Duration) -> std::result::Result<(f32, f32), &'static str> {
    let (ini, antes) = (Instant::now(), agora().unwrap_or(0.0));
    fim_do_cache(wsl(&["-u", "root", "--exec", "sh", "-c", "sync; echo 3 > /proc/sys/vm/drop_caches"]), prazo)?;
    // O Windows recebe a memória de volta aos poucos: espera ela parar de cair.
    let (mut w, mut parada) = (antes, 0);
    for _ in 0..25 {
        std::thread::sleep(Duration::from_secs(1));
        let n = agora().unwrap_or(0.0);
        parada = if (w - n).abs() < 0.05 { parada + 1 } else { 0 };
        w = n;
        if parada == 4 || ini.elapsed() >= total { break }
    }
    Ok((antes, w))
}

pub fn wsl_libera(s: &Saida) {
    let s = s.clone();
    std::thread::spawn(move || {
        if finge_wsl() { return s.manda(Evento::WslFim(Some(3.8), "Cache liberado, WSL foi de 12,7 para 3,8 GB".into())) }
        let r = cache_wsl(Duration::from_secs(60), Duration::from_secs(90));
        s.manda(Evento::WslFim(agora(), match r {
            Err(m) => m.into(),
            Ok((a, d)) if a - d >= 0.1 => format!("Cache liberado, WSL foi de {} para {} GB", crate::num(a, 1), crate::num(d, 1)),
            _ => "O WSL não tinha cache para devolver".into(),
        }));
    });
}

/// A parte do "Liberar memória" que não depende do navegador: programas parados e o cache do WSL, se estiver ligado.
/// Quem pediu desiste em 50 segundos: o WSL tem 40, para a conta dos programas chegar a tempo mesmo com ele travado.
pub fn libera(s: &Saida, ini: Instant) {
    let s = s.clone();
    std::thread::spawn(move || {
        if cfg!(test) || crate::som::SO.is_some() { std::thread::sleep(Duration::from_secs(2)); return s.manda(Evento::Liberou { ini, apps: 7, wsl: Some(true) }) }
        const LIMITE: Duration = Duration::from_secs(40);
        let apps = recolhe();
        let wsl = if agora().is_none_or(|m| m <= 1.0) { Some(false) } else { match cache_wsl(LIMITE, LIMITE) { Err(TRAVADO) => None, r => Some(r.is_ok_and(|(a, d)| a - d >= 0.1)) } };
        s.manda(Evento::Liberou { ini, apps, wsl });
    });
}
