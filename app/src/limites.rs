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
    /// Só o número, para quem já sabe a hora.
    fn vale(&self, hoje: i64) -> f32 { if self.volta.is_some_and(|t| t <= hoje) { 0.0 } else { self.pct } }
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

/// O limite mais perto de acabar.
fn aperto(c: &Conta, hoje: i64) -> Option<f32> { c.limites.iter().map(|l| l.vale(hoje)).reduce(f32::max) }

/// A conta com mais espaço, pelo limite mais apertado de cada uma. `None` se não há duas para comparar.
pub fn mais_folga(contas: &[Conta]) -> Option<usize> { mais_folga_em(contas, hoje()) }
fn mais_folga_em(contas: &[Conta], hoje: i64) -> Option<usize> {
    let v: Vec<(usize, f32)> = contas.iter().enumerate().filter_map(|(n, c)| Some((n, aperto(c, hoje)?))).collect();
    if v.len() < 2 { return None }
    v.into_iter().min_by(|a, b| a.1.total_cmp(&b.1)).map(|a| a.0)
}

/// Um aviso pronto para a ilha.
#[derive(Clone, PartialEq, Debug)]
pub struct Recado { pub titulo: String, pub texto: String }

/// A partir de quanto avisar, e de novo.
const NIVEIS: [f32; 2] = [80.0, 95.0];
/// A hora da volta oscila um pouco de uma leitura para outra. A menor janela dura 5 h: meia hora nunca junta duas.
const TREMOR: i64 = 1800;
/// Quantos pontos a menos a outra conta precisa ter para valer a troca.
const VANTAGEM: f32 = 25.0;
/// Só sugere uma conta lida há pouco: a que perdeu o login guarda números velhos, que parecem renovados.
const FRESCA: i64 = 3600;

/// O que já se sabe da janela atual de um limite. `aviso` é quantos dos `NIVEIS` já foram ditos.
struct Janela { conta: String, limite: String, volta: Option<i64>, pct: f32, aviso: usize, acabou: bool }

impl Janela {
    fn nova(c: &Conta, l: &Limite) -> Janela { Janela { conta: c.id.clone(), limite: l.nome.clone(), volta: l.volta, pct: l.pct, aviso: 0, acabou: false } }
    /// A leitura já é de outra janela? `None` se é de uma mais antiga que esta.
    fn trocou(&self, l: &Limite, hoje: i64) -> Option<bool> {
        match (self.volta, l.volta) {
            (Some(a), Some(b)) if (a - b).abs() <= TREMOR => Some(false),
            (Some(a), Some(b)) if b < a && b <= hoje => None,
            // Com a hora mudada antes de a janela acabar, só é outra se o uso caiu: dentro de uma janela ele não desce.
            (Some(a), Some(_)) => Some(a <= hoje || l.pct < self.pct),
            // Sem hora para comparar, só uma queda grande diz que recomeçou.
            _ => Some(l.pct + 40.0 < self.pct),
        }
    }
}

/// Compara cada leitura com as anteriores e diz o que merece aviso: um limite que encheu, ou um cheio que voltou.
/// Chame também sem leitura nova, com as mesmas contas: é a hora que passa que renova.
#[derive(Default)]
pub struct Vigia { janelas: Vec<Janela>, lidos: Vec<(String, i64)> }

impl Vigia {
    pub fn ve(&mut self, contas: &[Conta]) -> Vec<Recado> { self.ve_em(contas, hoje(), fuso()) }

