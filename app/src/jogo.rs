//! Qual programa está na frente, e se ele é um jogo.
use crate::processos::caminho;
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// Pastas em que as lojas instalam os jogos.
const PASTAS: [&str; 7] = ["\\riot games\\", "\\steamapps\\common\\", "\\epic games\\", "\\ea games\\", "\\ubisoft game launcher\\games\\", "\\xboxgames\\", "\\gog games\\"];
/// O que mora nelas mas não é o jogo: as lojas, os clientes e as ferramentas.
const NAO: [&str; 10] = ["\\riot client\\", "leagueclient", "riotclient", "\\epic games\\launcher\\", "launcher.exe", "crash", "\\wallpaper_engine\\", "\\steamvr\\", "setup.exe", "\\directxredist\\"];

#[derive(Default)]
pub struct Frente { pid: u32, pub exe: String, pub jogo: bool }

impl Frente {
    /// Olha a janela em uso; só consulta o caminho quando ela muda.
    pub fn olha(&mut self) {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
            if pid != self.pid || pid == 0 {
                let c = if pid == 0 { String::new() } else { caminho(pid).unwrap_or_default().to_lowercase() };
                *self = Frente { pid, exe: nome(&c), jogo: eh_jogo(&c) || !c.is_empty() && !exclui(&c) && conhecido(&c) };
            }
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
    fn frente_agora() { let mut f = Frente::default(); f.olha(); println!("FRENTE {} jogo={}", f.exe, f.jogo) }
}
