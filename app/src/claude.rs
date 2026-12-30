//! Avisos do Claude Code: cada sessão conta, por um gancho, quando terminou ou quando espera por você.
//! O gancho abre este mesmo programa com `--claude`; ele só repassa o recado para a ilha aberta e sai.
use crate::json::{aspas, le, No, Valor};
use crate::trabalho::{agora, wsl_com, Evento, Saida};
use std::io::Read;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Marca dos recados, para não confundir com o `WM_COPYDATA` de outro programa.
const MARCA: usize = 0x50434943;
const SEPARA: char = '\u{1f}';
/// Uma sessão sem notícias há tanto tempo já foi embora sem avisar.
const ESQUECE: Duration = Duration::from_secs(12 * 3600);
/// Até quando uma sessão que diz trabalhar segura o PC acordado. Entre o pedido e o fim da resposta não chega nenhuma
/// notícia, então o silêncio não prova nada: pouco tempo cortaria uma tarefa longa no meio. Mas a sessão morta sem o
/// `SessionEnd` fica igual para sempre: 3 h cobrem quase toda tarefa e, no pior caso, custam 3 h de PC ligado, não a noite.
const SEGURA: Duration = Duration::from_secs(3 * 3600);
pub const MAX: usize = 7;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Estado { Trabalha, Espera, Fim, Erro }

/// Onde a sessão está aberta.
#[derive(Clone, PartialEq, Debug)]
pub enum Onde { App(String), Orca, VsCode, Terminal }
impl Onde {
    fn exe(&self) -> &'static str { match self { Onde::App(_) => "claude.exe", Onde::Orca => "orca.exe", Onde::VsCode => "code.exe", Onde::Terminal => "windowsterminal.exe" } }
}

impl Sessao { pub fn na_frente(&self, exe: &str) -> bool { self.onde.exe() == exe } }
pub struct Sessao { pub n: u32, id: String, pub nome: String, pub titulo: String, pub texto: String, pub estado: Estado, pub desde: Instant, visto: Instant, pub novo: bool, pub onde: Onde }

#[derive(Default)]
pub struct Sessoes { pub v: Vec<Sessao>, conta: u32, na_frente: u32 }

#[derive(Debug, PartialEq, Default)]
struct Recado { evento: String, id: String, pasta: String, entrada: String, app: String, orca: String, terminal: String, tipo: String, texto: String, titulo: String }

impl Recado {
    fn vira(&self) -> String { [&self.evento, &self.id, &self.pasta, &self.entrada, &self.app, &self.orca, &self.terminal, &self.tipo, &self.texto, &self.titulo].map(|s| s.replace(SEPARA, " ")).join(&SEPARA.to_string()) }
    fn volta(s: &str) -> Option<Recado> {
        let mut p = s.split(SEPARA).map(String::from);
        let mut c = || p.next();
        let r = Recado { evento: c()?, id: c()?, pasta: c()?, entrada: c()?, app: c()?, orca: c()?, terminal: c()?, tipo: c()?, texto: c()?, titulo: c()? };
        (!r.id.is_empty()).then_some(r)
    }
}

/// O começo do texto, sem os sinais do Markdown. Um título ou um "Pronto." sozinhos dizem pouco: leva a linha seguinte.
fn resumo(s: &str) -> String {
    let limpa = |l: &str| l.trim_start_matches(['#', '>', '-', '*', ' ', '\t']).trim().replace("**", "").replace('`', "");
    let linhas = || s.lines().filter(|l| l.chars().any(char::is_alphanumeric));
    let mut v = linhas().filter(|l| !l.trim_start().starts_with('#')).map(limpa);
    let Some(mut r) = v.next() else { return linhas().next().map_or(String::new(), |l| corta(&limpa(l), 160)) };
    if r.chars().count() < 25 { if let Some(p) = v.next() { r = format!("{r} {p}") } }
    corta(&r, 160)
}
pub fn corta(s: &str, n: usize) -> String { if s.chars().count() <= n { s.into() } else { s.chars().take(n - 1).collect::<String>().trim_end().to_string() + "…" } }