    fn ve_em(&mut self, contas: &[Conta], hoje: i64, fuso: i64) -> Vec<Recado> {
        let mut r = Vec::new();
        for (n, c) in contas.iter().enumerate().filter(|(_, c)| !c.limites.is_empty()) {
            let (mut subiu, mut voltou): (Vec<&Limite>, Vec<String>) = Default::default();
            // Uma conta que some e volta pode trazer números mais velhos que os já vistos: deles não se conclui nada.
            let nova = match self.lidos.iter_mut().find(|x| x.0 == c.id) { Some(x) => { let nova = c.lido >= x.1; x.1 = x.1.max(c.lido); nova } None => { self.lidos.push((c.id.clone(), c.lido)); true } };
            for l in c.limites.iter().filter(|_| nova) {
                let i = self.janelas.iter().position(|j| j.conta == c.id && j.limite == l.nome).unwrap_or_else(|| { self.janelas.push(Janela::nova(c, l)); self.janelas.len() - 1 });
                let j = &mut self.janelas[i];
                match j.trocou(l, hoje) {
                    None => continue,
                    Some(true) => {
                        // Se a janela nova já está cheia, "pode continuar" seria mentira: fica só o aviso dela.
                        if j.aviso > 0 && !j.acabou && l.vale(hoje) < NIVEIS[0] { voltou.push(l.nome.clone()) }
                        *j = Janela::nova(c, l);
                    }
                    Some(false) => if !j.acabou { (j.volta, j.pct) = (l.volta.or(j.volta), l.pct) },
                }
                if j.acabou || j.volta.is_some_and(|t| t <= hoje) { continue }
                let nivel = NIVEIS.iter().filter(|x| l.pct >= **x).count();
                if nivel > j.aviso { j.aviso = nivel; subiu.push(l) }
            }
            // Passou da hora. Quem já chegou aqui vencido, sem aviso nenhum, acaba calado.
            for j in self.janelas.iter_mut().filter(|j| j.conta == c.id && !j.acabou && j.volta.is_some_and(|t| t <= hoje)) {
                j.acabou = true;
                if j.aviso > 0 { voltou.push(j.limite.clone()) }
            }
            if !voltou.is_empty() { r.push(Recado { titulo: format!("{} renovou", rotulo(n)), texto: liberado(c, &voltou, hoje) }) }
            if !subiu.is_empty() { r.push(encheu(contas, n, subiu, hoje, fuso)) }
        }
        r
    }
}

/// "Semana, Fable" no meio de uma frase: "semana do Fable".
fn dito(nome: &str) -> String { nome.to_lowercase().split_once(", ").map_or_else(|| nome.to_lowercase(), |(a, _)| format!("{a} do {}", &nome[a.len() + 2..])) }
fn maiuscula(s: &str) -> String { let mut c = s.chars(); c.next().map_or(String::new(), |p| p.to_uppercase().chain(c).collect()) }

/// "Sessão liberada, pode continuar", a não ser que outro limite ainda segure a conta.
fn liberado(c: &Conta, voltou: &[String], hoje: i64) -> String {
    let nomes: Vec<String> = voltou.iter().map(|v| dito(v)).collect();
    let s = if nomes.len() > 1 { "s" } else { "" };
    let frase = maiuscula(&match nomes.split_last() { Some((u, a)) if !a.is_empty() => format!("{} e {u} liberada{s}", a.join(", ")), _ => format!("{} liberada{s}", nomes.concat()) });
    // O limite de um modelo só não para a conta: dá para usar os outros.
    match c.limites.iter().find(|l| !voltou.contains(&l.nome) && !l.nome.contains(',') && l.vale(hoje) >= NIVEIS[1]) { Some(l) => format!("{frase}, mas a {} está em {:.0}%", dito(&l.nome), l.pct), None => format!("{frase}, pode continuar") }
}

/// Um aviso só por conta, com o mais apertado na frente.
fn encheu(contas: &[Conta], n: usize, mut subiu: Vec<&Limite>, hoje: i64, fuso: i64) -> Recado {
    subiu.sort_by(|a, b| b.pct.total_cmp(&a.pct));
    let (pior, varios) = (subiu[0], subiu.len() > 1);
    let titulo = if varios { format!("{}: {}", rotulo(n), subiu.iter().map(|l| format!("{} {:.0}%", dito(&l.nome), l.pct)).collect::<Vec<_>>().join(", ")) } else { format!("{} em {:.0}% da {}", rotulo(n), pior.pct, dito(&pior.nome)) };
    let mut partes: Vec<String> = pior.volta.map(|t| { let q = quando(t, hoje, fuso); if varios { format!("{} renova {q}", maiuscula(&dito(&pior.nome))) } else { format!("Renova {q}") } }).into_iter().collect();
    if let Some(o) = saida(contas, n, hoje) { partes.push(format!("{} tem mais folga", rotulo(o))) }
    if partes.is_empty() { partes.push("Está perto do limite".into()) }
    Recado { titulo, texto: partes.join(". ") }
}

