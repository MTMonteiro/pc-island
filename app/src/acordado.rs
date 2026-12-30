//! Segura o PC acordado enquanto o Claude Code trabalha: uma tarefa longa não morre porque ninguém mexeu no mouse.
//! Só o PC: a tela pode apagar, e fechar a tampa ou mandar suspender continua valendo.
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};

/// O pedido pertence à linha de execução que o fez: chame sempre da mesma (a da interface). Se ela acaba, o Windows o desfaz.
#[derive(Default)]
pub struct Acordado { ligado: bool }

impl Acordado {
    /// Pode ser chamada a cada tique: só fala com o Windows quando muda. Se ele recusar (devolve zero), tenta na próxima.
    pub fn ajusta(&mut self, quer: bool) {
        if quer == self.ligado { return }
        let antes = unsafe { SetThreadExecutionState(if quer { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS }) };
        if antes.0 != 0 { self.ligado = quer }
    }
}
impl Drop for Acordado { fn drop(&mut self) { self.ajusta(false) } }

#[cfg(test)]
mod testes {
    use super::*;
    /// O que está pedido agora. O Windows só conta ao trocar, então troca pelo mesmo.
    fn pedido() -> bool {
        unsafe {
            let antes = SetThreadExecutionState(ES_CONTINUOUS);
            SetThreadExecutionState(antes);
            antes.0 & ES_SYSTEM_REQUIRED.0 != 0
        }
    }
    #[test]
    fn segura_e_solta() {
        let mut a = Acordado::default();
        assert!(!pedido());
        for quer in [false, true, true, false, false, true] { a.ajusta(quer); assert_eq!((pedido(), a.ligado), (quer, quer)) }
        drop(a);
        assert!(!pedido(), "ao fechar, solta");
    }
}
