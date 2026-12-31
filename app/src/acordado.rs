//! Segura o PC acordado enquanto o Claude Code trabalha: uma tarefa longa não morre porque ninguém mexeu no mouse. Nesse
//! caso a tela pode apagar. E segura também a tela, pelo tempo que a pessoa pedir na tela Foco.
//! Fechar a tampa ou mandar suspender continua valendo.
use std::time::Instant;
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, EXECUTION_STATE};

/// O pedido pertence à linha de execução que o fez: chame sempre da mesma (a da interface). Se ela acaba, o Windows o desfaz.
#[derive(Default)]
pub struct Acordado { feito: (bool, bool) }

/// O pedido inteiro, e não a diferença: parar um motivo não solta o outro. Tela acesa com o PC dormindo não existe.
fn pedido(pc: bool, tela: bool) -> EXECUTION_STATE {
    let mut e = ES_CONTINUOUS;
    if pc || tela { e |= ES_SYSTEM_REQUIRED }
    if tela { e |= ES_DISPLAY_REQUIRED }
    e
}

impl Acordado {
    /// Pode ser chamada a cada tique: só fala com o Windows quando muda. Se ele recusar (devolve zero), tenta na próxima.
    pub fn ajusta(&mut self, pc: bool, tela: bool) {
        if (pc, tela) == self.feito { return }
        if unsafe { SetThreadExecutionState(pedido(pc, tela)) }.0 != 0 { self.feito = (pc, tela) }
    }
}
impl Drop for Acordado { fn drop(&mut self) { self.ajusta(false, false) } }

/// Até quando a tela fica ligada: a conta é pelo relógio que não volta atrás, e a tela mostra a hora do dia.
#[derive(Clone, Copy)]
pub struct Prazo { fim: Instant, minuto: u32 }
impl Prazo {
    /// `minuto` são os minutos do dia agora.
    pub fn novo(horas: u32, agora: Instant, minuto: u32) -> Self { Prazo { fim: agora + crate::foco::min(horas * 60), minuto: (minuto + horas * 60) % 1440 } }
    pub fn acabou(&self, agora: Instant) -> bool { agora >= self.fim }
    pub fn hora(&self) -> String { format!("{:02}:{:02}", self.minuto / 60, self.minuto % 60) }
}

#[cfg(test)]
mod testes {
    use super::*;
    /// O que está pedido agora, para o PC e para a tela. O Windows só conta ao trocar, então troca pelo mesmo.
    fn no_windows() -> (bool, bool) {
        unsafe {
            let antes = SetThreadExecutionState(ES_CONTINUOUS);
            SetThreadExecutionState(antes);
            (antes.0 & ES_SYSTEM_REQUIRED.0 != 0, antes.0 & ES_DISPLAY_REQUIRED.0 != 0)
        }
    }
    #[test]
    fn segura_e_solta() {
        let mut a = Acordado::default();
        assert_eq!(no_windows(), (false, false));
        for quer in [false, true, true, false, false, true] { a.ajusta(quer, false); assert_eq!((no_windows(), a.feito), ((quer, false), (quer, false))) }
        drop(a);
        assert_eq!(no_windows(), (false, false), "ao fechar, solta");
    }
    #[test]
    fn parar_um_motivo_nao_solta_o_outro() {
        let mut a = Acordado::default();
        for ((pc, tela), vale) in [((false, true), (true, true)), ((true, true), (true, true)), ((true, false), (true, false)), ((true, true), (true, true)), ((false, true), (true, true)), ((false, false), (false, false))] {
            a.ajusta(pc, tela);
            assert_eq!(no_windows(), vale, "Claude {pc}, prazo {tela}");
        }
        a.ajusta(true, true);
        drop(a);
        assert_eq!(no_windows(), (false, false), "ao fechar, solta os dois");
    }
    #[test]
    fn o_prazo_acaba_na_hora_escrita() {
        let t = Instant::now();
        let p = Prazo::novo(1, t, 22 * 60 + 40);
        assert_eq!(p.hora(), "23:40");
        assert!(!p.acabou(t + crate::foco::min(59)) && p.acabou(t + crate::foco::min(60)));
        assert_eq!([Prazo::novo(4, t, 22 * 60 + 5).hora(), Prazo::novo(2, t, 0).hora()], ["02:05", "02:00"], "passa da meia-noite");
    }
}
