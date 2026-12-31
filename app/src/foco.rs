//! Pomodoro e lembretes. Só contas de tempo, sem interface; quem chama informa a hora, o que deixa tudo testável.
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fase { Foco, Pausa }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fim { Foco { pausa: u32 }, Pausa }

/// Depois de quantos focos vem a pausa longa, que dura o triplo.
pub const CICLOS: u32 = 4;

pub struct Pomodoro { pub fase: Fase, pub ciclo: u32, resta: Duration, desde: Option<Instant>, pub ativo: bool, andou: bool }

/// Na versão de teste um "minuto" dura um segundo.
const MINUTO: u64 = if crate::som::SO.is_some() { 1 } else { 60 };
pub fn min(m: u32) -> Duration { Duration::from_secs(m as u64 * MINUTO) }

impl Pomodoro {
    pub fn novo(foco: u32) -> Self { Pomodoro { fase: Fase::Foco, ciclo: 1, resta: min(foco), desde: None, ativo: false, andou: false } }
    /// A etapa atual já começou, mesmo que esteja pausada.
    pub fn andou(&self) -> bool { self.andou }
    pub fn correndo(&self) -> bool { self.desde.is_some() }
    pub fn resta(&self, agora: Instant) -> Duration { self.resta.saturating_sub(self.desde.map_or(Duration::ZERO, |d| agora.saturating_duration_since(d))) }
    pub fn pausa_min(&self, pausa: u32) -> u32 { if self.ciclo == CICLOS { pausa * 3 } else { pausa } }
    pub fn total(&self, foco: u32, pausa: u32) -> Duration { min(match self.fase { Fase::Foco => foco, Fase::Pausa => self.pausa_min(pausa) }) }

    pub fn alterna(&mut self, agora: Instant) {
        self.resta = self.resta(agora);
        self.desde = if self.desde.is_some() { None } else { Some(agora) };
        self.ativo = true;
        self.andou = true;
    }
    pub fn zera(&mut self, foco: u32) { *self = Self::novo(foco) }

    /// Vai para a próxima etapa. A pausa começa sozinha; o foco espera a pessoa mandar.
    pub fn pula(&mut self, foco: u32, pausa: u32, agora: Instant) {
        match self.fase {
            Fase::Foco => { self.fase = Fase::Pausa; self.resta = min(self.pausa_min(pausa)); self.desde = Some(agora); self.ativo = true; self.andou = true }
            Fase::Pausa => { self.fase = Fase::Foco; self.ciclo = self.ciclo % CICLOS + 1; self.resta = min(foco); self.desde = None; self.andou = false }
        }
    }

    pub fn tique(&mut self, foco: u32, pausa: u32, agora: Instant) -> Option<Fim> {
        if self.desde.is_none() || !self.resta(agora).is_zero() { return None }
        let fim = match self.fase { Fase::Foco => Fim::Foco { pausa: self.pausa_min(pausa) }, Fase::Pausa => Fim::Pausa };
        self.pula(foco, pausa, agora);
        Some(fim)
    }

    /// Mudou a duração: vale na hora se a etapa ainda não começou.
    pub fn ajusta(&mut self, foco: u32, pausa: u32) { if !self.andou { self.resta = self.total(foco, pausa) } }

