//! Volume por aba. O Windows só enxerga o navegador inteiro, então uma extensão conta quais abas têm som.
//!
//! O navegador abre este mesmo executável como ponte ("native messaging"): ela só repassa mensagens entre
//! a extensão e a ilha, por um canal local que não aceita conexões de fora do PC.
use crate::som::Volume;
use crate::trabalho::{Evento, Saida};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, INFINITE};
use windows::Win32::System::IO::*;

const ID: &str = "fdihpdmdogjbgmdajkdeioamjbclidbg";
/// A mesma extensão, instalada pela Chrome Web Store. A loja dá outro ID.
const ID_LOJA: &str = "kemdmhobkcdakmpghnkabakbaekdpnnm";
const HOST: &str = "com.pcisland.abas";
const NAVEGADORES: [&str; 4] = ["Google\\Chrome", "Microsoft\\Edge", "BraveSoftware\\Brave-Browser", "Chromium"];
const MAIOR: usize = 512 << 10;
const MANIFESTO: &str = include_str!("../extensao/manifest.json");
const FUNDO: &str = include_str!("../extensao/fundo.js");
const PAGINA: &str = include_str!("../extensao/pagina.js");

/// Compara versões como "1.5" e "1.5.1", número a número.
fn mais_velha(a: &str, b: &str) -> bool {
    let n = |v: &str| { let mut r = [0u32; 4]; for (r, p) in r.iter_mut().zip(v.split('.')) { *r = p.parse().unwrap_or(0) } r };
    n(a) < n(b)
}
fn versao_nova() -> &'static str { MANIFESTO.split("\"version\": \"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("") }

#[derive(Clone, PartialEq, Debug)]
pub struct Aba { pub conexao: u32, pub id: i64, pub titulo: String, pub vol: Volume, pub tocando: bool }

/// Pedido para descansar abas: esperando o navegador ou com a resposta ainda não lida.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Descanso { Esperando, Feito(usize) }

struct Ligacao { n: u32, cano: Arc<Cano>, navegador: String, versao: String, abas: Vec<Aba>, paradas: Option<usize>, descanso: Option<Descanso> }
impl Ligacao {
    /// A extensão sabe descansar abas desde a 1.5. Das antigas não se espera resposta.
    fn descansa(&self) -> bool {
        let mut v = self.versao.split('.').map(|x| x.parse().unwrap_or(0u32));
        (v.next().unwrap_or(0), v.next().unwrap_or(0)) >= (1, 5)
    }
}

#[derive(Clone, Default)]
pub struct Abas { l: Arc<Mutex<Vec<Ligacao>>> }

impl Abas {
    pub fn conectado(&self) -> bool { !self.l.lock().unwrap().is_empty() }
    /// O navegador ainda usa arquivos antigos da extensão? Quem recarrega é o usuário, para não cair no meio de uma chamada.
    /// A da loja se atualiza sozinha e pode estar à frente da que vem na ilha: isso não é problema.
    pub fn antiga(&self) -> bool { self.l.lock().unwrap().iter().any(|l| mais_velha(&l.versao, versao_nova())) }
    pub fn tem(&self, marca: &str) -> bool { self.l.lock().unwrap().iter().any(|l| l.navegador == marca) }
    /// Abas por navegador, com o nome que a extensão informou. Quem tem a extensão da loja e a instalada à mão ao mesmo
    /// tempo manda cada aba duas vezes: vale a primeira. O número da aba não se repete entre perfis do mesmo navegador.
    pub fn todas(&self) -> Vec<(String, Vec<Aba>)> {
        let mut r: Vec<(String, Vec<Aba>)> = Vec::new();
        for l in self.l.lock().unwrap().iter() {
            let novas = l.abas.iter().filter(|a| !r.iter().any(|(n, v)| *n == l.navegador && v.iter().any(|b| b.id == a.id))).cloned().collect();
            r.push((l.navegador.clone(), novas));
        }
        r
    }

    /// Pede um resumo de como a página toca o som, gravado em `diagnostico.txt`. Fica só neste PC.
    pub fn diagnostica(&self, conexao: u32, id: i64) { if let Some(l) = self.l.lock().unwrap().iter().find(|l| l.n == conexao) { let _ = l.cano.quadro(&format!("diag {id}")); } }