/// Tira de um gancho o que interessa. `None` se não muda nada na ilha.
fn le_gancho(json: &str, args: &[String]) -> Option<Recado> {
    let n = le(json)?;
    let arg = |i: usize| args.get(i).cloned().unwrap_or_default();
    let mut r = Recado { evento: n.diz("hook_event_name").into(), id: n.diz("session_id").into(), entrada: arg(0), app: arg(1), orca: arg(2), terminal: arg(3), pasta: arg(4), titulo: resumo(n.diz("session_title")), ..Default::default() };
    // Programas que usam o Claude por dentro, sem ninguém olhando.
    if r.entrada.starts_with("sdk") || r.id.is_empty() || n.campo("agent_id").is_some() { return None }
    if r.pasta.is_empty() { r.pasta = n.diz("cwd").into() }
    r.pasta = r.pasta.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("").into();
    r.texto = resumo(n.diz(match r.evento.as_str() { "Stop" | "StopFailure" => "last_assistant_message", "Notification" => "message", _ => "" }));
    match r.evento.as_str() {
        // Agentes ainda trabalhando: a sessão volta sozinha. Um servidor ligado em segundo plano não conta.
        "Stop" if n.campo("background_tasks").is_some_and(|t| t.lista().iter().any(|t| !matches!(t.diz("type"), "shell" | "monitor" | ""))) => r.evento = "Segue".into(),
        "StopFailure" => r.tipo = n.diz("error").into(),
        "Notification" => { r.tipo = n.diz("notification_type").into(); if !matches!(r.tipo.as_str(), "permission_prompt" | "elicitation_dialog" | "elicitation_url_dialog") { return None } }
        "PermissionRequest" => r.tipo = n.diz("tool_name").into(),
        "Stop" | "UserPromptSubmit" | "SessionEnd" | "PostToolUse" => {}
        _ => return None,
    }
    Some(r)
}

pub fn eh_gancho(args: &[String]) -> bool { args.get(1).is_some_and(|a| a == "--claude") }

/// O lado do gancho. Nunca escreve nada: o Claude Code leria como resposta.
pub fn gancho(args: &[String]) {
    let mut b = Vec::new();
    if std::io::stdin().lock().take(8 << 20).read_to_end(&mut b).is_err() { return }
    // No Windows o gancho herda as variáveis; do WSL elas não passam e vêm como argumentos.
    let env = |s: &str| std::env::var(s).unwrap_or_default();
    let args: Vec<String> = if args.len() > 2 { args[2..].to_vec() } else { vec![env("CLAUDE_CODE_ENTRYPOINT"), env("CLAUDE_CODE_HOST_SESSION_ID"), env("ORCA_PANE_KEY"), env("TERM_PROGRAM"), env("CLAUDE_PROJECT_DIR")] };
    let Some(r) = le_gancho(&String::from_utf8_lossy(&b), &args) else { return };
    let s = r.vira();
    unsafe {
        let Ok(h) = FindWindowW(&HSTRING::from(crate::CLASSE), w!("PC Island")) else { return };
        let c = COPYDATASTRUCT { dwData: MARCA, cbData: s.len() as u32, lpData: s.as_ptr() as *mut _ };
        SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&raw const c as isize), SMTO_ABORTIFHUNG, 2000, None);
    }
}

/// O recado que chegou pela mensagem do Windows.
pub unsafe fn recebe(lp: LPARAM) -> Option<String> {
    let c = (lp.0 as *const COPYDATASTRUCT).as_ref()?;
    if c.dwData != MARCA || c.lpData.is_null() || c.cbData > 16 << 10 { return None }
    String::from_utf8(std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize).to_vec()).ok()
}

/// O que a ilha faz com um recado: nada, só atualiza, ou avisa sobre a sessão deste número.
#[derive(PartialEq, Debug)]
pub enum Efeito { Nada, Muda, Avisa(u32) }

