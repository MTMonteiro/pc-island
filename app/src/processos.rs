//! Lista de processos somada por app. Só roda com a ilha aberta, num alerta ou para achar o WSL.
use std::collections::HashMap;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Threading::*;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: u32, buf: *mut u8, len: u32, ret: *mut u32) -> i32;
}

#[derive(Default, Clone)]
pub struct Grupo { pub exe: String, pub pids: Vec<u32>, pub mem: u64, pub cpu: f32, pub gpu: f32 }

#[derive(Default, Clone)]
pub struct Rotulo { pub nome: String, pub protegido: bool }

#[derive(Default)]
pub struct Processos {
    buf: Vec<u64>, // u64 para o buffer nascer alinhado
    tempos: HashMap<u32, u64>,
    antes: u64,
    rotulos: HashMap<String, Rotulo>,
    pdh: Option<Pdh>,
}

/// Uma leitura guardada à parte, para comparar daqui a pouco sem atrapalhar a lista de apps.
#[derive(Default)]
pub struct Marca { tempos: HashMap<u32, u64>, antes: u64 }

struct Pdh { q: PDH_HQUERY, c: PDH_HCOUNTER }
impl Drop for Pdh { fn drop(&mut self) { unsafe { PdhCloseQuery(self.q); } } }

pub fn eh_wsl(exe: &str) -> bool { exe == "vmmemWSL" || exe == "vmmem" }

impl Processos {
    /// Uma leitura. O uso de CPU é a diferença para a leitura anterior, então a primeira vem zerada.
    pub fn le(&mut self) -> Vec<Grupo> {
        if self.buf.is_empty() { self.buf = vec![0; 1 << 17] }
        let mut ret = 0u32;
        loop {
            let st = unsafe { NtQuerySystemInformation(5, self.buf.as_mut_ptr().cast(), (self.buf.len() * 8) as u32, &mut ret) };
            if st as u32 == 0xC0000004 { let n = self.buf.len() * 2; self.buf = vec![0; n]; continue }
            if st < 0 { return Vec::new() }
            break;
        }
        let base = self.buf.as_ptr() as usize;
        let b: &[u8] = unsafe { std::slice::from_raw_parts(base as *const u8, ret as usize) };
        let u32_ = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let u64_ = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        let agora = agora_100ns();
        let nucleos = std::thread::available_parallelism().map_or(1, |n| n.get()) as f32;
        let dt = agora.saturating_sub(self.antes) as f32 * nucleos;
        let primeira = self.antes == 0;
        let mut tempos = HashMap::with_capacity(self.tempos.len() + 32);
        let mut grupos: HashMap<&[u8], Grupo> = HashMap::with_capacity(256);
        let mut o = 0usize;
        loop {
            let len = (u32_(o + 56) & 0xffff) as usize;
            if len > 0 {
                let ini = u64_(o + 64) as usize - base;
                let pid = u64_(o + 80) as u32;
                let t = u64_(o + 40) + u64_(o + 48);
                let g = grupos.entry(&b[ini..ini + len]).or_default();
                g.mem += u64_(o + 8);
                g.pids.push(pid);
                // Quem não estava na leitura anterior nasceu depois dela: tudo que gastou foi neste intervalo.
                if !primeira { g.cpu += t.saturating_sub(self.tempos.get(&pid).copied().unwrap_or(0)) as f32 * 100.0 / dt }
                tempos.insert(pid, t);
            }
            let prox = u32_(o) as usize;
            if prox == 0 { break }
            o += prox;
        }
        let v = grupos.into_iter().map(|(n, mut g)| {
            g.exe = String::from_utf16_lossy(&n.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>());
            g
        }).collect();
        self.tempos = tempos;
        self.antes = agora;
        v
    }

    /// Uma leitura comparada com a da `Marca`, que passa a ser esta. A da lista de apps fica como estava.
    pub fn le_desde(&mut self, m: &mut Marca) -> Vec<Grupo> {
        let mut troca = |p: &mut Self| { std::mem::swap(&mut p.tempos, &mut m.tempos); std::mem::swap(&mut p.antes, &mut m.antes) };
        troca(self);
        let v = self.le();
        troca(self);
        v
    }