    pub fn pede(&self, conexao: u32, id: i64, vol: Volume, so_mudo: bool) {
        let mut l = self.l.lock().unwrap();
        let Some(l) = l.iter_mut().find(|l| l.n == conexao) else { return };
        if let Some(a) = l.abas.iter_mut().find(|a| a.id == id) { a.vol = vol }
        let _ = l.cano.quadro(&if so_mudo { format!("m {id} {}", vol.mudo as u8) } else { format!("v {id} {:.0}", vol.pct) });
    }

    /// Pergunta a cada navegador quantas abas estão sem uso há mais de `min` minutos. Avisa com `Evento::Abas`.
    pub fn conta_paradas(&self, min: u32) { for l in self.l.lock().unwrap().iter().filter(|l| l.descansa()) { let _ = l.cano.quadro(&format!("conta {min}")); } }
    /// Soma das últimas respostas; `None` se ninguém respondeu. É o máximo: as abas com algo digitado só são descobertas ao descansar.
    pub fn paradas(&self) -> Option<usize> { self.l.lock().unwrap().iter().filter_map(|l| l.paradas).reduce(|a, b| a + b) }

    /// Tira da memória as abas sem uso há mais de `min` minutos. Avisa com `Evento::Abas`.
    pub fn descansa(&self, min: u32) {
        for l in self.l.lock().unwrap().iter_mut().filter(|l| l.descansa() && l.descanso != Some(Descanso::Esperando)) {
            l.descanso = l.cano.quadro(&format!("descansa {min}")).ok().map(|_| Descanso::Esperando);
        }
    }
    /// Quantas abas dormiram no último `descansa`, uma vez só e quando todos os navegadores tiverem respondido.
    pub fn descansadas(&self) -> Option<usize> {
        let mut l = self.l.lock().unwrap();
        if l.iter().any(|l| l.descanso == Some(Descanso::Esperando)) { return None }
        l.iter_mut().filter_map(|l| match l.descanso.take()? { Descanso::Feito(n) => Some(n), _ => None }).reduce(|a, b| a + b)
    }

    /// Guarda o que um navegador disse. `false` se não muda nada para a ilha.
    fn recebe(&self, n: u32, cano: &Arc<Cano>, m: Msg) -> bool {
        let mut l = self.l.lock().unwrap();
        match (l.iter_mut().find(|l| l.n == n), m) {
            (Some(l), Msg::Lista(_, versao, abas)) => (l.versao, l.abas) = (versao, abas),
            (None, Msg::Lista(navegador, versao, abas)) => l.push(Ligacao { n, cano: cano.clone(), navegador, versao, abas, paradas: None, descanso: None }),
            (Some(l), Msg::Paradas(q)) => l.paradas = Some(q),
            (Some(l), Msg::Descanso(q)) if l.descanso == Some(Descanso::Esperando) => l.descanso = Some(Descanso::Feito(q)),
            _ => return false,
        }
        true
    }
}

/// Canal local de mão dupla. Leitura e escrita correm ao mesmo tempo, por isso usam E/S sobreposta.
struct Cano(HANDLE);
unsafe impl Send for Cano {}
unsafe impl Sync for Cano {}
impl Drop for Cano { fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } } }

impl Cano {
    fn faz(&self, f: impl FnOnce(*mut OVERLAPPED) -> Result<()>) -> Result<usize> {
        unsafe {
            let ev = Owned::new(CreateEventW(None, true, false, None)?);
            let mut o = OVERLAPPED { hEvent: *ev, ..Default::default() };
            if let Err(e) = f(&mut o) { if e.code() != ERROR_IO_PENDING.to_hresult() { return Err(e) } }
            let mut n = 0;
            GetOverlappedResultEx(self.0, &o, &mut n, INFINITE, false)?;
            Ok(n as usize)
        }
    }
    fn enche(&self, b: &mut [u8]) -> Result<()> {
        let mut i = 0;
        while i < b.len() {
            let n = self.faz(|o| unsafe { ReadFile(self.0, Some(&mut b[i..]), None, Some(o)) })?;
            if n == 0 { return Err(ERROR_BROKEN_PIPE.into()) }
            i += n;
        }
        Ok(())
    }
    fn le(&self) -> Result<Vec<u8>> {
        let mut t = [0u8; 4];
        self.enche(&mut t)?;
        let n = u32::from_le_bytes(t) as usize;
        if n > MAIOR { return Err(ERROR_INVALID_DATA.into()) }
        let mut b = vec![0; n];
        self.enche(&mut b)?;
        Ok(b)
    }
    fn escreve(&self, dados: &[u8]) -> Result<()> {
        let mut q = (dados.len() as u32).to_le_bytes().to_vec();
        q.extend_from_slice(dados);
        let mut i = 0;
        while i < q.len() { i += self.faz(|o| unsafe { WriteFile(self.0, Some(&q[i..]), None, Some(o)) })?; }
        Ok(())
    }
    /// Manda um texto simples (sem aspas nem barras) como mensagem JSON.
    fn quadro(&self, s: &str) -> Result<()> { self.escreve(format!("\"{s}\"").as_bytes()) }
}