impl Sessoes {
    pub fn chega(&mut self, s: &str) -> Efeito {
        let Some(r) = Recado::volta(s) else { return Efeito::Nada };
        let agora = Instant::now();
        self.v.retain(|s| agora - s.visto < ESQUECE);
        if r.evento == "SessionEnd" { let n = self.v.len(); self.v.retain(|s| s.id != r.id); return if n == self.v.len() { Efeito::Nada } else { Efeito::Muda } }
        let onde = if !r.orca.is_empty() { Onde::Orca } else if !r.app.is_empty() { Onde::App(r.app) } else if r.entrada.contains("vscode") || r.terminal == "vscode" { Onde::VsCode } else { Onde::Terminal };
        let i = self.v.iter().position(|s| s.id == r.id).unwrap_or_else(|| {
            self.conta += 1;
            self.v.push(Sessao { n: self.conta, id: r.id.clone(), nome: String::new(), titulo: String::new(), texto: String::new(), estado: Estado::Trabalha, desde: agora, visto: agora, novo: false, onde: onde.clone() });
            self.v.len() - 1
        });
        let s = &mut self.v[i];
        s.visto = agora;
        s.onde = onde;
        if !r.pasta.is_empty() { s.nome = r.pasta }
        if !r.titulo.is_empty() { s.titulo = r.titulo }
        let (estado, texto) = match r.evento.as_str() {
            "Stop" => (Estado::Fim, r.texto),
            "StopFailure" => (Estado::Erro, match r.tipo.as_str() { "rate_limit" => "Chegou ao limite de uso".into(), _ if !r.texto.is_empty() => r.texto, t => format!("Parou com um erro ({t})") }),
            "Notification" | "PermissionRequest" => (Estado::Espera, match r.tipo.as_str() { "AskUserQuestion" => "Tem uma pergunta para você".into(), "ExitPlanMode" => "Tem um plano para você aprovar".into(), "permission_prompt" => "Precisa da sua permissão".into(), _ if !r.texto.is_empty() => r.texto, _ => "Precisa de uma resposta".into() }),
            _ => (Estado::Trabalha, String::new()),
        };
        // Pergunta e pedido de permissão podem chegar pelos dois ganchos: vale o primeiro, que diz mais.
        if estado == Estado::Espera && s.estado == Estado::Espera { return Efeito::Nada }
        if s.estado != estado || estado != Estado::Trabalha { s.desde = agora }
        (s.estado, s.texto) = (estado, texto);
        s.novo = estado != Estado::Trabalha;
        if s.novo { Efeito::Avisa(s.n) } else { Efeito::Muda }
    }

    /// `exe` é o programa que está na frente. Uns segundos com o app da sessão aberto contam como visto; quem tinha uma
    /// pergunta provavelmente a respondeu ali.
    pub fn olha(&mut self, exe: &str) -> bool {
        let algum = self.v.iter().any(|s| s.novo && s.onde.exe() == exe);
        self.na_frente = if algum { self.na_frente + 1 } else { 0 };
        if self.na_frente < 3 { return false }
        self.na_frente = 0;
        for s in self.v.iter_mut().filter(|s| s.novo && s.onde.exe() == exe) {
            s.novo = false;
            // A resposta dada ali é uma notícia: o trabalho recomeça a contar daqui.
            if s.estado == Estado::Espera { (s.estado, s.texto, s.visto) = (Estado::Trabalha, String::new(), Instant::now()) }
        }
        true
    }
    /// Quantas sessões trabalham de verdade agora: é o que segura o PC acordado. Quem espera por você não conta.
    pub fn trabalhando(&self) -> usize { self.trabalhando_em(Instant::now()) }
    fn trabalhando_em(&self, agora: Instant) -> usize { self.v.iter().filter(|s| s.estado == Estado::Trabalha && agora.saturating_duration_since(s.visto) < SEGURA).count() }
    pub fn novas(&self) -> usize { self.v.iter().filter(|s| s.novo).count() }
    pub fn acha(&self, n: u32) -> Option<&Sessao> { self.v.iter().find(|s| s.n == n) }
    /// Quem espera por você primeiro, depois o que mudou por último.
    pub fn ordem(&self) -> Vec<&Sessao> {
        let mut v: Vec<&Sessao> = self.v.iter().collect();
        v.sort_by_key(|s| (s.estado != Estado::Espera, !s.novo, std::cmp::Reverse(s.desde)));
        v.truncate(MAX);
        v
    }
    /// Leva até a sessão. Devolve se achou para onde ir.
    pub fn abre(&mut self, n: u32) -> bool {
        let Some(s) = self.v.iter_mut().find(|s| s.n == n) else { return false };
        s.novo = false;
        if crate::som::SO.is_some() { return true }
        if let Onde::App(id) = &s.onde {
            // O próprio app do Claude abre a sessão por este endereço.
            if id.len() < 80 && id.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)) {
                let r = unsafe { windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), &HSTRING::from(format!("claude://code/continue?session={id}")), None, None, SW_SHOWNORMAL) };
                if r.0 as isize > 32 { return true }
            }
        }
        traz(s.onde.exe())
    }
}

