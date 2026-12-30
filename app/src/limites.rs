//! Limites de uso do Claude: quanto da sessão e da semana já foi gasto, e quando volta. O próprio Claude Code guarda esses
//! números em `.claude.json`; a ilha só os lê dali. Não usa senha, não abre o arquivo de credenciais nem fala com a internet.
use crate::json::{le, No};
use crate::trabalho::{agora, wsl_com, Evento, Saida};
use std::sync::Mutex;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::GetLocalTime;

#[derive(Clone, PartialEq, Debug)]
pub struct Limite { pub nome: String, pub pct: f32, pub volta: Option<i64> }
/// Uma conta do Claude, com a hora em que o Claude Code leu os números.
#[derive(Clone, PartialEq, Debug)]
pub struct Conta { id: String, pub nome: String, pub lido: i64, pub limites: Vec<Limite> }

/// Segundos desde 1970 de uma data como "2026-12-30T16:40:00+00:00".
fn instante(s: &str) -> Option<i64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let (a, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let fuso = match s.get(19..).map(|f| f.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit())) {
        Some(f) if f.starts_with(['+', '-']) => (f.get(1..3)?.parse::<i64>().ok()? * 60 + f.get(4..6)?.parse::<i64>().ok()?) * if f.starts_with('-') { -60 } else { 60 },
        _ => 0,
    };
    Some(dias(a, m, d) * 86400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)? - fuso)
}
/// Dias entre 1970 e uma data.
fn dias(a: i64, m: i64, d: i64) -> i64 {
    let a = if m <= 2 { a - 1 } else { a };
    let (era, doy) = (a.div_euclid(400), (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1);
    let y = a - era * 400;
    era * 146_097 + y * 365 + y / 4 - y / 100 + doy - 719_468
}

pub fn hoje() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) }
/// Quantos segundos somar para ter a hora local.
fn fuso() -> i64 { let t: SYSTEMTIME = unsafe { GetLocalTime() }; let l = dias(t.wYear as i64, t.wMonth as i64, t.wDay as i64) * 86400 + t.wHour as i64 * 3600 + t.wMinute as i64 * 60 + t.wSecond as i64; ((l - hoje()) as f64 / 900.0).round() as i64 * 900 }

/// "às 13:40", "amanhã às 4:00" ou "ter às 4:00".
fn quando(t: i64, agora: i64, fuso: i64) -> String {
    let (l, a) = (t + fuso, agora + fuso);
    let hora = format!("às {}:{:02}", l.rem_euclid(86400) / 3600, l.rem_euclid(3600) / 60);
    match l.div_euclid(86400) - a.div_euclid(86400) { 0 => hora, 1 => format!("amanhã {hora}"), _ => format!("{} {hora}", ["qui", "sex", "sáb", "dom", "seg", "ter", "qua"][l.div_euclid(86400).rem_euclid(7) as usize]) }
}

impl Limite {
    /// Quanto mostrar e o que dizer da volta. Passada a hora, o número guardado já não vale.
    pub fn agora(&self) -> (f32, String) {
        let h = hoje();
        match self.volta { Some(t) if t <= h => (0.0, "renovado".into()), Some(t) => (self.pct, format!("renova {}", quando(t, h, fuso()))), None => (self.pct, String::new()) }
    }
}

fn interpreta(json: &str) -> Option<Conta> {
    let raiz = le(json)?;
    let c = raiz.campo("cachedUsageUtilization")?;
    let (u, dono) = (c.campo("utilization")?, raiz.campo("oauthAccount")?);
    let num = |n: Option<&No>| n.map(|n| json[n.ini..n.fim].parse::<f64>()).and_then(Result::ok);
    // A pessoa trocou de conta e os números ainda são da outra.
    if c.diz("accountUuid") != dono.diz("accountUuid") { return None }
    let mut v: Vec<Limite> = u.campo("limits").map_or(&[][..], No::lista).iter().filter_map(|l| {
        let modelo = l.campo("scope").and_then(|s| s.campo("model")).map_or("", |m| m.diz("display_name"));
        let nome = match (l.diz("kind"), modelo) { ("session", _) => "Sessão".into(), ("weekly_all", _) => "Semana".into(), (_, m) if !m.is_empty() => format!("Semana, {m}"), _ => return None };
        Some(Limite { nome, pct: num(l.campo("percent"))? as f32, volta: instante(l.diz("resets_at")) })
    }).collect();
    // Versões que ainda não trazem a lista.
    if v.is_empty() { v = [("five_hour", "Sessão"), ("seven_day", "Semana")].into_iter().filter_map(|(k, n)| { let l = u.campo(k)?; Some(Limite { nome: n.into(), pct: num(l.campo("utilization"))? as f32, volta: instante(l.diz("resets_at")) }) }).collect() }
    v.truncate(4);
    let nome = dono.diz("emailAddress").split('@').next().unwrap_or("").to_string();
    (!v.is_empty()).then(|| Conta { id: dono.diz("accountUuid").into(), nome, lido: num(c.campo("fetchedAtMs")).unwrap_or(0.0) as i64 / 1000, limites: v })
}

fn le_windows() -> Option<Conta> { interpreta(&std::fs::read_to_string(std::path::PathBuf::from(std::env::var_os("USERPROFILE")?).join(".claude.json")).ok()?) }

