//! "Iniciar com o Windows", só para este usuário, na chave Run do registro.
use windows::core::*;
use windows::Win32::System::Registry::*;

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// Onde o Gerenciador de Tarefas anota o que foi desativado na aba de inicialização.
const APROVADO: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
const NOME: PCWSTR = w!("PC Island");

fn comando() -> Option<String> { Some(format!("\"{}\"", std::env::current_exe().ok()?.display())) }

pub fn ligado() -> bool {
    unsafe {
        let mut b = [0u16; 600];
        let mut n = size_of_val(&b) as u32;
        if RegGetValueW(HKEY_CURRENT_USER, RUN, NOME, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)).is_err() { return false }
        let salvo = String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]);
        let mut a = [0u8; 12];
        let mut n = a.len() as u32;
        let lido = RegGetValueW(HKEY_CURRENT_USER, APROVADO, NOME, RRF_RT_REG_BINARY, None, Some(a.as_mut_ptr().cast()), Some(&mut n)).is_ok();
        let desativado = lido && a[0] & 1 == 1;
        !desativado && comando().is_some_and(|c| c.eq_ignore_ascii_case(&salvo))
    }
}

pub fn muda(liga: bool) {
    unsafe {
        // Sem a anotação antiga, vale o que está na chave Run.
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APROVADO, NOME);
        if !liga { let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NOME); return }
        let Some(c) = comando() else { return };
        let u: Vec<u16> = c.encode_utf16().chain([0]).collect();
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NOME, REG_SZ.0, Some(u.as_ptr().cast()), (u.len() * 2) as u32);
    }
}