/// Um canal por usuário do Windows. Os testes usam outro, para não falar com o navegador de verdade.
fn canal() -> HSTRING {
    let teste = if crate::som::SO.is_some() { "teste-" } else { "" };
    HSTRING::from(format!("\\\\.\\pipe\\pc-island-{teste}{}", std::env::var("USERNAME").unwrap_or_default()))
}

/// Lado da ilha: atende um navegador por vez e volta a esperar o próximo.
pub fn atende(abas: Abas, s: Saida) {
    let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(move || for n in 1u32.. {
        let h = unsafe { CreateNamedPipeW(&canal(), PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED, PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES, 16384, 16384, 0, None) };
        if h.is_invalid() { std::thread::sleep(Duration::from_secs(5)); continue }
        let cano = Arc::new(Cano(h));
        match cano.faz(|o| unsafe { ConnectNamedPipe(h, Some(o)) }) {
            Ok(_) => {}
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => {}
            Err(_) => continue,
        }
        let (abas, s) = (abas.clone(), s.clone());
        let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(move || {
            let _ = cano.quadro("lista");
            while let Ok(b) = cano.le() {
                match texto_json(&b).and_then(|t| separa(&t, n)) {
                    Some(Msg::Diag(d)) => if let Some(p) = pasta() { let _ = std::fs::write(p.join("diagnostico.txt"), d); },
                    Some(m) => if abas.recebe(n, &cano, m) { s.manda(Evento::Abas) },
                    None => {}
                }
            }
            abas.l.lock().unwrap().retain(|l| l.n != n);
            s.manda(Evento::Abas);
        });
    });
}

#[derive(PartialEq, Debug)]
enum Msg { Diag(String), Paradas(usize), Descanso(usize), Lista(String, String, Vec<Aba>) }

/// O tipo da mensagem vem na primeira linha; a lista de abas começa pelo nome do navegador.
fn separa(t: &str, conexao: u32) -> Option<Msg> {
    if let Some(d) = t.strip_prefix("diag\n") { return Some(Msg::Diag(d.into())) }
    let mut l = t.split('\n');
    let tipo = l.next()?;
    let mut num = || l.next()?.parse::<usize>().ok().filter(|n| *n < 100_000);
    match tipo {
        "paradas" => { let n = num()?; num()?; Some(Msg::Paradas(n)) }
        "descanso" => num().map(Msg::Descanso),
        _ => interpreta(t, conexao).map(|(nav, versao, abas)| Msg::Lista(nav, versao, abas)),
    }
}

/// Primeira linha, o navegador e a versão da extensão; as outras, "id, volume, mudo, tocando, título" separados por tab.
fn interpreta(t: &str, conexao: u32) -> Option<(String, String, Vec<Aba>)> {
    let mut l = t.split('\n');
    let (nav, versao) = { let p = l.next()?; p.split_once('\t').unwrap_or((p, "")) };
    let abas = l.take(50).filter_map(|x| {
        let mut c = x.splitn(5, '\t');
        let id = c.next()?.parse().ok()?;
        let pct = c.next()?.parse::<f32>().ok()?.clamp(0.0, 100.0);
        let (mudo, tocando) = (c.next()? == "1", c.next()? == "1");
        Some(Aba { conexao, id, titulo: c.next()?.chars().filter(|c| !c.is_control()).take(120).collect(), vol: Volume { pct, mudo }, tocando })
    }).collect();
    Some((nav.chars().take(40).collect(), versao.into(), abas))
}

