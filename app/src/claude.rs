//! Avisos do Claude Code: cada sessão conta, por um gancho, quando terminou ou quando espera por você.
//! O gancho abre este mesmo programa com `--claude`; ele só repassa o recado para a ilha aberta e sai.
use crate::jogo::Frente;
use crate::json::{aspas, le, No, Valor};
use crate::limites::hoje;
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
/// O Claude Code repete a mesma pergunta por outro gancho uns 6 s depois. Um pedido novo não chega antes de 12 s: são uns
/// 4 s até a pergunta contar como vista, a recusa, o Claude pensar e mais os 6 s do aviso dele.
const REPETE: Duration = Duration::from_secs(12);
/// Por quanto tempo o app ainda pode trocar o nome de uma conversa que acabou de começar. Ele leva uns 5 s; com mais tempo
/// que isto, o nome de outra conversa que a pessoa abrisse passaria por ser o desta.
const BATISMO: Duration = Duration::from_secs(15);
/// Até quando uma pergunta já vista segura o PC acordado: a recusa não avisa nada, e a sessão pode ter seguido trabalhando.
const RECUSA: Duration = Duration::from_secs(30 * 60);
/// O app só encerra, por falta de memória, conversas paradas há mais de um minuto. A que acaba logo depois de responder é um
/// `claude -p` aberto dentro de outra conversa, que ninguém espera ver.
const PARADA: Duration = Duration::from_secs(45);
/// Como começam os pedidos que o Claude Code faz a si mesmo, quando um agente volta ou escreve, ou outra sessão escreve. A
/// pessoa não está nela por isso. É o texto que o gancho recebe; o do histórico da conversa tem uma frase a mais na frente.
const SOZINHO: [&str; 3] = ["<task-notification>", "<agent-message", "<cross-session-message"];
/// Até quando, em segundos, uma sessão guardada no disco ainda diz alguma coisa.
const GUARDADA: i64 = 2 * 86400;
pub const CAIU: &str = "Parou quando o PC reiniciou";
pub const MAX: usize = 7;
pub const SEM_JANELA: &str = "Não achei a janela desta sessão";
const COM_WSL: &str = "Parou junto com o WSL";
const NO_LIMITE: &str = "Chegou ao limite de uso";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Estado { Trabalha, Espera, Fim, Erro }

/// Onde a sessão está aberta.
#[derive(Clone, PartialEq, Debug)]
pub enum Onde { App(String), Orca, VsCode, Terminal }
impl Onde {
    fn exe(&self) -> &'static str { match self { Onde::App(_) => "claude.exe", Onde::Orca => "orca.exe", Onde::VsCode => "code.exe", Onde::Terminal => "windowsterminal.exe" } }
}

/// `pedido` é a hora da última mensagem da pessoa; `pergunta` diz se a espera é por uma pergunta ou um plano, que avisam
/// quando são respondidos (uma permissão não avisa); `sem_janela`, que o último clique não achou para onde ir. `nova` diz se
/// é uma conversa que acabou de começar no app (`None` até alguém reparar), e `janela` é o nome que se viu nela. `caiu`: o PC
/// reiniciou com ela no meio.
pub struct Sessao { pub n: u32, id: String, pub nome: String, pub titulo: String, pub texto: String, pub estado: Estado, pub desde: Instant, visto: Instant, pub novo: bool, pub onde: Onde, pedido: Option<Instant>, pergunta: bool, sem_janela: bool, nova: Option<bool>, janela: String,
    pub caiu: bool, horas: Horas,
    /// Roda dentro do WSL: para junto com ele.
    wsl: bool }
/// As mesmas horas da sessão no relógio do Windows, o único que vale depois de a ilha fechar.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Horas { visto: i64, desde: i64, pedido: i64 }
impl Sessao {
    /// A segunda linha dela na aba Claude.
    pub fn linha(&self) -> &str {
        if self.sem_janela { return SEM_JANELA }
        match self.estado { Estado::Trabalha => "Trabalhando", Estado::Fim if self.texto.is_empty() => "Terminou", _ => &self.texto }
    }
    /// A pessoa viu esta sessão, olhando para ela ou abrindo-a pelo aviso. Quem pediu permissão provavelmente a ganha ali, e
    /// nada avisa: o trabalho recomeça a contar daqui. Pergunta e plano avisam quando são respondidos, então até lá ela
    /// continua esperando.
    fn viu(&mut self) {
        self.novo = false;
        if self.estado != Estado::Espera { return }
        (self.visto, self.horas.visto) = (Instant::now(), hoje());
        if !self.pergunta { (self.estado, self.texto) = (Estado::Trabalha, String::new()) }
    }
}

/// `olhada` é a sessão nova que está à vista, e `na_frente` há quantas leituras.
#[derive(Default)]
pub struct Sessoes { pub v: Vec<Sessao>, conta: u32, na_frente: u32, olhada: Option<u32>,
    /// Algo mudou, e o disco ainda não sabe.
    pub mudou: bool }

#[derive(Debug, PartialEq, Default)]
struct Recado { evento: String, id: String, pasta: String, entrada: String, app: String, orca: String, terminal: String, tipo: String, texto: String, titulo: String,
    /// "1" se quem mandou foi o gancho do WSL.
    wsl: String }

impl Recado {
    fn vira(&self) -> String { [&self.evento, &self.id, &self.pasta, &self.entrada, &self.app, &self.orca, &self.terminal, &self.tipo, &self.texto, &self.titulo, &self.wsl].map(|s| s.replace(SEPARA, " ")).join(&SEPARA.to_string()) }
    fn volta(s: &str) -> Option<Recado> {
        let mut p = s.split(SEPARA).map(String::from);
        let mut c = || p.next();
        let r = Recado { evento: c()?, id: c()?, pasta: c()?, entrada: c()?, app: c()?, orca: c()?, terminal: c()?, tipo: c()?, texto: c()?, titulo: c()?, wsl: c().unwrap_or_default() };
        (!r.id.is_empty()).then_some(r)
    }
}

/// Uma linha sem os sinais do Markdown.
fn limpa(l: &str) -> String { l.trim_start_matches(['#', '>', '-', '*', ' ', '\t']).trim().replace("**", "").replace('`', "") }
/// O começo do texto, sem os sinais do Markdown. Um título ou um "Pronto." sozinhos dizem pouco: leva a linha seguinte.
fn resumo(s: &str) -> String {
    let linhas = || s.lines().filter(|l| l.chars().any(char::is_alphanumeric));
    let mut v = linhas().filter(|l| !l.trim_start().starts_with('#')).map(limpa);
    let Some(mut r) = v.next() else { return linhas().next().map_or(String::new(), |l| corta(&limpa(l), 160)) };
    if r.chars().count() < 25 { if let Some(p) = v.next() { r = format!("{r} {p}") } }
    corta(&r, 160)
}
pub fn corta(s: &str, n: usize) -> String { if s.chars().count() <= n { s.into() } else { s.chars().take(n - 1).collect::<String>().trim_end().to_string() + "…" } }