/// Do WSL, só relê o arquivo se ele mudou. Nunca liga o WSL.
fn le_wsl() -> Option<Conta> {
    static ANTES: Mutex<(String, Option<Conta>)> = Mutex::new((String::new(), None));
    if crate::trabalho::distro().is_none() || agora().is_none() { return None }
    let mut a = ANTES.lock().unwrap();
    let marca = if a.0.is_empty() { "x" } else { &a.0 };
    let (cod, saida) = wsl_com(&["--exec", "sh", "-c", "cd && m=$(stat -c %Y .claude.json) || exit 5; [ \"$m\" = \"$0\" ] && exit 4; echo \"$m\"; cat .claude.json", marca], b"")?;
    if cod == 4 { return a.1.clone() }
    let t = String::from_utf8(saida).ok().filter(|_| cod == 0)?;
    let (m, json) = t.split_once('\n')?;
    // No meio de uma gravação o arquivo vem pela metade: fica o que já se sabia.
    if let Some(c) = interpreta(json) { *a = (m.into(), Some(c)) }
    a.1.clone()
}

/// A mesma conta pode estar nos dois lados: vale a leitura mais nova.
fn junta(v: Vec<Conta>) -> Vec<Conta> {
    let mut r: Vec<Conta> = Vec::new();
    for c in v { match r.iter_mut().find(|x| x.id == c.id) { Some(x) => if c.lido > x.lido { *x = c }, None => r.push(c) } }
    r
}

pub fn le_tudo(s: &Saida) {
    let s = s.clone();
    std::thread::spawn(move || s.manda(Evento::Limites(if crate::som::SO.is_some() { exemplo() } else { junta([le_windows(), le_wsl()].into_iter().flatten().collect()) })));
}

/// Nos testes, números de mentira: as capturas podem ser publicadas.
fn exemplo() -> Vec<Conta> {
    let l = |n: &str, pct, h: i64| Limite { nome: n.into(), pct, volta: Some(hoje() + h * 3600) };
    vec![Conta { id: "a".into(), nome: "conta-exemplo".into(), lido: hoje() - 180, limites: vec![l("Sessão", 42.0, 3), l("Semana", 87.0, 60), l("Semana, Fable", 18.0, 60)] }]
}

#[cfg(test)]
mod testes {
    use super::*;
    const J: &str = r#"{"oauthAccount":{"accountUuid":"u1","emailAddress":"fulano@x.com"},"cachedUsageUtilization":{"fetchedAtMs":1798637269958,"accountUuid":"u1","utilization":{"five_hour":{"utilization":10,"resets_at":"2026-12-30T16:40:00+00:00"},"seven_day":{"utilization":7.5,"resets_at":null},"limits":[{"kind":"session","percent":10,"resets_at":"2026-12-30T16:40:00.123456+00:00","scope":null},{"kind":"weekly_all","percent":7,"resets_at":"2027-01-05T07:00:00Z"},{"kind":"weekly_scoped","percent":8,"resets_at":"2027-01-05T07:00:00+00:00","scope":{"model":{"display_name":"Fable"}}},{"kind":"outro","percent":1}]}}}"#;
    #[test]
    fn le_os_limites_guardados() {
        let c = interpreta(J).unwrap();
        assert_eq!((c.nome.as_str(), c.lido), ("fulano", 1_798_637_269));
        assert_eq!(c.limites.iter().map(|l| (l.nome.as_str(), l.pct, l.volta)).collect::<Vec<_>>(), [("Sessão", 10.0, Some(1_798_648_800)), ("Semana", 7.0, Some(1_799_132_400)), ("Semana, Fable", 8.0, Some(1_799_132_400))]);
        let velha = interpreta(&J.replace("\"limits\"", "\"nada\"")).unwrap();
        assert_eq!(velha.limites.iter().map(|l| (l.pct, l.volta.is_some())).collect::<Vec<_>>(), [(10.0, true), (7.5, false)]);
        for ruim in [&J.replace("\"accountUuid\":\"u1\",\"utilization\"", "\"accountUuid\":\"u2\",\"utilization\""), "{}", "lixo", &J[..400]] { assert_eq!(interpreta(ruim), None) }
    }
    #[test]
    fn datas_e_horas() {
        for (s, n) in [("1970-01-01T00:00:00Z", 0), ("2000-02-29T12:00:00+00:00", 951_825_600), ("2026-12-30T13:40:00-03:00", 1_798_648_800)] { assert_eq!(instante(s), Some(n), "{s}") }
        for s in ["", "ontem", "2026-12-30"] { assert_eq!(instante(s), None) }
        let a = 1_798_637_400; // quarta, 30/12/2026, 10:30 em Brasília
        assert_eq!([quando(1_798_648_800, a, -10800), quando(a + 86400, a, -10800), quando(1_799_132_400, a, -10800)], ["às 13:40", "amanhã às 10:30", "ter às 4:00"]);
        assert_eq!(Limite { nome: String::new(), pct: 90.0, volta: Some(1000) }.agora(), (0.0, "renovado".into()));
        assert_eq!(fuso() % 900, 0);
    }
    #[test]
    fn mesma_conta_dos_dois_lados() {
        let c = |id: &str, lido| Conta { id: id.into(), nome: String::new(), lido, limites: vec![] };
        assert_eq!(junta(vec![c("a", 5), c("a", 9), c("b", 1)]).iter().map(|c| c.lido).collect::<Vec<_>>(), [9, 1]);
    }
    /// Mostra os limites deste PC, sem dizer de quem são. Só lê.
    #[test]
    #[ignore]
    fn limites_agora() { for (l, c) in [("windows", le_windows()), ("wsl", le_wsl()), ("wsl de novo", le_wsl())] { println!("LIMITES {l}: {:?}", c.map(|c| (hoje() - c.lido, c.limites.iter().map(|l| (l.nome.clone(), l.agora())).collect::<Vec<_>>()))) } }
}