/// Traz para a frente a janela principal de um programa.
fn traz(exe: &'static str) -> bool {
    struct Busca { exe: &'static str, h: HWND }
    unsafe extern "system" fn olha(h: HWND, p: LPARAM) -> BOOL {
        let b = &mut *(p.0 as *mut Busca);
        if !IsWindowVisible(h).as_bool() || GetWindowTextLengthW(h) == 0 || GetWindow(h, GW_OWNER).is_ok_and(|d| !d.is_invalid()) || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 || crate::jogo::exe_da_janela(h) != b.exe { return true.into() }
        b.h = h;
        false.into()
    }
    let mut b = Busca { exe, h: HWND::default() };
    unsafe {
        let _ = EnumWindows(Some(olha), LPARAM(&raw mut b as isize));
        if b.h.is_invalid() { return false }
        if IsIconic(b.h).as_bool() { let _ = ShowWindow(b.h, SW_RESTORE); }
        SetForegroundWindow(b.h).as_bool()
    }
}

// ---- Ligar e desligar: os ganchos no settings.json do Claude Code ----

/// Quando chamar a ilha. O filtro vale só onde está escrito.
const GANCHOS: [(&str, &str); 7] = [("UserPromptSubmit", ""), ("Stop", ""), ("StopFailure", ""), ("Notification", "permission_prompt|elicitation_dialog|elicitation_url_dialog"), ("PermissionRequest", "AskUserQuestion|ExitPlanMode"), ("PostToolUse", "AskUserQuestion|ExitPlanMode"), ("SessionEnd", "")];

/// O gancho é nosso?
fn nosso(n: &No) -> bool {
    n.campo("hooks").is_some_and(|h| h.lista().iter().any(|h| {
        let args = h.campo("args").is_some_and(|a| a.lista().first().and_then(No::texto) == Some("--claude"));
        h.diz("command").contains("pc-island") && (args || h.diz("command").contains("--claude"))
    }))
}

/// Tira do texto o item `i` de uma lista ou objeto, com a vírgula dele.
fn corta_item(s: &str, itens: &[(usize, usize)], i: usize) -> String {
    let (a, b) = if i > 0 { (itens[i - 1].1, itens[i].1) } else if let Some(p) = itens.get(1) { (itens[0].0, p.0) } else { (itens[0].0, itens[0].1) };
    format!("{}{}", &s[..a], &s[b..])
}
fn trechos(n: &No) -> Vec<(usize, usize)> { match &n.v { Valor::Lista(v) => v.iter().map(|n| (n.ini, n.fim)).collect(), Valor::Objeto(v) => v.iter().map(|c| (c.1.chave, c.1.fim)).collect(), _ => vec![] } }

/// O arquivo sem os nossos ganchos. O que é da pessoa fica byte a byte como estava.
fn sem_ganchos(s: &str) -> Option<String> {
    let mut s = s.to_string();
    'de_novo: loop {
        let raiz = le(&s)?;
        if !matches!(raiz.v, Valor::Objeto(_)) { return None }
        let Some(h) = raiz.campo("hooks") else { return Some(s) };
        let Valor::Objeto(eventos) = &h.v else { return None };
        for (e, (_, lista)) in eventos.iter().enumerate() {
            let Some(i) = lista.lista().iter().position(nosso) else { continue };
            // Uma lista, ou os ganchos todos, que só existiam por nossa causa também saem.
            s = if lista.lista().len() > 1 { corta_item(&s, &trechos(lista), i) } else if eventos.len() > 1 { corta_item(&s, &trechos(h), e) } else {
                let t = trechos(&raiz);
                corta_item(&s, &t, t.iter().position(|t| t.1 == h.fim)?)
            };
            continue 'de_novo;
        }
        return Some(s);
    }
}

