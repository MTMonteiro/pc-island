//! Tudo que pode demorar roda fora da interface: lista de apps, encerrar processos e WSL.
use crate::leitura::GB;
use crate::processos::*;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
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
}

pub enum Evento {
    Lista { por: Por, linhas: Vec<Linha>, procs: usize, wsl: Option<f32> },
    Alerta { por: Por, linha: Option<Linha> },
    Wsl(Option<f32>),
    /// Os programas mais pesados desde a medida anterior: nome, % do PC inteiro e GB.
    Picos(Vec<(String, f32, f32)>),
    /// Fim de uma ação no WSL: estado final e o que dizer.
    WslFim(Option<f32>, String),
    Aviso(String),
    Som(crate::som::Estado),
    /// A lista de abas de algum navegador mudou.
    Abas,
    /// Quantos programas tiveram a memória recolhida, e se o WSL devolveu cache.
    Liberou { apps: usize, wsl: bool },
    /// O microfone está mudo?
    Mic(bool),
    Midia(Option<crate::midia::Faixa>),
    /// Os avisos do Claude Code foram ligados ou desligados, ou não deu.
    ClaudeMudou { liga: bool, ok: bool, texto: String },
    Servicos(crate::servicos::Lido),
    /// Uma placa de vídeo está ligada mas não funciona.
    PlacaParada(String),
    Limites(Vec<crate::limites::Conta>),
    /// A janela de login do Claude Code fechou, tenha dado certo ou não.
    Entrou,
    /// Resposta do GitHub: `None` se não deu para perguntar; dentro, a versão nova, se houver.
    Versao { achou: Option<Option<crate::atualiza::Nova>>, pediu: bool },
    Trocou(std::result::Result<(), &'static str>),
    Uso(crate::sensores::Uso),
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

fn mem_wsl(g: &[Grupo]) -> Option<f32> { g.iter().find(|g| eh_wsl(&g.exe)).map(|g| g.mem as f32 / GB) }

fn laco(rp: Receiver<Pedido>, s: Saida) {
    let mut p = Processos::default();
    let mut marca = Marca::default();
    while let Ok(ped) = rp.recv() {
        match ped {
            Pedido::Solta => p.solta(),
            Pedido::Picos => s.manda(Evento::Picos(amostra(&mut p, &mut marca))),
            Pedido::SoltaPicos => marca = Marca::default(),
            Pedido::GravaPicos(t) => crate::picos::grava(&t),
            Pedido::Wsl => { let w = mem_wsl(&p.le()); p.solta(); s.manda(Evento::Wsl(w)) }
            Pedido::Lista(por) => { let (linhas, procs, wsl) = lista(&mut p, por); s.manda(Evento::Lista { por, linhas, procs, wsl }) }
            Pedido::Alerta(por) => {
                let (l, _, _) = lista(&mut p, por);
                p.solta();
                s.manda(Evento::Alerta { por, linha: l.into_iter().find(|l| !l.protegido) })
            }
        }
    }
}

fn lista(p: &mut Processos, por: Por) -> (Vec<Linha>, usize, Option<f32>) {
    let mut v = if p.nova() && por != Por::Mem {
        // CPU e GPU são diferenças entre duas leituras; a primeira vez precisa das duas.
        p.le();
        if let Por::Gpu(l) = por { p.le_gpu(&mut [], l) }
        std::thread::sleep(Duration::from_millis(250));
        p.le()
    } else { p.le() };
    match por { Por::Gpu(l) => p.le_gpu(&mut v, l), _ => p.fecha_gpu() }
    let (procs, wsl) = (v.iter().map(|g| g.pids.len()).sum(), mem_wsl(&v));
    v.retain(|g| !eh_wsl(&g.exe) && g.exe != "pc-island.exe");
    let chave = |g: &Grupo| match por { Por::Mem => g.mem as f32, Por::Cpu => g.cpu, Por::Gpu(_) => g.gpu };
    v.sort_by(|a, b| chave(b).total_cmp(&chave(a)));
    // Executáveis com o mesmo nome amigável viram um app só (os três do League of Legends, por exemplo).
    let mut l: Vec<Linha> = Vec::new();
    for g in v.iter().take(14).filter(|g| chave(g) > 0.0) {
        let r = p.rotulo(g);
        let (mem, n) = (g.mem as f32 / GB, g.pids.len());
        match l.iter_mut().find(|x| x.nome == r.nome && x.protegido == r.protegido) {
            Some(x) => { x.exes.push(g.exe.clone()); x.n += n; x.mem += mem; x.cpu += g.cpu; x.gpu = (x.gpu + g.gpu).min(100.0) }
            None => l.push(Linha { nome: r.nome, exes: vec![g.exe.clone()], n, mem, cpu: g.cpu, gpu: g.gpu, protegido: r.protegido }),
        }
    }
    l.sort_by(|a, b| b.valor(por).total_cmp(&a.valor(por)));
    l.truncate(5);
    (l, procs, wsl)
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
        "System" | "Registry" | "Memory Compression" | "Secure System" => "Sistema do Windows",
        _ => return None,
    })
}

