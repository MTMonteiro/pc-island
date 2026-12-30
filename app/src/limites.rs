//! Limites de uso do Claude: quanto da sessão e da semana já foi gasto, e quando volta. Quem sabe é o Claude Code: a ilha
//! pergunta a ele com `/usage`, que não gasta nada, e aproveita os números que ele guarda em `.claude.json`. Ela não usa
//! senha nem abre o arquivo de credenciais. Cada perfil conectado, no Windows ou no WSL, é uma conta.
use crate::json::{le, No};
use crate::trabalho::{agora, wsl_com, Evento, Saida};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::GetLocalTime;

#[derive(Clone, PartialEq, Debug)]
pub struct Limite { pub nome: String, pub pct: f32, pub volta: Option<i64> }
/// Uma conta do Claude, com a hora em que os números foram lidos. Sem limites, é uma conta que precisa entrar de novo.
#[derive(Clone, PartialEq, Debug)]
pub struct Conta { pub id: String, pub nome: String, email: String, perfil: String, pub onde: &'static str, pub lido: i64, pub limites: Vec<Limite> }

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
pub(crate) fn fuso() -> i64 { let t: SYSTEMTIME = unsafe { GetLocalTime() }; let l = dias(t.wYear as i64, t.wMonth as i64, t.wDay as i64) * 86400 + t.wHour as i64 * 3600 + t.wMinute as i64 * 60 + t.wSecond as i64; ((l - hoje()) as f64 / 900.0).round() as i64 * 900 }

/// "às 13:40", "amanhã às 4:00" ou "ter às 4:00".
pub(crate) fn quando(t: i64, agora: i64, fuso: i64) -> String {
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

fn num(json: &str, n: Option<&No>) -> Option<f64> { n.and_then(|n| json[n.ini..n.fim].parse().ok()) }

/// A lista de limites, igual no arquivo e na resposta do `/usage`.
fn lista(json: &str, dono: &No) -> Vec<Limite> {
    let mut v: Vec<Limite> = dono.campo("limits").map_or(&[][..], No::lista).iter().filter_map(|l| {
        let modelo = l.campo("scope").and_then(|s| s.campo("model")).map_or("", |m| m.diz("display_name"));
        let nome = match (l.diz("kind"), modelo) { ("session", _) => "Sessão".into(), ("weekly_all", _) => "Semana".into(), (_, m) if !m.is_empty() => format!("Semana, {m}"), _ => return None };
        Some(Limite { nome, pct: num(json, l.campo("percent"))? as f32, volta: instante(l.diz("resets_at")) })
    }).collect();
    v.truncate(4);
    v
}

/// O que o `.claude.json` de um perfil diz: de quem é e os últimos números que o Claude Code guardou.
fn do_arquivo(json: &str, onde: &'static str) -> Option<Conta> {
    let raiz = le(json)?;
    let dono = raiz.campo("oauthAccount")?;
    let id = dono.diz("accountUuid");
    if id.is_empty() { return None }
    let mut c = Conta { id: id.into(), nome: dono.diz("emailAddress").split('@').next().unwrap_or("").into(), email: dono.diz("emailAddress").into(), perfil: String::new(), onde, lido: 0, limites: vec![] };
    // Se a pessoa trocou de conta, os números guardados ainda são da outra.
    if let Some((g, u)) = raiz.campo("cachedUsageUtilization").filter(|g| g.diz("accountUuid") == id).and_then(|g| Some((g, g.campo("utilization")?))) {
        c.limites = lista(json, u);
        // Versões que ainda não trazem a lista.
        if c.limites.is_empty() { c.limites = [("five_hour", "Sessão"), ("seven_day", "Semana")].into_iter().filter_map(|(k, n)| { let l = u.campo(k)?; Some(Limite { nome: n.into(), pct: num(json, l.campo("utilization"))? as f32, volta: instante(l.diz("resets_at")) }) }).collect() }
        c.lido = num(json, g.campo("fetchedAtMs")).unwrap_or(0.0) as i64 / 1000;
    }
    Some(c)
}

/// A resposta do `/usage`: uma mensagem por linha, e uma delas traz os números.
fn da_resposta(t: &str) -> Vec<Limite> {
    t.lines().filter(|l| l.contains("\"usage_report\"")).find_map(|l| { let r = le(l)?; let v = lista(l, r.campo("usage_report")?.campo("rate_limits")?); (!v.is_empty()).then_some(v) }).unwrap_or_default()
}

/// Sem ganchos, sem servidores e sem guardar conversa: só a pergunta.
const PERGUNTA: [&str; 9] = ["-p", "/usage", "--output-format", "stream-json", "--verbose", "--no-session-persistence", "--setting-sources", "project", "--strict-mcp-config"];

fn casa() -> Option<PathBuf> { std::env::var_os("USERPROFILE").map(PathBuf::from) }
fn claude_do_windows() -> PathBuf { casa().map(|c| c.join(".local\\bin\\claude.exe")).filter(|p| p.is_file()).unwrap_or_else(|| "claude.exe".into()) }

/// Abre o login do próprio Claude Code, numa janela dele, já com o e-mail da conta. A senha fica entre a pessoa e o navegador.
pub fn entra(s: &Saida, c: Conta) {
    let s = s.clone();
    std::thread::spawn(move || {
        if crate::som::SO.is_some() { std::thread::sleep(std::time::Duration::from_secs(3)); return s.manda(Evento::Entrou) }
        let mut args = vec!["auth", "login"];
        if c.email.contains('@') && c.email.starts_with(|c: char| c.is_ascii_alphanumeric()) && c.email.chars().all(|c| c.is_ascii_alphanumeric() || "._%+-@".contains(c)) { args.extend(["--email", &c.email]) }
        let mut p = if c.onde == "Windows" { Command::new(claude_do_windows()) } else { let mut p = Command::new("wsl.exe"); p.args(["--exec", "sh", "-c", ENTRA, &c.perfil]); p };
        let _ = p.args(args).creation_flags(0x10).status(); // CREATE_NEW_CONSOLE
        s.manda(Evento::Entrou);
        le_tudo(&s, true);
    });
}

fn le_windows(pergunta: bool) -> Option<Conta> {
    let casa = casa()?;
    let mut c = do_arquivo(&std::fs::read_to_string(casa.join(".claude.json")).ok()?, "Windows")?;
    if pergunta {
        let r = Command::new(claude_do_windows()).args(PERGUNTA).current_dir(std::env::temp_dir()).creation_flags(0x0800_0000).stdin(Stdio::null()).stderr(Stdio::null()).output();
        if let Ok(o) = r { let v = da_resposta(&String::from_utf8_lossy(&o.stdout)); if !v.is_empty() { (c.limites, c.lido) = (v, hoje()) } }
    }
    Some(c)
}

/// Acha o Claude Code no WSL: o `sh` sem login não conhece as pastas em que ele costuma ficar.
macro_rules! acha_claude { () => { r#"cd || exit 5; c=; for x in "$HOME/.local/bin/claude" "$HOME/.claude/local/claude" "$(command -v claude)" "$HOME"/.nvm/versions/node/*/bin/claude; do [ -x "$x" ] && { c=$x; break; }; done"# } }

/// Cada perfil do WSL: o principal e os `.claude-algumacoisa` que já tiveram login.
const SCRIPT: &str = concat!(acha_claude!(), r#"
for d in .claude .claude-*; do [ -f "$d/.credentials.json" ] || continue
j=$d/.claude.json; [ "$d" = .claude ] && j=.claude.json; [ -f "$j" ] || continue
printf '#perfil %s\n' "$d"; tr -d '\n' < "$j"; echo
[ "$0" = sim ] && [ -n "$c" ] && ( [ "$d" = .claude ] || export CLAUDE_CONFIG_DIR="$HOME/$d"; cd /tmp && PATH="$(dirname "$c"):$PATH" timeout 8 "$c" "$@" < /dev/null 2>/dev/null | grep '"usage_report"' )
done; exit 0"#);
/// O login de um perfil: o nome da pasta vem em `$0`, e o que pedir ao Claude Code, no resto.
const ENTRA: &str = concat!(acha_claude!(), r#"
[ -n "$c" ] || exit 6; [ "$0" = .claude ] || export CLAUDE_CONFIG_DIR="$HOME/$0"; PATH="$(dirname "$c"):$PATH" exec "$c" "$@""#);

/// Nunca liga o WSL.
fn le_wsl(pergunta: bool) -> Vec<Conta> {
    if crate::trabalho::distro().is_none() || agora().is_none() { return vec![] }
    let mut args = vec!["--exec", "sh", "-c", SCRIPT, if pergunta { "sim" } else { "nao" }];
    args.extend(PERGUNTA);
    match wsl_com(&args, b"") { Some((0, s)) => dos_perfis(&String::from_utf8_lossy(&s)), _ => vec![] }
}

fn dos_perfis(t: &str) -> Vec<Conta> {
    t.split("#perfil ").skip(1).filter_map(|p| {
        let (pasta, p) = p.split_once('\n')?;
        let (json, resto) = p.split_once('\n')?;
        let mut c = do_arquivo(json, "WSL")?;
        c.perfil = pasta.into();
        let v = da_resposta(resto);
        if !v.is_empty() { (c.limites, c.lido) = (v, hoje()) }
        Some(c)
    }).collect()
}

/// A mesma conta pode estar em mais de um perfil: vale a leitura mais nova. A ordem não muda entre uma leitura e outra.
pub fn junta(antes: Vec<Conta>, novas: Vec<Conta>) -> Vec<Conta> {
    let ids: Vec<String> = novas.iter().map(|c| c.id.clone()).collect();
    let mut r: Vec<Conta> = Vec::new();
    for c in antes.into_iter().filter(|c| ids.contains(&c.id)).chain(novas) { match r.iter_mut().find(|x| x.id == c.id) { Some(x) => if c.lido > x.lido { *x = c }, None => r.push(c) } }
    // Quem já tem números vem primeiro.
    r.sort_by_key(|c| c.limites.is_empty());
    r
}

/// `pergunta`: abre o Claude Code por um instante para ter os números de agora. Senão, só olha o que ele guardou.
pub fn le_tudo(s: &Saida, pergunta: bool) {
    let s = s.clone();
    std::thread::spawn(move || s.manda(Evento::Limites(if crate::som::SO.is_some() { exemplo() } else { le_wsl(pergunta).into_iter().chain(le_windows(pergunta)).collect() })));
}

/// "Claude", "Claude 2"...: o mesmo nome na aba e na ilha fechada.
pub fn rotulo(n: usize) -> String { if n == 0 { "Claude".into() } else { format!("Claude {}", n + 1) } }

/// O limite que interessa na ilha fechada: o da sessão, a não ser que outro esteja mais perto de acabar.
pub fn principal(c: &Conta) -> Option<f32> {
    let pct = |l: &Limite| l.agora().0;
    let pior = c.limites.iter().map(pct).fold(0.0, f32::max);
    c.limites.first().map(|l| if pior >= 80.0 { pior } else { pct(l) })
}

/// Nos testes, números de mentira: as capturas podem ser publicadas.
fn exemplo() -> Vec<Conta> {
    let l = |n: &str, pct, h: i64| Limite { nome: n.into(), pct, volta: Some(hoje() + h * 3600) };
    vec![
        Conta { id: "a".into(), nome: "conta-pessoal".into(), email: String::new(), perfil: String::new(), onde: "WSL", lido: hoje(), limites: vec![l("Sessão", 42.0, 3), l("Semana", 61.0, 60)] },
        Conta { id: "b".into(), nome: "conta-trabalho".into(), email: String::new(), perfil: String::new(), onde: "WSL", lido: hoje() - 180, limites: vec![l("Sessão", 12.0, 2), l("Semana", 87.0, 90)] },
        Conta { id: "c".into(), nome: "conta-antiga".into(), email: String::new(), perfil: String::new(), onde: "Windows", lido: 0, limites: vec![] },
    ]
}

#[cfg(test)]
mod testes {
    use super::*;
    const J: &str = r#"{"oauthAccount":{"accountUuid":"u1","emailAddress":"fulano@x.com"},"cachedUsageUtilization":{"fetchedAtMs":1798637269958,"accountUuid":"u1","utilization":{"five_hour":{"utilization":10,"resets_at":"2026-12-30T16:40:00+00:00"},"seven_day":{"utilization":7.5,"resets_at":null},"limits":[{"kind":"session","percent":10,"resets_at":"2026-12-30T16:40:00.123456+00:00","scope":null},{"kind":"weekly_all","percent":7,"resets_at":"2027-01-05T07:00:00Z"},{"kind":"weekly_scoped","percent":8,"resets_at":"2027-01-05T07:00:00+00:00","scope":{"model":{"display_name":"Fable"}}},{"kind":"outro","percent":1}]}}}"#;
    #[test]
    fn le_os_limites_guardados() {
        let c = do_arquivo(J, "WSL").unwrap();
        assert_eq!((c.nome.as_str(), c.lido), ("fulano", 1_798_637_269));
        assert_eq!(c.limites.iter().map(|l| (l.nome.as_str(), l.pct, l.volta)).collect::<Vec<_>>(), [("Sessão", 10.0, Some(1_798_648_800)), ("Semana", 7.0, Some(1_799_132_400)), ("Semana, Fable", 8.0, Some(1_799_132_400))]);
        let velha = do_arquivo(&J.replace("\"limits\"", "\"nada\""), "WSL").unwrap();
        assert_eq!(velha.limites.iter().map(|l| (l.pct, l.volta.is_some())).collect::<Vec<_>>(), [(10.0, true), (7.5, false)]);
        let trocou = do_arquivo(&J.replace("\"accountUuid\":\"u1\",\"utilization\"", "\"accountUuid\":\"u2\",\"utilization\""), "WSL").unwrap();
        assert!(trocou.limites.is_empty() && trocou.nome == "fulano");
        for ruim in ["{}", "lixo", &J[..400]] { assert_eq!(do_arquivo(ruim, "WSL"), None) }
    }
    #[test]
    fn le_a_resposta_de_cada_perfil() {
        let r = r#"{"type":"assistant","usage_report":{"session":{},"rate_limits":{"limits":[{"kind":"session","percent":55,"resets_at":null}]}}}"#;
        let v = dos_perfis(&format!("lixo\n#perfil .claude\n{J}\n{r}\n#perfil .claude-b\n{}\n#perfil x\nquebrado\n", J.replace("u1", "u9").replace("fulano", "beltrano")));
        assert_eq!(v.iter().map(|c| (c.nome.as_str(), c.limites[0].pct, c.lido == 1_798_637_269)).collect::<Vec<_>>(), [("fulano", 55.0, false), ("beltrano", 10.0, true)]);
        assert_eq!((v[1].perfil.as_str(), v[1].email.as_str()), (".claude-b", "beltrano@x.com"));
        for sem in ["", "{\"usage_report\":{\"rate_limits\":null}}", "{\"usage_report\""] { assert!(da_resposta(sem).is_empty()) }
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
    fn mesma_conta_em_varios_perfis() {
        let c = |id: &str, lido, pct: &[f32]| Conta { id: id.into(), nome: String::new(), email: String::new(), perfil: String::new(), onde: "", lido, limites: pct.iter().map(|p| Limite { nome: String::new(), pct: *p, volta: None }).collect() };
        let r = junta(vec![], vec![c("z", 0, &[]), c("a", 5, &[1.0]), c("a", 9, &[2.0]), c("b", 1, &[3.0])]);
        assert_eq!(r.iter().map(|c| (c.id.as_str(), c.lido)).collect::<Vec<_>>(), [("a", 9), ("b", 1), ("z", 0)]);
        let r = junta(r, vec![c("b", 7, &[4.0]), c("a", 3, &[9.0])]);
        assert_eq!(r.iter().map(|c| (c.id.as_str(), c.lido)).collect::<Vec<_>>(), [("a", 9), ("b", 7)], "a leitura velha não apaga a nova, e quem saiu some");
        assert_eq!([principal(&c("a", 0, &[12.0, 50.0])), principal(&c("a", 0, &[12.0, 87.0])), principal(&c("a", 0, &[]))], [Some(12.0), Some(87.0), None]);
    }
    /// Pergunta de verdade, e mostra sem dizer de quem são. Não roda sozinho.
    #[test]
    #[ignore]
    fn limites_agora() {
        for p in [false, true] {
            let t = std::time::Instant::now();
            let v = junta(vec![], le_wsl(p).into_iter().chain(le_windows(p)).collect());
            for c in v { println!("LIMITES perguntando={p} {:?} {} ha {} s: {:?}", t.elapsed(), c.onde, hoje() - c.lido, c.limites.iter().map(|l| (l.nome.clone(), l.agora())).collect::<Vec<_>>()) }
        }
    }
}
