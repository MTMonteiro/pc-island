//! Atalhos de teclado que valem em qualquer programa.
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// O que cada atalho faz; o número é o identificador que o Windows devolve.
pub const ABRIR: i32 = 1;
pub const MIC: i32 = 2;
pub const LIBERA: i32 = 3;
pub const TODOS: [i32; 3] = [ABRIR, MIC, LIBERA];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Atalho { pub mods: u32, pub tecla: u32 }

const MODS: [(&str, u32); 4] = [("Ctrl", MOD_CONTROL.0), ("Alt", MOD_ALT.0), ("Shift", MOD_SHIFT.0), ("Win", MOD_WIN.0)];
const TECLAS: [(&str, u32); 14] = [("Espaço", 0x20), ("PgUp", 0x21), ("PgDn", 0x22), ("End", 0x23), ("Home", 0x24), ("Esquerda", 0x25), ("Cima", 0x26), ("Direita", 0x27), ("Baixo", 0x28), ("Insert", 0x2D), ("Pause", 0x13), ("ScrollLock", 0x91), ("Tab", 0x09), ("Enter", 0x0D)];

impl Atalho {
    pub const fn padrao(id: i32) -> Atalho { Atalho { mods: MOD_CONTROL.0 | MOD_ALT.0, tecla: 0x77 + id as u32 } } // F9, F10 e F11: letras com Ctrl+Alt digitam acentos em alguns teclados

    pub fn nome(&self) -> String {
        let t = match self.tecla {
            t @ (0x30..=0x39 | 0x41..=0x5A) => (t as u8 as char).to_string(),
            t @ 0x70..=0x87 => format!("F{}", t - 0x6F),
            t => TECLAS.iter().find(|k| k.1 == t).map_or(String::new(), |k| k.0.into()),
        };
        MODS.iter().filter(|m| self.mods & m.1 != 0).map(|m| m.0).chain([t.as_str()]).collect::<Vec<_>>().join("+")
    }

    pub fn do_nome(s: &str) -> Option<Atalho> {
        let mut a = Atalho { mods: 0, tecla: 0 };
        for p in s.trim().split('+') {
            if let Some(m) = MODS.iter().find(|m| m.0 == p) { a.mods |= m.1; continue }
            a.tecla = match p {
                p if p.len() == 1 && p.as_bytes()[0].is_ascii_alphanumeric() => p.as_bytes()[0].to_ascii_uppercase() as u32,
                p if TECLAS.iter().any(|k| k.0 == p) => TECLAS.iter().find(|k| k.0 == p)?.1,
                p => p.strip_prefix('F')?.parse::<u32>().ok().filter(|n| (1..=24).contains(n))? + 0x6F,
            };
        }
        a.serve().then_some(a)
    }

    /// Precisa de Ctrl, Alt ou Win: sozinho, o F5 deixaria de recarregar páginas em todos os programas. As teclas F13
    /// em diante só existem em teclados com botões extras e podem vir sozinhas.
    fn serve(&self) -> bool { !self.nome().ends_with('+') && self.tecla != 0 && (self.mods & !MOD_SHIFT.0 != 0 || (0x7C..=0x87).contains(&self.tecla)) }

    /// A combinação que está sendo apertada agora, se servir como atalho.
    pub fn apertado(tecla: u32) -> Option<Atalho> {
        let baixo = |v: VIRTUAL_KEY| unsafe { GetKeyState(v.0 as i32) < 0 };
        let mods = [(VK_CONTROL, MOD_CONTROL), (VK_MENU, MOD_ALT), (VK_SHIFT, MOD_SHIFT), (VK_LWIN, MOD_WIN), (VK_RWIN, MOD_WIN)].into_iter().filter(|m| baixo(m.0)).fold(0, |s, m| s | m.1.0);
        Some(Atalho { mods, tecla }).filter(Atalho::serve)
    }
}

/// Liga ou desliga um atalho. Falha se outro programa já o usa.
pub fn registra(h: HWND, id: i32, a: Option<Atalho>) -> bool {
    unsafe {
        let _ = UnregisterHotKey(Some(h), id);
        a.is_none_or(|a| RegisterHotKey(Some(h), id, HOT_KEY_MODIFIERS(a.mods | MOD_NOREPEAT.0), a.tecla).is_ok())
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn nome_vai_e_volta() {
        for s in ["Ctrl+Alt+F9", "Ctrl+Alt+F10", "Win+K", "Ctrl+Shift+Espaço", "F13", "Ctrl+F5", "Alt+7", "Ctrl+Alt+Shift+Win+Home"] { assert_eq!(Atalho::do_nome(s).unwrap().nome(), s) }
        assert_eq!(Atalho::padrao(ABRIR).nome(), "Ctrl+Alt+F9");
        for s in ["", "A", "Shift+A", "Ctrl", "Ctrl+", "Ctrl+Xyz", "F25", "Ctrl+Alt+F0", "+", "F5", "Shift+F5"] { assert_eq!(Atalho::do_nome(s), None, "{s}") }
    }
}