    /// Uso de GPU por processo. Só é ligado quando os apps estão ordenados por uma GPU.
    pub fn le_gpu(&mut self, grupos: &mut [Grupo], luid: LUID) {
        if self.pdh.is_none() { self.pdh = abre_pdh() }
        let Some(p) = &self.pdh else { return };
        let marca = format!("luid_0x{:08X}_0x{:08X}", luid.HighPart, luid.LowPart).to_lowercase();
        let mut uso: HashMap<u32, f32> = HashMap::new();
        unsafe {
            PdhCollectQueryData(p.q);
            let (mut bytes, mut n) = (0u32, 0u32);
            PdhGetFormattedCounterArrayW(p.c, PDH_FMT_DOUBLE, &mut bytes, &mut n, None);
            if bytes == 0 { return }
            let mut v = vec![0u64; bytes as usize / 8 + 1];
            let itens = v.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(p.c, PDH_FMT_DOUBLE, &mut bytes, &mut n, Some(itens)) != 0 { return }
            for i in std::slice::from_raw_parts(itens, n as usize) {
                let x = i.FmtValue.Anonymous.doubleValue as f32;
                if x <= 0.0 { continue }
                let nome = i.szName.to_string().unwrap_or_default().to_lowercase();
                if !nome.contains(&marca) { continue }
                let Some(pid) = nome.strip_prefix("pid_").and_then(|r| r.split('_').next()).and_then(|r| r.parse().ok()) else { continue };
                let e = uso.entry(pid).or_default();
                *e = e.max(x);
            }
        }
        for g in grupos { g.gpu = g.pids.iter().filter_map(|p| uso.get(p)).sum::<f32>().min(100.0) }
    }

    /// Ainda não há leitura anterior para comparar.
    pub fn nova(&self) -> bool { self.antes == 0 }

    pub fn fecha_gpu(&mut self) { self.pdh = None }

    /// Nome amigável e se é protegido: do Windows, ou que não deixa nem consultar. Consulta o arquivo uma vez por app.
    pub fn rotulo(&mut self, g: &Grupo) -> Rotulo {
        if let Some(r) = self.rotulos.get(&g.exe) { return r.clone() }
        let sem = g.exe.strip_suffix(".exe").unwrap_or(&g.exe).to_string();
        let r = match g.pids.iter().find_map(|&p| caminho(p)) {
            None => Rotulo { nome: sem, protegido: true },
            Some(c) => Rotulo {
                protegido: c.to_lowercase().starts_with(&pasta_windows()),
                nome: descricao(&c).filter(|d| !d.is_empty() && d.chars().count() <= 40).unwrap_or(sem),
            },
        };
        self.rotulos.insert(g.exe.clone(), r.clone());
        r
    }

    /// Devolve a memória quando a ilha fecha.
    pub fn solta(&mut self) { *self = Processos { rotulos: std::mem::take(&mut self.rotulos), ..Default::default() } }
}

fn abre_pdh() -> Option<Pdh> {
    unsafe {
        let mut p = Pdh { q: Default::default(), c: Default::default() };
        if PdhOpenQueryW(None, 0, &mut p.q) != 0 { return None }
        if PdhAddEnglishCounterW(p.q, w!("\\GPU Engine(*)\\Utilization Percentage"), 0, &mut p.c) != 0 { return None }
        PdhCollectQueryData(p.q);
        Some(p)
    }
}

fn agora_100ns() -> u64 {
    let t = unsafe { windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime() };
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}

fn pasta_windows() -> String {
    std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase() + "\\"
}

pub fn do_windows(caminho: &str) -> bool { caminho.to_lowercase().starts_with(&pasta_windows()) }

fn caminho_de(h: HANDLE) -> Option<String> {
    let mut b = [0u16; 1024];
    let mut n = b.len() as u32;
    unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).ok()? };
    Some(String::from_utf16_lossy(&b[..n as usize]))
}

pub fn caminho(pid: u32) -> Option<String> {
    unsafe {
        let h = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        caminho_de(*h)
    }
}

/// Abre os processos do app para encerrar. Confere o nome de novo, porque um pid pode ser reaproveitado.
pub fn abre_para_encerrar(exe: &str, pids: &[u32]) -> Vec<(u32, Owned<HANDLE>)> {
    pids.iter().filter_map(|&pid| unsafe {
        let h = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid).ok()?);
        let c = caminho_de(*h)?;
        (c.rsplit('\\').next() == Some(exe) && !c.to_lowercase().starts_with(&pasta_windows())).then_some((pid, h))
    }).collect()
}

/// Pede ao Windows que recolha a memória dos programas parados em segundo plano, e devolve quantos foram. Nada fecha nem se
/// perde: o que eles não usavam é comprimido ou vai para o disco, e volta quando precisarem.
pub fn recolhe() -> usize {
    let mut p = Processos::default();
    p.le();
    let antes = std::mem::take(&mut p.tempos);
    std::thread::sleep(std::time::Duration::from_secs(2));
    let grupos = p.le();
    let (frente, visiveis) = janelas_a_vista();
    let mut n = 0;
    for g in grupos.iter().filter(|g| !g.pids.contains(&frente) && !eh_wsl(&g.exe) && g.exe != "pc-island.exe" && g.mem > 20 << 20) {
        // Parado é não ter gasto nada de processador nos dois segundos: quem toca música ou está numa chamada fica de fora.
        let parados = g.pids.iter().filter(|p2| !visiveis.contains(p2) && antes.contains_key(p2) && antes.get(p2) == p.tempos.get(p2));
        n += (parados.filter(|&&pid| unsafe { recolhe_um(pid) }).count() > 0) as usize;
    }
    n
}