/// Conteúdo de uma mensagem que é só um texto JSON: `"..."`.
fn texto_json(b: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(b).ok()?.trim().strip_prefix('"')?.strip_suffix('"')?;
    let mut u: Vec<u16> = Vec::with_capacity(s.len());
    let mut c = s.chars();
    while let Some(x) = c.next() {
        if x != '\\' { u.extend_from_slice(x.encode_utf16(&mut [0; 2])); continue }
        u.push(match c.next()? {
            'n' => 10, 't' => 9, 'r' => 13, 'b' => 8, 'f' => 12,
            'u' => { let h: String = c.by_ref().take(4).collect(); u16::from_str_radix(&h, 16).ok()? }
            o => o as u16,
        });
    }
    Some(String::from_utf16_lossy(&u))
}

/// O navegador abriu este executável como ponte?
pub fn eh_ponte(args: &[String]) -> bool { args.iter().any(|a| a.starts_with("chrome-extension://")) }

/// Lado do navegador: repassa mensagens e reconecta se a ilha fechar e abrir. Acaba quando o navegador fecha.
pub fn ponte() {
    let atual: Arc<Mutex<Option<Arc<Cano>>>> = Default::default();
    let a = atual.clone();
    std::thread::spawn(move || {
        let mut e = std::io::stdin().lock();
        loop {
            let mut t = [0u8; 4];
            if e.read_exact(&mut t).is_err() { std::process::exit(0) }
            let n = u32::from_le_bytes(t) as usize;
            if n > MAIOR { std::process::exit(1) }
            let mut b = vec![0; n];
            if e.read_exact(&mut b).is_err() { std::process::exit(0) }
            let c = a.lock().unwrap().clone();
            if let Some(c) = c { let _ = c.escreve(&b); }
        }
    });
    loop {
        // SECURITY_IDENTIFICATION: quem estiver do outro lado não pode agir em nome do usuário.
        let h = unsafe { CreateFileW(&canal(), GENERIC_READ.0 | GENERIC_WRITE.0, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, None) };
        if let Ok(h) = h {
            let c = Arc::new(Cano(h));
            *atual.lock().unwrap() = Some(c.clone());
            while let Ok(b) = c.le() {
                let mut s = std::io::stdout().lock();
                if s.write_all(&(b.len() as u32).to_le_bytes()).and_then(|_| s.write_all(&b)).and_then(|_| s.flush()).is_err() { return }
            }
            *atual.lock().unwrap() = None;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

pub(crate) fn pasta() -> Option<std::path::PathBuf> { Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("PC Island")) }

fn grava(ext: &std::path::Path) -> Option<()> {
    std::fs::write(ext.join("fundo.js"), FUNDO).ok()?;
    std::fs::write(ext.join("pagina.js"), PAGINA).ok()?;
    std::fs::write(ext.join("manifest.json"), MANIFESTO).ok()
}

pub fn pasta_da_extensao() -> Option<std::path::PathBuf> { pasta().map(|p| p.join("extensao")).filter(|e| e.is_dir()) }

/// Ao iniciar, deixa a extensão e a ponte iguais às deste executável. Assim tudo continua funcionando quando o app é
/// atualizado ou muda de pasta, e a extensão da loja se conecta sem nenhum passo na ilha.
pub fn atualiza() { prepara(); }

/// Um navegador instalado neste PC que aceita a extensão.
pub struct Navegador { pub nome: &'static str, pub marca: &'static str, pub endereco: &'static str, pub exe: String }

pub fn navegadores() -> Vec<Navegador> {
    let exe = |arq: &str| [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|raiz| unsafe {
        let mut b = [0u16; 600];
        let mut n = size_of_val(&b) as u32;
        let k = HSTRING::from(format!("Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{arq}"));
        RegGetValueW(raiz, &k, None, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)).ok().ok()?;
        Some(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]).trim_matches('"').to_string())
    });
    [("Chrome", "Google Chrome", "chrome://extensions", "chrome.exe"), ("Edge", "Microsoft Edge", "edge://extensions", "msedge.exe"), ("Brave", "Brave", "brave://extensions", "brave.exe")]
        .into_iter().filter_map(|(nome, marca, endereco, arq)| Some(Navegador { nome, marca, endereco, exe: exe(arq)? })).collect()
}

