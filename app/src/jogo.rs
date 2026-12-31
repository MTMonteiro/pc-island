//! Qual programa está na frente, e se ele é um jogo.
use crate::processos::caminho;
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Registry::*;
use windows::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_NOT_PRESENT, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId};

/// Pastas em que as lojas instalam os jogos.
const PASTAS: [&str; 7] = ["\\riot games\\", "\\steamapps\\common\\", "\\epic games\\", "\\ea games\\", "\\ubisoft game launcher\\games\\", "\\xboxgames\\", "\\gog games\\"];
/// O que mora nelas mas não é o jogo: as lojas, os clientes e as ferramentas.
const NAO: [&str; 10] = ["\\riot client\\", "leagueclient", "riotclient", "\\epic games\\launcher\\", "launcher.exe", "crash", "\\wallpaper_engine\\", "\\steamvr\\", "setup.exe", "\\directxredist\\"];

/// `titulo` só é lido no app do Claude, onde diz qual sessão está aberta, e com os avisos dele ligados; senão, fica vazio.
#[derive(Default)]
pub struct Frente { pid: u32, pub exe: String, pub jogo: bool, pub titulo: String }

impl Frente {
    /// Olha a janela em uso; só consulta o caminho quando ela muda. O título muda sem a janela mudar: se `titulo`, é lido sempre.
    pub fn olha(&mut self, titulo: bool) {
        unsafe {
            let mut pid = 0;
            let h = GetForegroundWindow();
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid != self.pid || pid == 0 {
                let c = if pid == 0 { String::new() } else { caminho(pid).unwrap_or_default().to_lowercase() };
                *self = Frente { pid, exe: nome(&c), jogo: eh_jogo(&c) || !c.is_empty() && !exclui(&c) && conhecido(&c), titulo: String::new() };
            }
            self.titulo = if titulo && self.exe == "claude.exe" { let mut b = [0u16; 512]; let n = GetWindowTextW(h, &mut b) as usize; String::from_utf16_lossy(&b[..n]) } else { String::new() };
            // Tela cheia exclusiva é sempre um jogo, venha de onde vier.
            if !self.jogo && SHQueryUserNotificationState() == Ok(QUNS_RUNNING_D3D_FULL_SCREEN) { self.jogo = true }
        }
    }
    pub fn pid(&self) -> u32 { self.pid }
}

fn nome(c: &str) -> String { c.rsplit('\\').next().unwrap_or("").into() }
fn exclui(c: &str) -> bool { NAO.iter().any(|p| c.contains(p)) }
fn eh_jogo(c: &str) -> bool { PASTAS.iter().any(|p| c.contains(p)) && !exclui(c) }

/// O executável da janela, em minúsculas e sem a pasta.
pub fn exe_da_janela(h: HWND) -> String {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)); }
    caminho(pid).map_or(String::new(), |c| nome(&c.to_lowercase()))
}

/// O PC está bloqueado, na tela da senha ou com a proteção de tela? A tela de bloqueio é um programa como outro qualquer. A
/// da senha fica em outra área de trabalho, que o Windows não deixa os programas abrirem.
pub fn ninguem() -> bool {
    unsafe {
        let da_pessoa = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS).map(|d| CloseDesktop(d)).is_ok();
        !da_pessoa || SHQueryUserNotificationState() == Ok(QUNS_NOT_PRESENT) || exe_da_janela(GetForegroundWindow()) == "lockapp.exe"
    }
}

/// Jogos que o próprio Windows reconheceu, para a barra de jogos dele.
fn conhecido(c: &str) -> bool {
    let raiz = "System\\GameConfigStore\\Children";
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(raiz), None, KEY_READ, &mut k).is_err() { return false }
        let mut achou = false;
        for i in 0.. {
            let mut n = [0u16; 80];
            let mut l = n.len() as u32;
            if RegEnumKeyExW(k, i, Some(PWSTR(n.as_mut_ptr())), &mut l, None, None, None, None).is_err() { break }
            let mut b = [0u16; 600];
            let mut t = size_of_val(&b) as u32;
            if RegGetValueW(k, PCWSTR(n.as_ptr()), w!("MatchedExeFullPath"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut t)).is_ok() && String::from_utf16_lossy(&b[..(t as usize / 2).saturating_sub(1)]).to_lowercase() == c { achou = true; break }
        }
        let _ = RegCloseKey(k);
        achou
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn separa_o_jogo_da_loja() {
        for c in ["C:\\Riot Games\\League of Legends\\Game\\League of Legends.exe", "D:\\SteamLibrary\\steamapps\\common\\No Man's Sky\\Binaries\\NMS.exe", "C:\\XboxGames\\Halo\\Content\\halo.exe"] { assert!(eh_jogo(&c.to_lowercase()), "{c}") }
        for c in ["C:\\Riot Games\\League of Legends\\LeagueClientUx.exe", "C:\\Riot Games\\Riot Client\\RiotClientServices.exe", "C:\\Program Files (x86)\\Epic Games\\Launcher\\Portal\\Binaries\\Win64\\EpicGamesLauncher.exe", "C:\\Program Files (x86)\\Steam\\steam.exe", "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe"] { assert!(!eh_jogo(&c.to_lowercase()), "{c}") }
    }
    /// Mostra o que está na frente agora. Só lê.
    #[test]
    #[ignore]
    fn frente_agora() { let mut f = Frente::default(); f.olha(true); println!("FRENTE {} jogo={} ninguem={}", f.exe, f.jogo, ninguem()) }
}