/// Outra conta para onde vale ir: folgada na sessão e na semana, com números de agora.
fn saida(contas: &[Conta], n: usize, hoje: i64) -> Option<usize> {
    let meu = aperto(&contas[n], hoje)?;
    let tem = |c: &Conta, nome: &str| c.limites.iter().any(|l| l.nome == nome);
    contas.iter().enumerate().filter(|(i, c)| *i != n && hoje - c.lido <= FRESCA && tem(c, "Sessão") && tem(c, "Semana"))
        .filter_map(|(i, c)| Some((i, aperto(c, hoje)?))).filter(|(_, p)| p + VANTAGEM <= meu).min_by(|a, b| a.1.total_cmp(&b.1)).map(|a| a.0)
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
    // Quarta, 30/12/2026, 10:30 em Brasília.
    const H: i64 = 1_798_637_400;
    /// Uma conta lida agora, com (nome, %, daqui a quantos minutos volta).
    fn conta(id: &str, lido: i64, l: &[(&str, f32, i64)]) -> Conta { Conta { id: id.into(), nome: String::new(), email: String::new(), perfil: String::new(), onde: "", lido, limites: l.iter().map(|(n, p, m)| Limite { nome: n.to_string(), pct: *p, volta: Some(H + m * 60) }).collect() } }
    /// O que o vigia diz `m` minutos depois de `H`, como "título | texto".
    fn diz(v: &mut Vigia, m: i64, contas: &[Conta]) -> Vec<String> { v.ve_em(contas, H + m * 60, -10800).into_iter().map(|r| format!("{} | {}", r.titulo, r.texto)).collect() }
    /// Uma conta só, lida na hora em que se pergunta.
    fn uma(v: &mut Vigia, m: i64, l: &[(&str, f32, i64)]) -> Vec<String> { diz(v, m, &[conta("a", H + m * 60, l)]) }
    const NADA: [&str; 0] = [];

    #[test]
    fn avisa_em_80_e_95_uma_vez_por_janela() {
        let mut v = Vigia::default();
        for (m, pct, sai) in [(0, 79.9, None), (1, 82.0, Some("Claude em 82% da sessão | Renova às 13:40")), (2, 83.0, None), (3, 79.0, None), (4, 81.0, None), (5, 95.0, Some("Claude em 95% da sessão | Renova às 13:40")), (6, 100.0, None), (7, 94.0, None), (8, 96.0, None)] {
            assert_eq!(uma(&mut v, m, &[("Sessão", pct, 190)]), sai.into_iter().collect::<Vec<_>>(), "{pct}");
        }
        // Um pulo por cima dos dois níveis é um aviso só.
        let mut v = Vigia::default();
        assert_eq!(uma(&mut v, 0, &[("Semana", 40.0, 8250)]), NADA);
        assert_eq!(uma(&mut v, 1, &[("Semana", 97.0, 8250)]), ["Claude em 97% da semana | Renova ter às 4:00"]);
        assert_eq!(uma(&mut v, 2, &[("Semana", 98.0, 8250)]), NADA);
    }
    #[test]
    fn a_hora_da_volta_oscila() {
        let mut v = Vigia::default();
        assert_eq!(uma(&mut v, 0, &[("Sessão", 85.0, 60)]).len(), 1);
        for (m, volta) in [(1, 61), (2, 59), (3, 70), (4, 50), (5, 60)] { assert_eq!(uma(&mut v, m, &[("Sessão", 86.0, volta)]), NADA, "{volta}") }
        assert_eq!(uma(&mut v, 60, &[("Sessão", 86.0, 60)]), ["Claude renovou | Sessão liberada, pode continuar"]);
        // A mesma janela, com a hora empurrada para a frente, não volta a encher nem a renovar.
        for m in [60, 61, 63, 70] { assert_eq!(uma(&mut v, m, &[("Sessão", 97.0, 62)]), NADA) }
        // Mudou muito a hora, mas a janela não acabou nem o uso caiu: ainda é a mesma.
        let mut v = Vigia::default();
        assert_eq!(uma(&mut v, 0, &[("Semana", 85.0, 3000)]).len(), 1);
        assert_eq!(uma(&mut v, 1, &[("Semana", 85.0, 3100)]), NADA);
        assert_eq!(uma(&mut v, 2, &[("Semana", 85.0, 2900)]), NADA);
    }
    #[test]
    fn avisa_quando_o_que_encheu_renova() {
        // Pela hora, mesmo sem leitura nova.
        let mut v = Vigia::default();
        let c = [conta("a", H, &[("Sessão", 85.0, 60), ("Semana", 30.0, 3000)])];
        assert_eq!(diz(&mut v, 0, &c).len(), 1);
        assert_eq!(diz(&mut v, 59, &c), NADA);
        assert_eq!(diz(&mut v, 60, &c), ["Claude renovou | Sessão liberada, pode continuar"]);
        assert_eq!(diz(&mut v, 61, &c), NADA);
        // A janela nova não repete o aviso, e enche de novo por conta própria.
        assert_eq!(uma(&mut v, 90, &[("Sessão", 3.0, 390)]), NADA);
        assert_eq!(uma(&mut v, 200, &[("Sessão", 81.0, 390)]), ["Claude em 81% da sessão | Renova às 17:00"]);
        // Pela janela nova: a hora passou enquanto o PC dormia, ou renovou antes da hora.
        assert_eq!(uma(&mut v, 700, &[("Sessão", 5.0, 900)]), ["Claude renovou | Sessão liberada, pode continuar"]);
        assert_eq!(uma(&mut v, 701, &[("Sessão", 90.0, 900)]).len(), 1);
        assert_eq!(uma(&mut v, 702, &[("Sessão", 0.0, 1002)]), ["Claude renovou | Sessão liberada, pode continuar"]);
        // Quem não chegou a 80% renova calado.
        assert_eq!(uma(&mut v, 703, &[("Sessão", 79.0, 1002)]), NADA);
        assert_eq!(uma(&mut v, 1002, &[("Sessão", 79.0, 1002)]), NADA);
        // Voltou e já encheu: só o aviso novo.
        let mut v = Vigia::default();
        assert_eq!(uma(&mut v, 0, &[("Sessão", 85.0, 60)]).len(), 1);
        assert_eq!(uma(&mut v, 300, &[("Sessão", 88.0, 400)]), ["Claude em 88% da sessão | Renova às 17:10"]);
    }
    #[test]
    fn sem_a_hora_da_volta() {
        let l = |pct| [Conta { limites: vec![Limite { nome: "Sessão".into(), pct, volta: None }], ..conta("a", H, &[]) }];
        let mut v = Vigia::default();
        assert_eq!(diz(&mut v, 0, &l(85.0)), ["Claude em 85% da sessão | Está perto do limite"]);
        assert_eq!(diz(&mut v, 1, &l(78.0)), NADA);
        assert_eq!(diz(&mut v, 2, &l(86.0)), NADA);
        assert_eq!(diz(&mut v, 3, &l(0.0)), ["Claude renovou | Sessão liberada, pode continuar"]);
        // Passada a hora, a leitura vem zerada e sem hora até alguém usar.
        let mut v = Vigia::default();
        assert_eq!(uma(&mut v, 0, &[("Sessão", 85.0, 60)]).len(), 1);
        assert_eq!(diz(&mut v, 61, &[Conta { lido: H + 3660, ..l(0.0)[0].clone() }]), ["Claude renovou | Sessão liberada, pode continuar"]);
        assert_eq!(uma(&mut v, 70, &[("Sessão", 2.0, 370)]), NADA);
        assert_eq!(uma(&mut v, 80, &[("Sessão", 80.0, 370)]).len(), 1);
    }
    #[test]
    fn a_primeira_leitura() {
        // Cheio ao abrir merece aviso; o que renovou antes, não.
        assert_eq!(uma(&mut Vigia::default(), 0, &[("Sessão", 96.0, 60), ("Semana", 20.0, 3000)]), ["Claude em 96% da sessão | Renova às 11:30"]);
        let mut v = Vigia::default();
        for m in [0, 1] { assert_eq!(uma(&mut v, m, &[("Sessão", 96.0, -5), ("Semana", 20.0, 3000)]), NADA) }
        assert_eq!(uma(&mut v, 2, &[("Sessão", 4.0, 302), ("Semana", 20.0, 3000)]), NADA);
    }
    #[test]
    fn varios_limites_num_aviso_so() {
        let mut v = Vigia::default();
        assert_eq!(uma(&mut v, 0, &[("Sessão", 82.0, 190), ("Semana", 96.0, 8250), ("Semana, Fable", 10.0, 8250)]), ["Claude: semana 96%, sessão 82% | Semana renova ter às 4:00"]);
        assert_eq!(uma(&mut v, 1, &[("Sessão", 83.0, 190), ("Semana", 96.0, 8250), ("Semana, Fable", 84.0, 8250)]), ["Claude em 84% da semana do Fable | Renova ter às 4:00"]);
        // A sessão volta, mas a semana ainda segura a conta.
        assert_eq!(uma(&mut v, 190, &[("Sessão", 83.0, 190), ("Semana", 96.0, 8250), ("Semana, Fable", 84.0, 8250)]), ["Claude renovou | Sessão liberada, mas a semana está em 96%"]);
        assert_eq!(uma(&mut v, 8250, &[("Sessão", 5.0, 8400), ("Semana", 96.0, 8250), ("Semana, Fable", 84.0, 8250)]), ["Claude renovou | Semana e semana do Fable liberadas, pode continuar"]);
        // Um volta e outro enche na mesma leitura: são duas notícias.
        let mut v = Vigia::default();
        assert_eq!(uma(&mut v, 0, &[("Sessão", 85.0, 60), ("Semana", 79.0, 8250)]).len(), 1);
        assert_eq!(uma(&mut v, 61, &[("Sessão", 0.0, 361), ("Semana", 80.0, 8250)]), ["Claude renovou | Sessão liberada, pode continuar", "Claude em 80% da semana | Renova ter às 4:00"]);
    }
    #[test]
    fn varias_contas_e_a_que_some() {
        let mut v = Vigia::default();
        let (a, b, z) = (conta("a", H, &[("Sessão", 20.0, 100), ("Semana", 50.0, 8250)]), conta("b", H, &[("Sessão", 82.0, 190), ("Semana", 40.0, 8250)]), conta("z", 0, &[]));
        assert_eq!(diz(&mut v, 0, &[a.clone(), b.clone(), z.clone()]), ["Claude 2 em 82% da sessão | Renova às 13:40. Claude tem mais folga"]);
        // Some, perde os limites, muda de lugar e volta: nada se repete.
        for contas in [vec![a.clone()], vec![], vec![a.clone(), Conta { limites: vec![], ..b.clone() }], vec![b.clone(), a.clone()], vec![a.clone(), b.clone()]] { assert_eq!(diz(&mut v, 1, &contas), NADA) }
        // Volta com números velhos, da janela anterior ou desta: não desfazem o que já se sabia.
        for velha in [conta("b", H - 9000, &[("Sessão", 97.0, -5)]), conta("b", H - 60, &[("Sessão", 10.0, 190)]), conta("b", H - 60, &[("Sessão", 99.0, 900)])] { assert_eq!(diz(&mut v, 2, &[a.clone(), velha]), NADA) }
        assert_eq!(diz(&mut v, 3, &[a.clone(), b.clone()]), NADA);
        // Renovou enquanto estava fora: avisa quando volta, uma vez.
        assert_eq!(diz(&mut v, 200, std::slice::from_ref(&a)), NADA);
        assert_eq!(diz(&mut v, 201, &[a.clone(), b.clone()]), ["Claude 2 renovou | Sessão liberada, pode continuar"]);
        assert_eq!(diz(&mut v, 202, &[a, b]), NADA);
    }
    #[test]
    fn so_sugere_conta_bem_mais_folgada() {
        let texto = |outra: Conta| Vigia::default().ve_em(&[conta("b", H, &[("Sessão", 82.0, 190), ("Semana", 40.0, 8250)]), outra], H, -10800)[0].texto.clone();
        let com = |s, m| conta("a", H, &[("Sessão", s, 100), ("Semana", m, 8250)]);
        assert_eq!(texto(com(57.0, 10.0)), "Renova às 13:40. Claude 2 tem mais folga");
        for (outra, por) in [(com(58.0, 10.0), "sessão parecida"), (com(5.0, 70.0), "semana apertada"), (conta("a", H, &[("Sessão", 5.0, 100)]), "semana desconhecida"), (conta("a", H - 4000, &[("Sessão", 5.0, 100), ("Semana", 5.0, 8250)]), "leitura velha"), (conta("a", H, &[]), "sem limites")] { assert_eq!(texto(outra), "Renova às 13:40", "{por}") }
    }
    #[test]
    fn a_conta_com_mais_folga() {
        let c = |s, m| conta("x", H, &[("Sessão", s, 100), ("Semana", m, 8250)]);
        let f = |v: &[Conta]| mais_folga_em(v, H);
        assert_eq!([f(&[]), f(&[c(1.0, 1.0)]), f(&[c(1.0, 1.0), conta("z", H, &[])])], [None; 3]);
        assert_eq!(f(&[c(5.0, 90.0), conta("z", H, &[]), c(60.0, 50.0)]), Some(2), "vale o limite mais apertado");
        assert_eq!(f(&[c(50.0, 50.0), c(50.0, 10.0)]), Some(0), "no empate, a primeira");
        assert_eq!(f(&[c(50.0, 50.0), conta("y", H, &[("Sessão", 99.0, -1), ("Semana", 10.0, 8250)])]), Some(1), "o que já renovou não pesa");
        assert_eq!(mais_folga(&exemplo()), Some(0));
        assert_eq!(Vigia::default().ve(&exemplo()).len(), 1);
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