unsafe fn recolhe_um(pid: u32) -> bool {
    let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map(|h| Owned::new(h)) else { return false };
    if caminho_de(*h).is_none_or(|c| intocavel(&c)) { return false }
    let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, pid).map(|h| Owned::new(h)) else { return false };
    windows::Win32::System::ProcessStatus::K32EmptyWorkingSet(*h).as_bool()
}

/// Fora o Windows e os jogos: antitrapaças desconfiam de qualquer programa que mexa neles.
fn intocavel(caminho: &str) -> bool {
    let c = caminho.to_lowercase();
    c.starts_with(&pasta_windows()) || ["\\riot ", "\\steamapps\\common\\", "\\epic games\\", "\\easyanticheat", "\\battleye", "\\ea games\\", "\\ubisoft"].iter().any(|p| c.contains(p))
}

/// O processo da janela em uso, e os de todas as que não estão minimizadas.
fn janelas_a_vista() -> (u32, Vec<u32>) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe extern "system" fn junta(h: HWND, p: LPARAM) -> BOOL {
        if IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && GetWindowTextLengthW(h) > 0 {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            (*(p.0 as *mut Vec<u32>)).push(pid);
        }
        true.into()
    }
    let (mut v, mut frente) = (Vec::new(), 0);
    unsafe {
        let _ = EnumWindows(Some(junta), LPARAM(&raw mut v as isize));
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut frente));
    }
    (frente, v)
}

/// Nome amigável de um processo, para a tela Som.
pub fn nome_do_app(pid: u32) -> Option<String> {
    let c = caminho(pid)?;
    let exe = c.rsplit('\\').next()?;
    Some(descricao(&c).filter(|d| !d.is_empty() && d.chars().count() <= 40).unwrap_or_else(|| exe.strip_suffix(".exe").unwrap_or(exe).to_string()))
}

/// "Descrição do arquivo", a mesma que o Gerenciador de Tarefas mostra.
fn descricao(caminho: &str) -> Option<String> {
    unsafe {
        let c = HSTRING::from(caminho);
        let n = GetFileVersionInfoSizeW(&c, None);
        if n == 0 { return None }
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(&c, None, n, b.as_mut_ptr().cast()).ok()?;
        let (mut p, mut l) = (std::ptr::null_mut(), 0u32);
        if !VerQueryValueW(b.as_ptr().cast(), w!("\\VarFileInfo\\Translation"), &mut p, &mut l).as_bool() || l < 4 { return None }
        let t = std::slice::from_raw_parts(p.cast::<u16>(), 2);
        let q = HSTRING::from(format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", t[0], t[1]));
        if !VerQueryValueW(b.as_ptr().cast(), &q, &mut p, &mut l).as_bool() || l == 0 { return None }
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(p.cast::<u16>(), l as usize)).trim_matches(['\0', ' ']).to_string())
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn jogos_e_windows_sao_intocaveis() {
        for c in ["C:\\Windows\\System32\\svchost.exe", "C:\\Riot Games\\League of Legends\\LeagueClient.exe", "C:\\Program Files\\Riot Vanguard\\vgtray.exe", "D:\\SteamLibrary\\steamapps\\common\\Jogo\\jogo.exe"] { assert!(intocavel(c), "{c}") }
        for c in ["C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe", "C:\\Users\\x\\AppData\\Local\\Discord\\Discord.exe"] { assert!(!intocavel(c), "{c}") }
    }

    /// Recolhe de verdade e mostra o resultado. Não roda sozinho.
    #[test]
    #[ignore]
    fn recolhe_agora() {
        let livre = || { let mut t = crate::leitura::Totais::default(); t.le(); t.cheio - t.usado };
        let (a, i) = (livre(), std::time::Instant::now());
        let n = recolhe();
        println!("RECOLHEU {n} programas em {:?}: livres {a:.2} -> {:.2} GB", i.elapsed(), livre());
        for s in [5, 15, 30] { std::thread::sleep(std::time::Duration::from_secs(if s == 5 { 5 } else if s == 15 { 10 } else { 15 })); println!("RECOLHEU depois de {s} s: {:.2} GB livres", livre()) }
    }
}