/// O título guardado é o desta janela ("<sessão> — Claude")? O guardado passou por `resumo`: perdeu os sinais e, se era
/// longo, o fim. `Some(true)` é igual por inteiro; `Some(false)`, igual até onde foi cortado.
fn bate(guardado: &str, janela: &str) -> Option<bool> {
    let junta = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let (g, j) = (junta(guardado), junta(&limpa(janela.strip_suffix(" — Claude").unwrap_or(janela))));
    if g.is_empty() { return None }
    if g == j { return Some(true) }
    // O app corta o nome no título da janela em 80 letras.
    if j.strip_suffix('…').is_some_and(|c| c.chars().count() > 70 && g.starts_with(c)) { return Some(false) }
    // Reticências num título curto são da pessoa, não do corte.
    g.strip_suffix('…').filter(|c| c.chars().count() > 100 && j.starts_with(c)).map(|_| false)
}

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
        "UserPromptSubmit" if SOZINHO.iter().any(|s| n.diz("prompt").trim_start().starts_with(s)) => r.evento = "Segue".into(),
        "StopFailure" => r.tipo = n.diz("error").into(),
        "Notification" => { r.tipo = n.diz("notification_type").into(); if !matches!(r.tipo.as_str(), "permission_prompt" | "elicitation_dialog" | "elicitation_url_dialog") { return None } }
        "PermissionRequest" => r.tipo = n.diz("tool_name").into(),
        "SessionEnd" => r.tipo = n.diz("reason").into(),
        "Stop" | "UserPromptSubmit" | "PostToolUse" => {}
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
    let do_wsl = args.len() > 2;
    let args: Vec<String> = if args.len() > 2 { args[2..].to_vec() } else { vec![env("CLAUDE_CODE_ENTRYPOINT"), env("CLAUDE_CODE_HOST_SESSION_ID"), env("ORCA_PANE_KEY"), env("TERM_PROGRAM"), env("CLAUDE_PROJECT_DIR")] };
    let Some(mut r) = le_gancho(&String::from_utf8_lossy(&b), &args) else { return };
    if do_wsl { r.wsl = "1".into() }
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

/// Ao desligar, o Windows fecha os programas, e cada conversa se despede como se tivesse acabado. Quem a interrompeu foi o PC.
pub fn cai_com_o_pc(r: &str, desligando: bool) -> bool { desligando && r.split(SEPARA).next() == Some("SessionEnd") }

impl Sessoes {
    pub fn chega(&mut self, s: &str) -> Efeito {
        let Some(r) = Recado::volta(s) else { return Efeito::Nada };
        let agora = Instant::now();
        let hora = hoje();
        self.mudou = true;
        self.v.retain(|s| agora - s.visto < ESQUECE || s.caiu && hora - s.horas.visto < GUARDADA);
        if r.evento == "SessionEnd" {
            // Com pouca memória, o app do Claude encerra as conversas paradas que não estão na tela: justo as que têm um aviso
            // que ninguém viu. Elas ficam, e o clique ainda as abre. Num terminal, ou com um /clear, quem fechou foi a pessoa.
            let fica = |s: &Sessao| s.novo && !s.caiu && s.estado != Estado::Espera && matches!(s.onde, Onde::App(_)) && r.tipo != "clear" && agora.saturating_duration_since(s.desde) >= PARADA;
            let n = self.v.len();
            self.v.retain(|s| s.id != r.id || fica(s));
            return if n == self.v.len() { Efeito::Nada } else { Efeito::Muda };
        }
        // As conversas do Orca não trazem a variável do painel, só a entrada.
        let onde = if !r.orca.is_empty() || r.entrada == "orca" { Onde::Orca } else if !r.app.is_empty() { Onde::App(r.app) } else if r.entrada.contains("vscode") || r.terminal == "vscode" { Onde::VsCode } else { Onde::Terminal };
        let i = self.v.iter().position(|s| s.id == r.id).unwrap_or_else(|| {
            self.conta += 1;
            self.v.push(Sessao { n: self.conta, id: r.id.clone(), nome: String::new(), titulo: String::new(), texto: String::new(), estado: Estado::Trabalha, desde: agora, visto: agora, novo: false, onde: onde.clone(), pedido: None, pergunta: false, sem_janela: false, nova: Some(false), janela: String::new(),
                caiu: false, horas: Horas { desde: hora, ..Default::default() }, wsl: false });
            self.v.len() - 1
        });
        let s = &mut self.v[i];
        (s.visto, s.horas.visto) = (agora, hora);
        s.caiu = false;
        s.onde = onde;
        s.wsl = r.wsl == "1";
        s.sem_janela = false;
        if r.evento == "UserPromptSubmit" {
            // No segundo pedido em diante o título já é o de verdade.
            (s.nova, s.janela) = (if s.pedido.is_none() { None } else { Some(false) }, String::new());
            (s.pedido, s.horas.pedido) = (Some(agora), hora);
        }
        if !r.pasta.is_empty() { s.nome = r.pasta }
        if !r.titulo.is_empty() { s.titulo = r.titulo }
        let (estado, texto) = match r.evento.as_str() {
            "Stop" => (Estado::Fim, r.texto),
            "StopFailure" => (Estado::Erro, match r.tipo.as_str() { "rate_limit" => NO_LIMITE.into(), _ if !r.texto.is_empty() => r.texto, t => format!("Parou com um erro ({t})") }),
            "Notification" | "PermissionRequest" => (Estado::Espera, match r.tipo.as_str() { "AskUserQuestion" => "Tem uma pergunta para você".into(), "ExitPlanMode" => "Tem um plano para você aprovar".into(), "permission_prompt" => "Precisa da sua permissão".into(), _ if !r.texto.is_empty() => r.texto, _ => "Precisa de uma resposta".into() }),
            _ => (Estado::Trabalha, String::new()),
        };
        // Pergunta e pedido de permissão podem chegar pelos dois ganchos: vale o primeiro, que diz mais. Mas um plano recusado
        // não avisa nada, e a sessão segue: depois de vista, a próxima pergunta é outra.
        let talvez = s.pergunta && s.estado == Estado::Espera && r.tipo == "permission_prompt";
        let repete = s.novo || talvez && agora.saturating_duration_since(s.desde) < REPETE;
        if estado == Estado::Espera && s.estado == Estado::Espera && repete { return Efeito::Nada }
        // No terminal cada tecla adia a repetição, e o tempo não separa a mesma pergunta de uma permissão nova: avisa com um
        // texto que serve às duas e segue como pergunta, para olhar não virar "Trabalhando" com ela ainda aberta.
        let incerta = talvez && matches!(s.onde, Onde::Orca | Onde::Terminal);
        let texto = if incerta { "Precisa de uma resposta".into() } else { texto };
        s.pergunta = incerta || matches!(r.tipo.as_str(), "AskUserQuestion" | "ExitPlanMode");
        if s.estado != estado || estado != Estado::Trabalha { (s.desde, s.horas.desde) = (agora, hora) }
        (s.estado, s.texto) = (estado, texto);
        s.novo = estado != Estado::Trabalha;
        if s.novo { Efeito::Avisa(s.n) } else { Efeito::Muda }
    }