/// Grava a extensão e avisa os navegadores onde está a ponte. Devolve a pasta que o usuário vai carregar.
pub fn prepara() -> Option<std::path::PathBuf> {
    if crate::som::SO.is_some() { return pasta_da_extensao() }
    let p = pasta()?;
    let ext = p.join("extensao");
    std::fs::create_dir_all(&ext).ok()?;
    grava(&ext)?;
    let exe = std::env::current_exe().ok()?.display().to_string().replace('\\', "\\\\");
    let man = p.join("ponte.json");
    std::fs::write(&man, format!("{{\n  \"name\": \"{HOST}\",\n  \"description\": \"PC Island\",\n  \"path\": \"{exe}\",\n  \"type\": \"stdio\",\n  \"allowed_origins\": [\"chrome-extension://{ID}/\", \"chrome-extension://{ID_LOJA}/\"]\n}}\n")).ok()?;
    let u: Vec<u16> = man.display().to_string().encode_utf16().chain([0]).collect();
    for n in NAVEGADORES {
        // Só onde o navegador existe para este usuário.
        let raiz = HSTRING::from(format!("Software\\{n}"));
        let mut k = HKEY::default();
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, &raiz, None, KEY_READ, &mut k).is_err() { continue }
            let _ = RegCloseKey(k);
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(format!("Software\\{n}\\NativeMessagingHosts\\{HOST}")), None, REG_SZ.0, Some(u.as_ptr().cast()), (u.len() * 2) as u32);
        }
    }
    Some(ext)
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn le_a_mensagem_da_extensao() {
        let m = r#""Google Chrome\t1.1\n12\t40\t0\t1\tVídeo \"legal\" \u00e9 \ud83c\udfb5\n7\t999\t1\t0\tOutra\nlixo\n8\tx\t0\t0\tz""#;
        let (n, v, a) = interpreta(&texto_json(m.as_bytes()).unwrap(), 3).unwrap();
        assert_eq!((n.as_str(), v.as_str()), ("Google Chrome", "1.1"));
        assert_eq!(interpreta("Brave", 1).unwrap().1, "");
        assert!(versao_nova().starts_with(|c: char| c.is_ascii_digit()));
        assert_eq!(a.len(), 2);
        assert_eq!((a[0].id, a[0].vol.pct, a[0].vol.mudo, a[0].tocando, a[0].titulo.as_str()), (12, 40.0, false, true, "Vídeo \"legal\" é 🎵"));
        assert_eq!((a[1].vol.pct, a[1].vol.mudo), (100.0, true));
        for ruim in ["", "\"", "{}", "\"\\", "\"\\u12\"", "null"] { let _ = texto_json(ruim.as_bytes()); }
    }
    #[test]
    fn separa_os_tipos_de_mensagem() {
        let le = |m: &str| separa(&texto_json(m.as_bytes()).unwrap(), 3);
        assert_eq!(le(r#""paradas\n12\n40""#), Some(Msg::Paradas(12)));
        assert_eq!(le(r#""descanso\n0""#), Some(Msg::Descanso(0)));
        assert_eq!(le(r#""diag\n[{\"a\": 1}]""#), Some(Msg::Diag("[{\"a\": 1}]".into())));
        for ruim in ["paradas", "paradas\\n3", "paradas\\nx\\n4", "paradas\\n-1\\n4", "paradas\\n99999999999999999999\\n4", "descanso", "descanso\\n", "descanso\\n1.5"] {
            assert_eq!(le(&format!("\"{ruim}\"")), None, "{ruim}");
        }
        assert!(matches!(le(r#""Brave\t1.5\n7\t100\t0\t1\tparadas""#), Some(Msg::Lista(n, v, a)) if n == "Brave" && v == "1.5" && a.len() == 1));
    }

    /// Um canal só deste teste, com as duas pontas: a da ilha e a do navegador.
    fn par(nome: &str) -> (Arc<Cano>, Cano) {
        let nome = HSTRING::from(format!("\\\\.\\pipe\\pc-island-unidade-{nome}-{}", std::process::id()));
        unsafe {
            let a = CreateNamedPipeW(&nome, PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED, PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS, 1, 4096, 4096, 0, None);
            assert!(!a.is_invalid());
            (Arc::new(Cano(a)), Cano(CreateFileW(&nome, GENERIC_READ.0 | GENERIC_WRITE.0, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None).unwrap()))
        }
    }
    #[test]
    fn soma_os_navegadores_ao_descansar_abas() {
        let abas = Abas::default();
        let (novo, antigo) = (["n1", "n2"].map(par), par("velho"));
        let ouve = |c: &Cano| String::from_utf8(c.le().unwrap()).unwrap();
        let diz = |n: u32, c: &Arc<Cano>, t: &str| abas.recebe(n, c, separa(t, n).unwrap());
        assert!(!diz(1, &novo[0].0, "paradas\n3\n9"), "ainda não se apresentou");
        abas.descansa(30);
        assert_eq!((abas.paradas(), abas.descansadas()), (None, None));
        diz(9, &antigo.0, "Brave\t1.4");
        abas.conta_paradas(30);
        abas.descansa(30);
        assert_eq!((abas.paradas(), abas.descansadas()), (None, None));
        for (i, c) in novo.iter().enumerate() { diz(i as u32 + 1, &c.0, "Google Chrome\t1.5"); }

        abas.conta_paradas(30);
        for c in &novo { assert_eq!(ouve(&c.1), "\"conta 30\""); }
        assert_eq!(abas.paradas(), None);
        assert!(diz(1, &novo[0].0, "paradas\n3\n9"));
        assert_eq!(abas.paradas(), Some(3));
        diz(2, &novo[1].0, "paradas\n4\n9");
        assert_eq!(abas.paradas(), Some(7));

        assert!(!diz(1, &novo[0].0, "descanso\n8"), "ninguém pediu");
        abas.descansa(45);
        abas.descansa(45); // clique repetido: não pede de novo
        for c in &novo { assert_eq!(ouve(&c.1), "\"descansa 45\""); }
        diz(1, &novo[0].0, "descanso\n2");
        assert_eq!(abas.descansadas(), None, "falta o outro navegador");
        diz(2, &novo[1].0, "Google Chrome\t1.5"); // uma lista no meio não apaga a espera nem a conta
        assert_eq!((abas.descansadas(), abas.paradas()), (None, Some(7)));
        diz(2, &novo[1].0, "descanso\n0");
        assert_eq!((abas.descansadas(), abas.descansadas()), (Some(2), None));

        // Um navegador que fecha no meio não prende a resposta do outro.
        abas.descansa(45);
        diz(1, &novo[0].0, "descanso\n1");
        abas.l.lock().unwrap().retain(|l| l.n != 2);
        assert_eq!((abas.descansadas(), abas.paradas()), (Some(1), Some(3)));
        assert_eq!(ouve(&novo[0].1), "\"descansa 45\"");
    }
    #[test]
    fn extensao_instalada_duas_vezes_nao_repete_abas() {
        let abas = Abas::default();
        let c = ["d1", "d2", "d3"].map(par);
        for (i, t) in ["Google Chrome\t1.5\n7\t100\t0\t1\tA\n8\t100\t0\t1\tB", "Google Chrome\t1.5\n7\t100\t0\t1\tA\n9\t100\t0\t1\tC", "Brave\t1.5\n7\t100\t0\t1\tD"].iter().enumerate() { abas.recebe(i as u32 + 1, &c[i].0, separa(t, i as u32 + 1).unwrap()); }
        assert_eq!(abas.todas().iter().map(|(_, v)| v.iter().map(|a| a.id).collect::<Vec<_>>()).collect::<Vec<_>>(), [vec![7, 8], vec![9], vec![7]]);
    }
    #[test]
    fn so_versao_menor_e_antiga() {
        for (a, b) in [("1.4", "1.5"), ("1.5", "1.5.1"), ("1.9", "1.10"), ("", "1.5"), ("lixo", "1.5")] { assert!(mais_velha(a, b) && !mais_velha(b, a), "{a} {b}") }
        assert!(!mais_velha("1.5", "1.5") && !mais_velha("1.5.0", "1.5"));
    }
    #[test]
    fn so_a_extensao_nova_descansa_abas() {
        let l = |v: &str| Ligacao { n: 1, cano: Arc::new(Cano(INVALID_HANDLE_VALUE)), navegador: String::new(), versao: v.into(), abas: vec![], paradas: None, descanso: None }.descansa();
        for v in ["1.5", "1.5.1", "1.10", "2", "2.0", versao_nova()] { assert!(l(v), "{v}") }
        for v in ["", "1", "1.4", "1.4.9", "0.9", "lixo"] { assert!(!l(v), "{v}") }
    }
}