/// Pede para as janelas fecharem, espera até 3 segundos e só então força o que sobrou.
pub fn encerra(s: &Saida, l: Linha) {
    let s = s.clone();
    std::thread::spawn(move || {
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
    fn nomes_que_a_pessoa_entende() {
        for (e, n) in [("vmmemWSL", Some("WSL")), ("MsMpEng.exe", Some("Antivírus do Windows")), ("chrome.exe", None)] { assert_eq!(conhecido(e), n) }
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

fn wsl(args: &[&str]) -> std::io::Result<Child> {
    Command::new(WSL).args(args).creation_flags(CREATE_NO_WINDOW.0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
}
/// Roda algo no WSL com uma entrada, e devolve o código de saída e o que foi escrito. Desiste depois de 20 segundos.
pub fn wsl_com(args: &[&str], entrada: &[u8]) -> Option<(i32, Vec<u8>)> {
    use std::io::{Read, Write};
    let mut f = Command::new("wsl.exe").args(args).creation_flags(CREATE_NO_WINDOW.0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let (mut i, mut o, dados) = (f.stdin.take()?, f.stdout.take()?, entrada.to_vec());
    std::thread::spawn(move || { let _ = i.write_all(&dados); });
    let le = std::thread::spawn(move || { let mut v = Vec::new(); o.read_to_end(&mut v).map(|_| v).ok() });
    if !espera(Duration::from_secs(20), || !matches!(f.try_wait(), Ok(None))) { let _ = f.kill(); return None }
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

pub fn wsl_para(s: &Saida) {
    let s = s.clone();
    std::thread::spawn(move || {
        let ok = wsl(&["--shutdown"]).and_then(|mut c| c.wait()).is_ok() && espera(Duration::from_secs(15), || agora().is_none());
        s.manda(Evento::WslFim(agora(), if ok { "WSL parado".into() } else { "O WSL não parou".into() }));
    });
}

pub fn wsl_inicia(s: &Saida) {
    let s = s.clone();
    std::thread::spawn(move || {
        // Sem nada rodando o WSL desliga sozinho em segundos; este `sleep` o mantém ligado até você parar.
        let mut filho = wsl(&["--exec", "sleep", "infinity"]).ok();
        let ok = espera(Duration::from_secs(30), || agora().is_some() || !matches!(filho.as_mut().map(|c| c.try_wait()), Some(Ok(None))));
        let w = agora();
        s.manda(Evento::WslFim(w, if ok && w.is_some() { "WSL ligado".into() } else { "O WSL não iniciou".into() }));
    });
}

/// Devolve o cache do Linux ao Windows. `None` se não deu; senão, a memória do WSL antes e depois.
fn cache_wsl() -> Option<(f32, f32)> {
    let antes = agora().unwrap_or(0.0);
    let ok = wsl(&["-u", "root", "--exec", "sh", "-c", "sync; echo 3 > /proc/sys/vm/drop_caches"]).and_then(|mut c| c.wait()).is_ok_and(|c| c.success());
    if !ok { return None }
    // O Windows recebe a memória de volta aos poucos: espera ela parar de cair.
    let (mut w, mut parada) = (antes, 0);
    for _ in 0..25 {
        std::thread::sleep(Duration::from_secs(1));
        let n = agora().unwrap_or(0.0);
        parada = if (w - n).abs() < 0.05 { parada + 1 } else { 0 };
        w = n;
        if parada == 4 { break }
    }
    Some((antes, w))
}

pub fn wsl_libera(s: &Saida) {
    let s = s.clone();
    std::thread::spawn(move || {
        let r = cache_wsl();
        s.manda(Evento::WslFim(agora(), match r {
            None => "Não foi possível liberar o cache do WSL".into(),
            Some((a, d)) if a - d >= 0.1 => format!("Cache liberado, WSL foi de {} para {} GB", crate::num(a, 1), crate::num(d, 1)),
            _ => "O WSL não tinha cache para devolver".into(),
        }));
    });
}

/// A parte do "Liberar memória" que não depende do navegador: programas parados e o cache do WSL, se estiver ligado.
pub fn libera(s: &Saida) {
    let s = s.clone();
    std::thread::spawn(move || {
        if crate::som::SO.is_some() { std::thread::sleep(Duration::from_secs(2)); return s.manda(Evento::Liberou { apps: 7, wsl: true }) }
        let apps = recolhe();
        let wsl = agora().is_some_and(|m| m > 1.0) && cache_wsl().is_some_and(|(a, d)| a - d >= 0.1);
        s.manda(Evento::Liberou { apps, wsl });
    });
}