    /// A sessão que a pessoa tem diante dos olhos. O app do Claude diz qual é no título da janela; nos outros programas não
    /// há como ver a aba, e a do último pedido é o melhor palpite. Na dúvida, nenhuma: um aviso a mais é melhor que um a menos.
    pub fn a_vista(&self, f: &Frente) -> Option<u32> {
        let mut v: Vec<&Sessao> = self.v.iter().filter(|s| s.onde.exe() == f.exe).collect();
        if f.exe == "claude.exe" {
            let b: Vec<_> = v.iter().map(|s| if !s.janela.is_empty() && s.janela == f.titulo { Some(true) } else { bate(&s.titulo, &f.titulo) }).collect();
            let melhor = b.iter().copied().max().flatten()?;
            let mut b = b.into_iter();
            v.retain(|_| b.next() == Some(Some(melhor)));
            if let [s] = v[..] { return Some(s.n) }
        }
        v.into_iter().filter(|s| s.pedido.is_some()).max_by_key(|s| s.pedido).map(|s| s.n)
    }
    /// Chame depois de cada recado, com o que está na frente. O título de uma conversa só chega à ilha com o pedido, e o app
    /// dá nome a uma nova depois do primeiro. Ela se denuncia: o primeiro pedido vem sem título.
    pub fn repara(&mut self, f: &Frente) {
        for s in self.v.iter_mut().filter(|s| s.nova.is_none()) { s.nova = Some(f.exe == "claude.exe" && s.onde.exe() == f.exe && s.titulo.is_empty()) }
    }
    /// O nome que a janela mostra no começo de uma conversa nova é o dela, se não for o de outra sessão.
    fn aprende(&mut self, f: &Frente) {
        if f.exe != "claude.exe" || !self.v.iter().any(|s| s.nova == Some(true)) { return }
        match self.a_vista(f) {
            // A pessoa foi ver outra: daqui em diante, um nome desconhecido pode ser de qualquer uma.
            Some(n) => for s in self.v.iter_mut().filter(|s| s.n != n && s.nova == Some(true)) { s.nova = Some(false) },
            None => if let Some(s) = self.v.iter_mut().filter(|s| s.nova == Some(true)).max_by_key(|s| s.pedido) {
                // De volta ao começo do app depois de já ter um nome, a pessoa saiu dela: o próximo nome é de outra.
                let saiu = !s.janela.is_empty() && f.titulo == "Claude";
                if saiu || s.pedido.is_none_or(|p| p.elapsed() >= BATISMO) { s.nova = Some(false) } else if f.titulo.ends_with(" — Claude") && s.janela != f.titulo { s.janela = f.titulo.clone(); self.mudou = true }
            },
        }
    }
    /// Uns segundos seguidos com a mesma sessão à vista contam como vista, só ela.
    pub fn olha(&mut self, f: &Frente) -> bool {
        self.aprende(f);
        let n = if self.novas() > 0 { self.a_vista(f).filter(|&n| self.acha(n).is_some_and(|s| s.novo)) } else { None };
        self.na_frente = if n.is_none() { 0 } else if n == self.olhada { self.na_frente + 1 } else { 1 };
        self.olhada = n;
        if self.na_frente < 3 { return false }
        self.na_frente = 0;
        self.mudou = true;
        if let Some(s) = self.v.iter_mut().find(|s| Some(s.n) == n) { s.viu() }
        true
    }
    /// Quantas sessões trabalham de verdade agora: é o que segura o PC acordado. Quem espera por você não conta, a não ser
    /// por um tempo depois de você ver a pergunta: recusada, ela não avisa nada.
    pub fn trabalhando(&self) -> usize { self.trabalhando_em(Instant::now()) }
    fn trabalhando_em(&self, agora: Instant) -> usize {
        self.v.iter().filter(|s| {
            let ha = agora.saturating_duration_since(s.visto);
            match s.estado { Estado::Trabalha => ha < SEGURA, Estado::Espera => s.pergunta && !s.novo && ha < RECUSA, _ => false }
        }).count()
    }
    /// Quantas trabalham dentro do WSL: as que parar o WSL corta no meio.
    pub fn no_wsl(&self) -> usize { self.no_wsl_em(Instant::now()) }
    fn no_wsl_em(&self, agora: Instant) -> usize { self.v.iter().filter(|s| s.wsl && s.estado == Estado::Trabalha && agora.saturating_duration_since(s.visto) < SEGURA).count() }
    /// O WSL parou: quem trabalhava nele não vai mandar mais notícia nenhuma, e ficaria horas como "Trabalhando".
    pub fn parou_o_wsl(&mut self) {
        for s in self.v.iter_mut().filter(|s| s.wsl && s.estado == Estado::Trabalha) {
            (s.estado, s.texto, s.desde, s.horas.desde) = (Estado::Erro, COM_WSL.into(), Instant::now(), hoje());
            self.mudou = true;
        }
    }
    pub fn novas(&self) -> usize { self.v.iter().filter(|s| s.novo).count() }
    pub fn acha(&self, n: u32) -> Option<&Sessao> { self.v.iter().find(|s| s.n == n) }
    /// Quem espera por você primeiro, depois o que mudou por último. A que o clique não achou fica no alto como as novas:
    /// descendo, podia sair da lista, e o clique ficaria sem resposta.
    pub fn ordem(&self) -> Vec<&Sessao> {
        let mut v: Vec<&Sessao> = self.v.iter().collect();
        v.sort_by_key(|s| (s.estado != Estado::Espera, !(s.novo || s.sem_janela), std::cmp::Reverse(s.desde)));
        v.truncate(MAX);
        v
    }
    /// Leva até a sessão. Devolve se achou para onde ir; se não, a pessoa não viu nada, e ela continua como estava.
    pub fn abre(&mut self, n: u32) -> bool {
        let Some(s) = self.v.iter_mut().find(|s| s.n == n) else { return false };
        self.mudou = true;
        s.novo = false;
        s.sem_janela = false;
        if cfg!(test) || crate::som::SO.is_some() { s.viu(); return true }
        if let Onde::App(id) = &s.onde {
            // O próprio app do Claude abre a sessão por este endereço.
            if id.len() < 80 && id.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)) {
                let r = unsafe { windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), &HSTRING::from(format!("claude://code/continue?session={id}")), None, None, SW_SHOWNORMAL) };
                if r.0 as isize > 32 { s.viu(); return true }
            }
        }
        s.sem_janela = !traz(s.onde.exe());
        if !s.sem_janela { s.viu() }
        !s.sem_janela
    }
}

// ---- No disco: a ilha que fecha e abre continua de onde parou ----

/// O instante de `seg` segundos atrás. O relógio do `Instant` começa quando o PC liga, e antes disso não há nada: fica o
/// começo dele.
fn atras(agora: Instant, seg: i64) -> Instant {
    let (mut a, mut b) = (0, seg.max(0) as u64 + 1);
    while b - a > 1 { let m = (a + b) / 2; if agora.checked_sub(Duration::from_secs(m)).is_some() { a = m } else { b = m } }
    agora - Duration::from_secs(a)
}

impl Sessao {
    /// Há quantos minutos ela está assim.
    pub fn min(&self) -> u64 { (hoje() - self.horas.desde).max(0) as u64 / 60 }

    /// Estado, aviso não visto, horas, onde está aberta, número, pasta, título e se é no WSL. A pergunta e a resposta não vão para o disco.
    fn guarda(&self) -> String {
        let estado = match self.estado { _ if self.caiu => "caiu", Estado::Trabalha => "trabalha", Estado::Espera if self.pergunta => "pergunta", Estado::Espera => "espera", Estado::Fim => "fim", Estado::Erro if self.texto == COM_WSL => "wsl", Estado::Erro if self.texto == NO_LIMITE => "limite", Estado::Erro => "erro" };
        let onde = match &self.onde { Onde::App(id) => format!("app:{id}"), Onde::Orca => "orca".into(), Onde::VsCode => "vscode".into(), Onde::Terminal => "terminal".into() };
        let titulo = if self.titulo.is_empty() { self.janela.strip_suffix(" — Claude").unwrap_or("") } else { &self.titulo };
        let h = self.horas;
        [estado, if self.novo { "1" } else { "0" }, &h.visto.to_string(), &h.desde.to_string(), &h.pedido.to_string(), &onde, &self.id, &self.nome, titulo, if self.wsl { "1" } else { "0" }].map(|s| s.replace(|c: char| c.is_control(), " ")).join("\t") + "\n"
    }

    /// `gravado` é a hora do arquivo, e `reiniciou`, a do reinício, se houve um depois dele. Nada se ela venceu ou se já
    /// estava morta quando o PC caiu.
    fn volta(l: &str, gravado: i64, reiniciou: Option<i64>, agora: Instant, hoje: i64) -> Option<Sessao> {
        let mut c = l.split('\t');
        let (estado, mut novo) = (c.next()?, c.next()? == "1");
        let mut hora = || c.next()?.parse().ok().filter(|h| (0..=hoje + 86400).contains(h));
        let mut horas = Horas { visto: hora()?, desde: hora()?, pedido: hora()? };
        let onde = match c.next()? { "orca" => Onde::Orca, "vscode" => Onde::VsCode, "terminal" => Onde::Terminal, o => Onde::App(o.strip_prefix("app:")?.into()) };
        let id = c.next().filter(|i| !i.is_empty())?.into();
        let (nome, titulo, wsl) = (c.next()?.into(), c.next()?.into(), c.next() == Some("1"));
        if hoje - horas.visto >= GUARDADA { return None }
        let (mut caiu, mut pergunta) = (estado == "caiu", estado == "pergunta");
        let (mut estado, mut texto) = match estado {
            "trabalha" => (Estado::Trabalha, ""), "fim" => (Estado::Fim, ""), "erro" => (Estado::Erro, "Parou com um erro"), "caiu" => (Estado::Erro, CAIU),
            "wsl" => (Estado::Erro, COM_WSL), "limite" => (Estado::Erro, NO_LIMITE),
            "espera" | "pergunta" => (Estado::Espera, "Precisa de uma resposta"), _ => return None,
        };
        if let Some(r) = reiniciou {
            // O programa em que ela estava aberta também fechou: já não se sabe o que ele mostra.
            horas.pedido = 0;
            if matches!(estado, Estado::Trabalha | Estado::Espera) {
                if gravado - horas.visto >= SEGURA.as_secs() as i64 { return None }
                (estado, texto, caiu, novo, pergunta, horas.desde) = (Estado::Erro, CAIU, true, true, false, r);
            }
        }
        let em = |h: i64| atras(agora, hoje - h);
        Some(Sessao { n: 0, id, nome, titulo, texto: texto.into(), estado, desde: em(horas.desde), visto: em(horas.visto), novo, onde, pedido: (horas.pedido > 0).then(|| em(horas.pedido)), pergunta, sem_janela: false, nova: Some(false), janela: String::new(), caiu, horas, wsl })
    }
}