/// Põe um item no fim de uma lista ou objeto.
fn poe(s: &str, n: &No, item: &str, recuo: &str) -> String {
    let fim = trechos(n).last().map(|t| t.1);
    let (a, b) = match fim { Some(f) => (format!(",\n{recuo}{item}"), f), None => (format!("\n{recuo}{item}\n{}", &recuo[2..]), n.ini + 1) };
    // Numa lista vazia, os espaços que havia entre os colchetes dão lugar ao item.
    let resto = if fim.is_some() { &s[b..] } else { &s[n.fim - 1..] };
    format!("{}{a}{resto}", &s[..b])
}

/// O arquivo com os nossos ganchos. `comando` é o trecho JSON que diz o que executar.
fn com_ganchos(s: &str, comando: &str) -> Option<String> {
    let mut s = if s.trim_matches(['\u{FEFF}', ' ', '\r', '\n', '\t']).is_empty() { "{}\n".into() } else { sem_ganchos(s)? };
    for (evento, filtro) in GANCHOS {
        let filtro = if filtro.is_empty() { String::new() } else { format!("\"matcher\": {}, ", aspas(filtro)) };
        let item = format!("{{ {filtro}\"hooks\": [{{ \"type\": \"command\", {comando}, \"timeout\": 10, \"async\": true }}] }}");
        let raiz = le(&s)?;
        s = match raiz.campo("hooks") {
            None => poe(&s, &raiz, &format!("\"hooks\": {{\n    \"{evento}\": [\n      {item}\n    ]\n  }}"), "  "),
            Some(h) if !matches!(h.v, Valor::Objeto(_)) => return None,
            Some(h) => match h.campo(evento) {
                None => poe(&s, h, &format!("\"{evento}\": [\n      {item}\n    ]"), "    "),
                Some(l) if matches!(l.v, Valor::Lista(_)) => poe(&s, l, &item, "      "),
                Some(_) => return None,
            },
        };
    }
    le(&s)?;
    Some(s)
}

/// No Windows o Claude Code abre o programa direto, sem passar por um terminal.
fn comando_windows(exe: &str) -> String { format!("\"command\": {}, \"args\": [\"--claude\"]", aspas(exe)) }
fn comando_wsl(exe: &str) -> String {
    let c = format!("x='{}'; [ -x \"$x\" ] && \"$x\" --claude \"${{CLAUDE_CODE_ENTRYPOINT-}}\" \"${{CLAUDE_CODE_HOST_SESSION_ID-}}\" \"${{ORCA_PANE_KEY:+orca}}\" \"${{TERM_PROGRAM-}}\" \"${{CLAUDE_PROJECT_DIR-}}\" >/dev/null 2>&1; exit 0", exe.replace('\'', "'\\''"));
    format!("\"command\": {}", aspas(&c))
}

/// Pasta que faz as vezes da pessoal nos testes.
const TESTE: Option<&str> = option_env!("PC_ISLAND_CLAUDE_TESTE");

#[derive(PartialEq, Debug)]
enum Feito { Sim, SemClaude, Falhou }

fn muda_windows(liga: bool, exe: &str) -> Feito {
    let Some(p) = TESTE.map(|t| format!("{t}\\win").into()).or_else(|| std::env::var_os("USERPROFILE")).map(|p| std::path::PathBuf::from(p).join(".claude")).filter(|p| p.is_dir()) else { return Feito::SemClaude };
    let arq = p.join("settings.json");
    let antes = match std::fs::read(&arq) { Ok(b) => match String::from_utf8(b) { Ok(s) => s, Err(_) => return Feito::Falhou }, Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(), Err(_) => return Feito::Falhou };
    let Some(novo) = (if liga { com_ganchos(&antes, &comando_windows(exe)) } else if antes.is_empty() { Some(String::new()) } else { sem_ganchos(&antes) }) else { return Feito::Falhou };
    if novo == antes { return Feito::Sim }
    let copia = p.join("settings.json.antes-da-ilha");
    if !antes.is_empty() && !copia.exists() && std::fs::write(&copia, &antes).is_err() { return Feito::Falhou }
    let tmp = p.join("settings.json.pc-island");
    if std::fs::write(&tmp, &novo).and_then(|_| std::fs::rename(&tmp, &arq)).is_err() { let _ = std::fs::remove_file(&tmp); return Feito::Falhou }
    Feito::Sim
}

