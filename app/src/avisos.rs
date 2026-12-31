//! Quanto tempo um aviso fica na tela, e quando uma confirmação já vale. Só contas, sem interface: quem chama diz as horas
//! e se alguém mexeu no PC.
use std::time::Duration;

/// De quanto em quanto tempo conferir se a pessoa voltou, em milissegundos.
const OLHA: u32 = 1000;
/// Um aviso que ninguém viu espera a pessoa voltar, mas não para sempre: 4 horas de PC ligado. Conta as olhadas, e não o
/// relógio, porque com o PC dormindo não passa tempo nenhum: quem abre o notebook de manhã ainda encontra o aviso.
const TETO: u32 = 4 * 3600;

/// O que fazer quando o tempo do aviso acaba: ficar por mais tantos milissegundos, ou fechar.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Passo { Fica(u32), Fecha }

/// Quantas vezes o aviso já esperou por alguém.
#[derive(Default)]
pub struct Espera { olhadas: u32 }

impl Espera {
    /// `mexeu`: alguém usou o teclado ou o mouse depois que o aviso apareceu. `cheia`: um vídeo cobre a tela, e há alguém
    /// olhando mesmo sem mexer em nada. `bloqueado`: a tela de bloqueio também cobre tudo, mas atrás dela não há ninguém, e
    /// quem mexe no PC ali ainda está digitando a senha. `dura`: quanto o aviso fica na tela.
    pub fn passo(&mut self, mexeu: bool, cheia: bool, bloqueado: bool, dura: u32) -> Passo {
        if cheia && !bloqueado { return Passo::Fecha }
        let mexeu = mexeu && !bloqueado;
        if !mexeu && self.olhadas < TETO { self.olhadas += 1; return Passo::Fica(OLHA) }
        // A pessoa acabou de voltar: é agora que o tempo dele começa a contar.
        if std::mem::take(&mut self.olhadas) > 0 && mexeu { Passo::Fica(dura) } else { Passo::Fecha }
    }
}

/// O botão que confirma nasce no lugar do que fez a pergunta: o segundo clique de um clique duplo cairia nele, e a pessoa
/// encerraria um programa sem ler nada. `ha` é o tempo desde a pergunta; `duplo`, o do clique duplo no Windows, em ms.
pub fn cedo_demais(ha: Option<Duration>, duplo: u32) -> bool { ha.is_some_and(|t| t < Duration::from_millis(duplo as u64 + 100)) }

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn o_segundo_clique_de_um_clique_duplo_nao_confirma() {
        let ms = |n| Some(Duration::from_millis(n));
        assert!([0, 90, 500, 599].iter().all(|&n| cedo_demais(ms(n), 500)));
        assert!(!cedo_demais(ms(600), 500) && !cedo_demais(ms(5000), 500) && !cedo_demais(None, 500));
        // Quem deixou o clique duplo mais lento no Windows ganha mais tempo.
        assert!(cedo_demais(ms(900), 900));
    }
    #[test]
    fn com_alguem_no_pc_fecha_na_hora() { assert_eq!(Espera::default().passo(true, false, false, 12_000), Passo::Fecha) }
    #[test]
    fn sem_ninguem_espera_e_conta_o_tempo_inteiro_na_volta() {
        let mut e = Espera::default();
        for _ in 0..600 { assert_eq!(e.passo(false, false, false, 12_000), Passo::Fica(OLHA)) }
        assert_eq!(e.passo(true, false, false, 12_000), Passo::Fica(12_000));
        assert_eq!(e.passo(true, false, false, 12_000), Passo::Fecha);
    }
    #[test]
    fn com_o_pc_bloqueado_espera_e_com_um_video_nao() {
        assert_eq!(Espera::default().passo(false, true, false, 12_000), Passo::Fecha, "há alguém vendo o vídeo");
        // Sem ninguém, o PC dorme e bloqueia; a pessoa volta e digita a senha.
        let mut e = Espera::default();
        for (mexeu, cheia, bloqueado) in [(false, false, false), (false, true, true), (true, true, true), (true, false, true)] { assert_eq!(e.passo(mexeu, cheia, bloqueado, 12_000), Passo::Fica(OLHA)) }
        assert_eq!(e.passo(true, false, false, 12_000), Passo::Fica(12_000), "o tempo só começa com o PC aberto");
        assert_eq!(e.passo(true, false, false, 12_000), Passo::Fecha);
    }
    #[test]
    fn nao_espera_para_sempre() {
        let mut e = Espera::default();
        for _ in 0..TETO { assert_eq!(e.passo(false, false, false, 8000), Passo::Fica(OLHA)) }
        assert_eq!(e.passo(false, false, false, 8000), Passo::Fecha);
    }
}