impl Sessoes {
    pub fn guarda(&self) -> String { self.v.iter().map(Sessao::guarda).collect() }
    /// A lista como estava, e quantas o reinício do PC acabou de interromper.
    pub fn volta(linhas: &[&str], gravado: i64, reiniciou: Option<i64>, agora: Instant, hoje: i64) -> (Self, usize) {
        let mut v: Vec<Sessao> = linhas.iter().filter_map(|l| Sessao::volta(l, gravado, reiniciou, agora, hoje)).collect();
        // As de antes de o PC ligar ficam todas com o mesmo instante: esta ordem as desempata na tela.
        v.sort_by_key(|s| std::cmp::Reverse(s.horas.desde));
        for (s, n) in v.iter_mut().zip(1..) { s.n = n }
        let paradas = v.iter().filter(|s| s.caiu && Some(s.horas.desde) == reiniciou).count();
        (Sessoes { conta: v.len() as u32, v, ..Default::default() }, paradas)
    }
    /// Desligada, a ilha não lembra de nenhuma, nem no disco.
    pub fn esquece(&mut self) { *self = Sessoes { mudou: true, ..Default::default() } }
    /// Resta alguma parada pelo reinício que a pessoa ainda não viu?
    pub fn alguma_caiu(&self) -> bool { self.v.iter().any(|s| s.caiu && s.novo) }
    /// Tira as que passaram 2 dias sem notícia. Sem isto, com o Claude parado, elas ficariam no disco até a ilha fechar.
    pub fn vence(&mut self, hoje: i64) {
        let n = self.v.len();
        self.v.retain(|s| hoje - s.horas.visto < GUARDADA);
        self.mudou |= n != self.v.len();
    }
}