fn muda_wsl(liga: bool, exe: &str) -> Feito {
    let casa = TESTE.map_or("cd".to_string(), |_| "cd /tmp/pc-island-teste-claude".into());
    let Some((cod, saida)) = wsl_com(&["--exec", "sh", "-c", &format!("{casa} && [ -d .claude ] || exit 3; wslpath -u \"$0\" || exit 5; [ ! -e .claude/settings.json ] || cat .claude/settings.json"), exe], b"") else { return Feito::Falhou };
    if cod == 3 { return Feito::SemClaude }
    let Some((exe, antes)) = String::from_utf8(saida).ok().filter(|_| cod == 0).and_then(|s| s.split_once('\n').map(|(a, b)| (a.to_string(), b.to_string()))) else { return Feito::Falhou };
    let Some(novo) = (if liga { com_ganchos(&antes, &comando_wsl(&exe)) } else if antes.is_empty() { Some(String::new()) } else { sem_ganchos(&antes) }) else { return Feito::Falhou };
    if novo == antes { return Feito::Sim }
    // Confere se ninguém mexeu no meio e se chegou inteiro. Escreve por cima em vez de trocar o arquivo, que pode ser um atalho para outro lugar.
    let script = format!("{casa} && cd .claude || exit 1; n=settings.json; t=$n.pc-island; cat > $t && [ \"$(wc -c < $t)\" -eq \"$0\" ] || {{ rm -f $t; exit 1; }}; if [ -e $n ]; then [ \"$(wc -c < $n)\" -eq \"$1\" ] || {{ rm -f $t; exit 1; }}; [ -e $n.antes-da-ilha ] || cp -p $n $n.antes-da-ilha || exit 1; fi; cat $t > $n && rm -f $t");
    match wsl_com(&["--exec", "sh", "-c", &script, &novo.len().to_string(), &antes.len().to_string()], novo.as_bytes()) { Some((0, _)) => Feito::Sim, _ => Feito::Falhou }
}

/// Liga ou desliga em tudo o que houver: o Claude Code do Windows e o do WSL.
pub fn muda(s: &Saida, liga: bool) {
    let s = s.clone();
    std::thread::spawn(move || {
        if crate::som::SO.is_some() && TESTE.is_none() { return s.manda(Evento::ClaudeMudou { liga, ok: true, texto: String::new() }) }
        let Some(exe) = std::env::current_exe().ok().map(|e| e.display().to_string()) else { return };
        let tem_wsl = crate::trabalho::distro().is_some();
        let ligado = tem_wsl && agora().is_some();
        let (w, l) = (muda_windows(liga, &exe), if ligado { muda_wsl(liga, &exe) } else { Feito::SemClaude });
        let ok = [&w, &l].contains(&&Feito::Sim) || !liga && ![&w, &l].contains(&&Feito::Falhou);
        let texto = if [&w, &l].contains(&&Feito::Falhou) { "Não deu para mudar as configurações do Claude Code" }
            else if tem_wsl && !ligado { if ok && liga { "Ligado só no Windows. Com o WSL ligado, marque de novo" } else if liga { "Ligue o WSL e marque de novo" } else { "Com o WSL ligado, desmarque de novo para tirar de lá" } }
            else if !ok { "Não achei o Claude Code neste PC" } else { "" };
        s.manda(Evento::ClaudeMudou { liga: if ok { liga } else { !liga }, ok, texto: texto.into() });
    });
}

#[cfg(test)]
mod testes {
    use super::*;
    fn args(v: &[&str]) -> Vec<String> { v.iter().map(|s| s.to_string()).collect() }
    fn manda(s: &mut Sessoes, json: &str) -> Efeito { le_gancho(json, &args(&["claude-desktop", "local_1", "", "", "/home/x/projetos/ilha"])).map_or(Efeito::Nada, |r| s.chega(&r.vira())) }