    /// Para o disco, quando a ilha fecha: etapa, ciclo, segundos que faltam, se está correndo e se a etapa já começou. Nada
    /// se ninguém o usou.
    pub fn guarda(&self, agora: Instant) -> Option<String> {
        self.ativo.then(|| format!("{}\t{}\t{}\t{}\t{}", if self.fase == Fase::Foco { "foco" } else { "pausa" }, self.ciclo, self.resta(agora).as_secs(), self.correndo() as u8, self.andou as u8))
    }
    /// De volta depois de `ha`. Com a ilha fechada o tempo da pessoa continuou correndo; pausado, não.
    pub fn volta(s: &str, ha: Duration, agora: Instant) -> Option<Self> {
        let mut c = s.split('\t');
        let fase = match c.next()? { "foco" => Fase::Foco, "pausa" => Fase::Pausa, _ => return None };
        let ciclo = c.next()?.parse().ok().filter(|c| (1..=CICLOS).contains(c))?;
        let resta = Duration::from_secs(c.next()?.parse().ok().filter(|s| *s <= 6 * 3600)?);
        let (correndo, andou) = (c.next()? == "1", c.next()? == "1");
        Some(Pomodoro { fase, ciclo, resta: if correndo { resta.saturating_sub(ha) } else { resta }, desde: correndo.then_some(agora), ativo: true, andou })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Quando { Cada(u32), As(u32, u32) }

#[derive(Clone, PartialEq, Debug)]
pub struct Lembrete { pub ligado: bool, pub quando: Quando, pub texto: String }

impl Lembrete {
    pub fn prontos() -> Vec<Lembrete> {
        [(50, "Fazer uma pausa"), (60, "Beber água"), (20, "Descansar os olhos")].map(|(m, t)| Lembrete { ligado: false, quando: Quando::Cada(m), texto: t.into() }).to_vec()
    }
    pub fn frase(&self) -> String { match self.quando { Quando::Cada(m) => format!("a cada {m} min"), Quando::As(h, m) => format!("às {h:02}:{m:02}") } }

    /// "1;cada;50;Fazer uma pausa" ou "0;as;14:30;Reunião".
    pub fn linha(&self) -> String {
        let (tipo, v) = match self.quando { Quando::Cada(m) => ("cada", m.to_string()), Quando::As(h, m) => ("as", format!("{h:02}:{m:02}")) };
        format!("{};{tipo};{v};{}", self.ligado as u8, self.texto)
    }
    pub fn da_linha(s: &str) -> Option<Lembrete> {
        let mut p = s.trim().splitn(4, ';');
        let ligado = p.next()? == "1";
        let (tipo, v) = (p.next()?, p.next()?);
        let quando = match tipo {
            "cada" => Quando::Cada(v.parse::<u32>().ok()?.clamp(5, 240)),
            "as" => { let (h, m) = v.split_once(':')?; Quando::As(h.parse().ok().filter(|h| *h < 24)?, m.parse().ok().filter(|m| *m < 60)?) }
            _ => return None,
        };
        Some(Lembrete { ligado, quando, texto: p.next()?.chars().filter(|c| !c.is_control()).take(TEXTO_MAX).collect() })
    }
}
pub const TEXTO_MAX: usize = 40;

/// O que cada lembrete já contou. Fica fora da configuração: recomeça quando o app abre.
#[derive(Clone, Default, Debug)]
pub struct Conta { usado: Duration, dia: Option<u32>, adiado: Option<Instant> }

/// Afastado por este tempo, a pessoa já fez a pausa: os "a cada" recomeçam.
pub const AFASTADO: Duration = Duration::from_secs(300);

impl Conta {
    pub fn adia(&mut self, agora: Instant) { self.adiado = Some(agora + min(5)) }

    /// `passou` é o tempo desde a última chamada; `hora`, os minutos do dia; `dia`, qualquer número que mude a cada dia.
    pub fn tique(&mut self, l: &Lembrete, agora: Instant, passou: Duration, parado: Duration, hora: u32, dia: u32) -> bool {
        if !l.ligado { *self = Conta::default(); return false }
        if self.adiado.is_some_and(|a| agora >= a) { self.adiado = None; return true }
        match l.quando {
            Quando::Cada(m) => {
                // Um salto grande entre chamadas é o PC voltando da suspensão.
                if parado >= AFASTADO || passou > Duration::from_secs(120) { self.usado = Duration::ZERO; self.adiado = None; return false }
                self.usado += passou;
                if self.usado < min(m) { return false }
                self.usado = Duration::ZERO;
                true
            }
            // Só avisa perto da hora: abrir o PC à tarde não dispara o lembrete da manhã.
            Quando::As(h, m) => {
                let certo = h * 60 + m;
                if self.dia == Some(dia) || hora < certo || hora >= certo + 10 { return false }
                self.dia = Some(dia);
                true
            }
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    const S: Duration = Duration::from_secs(1);

    #[test]
    fn pomodoro_de_ponta_a_ponta() {
        let t0 = Instant::now();
        let mut p = Pomodoro::novo(25);
        assert_eq!(p.tique(25, 5, t0 + min(60)), None); // parado não anda
        let mut t = t0;
        for c in 1..=4 {
            assert_eq!((p.fase, p.ciclo, p.correndo()), (Fase::Foco, c, false));
            p.alterna(t);
            assert_eq!(p.tique(25, 5, t + min(25) - S), None);
            t += min(25);
            let pausa = if c == 4 { 15 } else { 5 };
            assert_eq!(p.tique(25, 5, t), Some(Fim::Foco { pausa }));
            assert!(p.correndo() && p.fase == Fase::Pausa);
            t += min(pausa);
            assert_eq!(p.tique(25, 5, t), Some(Fim::Pausa));
        }
        assert_eq!((p.ciclo, p.correndo()), (1, false));
    }

    #[test]
    fn pausar_guarda_o_tempo() {
        let t = Instant::now();
        let mut p = Pomodoro::novo(25);
        p.alterna(t);
        p.alterna(t + min(10));
        assert_eq!(p.resta(t + min(500)), min(15));
        p.ajusta(50, 5);
        assert_eq!(p.resta(t + min(500)), min(15)); // já andou: não perde o progresso
        p.alterna(t + min(600));
        assert_eq!(p.resta(t + min(605)), min(10));
        p.zera(50);
        p.ajusta(30, 5);
        assert_eq!(p.resta(t), min(30));
    }

    #[test]
    fn a_ilha_fecha_e_devolve_o_pomodoro() {
        let t = Instant::now();
        let volta = |p: &Pomodoro, ha: u32| Pomodoro::volta(&p.guarda(t + min(10)).unwrap(), min(ha), t).unwrap();
        let mut p = Pomodoro::novo(25);
        assert_eq!(p.guarda(t), None, "ninguém o usou");
        p.alterna(t);
        let q = volta(&p, 2);
        assert_eq!((q.fase, q.ciclo, q.correndo(), q.andou(), q.resta(t + min(3))), (Fase::Foco, 1, true, true, min(10)));
        // A etapa acabou com a ilha fechada: avisa ao abrir.
        assert_eq!(volta(&p, 20).tique(25, 5, t), Some(Fim::Foco { pausa: 5 }));
        p.alterna(t + min(10));
        let q = volta(&p, 4);
        assert_eq!((q.correndo(), q.ativo, q.resta(t + min(60))), (false, true, min(15)));
        for r in ["", "foco", "foco\t9\t60\t1\t1", "foco\t1\tx\t1\t1", "foco\t1\t999999999\t1\t1", "zzz\t1\t60\t1\t1", "foco\t1\t60"] { assert!(Pomodoro::volta(r, S, t).is_none(), "{r}") }
    }

    #[test]
    fn cada_conta_so_o_uso() {
        let l = Lembrete { ligado: true, quando: Quando::Cada(5), texto: "x".into() };
        let (mut c, t) = (Conta::default(), Instant::now());
        let roda = |c: &mut Conta, seg: u32, parado: Duration| (0..seg).filter(|_| c.tique(&l, t, S, parado, 0, 1)).count();
        assert_eq!(roda(&mut c, 299, Duration::ZERO), 0);
        assert_eq!(roda(&mut c, 1, Duration::ZERO), 1);
        assert_eq!(roda(&mut c, 299, Duration::ZERO), 0);
        assert_eq!(roda(&mut c, 1, AFASTADO), 0); // saiu da frente: zera
        assert_eq!(roda(&mut c, 299, Duration::ZERO), 0);
        assert!(!c.tique(&l, t, min(200), Duration::ZERO, 0, 1)); // voltou da suspensão
        assert_eq!(roda(&mut c, 600, Duration::ZERO), 2);
    }

    #[test]
    fn horario_uma_vez_por_dia_e_adiar() {
        let l = Lembrete { ligado: true, quando: Quando::As(14, 30), texto: "x".into() };
        let (mut c, t) = (Conta::default(), Instant::now());
        let em = |c: &mut Conta, t, h: u32, m: u32, d| c.tique(&l, t, S, min(60), h * 60 + m, d);
        assert!(!em(&mut c, t, 14, 29, 1) && em(&mut c, t, 14, 30, 1) && !em(&mut c, t, 14, 31, 1));
        c.adia(t);
        assert!(!em(&mut c, t + min(4), 14, 34, 1) && em(&mut c, t + min(5), 14, 36, 1) && !em(&mut c, t + min(6), 14, 37, 1));
        assert!(!em(&mut c, t, 18, 0, 2) && em(&mut c, t, 14, 32, 3));
    }

    #[test]
    fn linha_vai_e_volta() {
        for l in Lembrete::prontos().into_iter().chain([Lembrete { ligado: true, quando: Quando::As(9, 5), texto: "Reunião; levar café".into() }]) { assert_eq!(Lembrete::da_linha(&l.linha()), Some(l)) }
        for r in ["", "1;cada", "1;as;25:00;x", "1;as;10:99;x", "1;zzz;1;x", "1;cada;abc;x"] { assert_eq!(Lembrete::da_linha(r), None) }
    }
}