/// Traz para a frente a janela principal de um programa. Devolve se ela existe: se o Windows não deixar trazer, ela pisca na barra.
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
        let _ = SetForegroundWindow(b.h);
        true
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
            else if tem_wsl && !ligado { if ok && liga { "Claude avisa só no Windows. Ligue o WSL, desmarque e marque" } else if liga { "Avisos do Claude desligados. Ligue o WSL e marque de novo" } else { "Ainda há avisos no WSL. Com ele ligado, marque e desmarque" } }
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
        // Três leituras seguidas com a sessão à vista contam como visto; outro programa não.
        assert!(!olha3(&mut s, &frente("chrome.exe", "")));
        let f = no_app("Volume");
        assert_eq!([s.olha(&f), s.olha(&f), s.olha(&f)], [false, false, true]);
        assert_eq!((s.v[0].estado, s.novas()), (Estado::Espera, 0));
        assert_eq!(manda(&mut s, r#"{"hook_event_name":"PostToolUse","session_id":"a","tool_name":"AskUserQuestion"}"#), Efeito::Muda);
        assert_eq!(s.v[0].estado, Estado::Trabalha);
        assert_eq!(manda(&mut s, r#"{"hook_event_name":"StopFailure","session_id":"b","error":"rate_limit"}"#), Efeito::Avisa(2));
        assert_eq!(s.ordem()[0].texto, "Chegou ao limite de uso");
        assert_eq!(manda(&mut s, r#"{"hook_event_name":"SessionEnd","session_id":"a"}"#), Efeito::Muda);
        assert_eq!(s.v.len(), 1);
    }

    fn frente(exe: &str, titulo: &str) -> Frente { let mut f = Frente::default(); (f.exe, f.titulo) = (exe.into(), titulo.into()); f }
    fn no_app(titulo: &str) -> Frente { frente("claude.exe", &format!("{titulo} — Claude")) }
    fn olha3(s: &mut Sessoes, f: &Frente) -> bool { [0; 3].map(|_| s.olha(f)).contains(&true) }
    /// Um evento de uma sessão do Orca (`entrada` "orca") ou de outro lugar.
    fn ev(s: &mut Sessoes, entrada: &str, evento: &str, id: &str, titulo: &str, tipo: &str) -> Efeito {
        let json = format!(r#"{{"hook_event_name":"{evento}","session_id":"{id}","session_title":"{titulo}","tool_name":"{tipo}","notification_type":"{tipo}"}}"#);
        s.chega(&le_gancho(&json, &args(&[entrada, if entrada == "claude-desktop" { "local_1" } else { "" }, "", "", "/x/ilha"])).unwrap().vira())
    }
    const APP: &str = "claude-desktop";

    #[test]
    fn o_wsl_para_e_leva_as_conversas_dele() {
        let mut s = Sessoes::default();
        let r = |evento: &str, id: &str, wsl: &str| [evento, id, "loja", "cli", "", "", "", "", "", "", wsl].join("\u{1f}");
        for (e, id, w) in [("UserPromptSubmit", "a", "1"), ("UserPromptSubmit", "b", ""), ("Stop", "c", "1"), ("UserPromptSubmit", "d", "1")] { s.chega(&r(e, id, w)); }
        assert_eq!((s.no_wsl(), s.no_wsl_em(Instant::now() + SEGURA)), (2, 0), "a do Windows, a que terminou e as esquecidas não contam");
        s.parou_o_wsl();
        assert_eq!(s.v.iter().map(|s| s.estado).collect::<Vec<_>>(), [Estado::Erro, Estado::Trabalha, Estado::Fim, Estado::Erro]);
        assert_eq!((s.v[0].linha(), s.novas(), s.no_wsl(), s.trabalhando()), ("Parou junto com o WSL", 1, 0, 1), "sem aviso novo: só o da que já tinha terminado");
        s.chega(&r("UserPromptSubmit", "a", "1"));
        assert_eq!((s.v[0].linha(), s.no_wsl()), ("Trabalhando", 1), "retomada, volta ao normal");
        // A ilha que fecha e abre continua sabendo quais são do WSL.
        s.mudou = false;
        let t = s.guarda();
        let (mut d, _) = Sessoes::volta(&t.lines().collect::<Vec<_>>(), hoje(), None, Instant::now(), hoje());
        assert_eq!((d.no_wsl(), d.trabalhando()), (1, 2));
        d.parou_o_wsl();
        assert_eq!((d.no_wsl(), d.trabalhando(), d.mudou), (0, 1, true), "e isso também vai para o disco");
        // O motivo é da ilha, e não da conversa: volta do disco igual.
        d.chega(&["StopFailure", "d", "loja", "cli", "", "", "", "rate_limit", "", "", "1"].join("\u{1f}"));
        let t = d.guarda();
        let (d, _) = Sessoes::volta(&t.lines().collect::<Vec<_>>(), hoje(), None, Instant::now(), hoje());
        for motivo in [COM_WSL, NO_LIMITE] { assert_eq!(d.v.iter().filter(|s| s.linha() == motivo).count(), 1, "{motivo}") }
        // Um recado de uma ilha mais antiga vem sem a marca.
        assert_eq!(Recado::volta(&["Stop", "x", "", "", "", "", "", "", "", ""].join("\u{1f}")).map(|r| r.wsl), Some(String::new()));
    }

    #[test]
    fn no_app_so_a_do_titulo_esta_a_vista() {
        let mut s = Sessoes::default();
        let longo = "Conserto ".repeat(30);
        // 1 e 2 são começo uma da outra; 3 é cortada; 4 é, inteira, o começo da 3 até o corte.
        let ate_o_corte = resumo(&longo).trim_end_matches('…').to_string();
        for (id, t) in [("a", "Design"), ("b", "Design e **funcionalidades**  do `PC Island`"), ("c", longo.as_str()), ("d", ate_o_corte.as_str())] { ev(&mut s, APP, "Stop", id, t, ""); }
        assert!(s.v[2].titulo.ends_with('…') && s.v[3].titulo == ate_o_corte);
        let ve = |s: &Sessoes, t: &str| s.a_vista(&no_app(t));
        assert_eq!([ve(&s, "Design"), ve(&s, "Design e **funcionalidades** do `PC Island`"), ve(&s, longo.trim()), ve(&s, &ate_o_corte)], [Some(1), Some(2), Some(3), Some(4)]);
        assert_eq!([ve(&s, "Design e"), ve(&s, "Outra"), s.a_vista(&frente("claude.exe", "Claude")), s.a_vista(&frente("claude.exe", "")), s.a_vista(&frente("orca.exe", "Design — Claude"))], [None; 5]);
        // Sem título guardado, nem uma sessão sozinha conta.
        let mut so = Sessoes::default();
        ev(&mut so, APP, "Stop", "z", "", "");
        assert_eq!(so.a_vista(&frente("claude.exe", "")), None);
        // Olhar uma não mexe nas outras.
        assert!(olha3(&mut s, &no_app("Design")));
        assert_eq!(s.v.iter().map(|s| s.novo).collect::<Vec<_>>(), [false, true, true, true]);
        // Dois títulos iguais: a do último pedido.
        ev(&mut s, APP, "UserPromptSubmit", "e", "Design", "");
        assert_eq!(ve(&s, "Design"), Some(5));
        ev(&mut s, APP, "UserPromptSubmit", "a", "Design", "");
        assert_eq!(ve(&s, "Design"), Some(1));
        // Reticências escritas pela pessoa não viram "qualquer coisa que comece assim".
        assert_eq!((bate("Design…", "Design e mais — Claude"), bate("Design…", "Design… — Claude")), (None, Some(true)));
    }

    #[test]
    fn no_orca_vale_a_do_ultimo_pedido() {
        let mut s = Sessoes::default();
        let f = frente("orca.exe", "");
        ev(&mut s, "orca", "Stop", "a", "", "");
        ev(&mut s, "cli", "Stop", "t", "", "");
        // A ilha acabou de abrir e não viu nenhum pedido: mesmo a única conhecida pode não ser a que está na tela.
        assert_eq!((s.a_vista(&f), s.a_vista(&frente("windowsterminal.exe", ""))), (None, None));
        assert!(!olha3(&mut s, &f) && s.novas() == 2);
        ev(&mut s, "orca", "Stop", "b", "", "");
        for (id, n) in [("a", 1), ("b", 3), ("a", 1)] { ev(&mut s, "orca", "UserPromptSubmit", id, "", ""); assert_eq!(s.a_vista(&f), Some(n)) }
        for id in ["a", "b"] { ev(&mut s, "orca", "Stop", id, "", ""); }
        assert!(olha3(&mut s, &f));
        assert_eq!(s.v.iter().map(|s| (s.n, s.novo)).collect::<Vec<_>>(), [(1, false), (2, true), (3, true)]);
        // A outra continua com a marca, por mais que o Orca fique na frente.
        assert!(!olha3(&mut s, &f) && s.novas() == 2);
    }

    #[test]
    fn as_tres_leituras_sao_da_mesma_sessao() {
        let mut s = Sessoes::default();
        for id in ["a", "b"] { ev(&mut s, APP, "Stop", id, id, ""); }
        let (a, b) = (no_app("a"), no_app("b"));
        assert_eq!([&a, &a, &b, &b, &a, &a].map(|f| s.olha(f)), [false; 6]);
        assert_eq!(s.novas(), 2);
        assert!(s.olha(&a));
        assert_eq!((s.v[0].novo, s.v[1].novo), (false, true));
        // Outro programa no meio recomeça a conta.
        assert_eq!([&b, &b, &frente("chrome.exe", ""), &b, &b].map(|f| s.olha(f)), [false; 5]);
        assert!(s.olha(&b));
    }

    #[test]
    fn pergunta_vista_continua_esperando_e_permissao_nao() {
        let mut s = Sessoes::default();
        let f = no_app("T");
        for tipo in ["AskUserQuestion", "ExitPlanMode"] {
            assert_eq!(ev(&mut s, APP, "PermissionRequest", "a", "T", tipo), Efeito::Avisa(1));
            assert!(olha3(&mut s, &f));
            assert_eq!((s.v[0].estado, s.novas(), s.trabalhando()), (Estado::Espera, 0, 1), "{tipo}");
            // O segundo gancho da mesma pergunta chega depois de vista, e não é novidade.
            assert_eq!(ev(&mut s, APP, "Notification", "a", "T", "permission_prompt"), Efeito::Nada);
            ev(&mut s, APP, "PostToolUse", "a", "T", tipo);
            assert_eq!(s.v[0].estado, Estado::Trabalha);
        }
        // Um plano recusado não avisa: o plano seguinte, e a permissão bem depois, são outra coisa.
        for _ in 0..2 { assert_eq!(ev(&mut s, APP, "PermissionRequest", "a", "T", "ExitPlanMode"), Efeito::Avisa(1)); assert!(olha3(&mut s, &f)) }
        s.v[0].desde -= REPETE;
        assert_eq!(ev(&mut s, APP, "Notification", "a", "T", "permission_prompt"), Efeito::Avisa(1));
        assert!(olha3(&mut s, &f));
        assert_eq!((s.v[0].estado, s.novas()), (Estado::Trabalha, 0));
        ev(&mut s, APP, "Notification", "a", "T", "elicitation_dialog");
        assert!(olha3(&mut s, &f) && s.v[0].estado == Estado::Trabalha);
    }

    /// Um plano visto e, `seg` segundos depois, o aviso de permissão. Devolve o efeito e o texto, e o estado depois de olhar.
    fn plano_e_permissao(entrada: &str, f: &Frente, seg: u64) -> (Efeito, String, Estado) {
        let mut s = Sessoes::default();
        ev(&mut s, entrada, "UserPromptSubmit", "a", "T", "");
        ev(&mut s, entrada, "PermissionRequest", "a", "T", "ExitPlanMode");
        assert!(olha3(&mut s, f));
        s.v[0].desde -= Duration::from_secs(seg);
        let e = ev(&mut s, entrada, "Notification", "a", "T", "permission_prompt");
        let texto = s.v[0].texto.clone();
        olha3(&mut s, f);
        (e, texto, s.v[0].estado)
    }

    #[test]
    fn permissao_depois_de_um_plano_recusado_avisa() {
        let plano = "Tem um plano para você aprovar".to_string();
        for (entrada, f) in [(APP, no_app("T")), ("claude-vscode", frente("code.exe", ""))] {
            assert_eq!(plano_e_permissao(entrada, &f, 7), (Efeito::Nada, plano.clone(), Estado::Espera), "{entrada}");
            assert_eq!(plano_e_permissao(entrada, &f, 40), (Efeito::Avisa(1), "Precisa da sua permissão".into(), Estado::Trabalha), "{entrada}");
        }
        // Aqui pode ser a mesma pergunta, atrasada pelas teclas: avisa, mas olhar não a dá por respondida.
        for (entrada, f) in [("cli", frente("windowsterminal.exe", "")), ("orca", frente("orca.exe", ""))] {
            assert_eq!(plano_e_permissao(entrada, &f, 7), (Efeito::Nada, plano.clone(), Estado::Espera), "{entrada}");
            assert_eq!(plano_e_permissao(entrada, &f, 90), (Efeito::Avisa(1), "Precisa de uma resposta".into(), Estado::Espera), "{entrada}");
        }
        // Outro tipo de pedido nunca é a repetição da pergunta.
        let mut s = Sessoes::default();
        ev(&mut s, APP, "PermissionRequest", "a", "T", "AskUserQuestion");
        assert!(olha3(&mut s, &no_app("T")));
        assert_eq!(ev(&mut s, APP, "Notification", "a", "T", "elicitation_dialog"), Efeito::Avisa(1));
    }

    /// Um pedido, como a ilha recebe: o recado e, em seguida, o que está na frente.
    fn pede(s: &mut Sessoes, id: &str, titulo: &str, f: &Frente) { manda(s, &format!(r#"{{"hook_event_name":"UserPromptSubmit","session_id":"{id}","session_title":"{titulo}"}}"#)); s.repara(f) }
    fn para(s: &mut Sessoes, id: &str) { manda(s, &format!(r#"{{"hook_event_name":"Stop","session_id":"{id}"}}"#)); }

    /// O título só vem com o pedido, e o app dá nome à conversa depois do primeiro: a ilha aprende o nome pela janela.
    #[test]
    fn conversa_nova_no_app_aprende_o_nome_pela_janela() {
        let mut s = Sessoes::default();
        pede(&mut s, "a", "", &frente("claude.exe", "Claude"));
        // A janela muda de nome sozinha nos primeiros segundos: vale o último.
        for t in ["Nova sessão", "Nome definitivo"] { assert!(!s.olha(&no_app(t))); assert_eq!(s.a_vista(&no_app(t)), Some(1), "{t}") }
        para(&mut s, "a");
        assert_eq!((s.a_vista(&no_app("Nome definitivo")), s.a_vista(&no_app("Outra"))), (Some(1), None));
        assert!(olha3(&mut s, &no_app("Nome definitivo")) && s.novas() == 0);
        // No segundo pedido o título vem certo, e o aprendido já não vale.
        pede(&mut s, "a", "Nome certo", &no_app("Nome certo"));
        assert_eq!((s.a_vista(&no_app("Nome certo")), s.a_vista(&no_app("Nome definitivo"))), (Some(1), None));
    }

    /// Duas conversas novas seguidas: cada uma fica com o próprio nome, e quem termina longe dos olhos avisa.
    #[test]
    fn duas_conversas_novas_seguidas_nao_trocam_de_nome() {
        let mut s = Sessoes::default();
        let inicio = frente("claude.exe", "Claude");
        pede(&mut s, "a", "", &inicio);
        for t in ["Provisório", "Nome A"] { s.olha(&no_app(t)); }
        // A pessoa volta ao começo e abre outra. O app mostra o nome dela uns 2 s antes de o pedido chegar à ilha.
        s.olha(&inicio);
        s.olha(&no_app("Nome B"));
        pede(&mut s, "b", "", &no_app("Nome B"));
        s.olha(&no_app("Nome B"));
        assert_eq!((s.v[0].janela.as_str(), s.v[1].janela.as_str()), ("Nome A — Claude", "Nome B — Claude"));
        para(&mut s, "a");
        assert_eq!((s.a_vista(&no_app("Nome B")), s.acha(1).unwrap().novo), (Some(2), true));
        assert!(!olha3(&mut s, &no_app("Nome B")) && s.novas() == 1);
    }

    /// O agente que volta e a mensagem de outra sessão chegam como um pedido. Não dizem onde a pessoa está.
    #[test]
    fn agente_que_volta_nao_conta_como_pedido_da_pessoa() {
        for texto in [r"<task-notification>\n<task-id>x</task-id>", "  <task-notification>", r#"<agent-message from=\"a1\">\nx"#, r#"<cross-session-message from=\"uds:/x\" from-name=\"o\">\nx"#] {
            let volta = |s: &mut Sessoes, entrada: &str, id: &str, titulo: &str| s.chega(&le_gancho(&format!(r#"{{"hook_event_name":"UserPromptSubmit","session_id":"{id}","session_title":"{titulo}","prompt":"{texto}"}}"#), &args(&[entrada, "", "", "", "/x/ilha"])).unwrap().vira());
            let mut s = Sessoes::default();
            let f = frente("orca.exe", "");
            for id in ["a", "b"] { ev(&mut s, "orca", "UserPromptSubmit", id, "", ""); }
            ev(&mut s, "orca", "Stop", "a", "", "");
            assert_eq!((volta(&mut s, "orca", "a", ""), s.a_vista(&f)), (Efeito::Muda, Some(2)), "{texto}");
            assert_eq!((s.v[0].estado, s.novas()), (Estado::Trabalha, 0), "voltou a trabalhar");
            assert_eq!(ev(&mut s, "orca", "Stop", "a", "", ""), Efeito::Avisa(1));
            assert!(!olha3(&mut s, &f) && s.novas() == 1);
        }
        // Com a ilha recém-aberta: a pessoa olha uma conversa que a ilha não conhece, e o agente de outra volta.
        let mut s = Sessoes::default();
        let r = le_gancho(r#"{"hook_event_name":"UserPromptSubmit","session_id":"a","session_title":"Conversa A","prompt":"<task-notification>"}"#, &args(&[APP, "local_1", "", "", "/x/ilha"])).unwrap();
        s.chega(&r.vira());
        s.repara(&no_app("Conversa B"));
        ev(&mut s, APP, "Stop", "a", "Conversa A", "");
        assert!(!olha3(&mut s, &no_app("Conversa B")) && s.novas() == 1 && s.v[0].janela.is_empty());
    }

    /// Um pedido de verdade numa conversa antiga também não a faz passar por nova.
    #[test]
    fn conversa_que_ja_tem_titulo_nao_e_nova() {
        let mut s = Sessoes::default();
        pede(&mut s, "a", "Conversa A", &no_app("Conversa B"));
        assert_eq!(s.v[0].nova, Some(false));
        s.olha(&no_app("Conversa B"));
        assert_eq!((s.a_vista(&no_app("Conversa B")), s.a_vista(&no_app("Conversa A"))), (None, Some(1)));
    }

    /// Com pouca memória, o app encerra as conversas paradas. O aviso que ninguém viu continua.
    #[test]
    fn o_app_que_encerra_a_conversa_nao_leva_o_aviso() {
        let acaba = |s: &mut Sessoes, entrada: &str, motivo: &str| s.chega(&le_gancho(&format!(r#"{{"hook_event_name":"SessionEnd","session_id":"a","reason":"{motivo}"}}"#), &args(&[entrada, if entrada == APP { "local_1" } else { "" }, "", "", "/x/ilha"])).unwrap().vira());
        let fim = |entrada: &str, evento: &str, ha: Duration, motivo: &str| {
            let mut s = Sessoes::default();
            ev(&mut s, entrada, evento, "a", "T", "permission_prompt");
            s.v[0].desde -= ha;
            (acaba(&mut s, entrada, motivo), s.v.len(), s.novas())
        };
        let (fica, sai) = ((Efeito::Nada, 1, 1), || (Efeito::Muda, 0, 0));
        assert_eq!([fim(APP, "Stop", PARADA, "other"), fim(APP, "StopFailure", PARADA, "other")], [fica, (Efeito::Nada, 1, 1)]);
        // Trabalhando ou esperando uma resposta, não há mais o que abrir; num terminal ou com um /clear, foi a pessoa que fechou.
        assert_eq!([fim(APP, "UserPromptSubmit", PARADA, "other"), fim(APP, "Notification", PARADA, "other"), fim("orca", "Stop", PARADA, "other"), fim("cli", "Stop", PARADA, "other"), fim(APP, "Stop", PARADA, "clear")], [sai(), sai(), sai(), sai(), sai()]);
        // Um `claude -p` de dentro da conversa responde e sai: não é a conversa.
        assert_eq!(fim(APP, "Stop", Duration::ZERO, "other"), sai());
        // Já vista, ela sai.
        let mut s = Sessoes::default();
        ev(&mut s, APP, "Stop", "a", "T", "");
        s.v[0].desde -= PARADA;
        assert!(olha3(&mut s, &no_app("T")));
        assert_eq!((acaba(&mut s, APP, "other"), s.v.len()), (Efeito::Muda, 0));
    }

    /// Ver a pergunta olhando para a sessão ou abrindo-a pelo aviso dá no mesmo, até depois de ele esperar muito.
    #[test]
    fn abrir_pelo_aviso_conta_como_ver() {
        for (clica, plano) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut s = Sessoes::default();
            if plano { ev(&mut s, APP, "PermissionRequest", "a", "T", "ExitPlanMode") } else { ev(&mut s, APP, "Notification", "a", "T", "permission_prompt") };
            let Some(antes) = s.v[0].visto.checked_sub(RECUSA) else { return }; // PC ligado há pouco
            (s.v[0].desde, s.v[0].visto) = (antes, antes);
            assert_eq!((s.novas(), s.trabalhando()), (1, 0));
            assert!(if clica { s.abre(1) } else { olha3(&mut s, &no_app("T")) });
            assert_eq!((s.v[0].estado, s.novas(), s.trabalhando()), (if plano { Estado::Espera } else { Estado::Trabalha }, 0, 1), "clica={clica} plano={plano}");
        }
    }

    #[test]
    fn nome_comprido_que_o_app_corta_e_reconhecido() {
        let nome = "Conserto da tela de limites quando a conta do Claude no WSL perde o login no meio da leitura";
        let na_janela = no_app(&corta(nome, 80));
        assert!(nome.chars().count() > 80 && na_janela.titulo.contains('…'));
        let mut s = Sessoes::default();
        for _ in 0..2 { pede(&mut s, "a", nome, &na_janela); assert_eq!(s.a_vista(&na_janela), Some(1)) }
        assert_eq!(s.a_vista(&no_app(&corta(&nome.replace("tela", "aba"), 80))), None);
    }

    /// Um nome desconhecido só é o da conversa nova se nada disser o contrário: senão, a pessoa perderia o aviso dela.
    #[test]
    fn nome_desconhecido_nem_sempre_e_o_da_conversa_nova() {
        let ve = |s: &mut Sessoes, t: &str| { s.olha(&no_app(t)); s.a_vista(&no_app(t)) };
        // Conversa antiga, de antes de a ilha abrir: a janela mostra o título que veio com o pedido.
        let mut s = Sessoes::default();
        pede(&mut s, "a", "Antiga", &no_app("Antiga"));
        assert_eq!([ve(&mut s, "Outra antiga"), ve(&mut s, "Antiga")], [None, Some(1)]);
        // A pessoa mandou o pedido e foi ver outra sessão conhecida; depois, uma que a ilha não conhece.
        pede(&mut s, "b", "", &frente("claude.exe", "Claude"));
        assert_eq!([ve(&mut s, "Antiga"), ve(&mut s, "Desconhecida")], [Some(1), None]);
        // Passado o primeiro minuto, o nome já não muda sozinho.
        pede(&mut s, "c", "", &frente("claude.exe", "Claude"));
        s.v[2].pedido = Some(Instant::now() - BATISMO);
        assert_eq!([ve(&mut s, "Tarde demais"), s.a_vista(&no_app("Tarde demais"))], [None; 2]);
        // Fora de uma conversa, ou em outro programa, não há nome para aprender.
        pede(&mut s, "d", "", &frente("claude.exe", "Claude"));
        s.olha(&frente("claude.exe", "Claude"));
        s.olha(&frente("chrome.exe", "Página — Claude"));
        assert!(s.v[3].janela.is_empty() && s.v[3].nova == Some(true));
        // Pedido feito com outro programa na frente: não se sabe onde ela está.
        pede(&mut s, "e", "", &frente("chrome.exe", "x"));
        assert_eq!(s.v[4].nova, Some(false));
    }

    #[test]
    fn a_linha_diz_que_nao_achou_a_janela_ate_a_proxima_noticia() {
        let mut s = Sessoes::default();
        ev(&mut s, "cli", "UserPromptSubmit", "a", "", "");
        assert_eq!(s.v[0].linha(), "Trabalhando");
        s.v[0].sem_janela = true;
        assert_eq!(s.v[0].linha(), SEM_JANELA);
        ev(&mut s, "cli", "Stop", "a", "", "");
        assert_eq!(s.v[0].linha(), "Terminou");
    }

    #[test]
    fn a_que_o_clique_nao_achou_continua_na_lista() {
        let mut s = Sessoes::default();
        for i in 0..=MAX { ev(&mut s, "cli", "Stop", &i.to_string(), "", ""); s.v[i].novo = i == 0; s.v[i].desde += Duration::from_secs(i as u64) }
        assert_eq!(s.ordem()[0].n, 1);
        // O que `abre` faz quando não acha a janela.
        (s.v[0].novo, s.v[0].sem_janela) = (false, true);
        assert_eq!((s.ordem()[0].n, s.ordem()[0].linha()), (1, SEM_JANELA));
        // Com outra notícia ela volta ao lugar dela.
        s.v[0].sem_janela = false;
        assert!(s.ordem().iter().all(|s| s.n != 1));
    }

    #[test]
    fn so_quem_trabalha_segura_o_pc() {
        let mut s = Sessoes::default();
        let ev = |e: &str, id: &str| format!(r#"{{"hook_event_name":"{e}","session_id":"{id}","session_title":"T{id}","tool_name":"ExitPlanMode","notification_type":"permission_prompt","error":"x"}}"#);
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
        // Liberada no app dela, a que esperava volta a trabalhar, e o tempo parado não conta.
        manda(&mut s, &ev("Notification", "d"));
        let antes = Instant::now();
        olha3(&mut s, &no_app("Td"));
        let d = s.v.iter().find(|s| s.id == "d").unwrap();
        assert!(d.estado == Estado::Trabalha && d.visto >= antes);
        assert_eq!(s.trabalhando(), 1);
    }

    const T: i64 = 1_798_637_400;
    /// Um `agora` longe da hora em que o PC ligou, para haver passado de sobra.
    fn depois() -> Instant { Instant::now() + Duration::from_secs(5 * 86400) }
    /// Uma linha do arquivo: a última notícia foi `ha` segundos antes de `T`.
    fn guardada(estado: &str, id: &str, novo: u8, ha: i64) -> String { format!("{estado}\t{novo}\t{}\t{}\t{}\tapp:local_1\t{id}\tilha\tT{id}", T - ha, T - ha, T - ha) }
    /// Abre a ilha em `T + depois`, com o arquivo gravado em `T`.
    fn abre_com(linhas: &[String], reiniciou: Option<i64>, ha: i64) -> (Sessoes, usize) { Sessoes::volta(&linhas.iter().map(String::as_str).collect::<Vec<_>>(), T, reiniciou, depois(), T + ha) }
    const HORA: i64 = 3600;

    #[test]
    fn a_ilha_que_fecha_e_abre_volta_como_estava() {
        let mut s = Sessoes::default();
        ev(&mut s, APP, "UserPromptSubmit", "a", "Trabalho", "");
        ev(&mut s, "orca", "UserPromptSubmit", "b", "", "");
        ev(&mut s, "orca", "Stop", "b", "", "");
        ev(&mut s, "claude-vscode", "PermissionRequest", "c", "", "AskUserQuestion");
        ev(&mut s, "cli", "StopFailure", "d", "", "");
        assert!(std::mem::take(&mut s.mudou));
        // Uma conversa nova, que só tem o nome visto na janela.
        pede(&mut s, "e", "", &frente("claude.exe", "Claude"));
        s.olha(&no_app("Nome da janela"));
        let t = s.guarda();
        let ver = |s: &Sessoes| { let mut v: Vec<_> = s.v.iter().map(|s| (s.id.clone(), s.nome.clone(), s.estado, s.novo, s.onde.clone(), s.pedido.is_some(), s.pergunta, s.horas)).collect(); v.sort_by_key(|x| x.0.clone()); v };
        let linhas: Vec<&str> = t.lines().collect();
        let (d, n) = Sessoes::volta(&linhas, hoje(), None, depois(), hoje());
        assert_eq!((ver(&d), n, d.novas(), d.trabalhando_em(depois())), (ver(&s), 0, 3, 2));
        assert_eq!(d.a_vista(&no_app("Nome da janela")).and_then(|n| d.acha(n)).map(|s| s.id.as_str()), Some("e"));
        assert_eq!(d.a_vista(&frente("orca.exe", "")).and_then(|n| d.acha(n)).map(|s| s.id.as_str()), Some("b"));
        let mut linhas_de_volta: Vec<_> = d.v.iter().map(|s| s.linha().to_string()).collect();
        linhas_de_volta.sort();
        assert_eq!(linhas_de_volta, ["Parou com um erro", "Precisa de uma resposta", "Terminou", "Trabalhando", "Trabalhando"], "nem a resposta nem a pergunta vão para o disco");
        // As que chegam depois continuam a numeração.
        let mut d = d;
        assert_eq!(ev(&mut d, "cli", "Stop", "z", "", ""), Efeito::Avisa(6));
    }

    #[test]
    fn a_resposta_nao_vai_para_o_disco() {
        let mut s = Sessoes::default();
        manda(&mut s, r#"{"hook_event_name":"Stop","session_id":"a","session_title":"Um\ttítulo","last_assistant_message":"segredo da resposta"}"#);
        let t = s.guarda();
        assert!(!t.contains("segredo") && t.lines().count() == 1 && t.trim_end().split('\t').count() == 10, "{t}");
        s.v[0].titulo = "a\tb\nc".into();
        assert_eq!(s.guarda().lines().next().unwrap().split('\t').nth(8), Some("a b c"));
    }

    #[test]
    fn sem_reiniciar_quem_trabalhava_segura_o_pc() {
        let v = [guardada("trabalha", "a", 0, 60), guardada("fim", "b", 1, 60), guardada("pergunta", "c", 0, 60)];
        let (s, n) = abre_com(&v, None, 5);
        assert_eq!((n, s.novas(), s.trabalhando_em(depois())), (0, 1, 2));
        // Fechada por muito tempo, vale a hora da última notícia.
        assert_eq!(abre_com(&v, None, 4 * HORA).0.trabalhando_em(depois()), 0);
    }

    #[test]
    fn o_pc_que_reinicia_interrompe_quem_estava_no_meio() {
        let v = [guardada("trabalha", "a", 0, 60), guardada("espera", "b", 0, 2 * HORA), guardada("pergunta", "c", 1, 60), guardada("fim", "d", 1, 60), guardada("fim", "e", 0, 60), guardada("trabalha", "f", 0, 3 * HORA)];
        let (mut s, n) = abre_com(&v, Some(T + 600), 660);
        assert_eq!((n, s.v.len(), s.trabalhando_em(depois())), (3, 5, 0), "a sem notícia há 3 h já estava morta");
        for id in ["a", "b", "c"] { let x = s.v.iter().find(|s| s.id == id).unwrap(); assert_eq!((x.estado, x.linha(), x.novo, x.caiu, x.horas.desde), (Estado::Erro, CAIU, true, true, T + 600), "{id}") }
        assert_eq!((s.v.iter().find(|s| s.id == "d").unwrap().linha(), s.novas()), ("Terminou", 4));
        assert_eq!(s.ordem()[..3].iter().filter(|s| s.caiu).count(), 3, "no alto da lista");
        // A ilha fecha e abre de novo, ou se atualiza: a marca continua, e não há outro aviso.
        let t = s.guarda();
        let (r, n) = Sessoes::volta(&t.lines().collect::<Vec<_>>(), T + 660, None, depois(), T + 900);
        assert_eq!((n, r.v.iter().filter(|s| s.linha() == CAIU).count(), r.novas()), (0, 3, 4));
        // Outro reinício não conta as mesmas de novo.
        assert_eq!(Sessoes::volta(&t.lines().collect::<Vec<_>>(), T + 660, Some(T + 5000), depois(), T + 5060).1, 0);
        // Olhar não tira a marca; qualquer notícia tira.
        assert!(s.abre(s.v.iter().find(|s| s.id == "a").unwrap().n));
        assert_eq!(s.v.iter().find(|s| s.id == "a").map(|s| (s.novo, s.linha())), Some((false, CAIU)));
        for (id, e) in [("a", "UserPromptSubmit"), ("b", "Stop"), ("c", "SessionEnd")] { ev(&mut s, APP, e, id, "", ""); assert!(!s.v.iter().any(|s| s.id == id && s.caiu), "{id}") }
        assert!(!s.alguma_caiu());
    }

    #[test]
    fn o_arquivo_vence_em_dois_dias() {
        let v = [guardada("trabalha", "a", 0, 0), guardada("fim", "b", 1, 0), guardada("caiu", "c", 1, 0)];
        for r in [None, Some(T + 60)] { assert_eq!([abre_com(&v, r, 2 * 86400 - 1).0.v.len(), abre_com(&v, r, 2 * 86400).0.v.len()], [3, 0]) }
    }

    #[test]
    fn com_a_ilha_aberta_tambem_vence() {
        let v = [guardada("trabalha", "a", 0, 60), guardada("fim", "b", 1, 2 * 86400 - 60)];
        let mut s = abre_com(&v, None, 0).0;
        s.vence(T + 59);
        assert_eq!((s.v.len(), s.mudou), (2, false));
        s.vence(T + 60);
        assert_eq!((s.v.len(), s.novas(), s.mudou), (1, 0, true));
    }

    /// O nome que o app dá a uma conversa nova chega depois do pedido: se o PC cair, a lista ainda diz qual é.
    #[test]
    fn o_nome_visto_na_janela_vai_para_o_disco() {
        let mut s = Sessoes::default();
        pede(&mut s, "e", "", &frente("claude.exe", "Claude"));
        s.mudou = false;
        s.olha(&no_app("Nome da janela"));
        assert!(std::mem::take(&mut s.mudou) && s.guarda().ends_with("\tNome da janela\t0\n"));
        s.olha(&no_app("Nome da janela"));
        assert!(!s.mudou, "o mesmo nome não escreve de novo");
    }

    #[test]
    fn o_windows_que_desliga_nao_encerra_a_conversa() {
        let fim = ["SessionEnd", "a", "loja"].join("\u{1f}");
        assert!(cai_com_o_pc(&fim, true) && !cai_com_o_pc(&fim, false) && !cai_com_o_pc(&fim.replace("SessionEnd", "Stop"), true));
    }

    /// Ligado há pouco, o PC não tem um instante para a hora de antes: a tela conta pelo relógio.
    #[test]
    fn logo_depois_de_ligar_o_instante_nao_alcanca_o_passado() {
        let agora = Instant::now();
        assert!(atras(agora, 40 * 365 * 86400) < agora && atras(agora, 0) == agora && atras(agora, -5) == agora);
        let d = depois();
        assert_eq!(atras(d, HORA) + Duration::from_secs(HORA as u64), d);
    }

    #[test]
    fn linha_estragada_fica_de_fora() {
        let boa = guardada("trabalha", "a", 0, 0);
        for r in ["", "trabalha", &boa.replace("trabalha", "zzz"), &boa.replace("app:", "x:"), &boa.replace("\ta\t", "\t\t"), &boa.replacen(&T.to_string(), "-1", 1), &boa.replacen(&T.to_string(), "99999999999", 1), boa.rsplit_once('\t').unwrap().0] { assert_eq!(abre_com(&[r.to_string()], None, 0).0.v.len(), 0, "{r}") }
        assert_eq!(abre_com(&[boa], None, 0).0.v.len(), 1);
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
        assert_eq!([onde(&["cli", "", "orca", "x", ""]), onde(&["claude-vscode", "", "", "", ""]), onde(&["cli", "", "", "", ""]), onde(&["claude-desktop", "local_1", "", "", ""]), onde(&["orca", "", "", "", ""])], [Onde::Orca, Onde::VsCode, Onde::Terminal, Onde::App("local_1".into()), Onde::Orca]);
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