    #[test]
    fn a_sessao_termina_espera_e_volta() {
        let mut s = Sessoes::default();
        assert_eq!(manda(&mut s, r#"{"hook_event_name":"UserPromptSubmit","session_id":"a","cwd":"/x","session_title":"Volume"}"#), Efeito::Muda);
        assert_eq!((s.v[0].nome.as_str(), s.v[0].titulo.as_str(), s.v[0].estado, s.novas()), ("ilha", "Volume", Estado::Trabalha, 0));
        assert_eq!(manda(&mut s, r###"{"hook_event_name":"Stop","session_id":"a","last_assistant_message":"\n## Pronto\n**x**","background_tasks":[{"type":"shell","status":"running"}]}"###), Efeito::Avisa(1));
        assert_eq!((s.v[0].texto.as_str(), s.v[0].estado, s.novas()), ("x", Estado::Fim, 1));
        assert_eq!(manda(&mut s, r#"{"hook_event_name":"UserPromptSubmit","session_id":"a"}"#), Efeito::Muda);
        assert_eq!(manda(&mut s, r#"{"hook_event_name":"Stop","session_id":"a","background_tasks":[{"type":"subagent","status":"running"}]}"#), Efeito::Muda);
        assert_eq!((s.v[0].estado, s.novas()), (Estado::Trabalha, 0));
        assert_eq!(manda(&mut s, r#"{"hook_event_name":"PermissionRequest","session_id":"a","tool_name":"AskUserQuestion"}"#), Efeito::Avisa(1));
        assert_eq!(manda(&mut s, r#"{"hook_event_name":"Notification","session_id":"a","notification_type":"permission_prompt","message":"x"}"#), Efeito::Nada);
        assert_eq!(s.v[0].texto, "Tem uma pergunta para você");
        // Três leituras seguidas com o app na frente contam como visto; outro programa não.
        assert!(![0; 5].iter().any(|_| s.olha("chrome.exe")));
        assert_eq!([s.olha("claude.exe"), s.olha("claude.exe"), s.olha("claude.exe")], [false, false, true]);
        assert_eq!((s.v[0].estado, s.novas()), (Estado::Trabalha, 0));
        assert_eq!(manda(&mut s, r#"{"hook_event_name":"StopFailure","session_id":"b","error":"rate_limit"}"#), Efeito::Avisa(2));
        assert_eq!(s.ordem()[0].texto, "Chegou ao limite de uso");
        assert_eq!(manda(&mut s, r#"{"hook_event_name":"SessionEnd","session_id":"a"}"#), Efeito::Muda);
        assert_eq!(s.v.len(), 1);
    }

    #[test]
    fn so_quem_trabalha_segura_o_pc() {
        let mut s = Sessoes::default();
        let ev = |e: &str, id: &str| format!(r#"{{"hook_event_name":"{e}","session_id":"{id}","tool_name":"ExitPlanMode","error":"x"}}"#);
        assert_eq!(s.trabalhando(), 0);
        for id in ["a", "b", "c", "d"] { manda(&mut s, &ev("UserPromptSubmit", id)); }
        assert_eq!(s.trabalhando(), 4);
        for (e, id, n) in [("Stop", "a", 3), ("StopFailure", "b", 2), ("PermissionRequest", "c", 1), ("PostToolUse", "c", 2), ("SessionEnd", "c", 1)] { manda(&mut s, &ev(e, id)); assert_eq!(s.trabalhando(), n, "{e}") }
        // A "d" morreu sem avisar: segura até o limite, e uma notícia nova recomeça a conta.
        let visto = s.v.iter().find(|s| s.id == "d").unwrap().visto;
        let min = |m: u64| visto + Duration::from_secs(m * 60);
        assert_eq!([s.trabalhando_em(min(179)), s.trabalhando_em(min(180)), s.trabalhando_em(min(9999))], [1, 0, 0]);
        s.v.iter_mut().find(|s| s.id == "d").unwrap().visto = min(170);
        assert_eq!(s.trabalhando_em(min(300)), 1);
        // Respondida no app dela, a que esperava volta a trabalhar, e o tempo parado não conta.
        manda(&mut s, &ev("PermissionRequest", "d"));
        let antes = Instant::now();
        for _ in 0..3 { s.olha("claude.exe"); }
        let d = s.v.iter().find(|s| s.id == "d").unwrap();
        assert!(d.estado == Estado::Trabalha && d.visto >= antes);
        assert_eq!(s.trabalhando(), 1);
    }

    #[test]
    fn o_que_nao_interessa_fica_de_fora() {
        let j = |e: &str| format!(r#"{{"hook_event_name":"{e}","session_id":"a","notification_type":"idle_prompt"}}"#);
        for e in ["Notification", "PreToolUse", ""] { assert_eq!(le_gancho(&j(e), &[]), None, "{e}") }
        assert_eq!(le_gancho(&j("Stop"), &args(&["sdk-py"])), None);
        assert_eq!(le_gancho(r#"{"hook_event_name":"Stop","session_id":"a","agent_id":"z"}"#, &[]), None);
        assert_eq!(le_gancho("lixo", &[]), None);
        assert_eq!(Sessoes::default().chega("lixo"), Efeito::Nada);
        assert_eq!(resumo("---\n\n- `a` **b**\n\nc"), "a b c");
        assert_eq!((resumo("## Pronto\n\nO checkout voltou a funcionar."), resumo("# Só título"), resumo("")), ("O checkout voltou a funcionar.".into(), "Só título".into(), String::new()));
        assert_eq!(corta("abcdef", 4), "abc…");
        let onde = |a: &[&str]| { let mut s = Sessoes::default(); s.chega(&le_gancho(&j("Stop"), &args(a)).unwrap().vira()); s.v.remove(0).onde };
        assert_eq!([onde(&["cli", "", "orca", "x", ""]), onde(&["claude-vscode", "", "", "", ""]), onde(&["cli", "", "", "", ""]), onde(&["claude-desktop", "local_1", "", "", ""])], [Onde::Orca, Onde::VsCode, Onde::Terminal, Onde::App("local_1".into())]);
    }

    #[test]
    fn por_e_tirar_ganchos_devolve_o_arquivo_igual() {
        let casos = [
            "{\n  \"model\": \"x\",\n  \"hooks\": {\n    \"Stop\": [\n      {\n        \"hooks\": [{\"type\":\"command\",\"command\":\"orca\"}]\n      }\n    ]\n  },\n  \"z\": [1,2]\n}\n",
            "{\"a\":1}", "{\"hooks\":{\"Outro\":[{\"hooks\":[]}]},\"b\":\"é\"}", "{\r\n  \"b\": {}\r\n}\r\n",
        ];
        for c in casos {
            for cmd in [comando_windows("C:\\Meus Apps\\pc-island.exe"), comando_wsl("/mnt/c/D'Arc/pc-island.exe")] {
                let com = com_ganchos(c, &cmd).unwrap();
                let n = le(&com).unwrap();
                for (e, _) in GANCHOS { assert_eq!(n.campo("hooks").unwrap().campo(e).unwrap().lista().iter().filter(|g| nosso(g)).count(), 1, "{e} em {com}") }
                assert_eq!(com_ganchos(&com, &cmd).unwrap(), com);
                assert_eq!(sem_ganchos(&com).unwrap(), c);
            }
        }
        for vazio in ["", "{}", "\u{FEFF}\n", "{ \"hooks\": { } }"] { let com = com_ganchos(vazio, &comando_wsl("/x/pc-island.exe")).unwrap(); assert_eq!(le(&com).unwrap().campo("hooks").unwrap().campo("Stop").unwrap().lista().len(), 1); assert!(!sem_ganchos(&com).unwrap().contains("pc-island")) }
        for ruim in ["{ // comentário\n}", "[]", "{\"hooks\":[]}", "{\"hooks\":{\"Stop\":{}}}"] { assert_eq!(com_ganchos(ruim, "\"command\": \"x\""), None, "{ruim}") }
    }

    /// Escreve de verdade, mas só nas pastas de teste. Precisa de PC_ISLAND_CLAUDE_TESTE. Não roda sozinho.
    #[test]
    #[ignore]
    fn liga_e_desliga_em_pastas_de_teste() {
        assert!(TESTE.is_some());
        let exe = "C:\\Program Files\\PC Island\\pc-island.exe";
        assert_eq!((muda_windows(true, exe), muda_wsl(true, exe)), (Feito::Sim, Feito::Sim));
    }
    #[test]
    #[ignore]
    fn so_desliga_em_pastas_de_teste() {
        assert!(TESTE.is_some());
        assert_eq!((muda_windows(false, ""), muda_wsl(false, "x")), (Feito::Sim, Feito::Sim));
    }
}
