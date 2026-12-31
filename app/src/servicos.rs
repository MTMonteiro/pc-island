//! Serviços abertos: programas que esperam conexões, no Windows e no WSL. Serve para achar o servidor que alguém, ou uma
//! IA, deixou ligado. As linhas de comando são lidas só para dar um nome; nunca aparecem nem são guardadas.
use crate::processos::caminho;
use crate::trabalho::{agora, wsl_ate, wsl_com, Evento, Saida};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::core::Owned;

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryInformationProcess(h: HANDLE, classe: u32, buf: *mut u8, len: u32, ret: *mut u32) -> i32;
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Lado { Windows, Wsl }
#[derive(Clone, PartialEq, Debug)]
pub enum Parar {
    Processo, Docker(String),
    /// Um serviço do sistema do WSL: só parar o processo faria ele voltar.
    Unidade(String),
    /// Um app do Windows, pelo executável: fecha inteiro, e com jeito.
    App(String),
    Nao,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Servico {
    pub lado: Lado, pub pid: u32,
    /// Quando o processo nasceu: um pid pode ser reaproveitado por outro.
    pub nasceu: u64,
    pub portas: Vec<u16>, pub nome: String, pub que: String, pub segundos: u64, pub conexoes: usize,
    /// No Windows, aceita conexões de outros aparelhos.
    pub rede: bool, pub claude: bool,
    /// Da pessoa, e não do Windows, de um app instalado ou de uma ferramenta de programação.
    pub meu: bool,
    pub banco: bool, pub parar: Parar,
}
impl Servico {
    /// Tem todas as palavras da busca, em qualquer ordem? Vale nome, tipo, lado e porta.
    pub fn combina(&self, busca: &str) -> bool {
        let portas = self.portas.iter().map(u16::to_string).collect::<Vec<_>>().join(" ");
        let tudo = simples(&format!("{} {} {:?} {portas} {}", self.nome, self.que, self.lado, if self.claude { "claude" } else { "" }));
        simples(busca).split_whitespace().all(|p| tudo.contains(p.trim_start_matches(':')))
    }
    /// O que a pessoa precisa saber antes de encerrar algo que não abriu.
    pub fn cuidado(&self) -> &'static str {
        match (&self.parar, self.meu) { (_, true) => "", (Parar::Unidade(_), _) => "É do sistema do WSL e volta quando ele reiniciar", (Parar::App(_), _) => "O app inteiro vai fechar", _ => "Pode derrubar o que estiver aberto nele" }
    }
    pub fn chave(&self) -> Chave { (self.lado, self.pid, self.nasceu) }
}
pub type Chave = (Lado, u32, u64);

/// Minúsculas e sem acentos.
fn simples(s: &str) -> String {
    s.to_lowercase().chars().map(|c| match c { 'á' | 'à' | 'â' | 'ã' => 'a', 'é' | 'ê' => 'e', 'í' => 'i', 'ó' | 'ô' | 'õ' => 'o', 'ú' | 'ü' => 'u', 'ç' => 'c', c => c }).collect()
}

/// O que uma leitura achou. `wsl`: se ele está ligado, e se deu para ler.
#[derive(Clone, Default)]
pub struct Lido { pub v: Vec<Servico>, pub wsl: Option<bool> }

/// Ferramentas que abrem portas para uso próprio: não são serviços de ninguém.
const FERRAMENTAS: [&str; 24] = ["/.orca", "\\orca\\", "orca-", "antigravity", "/.vscode", "\\.vscode", "vscode-server", "microsoft vs code", "/.cursor", "\\cursor\\", "windsurf", "/.gemini/", "/.codex/", "/.claude/", "\\.claude\\", "language_server", "language-server", "tsserver", "-mcp", "mcp-", ".mcp", "/mcp", "copilot", "jetbrains"];
/// Programas que rodam o código da pessoa. No Windows só eles contam, porque quase todo app instalado abre alguma porta.
const RODAM: [&str; 22] = ["node", "python", "python3", "pythonw", "py", "deno", "bun", "java", "javaw", "php", "php-cgi", "ruby", "go", "dotnet", "cargo", "nginx", "httpd", "caddy", "uvicorn", "ngrok", "ollama", "cloudflared"];
const BANCOS: [&str; 9] = ["postgres", "postgresql", "mysqld", "mariadbd", "mongod", "redis-server", "memcached", "sqlservr", "clickhouse"];
/// Pedaços da linha de comando que dizem o que é.
const CONHECIDOS: [(&str, &str); 34] = [("vite", "Vite"), ("next", "Next.js"), ("next-server", "Next.js"), ("nuxt", "Nuxt"), ("nuxi", "Nuxt"), ("astro", "Astro"), ("webpack", "Webpack"), ("webpack-dev-server", "Webpack"), ("react-scripts", "React"), ("ng", "Angular"), ("storybook", "Storybook"), ("expo", "Expo"), ("nest", "Nest"), ("wrangler", "Wrangler"), ("json-server", "json-server"), ("http-server", "Servidor de arquivos"), ("live-server", "Servidor de arquivos"), ("http.server", "Servidor de arquivos"), ("uvicorn", "Uvicorn"), ("gunicorn", "Gunicorn"), ("flask", "Flask"), ("manage", "Django"), ("streamlit", "Streamlit"), ("jupyter-lab", "Jupyter"), ("jupyter-notebook", "Jupyter"), ("artisan", "Laravel"), ("puma", "Rails"), ("rails", "Rails"), ("postgres", "PostgreSQL"), ("postgresql", "PostgreSQL"), ("mysqld", "MySQL"), ("mariadbd", "MariaDB"), ("mongod", "MongoDB"), ("redis-server", "Redis")];

fn base(s: &str) -> &str { s.trim_matches('"').trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("") }
fn sem_ext(s: &str) -> &str { [".exe", ".js", ".mjs", ".cjs", ".ts", ".py", ":"].iter().fold(s, |s, e| s.strip_suffix(e).unwrap_or(s)) }

/// As palavras de uma linha de comando do Windows, respeitando as aspas.
fn palavras(s: &str) -> Vec<String> {
    let (mut v, mut p, mut dentro) = (Vec::new(), String::new(), false);
    for c in s.chars() { match c { '"' => dentro = !dentro, c if c.is_whitespace() && !dentro => if !p.is_empty() { v.push(std::mem::take(&mut p)) }, c => p.push(c) } }
    if !p.is_empty() { v.push(p) }
    v
}

/// Testes e compiladores: gastam o processador, e só o pacote ou o título deles diz o nome.
const OBRAS: [(&str, &str); 9] = [("jest", "Jest"), ("jest-worker", "Jest"), ("vitest", "Vitest"), ("playwright", "Playwright"), ("playwright-core", "Playwright"), ("@playwright", "Playwright"), ("tsc", "TypeScript"), ("esbuild", "esbuild"), ("pytest", "pytest")];

fn obra(args: &[String]) -> Option<&'static str> {
    // O Gradle é um programa em Java, com o nome dele depois de muitas opções.
    if args.iter().any(|a| a.starts_with("org.gradle.")) { return Some("Gradle") }
    args.iter().take(8).find_map(|a| {
        // "node (vitest 2)" é como os ajudantes do Vitest se apresentam.
        let (b, pacote) = (sem_ext(base(a)).trim_matches(['(', ')']).to_lowercase(), a.replace('\\', "/"));
        let pacote = pacote.rsplit_once("node_modules/").and_then(|p| p.1.split('/').next());
        if b == "gradle" || b == "gradlew" { return Some("Gradle") }
        OBRAS.iter().find(|o| o.0 == b || pacote == Some(o.0)).map(|o| o.1)
    })
}

/// O que o programa é: "Vite", "Django", ou o nome do arquivo que ele roda.
fn que_e(args: &[String]) -> String {
    for a in args.iter().take(8) { let b = sem_ext(base(a)).to_lowercase(); if let Some(k) = CONHECIDOS.iter().find(|k| k.0 == b) { return k.1.into() } }
    if let Some(o) = obra(args) { return o.into() }
    let exe = sem_ext(args.first().map_or("", |a| base(a)));
    if RODAM.contains(&exe.to_lowercase().trim_end_matches(|c: char| c.is_ascii_digit() || c == '.')) || RODAM.contains(&exe.to_lowercase().as_str()) {
        // Depois de "-c" ou "-e" vem um pedaço de código, e não o nome de um arquivo.
        if let Some(s) = args.iter().skip(1).take_while(|a| !["-c", "-e", "-p", "-r", "--eval", "--print"].contains(&a.as_str())).find(|a| !a.starts_with('-')) { return base(s).into() }
    }
    exe.into()
}

/// A pasta do projeto: a de trabalho ou, sem ela, a que tem o arquivo que está rodando.
fn projeto(pasta: &str, args: &[String]) -> Option<String> {
    // A pasta pessoal e as da raiz não dizem de que projeto se trata.
    let pessoal = |p: &str| p == "/root" || (p.starts_with("/home/") || p.to_lowercase().get(1..9) == Some(":\\users\\")) && p.matches(['/', '\\']).count() == 2;
    // As mesmas, do Windows, vistas de dentro do WSL.
    let de_la = |p: &str| matches!(p.to_lowercase().split('/').collect::<Vec<_>>()[..], ["", "mnt", d] | ["", "mnt", d, "users"] | ["", "mnt", d, "users", _] if d.len() == 1);
    let serve = |p: &str| { let p = p.trim_end_matches(['/', '\\']); (p.matches(['/', '\\']).count() > 1 && !pessoal(p) && !de_la(p)).then(|| base(p).to_string()) };
    if let Some(p) = serve(pasta) { return Some(p) }
    let do_sistema = |a: &str| { let a = a.to_lowercase(); ["/usr/", "/opt/", "/snap/", "/bin/"].iter().any(|s| a.starts_with(s)) || ["\\program files", "/.nvm/", "/site-packages/", "\\site-packages\\", "\\windows\\"].iter().any(|s| a.contains(s)) };
    args.iter().skip(1).filter(|a| (a.starts_with('/') || a.get(1..3) == Some(":\\")) && !do_sistema(a)).find_map(|a| {
        let corte = ["/node_modules/", "\\node_modules\\", "/.venv/", "\\.venv\\"].iter().find_map(|c| a.find(c)).or_else(|| a.rfind(['/', '\\']))?;
        // "api/dist/main.js" é do projeto "api".
        let mut p = &a[..corte];
        while ["bin", "dist", "src", "build", "out", "server"].contains(&base(p)) { p = &p[..p.rfind(['/', '\\'])?] }
        serve(p)
    })
}

fn de_ferramenta(linha: &str) -> bool {
    // As cópias de trabalho que o Claude cria ficam dentro de `.claude`, mas o que roda nelas é da pessoa.
    let l = linha.to_lowercase().replace("/.claude/worktrees/", "/").replace("\\.claude\\worktrees\\", "\\");
    let exe = l.split_whitespace().next().map_or("", |a| sem_ext(base(a)));
    ["claude", "codex", "opencode"].contains(&exe) || FERRAMENTAS.iter().any(|f| l.contains(f))
}

/// O nome de uma ferramenta conhecida: quem vai encerrá-la precisa saber de quem ela é.
fn ferramenta(linha: &str) -> Option<&'static str> {
    let l = linha.to_lowercase();
    [("/.claude/", "Claude Code"), ("orca", "Orca"), ("antigravity", "Antigravity"), ("/.gemini/", "Antigravity"), (".vscode", "VS Code"), ("/.cursor", "Cursor"), ("windsurf", "Windsurf"), ("/.codex/", "Codex"), ("jetbrains", "JetBrains")].into_iter().find(|f| l.contains(f.0)).map(|f| f.1)
}

// ---- WSL ----

/// Roda como root, para ver também o que não é do usuário. Não muda nada.
const SCRIPT: &str = r#"command -v ss >/dev/null || exit 9
ss -tanpH; echo '#ps'; ps -ww -eo pid=,ppid=,etimes=,args=; echo '#pid'
for p in $(ss -ltnpH | grep -o 'pid=[0-9]*' | cut -d= -f2 | sort -u); do
printf '%s\t%s\t%s\t%s\t%s\n' "$p" "$(cut -d')' -f2- /proc/$p/stat 2>/dev/null | cut -d' ' -f21)" "$(readlink /proc/$p/cwd)" "$(tr '\0' '\n' 2>/dev/null </proc/$p/environ | grep -c '^CLAUDECODE=1')" "$(tr '\n' ' ' 2>/dev/null </proc/$p/cgroup)"
done; echo '#docker'; if ss -ltnpH | grep -q docker-proxy; then docker ps --format '{{.Names}}|{{.Image}}|{{.Ports}}'; fi; exit 0"#;

fn porta(s: &str) -> Option<u16> { s.rsplit(':').next()?.parse().ok() }

fn interpreta_wsl(t: &str) -> Vec<Servico> {
    let mut parte = "";
    let (mut ouve, mut ligadas): (HashMap<u16, Vec<u32>>, HashMap<u16, usize>) = Default::default();
    let mut ps: HashMap<u32, (u32, u64, &str)> = HashMap::new();
    let mut det: HashMap<u32, Vec<&str>> = HashMap::new();
    let mut docker: Vec<Vec<&str>> = Vec::new();
    for l in t.lines() {
        if l.starts_with('#') { parte = l; continue }
        match parte {
            "" => {
                let c: Vec<&str> = l.split_whitespace().collect();
                let (Some(&est), Some(p)) = (c.first(), c.get(3).and_then(|s| porta(s))) else { continue };
                if est == "ESTAB" { *ligadas.entry(p).or_default() += 1 }
                if est != "LISTEN" { continue }
                let pids = l.split("pid=").skip(1).filter_map(|x| x.split([',', ')']).next()?.parse::<u32>().ok());
                ouve.entry(p).or_default().extend(pids);
            }
            "#ps" => {
                let mut r = l.trim_start();
                let mut n = || { let (a, b) = r.split_once(char::is_whitespace)?; r = b.trim_start(); a.parse::<u64>().ok() };
                if let (Some(p), Some(pai), Some(seg)) = (n(), n(), n()) { ps.insert(p as u32, (pai as u32, seg, r)); }
            }
            "#pid" => { let c: Vec<&str> = l.split('\t').collect(); if let Some(p) = c.first().and_then(|p| p.parse().ok()) { det.insert(p, c); } }
            _ => docker.push(l.split('|').collect()),
        }
    }
    let mut v: Vec<Servico> = Vec::new();
    for (p, mut pids) in ouve {
        pids.sort();
        pids.dedup();
        // Entre um principal e os ajudantes dele, vale o principal.
        let Some(&pid) = pids.iter().find(|p| ps.get(p).is_some_and(|x| !pids.contains(&x.0))) else { continue };
        let conexoes = ligadas.get(&p).copied().unwrap_or(0);
        if let Some(s) = v.iter_mut().find(|s| s.pid == pid && !matches!(s.parar, Parar::Docker(_))) { s.portas.push(p); s.conexoes += conexoes; continue }
        let (_, segundos, linha) = ps[&pid];
        let d = det.get(&pid);
        let campo = |i: usize| d.and_then(|d| d.get(i)).copied().unwrap_or("");
        let args: Vec<String> = linha.split_whitespace().map(String::from).collect();
        let exe = sem_ext(args.first().map_or("", |a| base(a))).to_lowercase();
        let mut s = Servico { lado: Lado::Wsl, pid, nasceu: campo(1).parse().unwrap_or(0), portas: vec![p], nome: String::new(), que: que_e(&args), segundos, conexoes, rede: false, claude: campo(3) == "1", meu: true, banco: BANCOS.contains(&exe.as_str()), parar: Parar::Processo };
        if exe == "docker-proxy" {
            let Some(c) = docker.iter().find(|c| c.get(2).is_some_and(|x| x.contains(&format!(":{p}->")))) else { continue };
            (s.nome, s.que, s.parar) = (c[0].into(), format!("Docker, {}", base(c.get(1).unwrap_or(&""))), Parar::Docker(c[0].into()));
            s.banco = BANCOS.iter().chain(&["mysql", "mongo", "redis", "mariadb"]).any(|b| base(c[1]).starts_with(b));
            // Um contêiner com várias portas tem um ajudante para cada uma.
            if let Some(o) = v.iter_mut().find(|o| o.parar == s.parar) { o.portas.push(p); o.conexoes += conexoes; continue }
        } else {
            s.nome = projeto(campo(2), &args).unwrap_or_default();
            // O que o sistema abre sozinho voltaria logo depois de encerrado.
            let do_sistema = campo(4).contains("/system.slice/") || campo(4).contains("/init.scope");
            s.meu = !do_sistema && !de_ferramenta(linha);
            if do_sistema {
                let unidade = campo(4).trim().rsplit('/').next().unwrap_or("");
                s.parar = if let Some(u) = unidade.strip_suffix(".service") { (s.nome, s.que) = (u.into(), String::new()); Parar::Unidade(unidade.into()) } else { Parar::Nao };
            } else if let Some(f) = ferramenta(linha).filter(|_| !s.meu) {
                let pasta = std::mem::replace(&mut s.nome, f.into());
                s.que = if pasta.starts_with('.') || pasta.is_empty() { std::mem::take(&mut s.que) } else { pasta };
            }
        }
        if s.nome.is_empty() { s.nome = std::mem::take(&mut s.que) }
        v.push(s);
    }
    v
}

fn le_wsl() -> Option<Vec<Servico>> {
    let (cod, saida) = wsl_com(&["-u", "root", "--exec", "sh", "-c", SCRIPT], b"")?;
    (cod == 0).then(|| interpreta_wsl(&String::from_utf8_lossy(&saida)))
}

/// O que gastou processador no WSL: duas leituras de todos os programas, com um tempo no meio (o argumento, em segundos).
/// A primeira linha é o total; as outras, cada programa: gasto, raiz do projeto, pasta, projeto do Docker e linha de comando.
/// Uma cópia de trabalho do Git conta para o projeto de onde ela saiu. Também roda como root, e não muda nada.
const PESO: &str = r#"export LC_ALL=C; le() { cat /proc/[0-9]*/stat 2>/dev/null; }
a=$(le); sleep "$0"; printf '%s\n--\n%s\n' "$a" "$(le)" | awk '/^--$/{n=1;next}{p=$1;sub(/^.*\) /,"");k=p" "$20;c=$12+$13;if(!n)a[k]=c;else if(c>a[k]){v[p]=c-a[k];t+=v[p]}}END{print t+0,"total";for(p in v)print v[p],p}' | sort -rn | head -n 25 | while read -r n p; do
[ "$p" = total ] && { echo "$n"; continue; }
d=$(readlink "/proc/$p/cwd"); case $d in /*) d=${d% (deleted)};; *) d=;; esac
r=$d; while [ -n "$r" ] && [ ! -e "$r/.git" ]; do r=${r%/*}; done
[ -n "$r" ] && [ -f "$r/.git" ] && read -r _ g <"$r/.git" && case $g in /*/.git/worktrees/*) r=${g%%/.git/worktrees/*};; esac
i=$(tr '\n' ' ' 2>/dev/null <"/proc/$p/cgroup"); x=; case $i in *docker[-/]*) i=${i##*docker[-/]}; i=${i%%[!0-9a-f]*}
x=$(grep -oE '"com.docker.compose.project":"[^"]*"|"Name":"/[^"]*"' "/var/lib/docker/containers/$i/config.v2.json" 2>/dev/null | sort -r | head -n 1 | cut -d'"' -f4);; esac
printf '%s\t%s\t%s\t%s\t%s\n' "$n" "$r" "$d" "$x" "$(tr '\0\n\t' '   ' 2>/dev/null <"/proc/$p/cmdline" | cut -c1-2000)"
done; exit 0"#;

/// De quem é um programa: do projeto da pasta dele ou, sem projeto, o que ele é.
fn dono(raiz: &str, pasta: &str, linha: &str) -> String {
    // As pastas do sistema, as temporárias e as escondidas não são projeto de ninguém. As de pacotes ficam dentro do projeto.
    let serve = |p: &&str| { let p = p.split("/node_modules/").next().unwrap_or("").split("/.venv/").next().unwrap_or(""); !p.contains("/.") && !["/tmp/", "/usr/", "/run/", "/proc/", "/var/lib/"].iter().any(|s| format!("{p}/").starts_with(s)) };
    let do_windows = |p: &str| { let p = p.to_lowercase(); p.starts_with("/mnt/") && p.split('/').nth(3).is_some_and(|d| d == "windows" || d.starts_with("program files")) };
    let serve = |p: &&str| serve(p) && !do_windows(p);
    let args: Vec<String> = linha.split_whitespace().map(String::from).collect();
    let uteis: Vec<String> = args.iter().enumerate().filter(|(i, a)| *i == 0 || serve(&a.as_str())).map(|a| a.1.clone()).collect();
    [raiz, pasta].iter().filter(|p| serve(p)).find_map(|p| projeto(p, &[])).or_else(|| projeto("", &uteis)).or_else(|| ferramenta(linha).map(String::from)).unwrap_or_else(|| que_e(&args))
}

/// Os dois projetos que mais gastaram, e quanto cada um foi do total (%). Vazio quando nenhum se destacou.
fn interpreta_peso(t: &str) -> Vec<(String, f32)> {
    let mut l = t.lines();
    let Some(total) = l.next().and_then(|n| n.trim().parse::<f32>().ok()).filter(|n| *n > 0.0) else { return Vec::new() };
    let mut v: Vec<(String, f32)> = Vec::new();
    for l in l {
        let c: Vec<&str> = l.splitn(5, '\t').collect();
        let &[n, raiz, pasta, docker, linha] = c.as_slice() else { continue };
        let nome = if docker.is_empty() { dono(raiz, pasta, linha) } else { docker.trim_start_matches('/').into() };
        let Some(n) = n.parse::<f32>().ok().filter(|_| !nome.is_empty()) else { continue };
        let parte = n / total * 100.0;
        match v.iter_mut().find(|x| x.0 == nome) { Some(x) => x.1 += parte, None => v.push((nome, parte)) }
    }
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    let maior = v.first().map_or(0.0, |x| x.1);
    v.retain(|x| maior >= 20.0 && x.1 * 2.0 >= maior);
    v.truncate(2);
    v
}

/// Demora o tempo entre as leituras e um pouco mais. Só com o WSL já ligado.
pub fn projetos(entre: &str, prazo: Duration) -> Option<Vec<(String, f32)>> {
    let (cod, saida) = wsl_ate(&["-u", "root", "--exec", "sh", "-c", PESO, entre], b"", prazo)?;
    (cod == 0).then(|| interpreta_peso(&String::from_utf8_lossy(&saida)))
}

// ---- Windows ----

/// (porta, pid, está ouvindo, aceita conexões de fora) de cada conexão TCP.
fn conexoes() -> Vec<(u16, u32, bool, bool)> {
    let mut v = Vec::new();
    for familia in [2u32, 23] { unsafe {
        let mut n = 0u32;
        GetExtendedTcpTable(None, &mut n, false, familia, TCP_TABLE_OWNER_PID_ALL, 0);
        // A tabela pode crescer entre uma chamada e outra.
        let mut b = vec![0u64; (n as usize + 8192) / 8];
        n = (b.len() * 8) as u32;
        if GetExtendedTcpTable(Some(b.as_mut_ptr().cast()), &mut n, false, familia, TCP_TABLE_OWNER_PID_ALL, 0) != 0 { continue }
        let porta = |p: u32| (p as u16).swap_bytes();
        if familia == 2 {
            let t = b.as_ptr() as *const MIB_TCPTABLE_OWNER_PID;
            for r in std::slice::from_raw_parts((*t).table.as_ptr(), (*t).dwNumEntries as usize) { if [2, 5].contains(&r.dwState) { v.push((porta(r.dwLocalPort), r.dwOwningPid, r.dwState == 2, r.dwLocalAddr & 0xff != 127)) } }
        } else {
            let t = b.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID;
            for r in std::slice::from_raw_parts((*t).table.as_ptr(), (*t).dwNumEntries as usize) { if [2, 5].contains(&r.dwState) { v.push((porta(r.dwLocalPort), r.dwOwningPid, r.dwState == 2, r.ucLocalAddr[..15].iter().any(|b| *b != 0) || r.ucLocalAddr[15] != 1)) } }
        }
    } }
    v
}

fn pais() -> HashMap<u32, (u32, String)> {
    let mut v = HashMap::new();
    unsafe {
        let Ok(h) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map(|h| Owned::new(h)) else { return v };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(*h, &mut e).is_ok();
        while ok {
            let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            v.insert(e.th32ProcessID, (e.th32ParentProcessID, String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase()));
            ok = Process32NextW(*h, &mut e).is_ok();
        }
    }
    v
}

fn nascimento(h: HANDLE) -> u64 {
    let (mut c, mut x) = (FILETIME::default(), [FILETIME::default(); 3]);
    let [a, b, d] = &mut x;
    unsafe { let _ = GetProcessTimes(h, &mut c, a, b, d); }
    (c.dwHighDateTime as u64) << 32 | c.dwLowDateTime as u64
}

/// Linha de comando e nascimento de um processo do Windows.
fn detalhes(pid: u32) -> Option<(String, u64)> {
    unsafe {
        let h = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let mut b = vec![0u64; 8192];
        let mut n = 0;
        let linha = if NtQueryInformationProcess(*h, 60, b.as_mut_ptr().cast(), (b.len() * 8) as u32, &mut n) >= 0 {
            let u = &*(b.as_ptr() as *const UNICODE_STRING);
            if u.Buffer.is_null() { String::new() } else { String::from_utf16_lossy(std::slice::from_raw_parts(u.Buffer.0, u.Length as usize / 2)) }
        } else { String::new() };
        Some((linha, nascimento(*h)))
    }
}

/// O nome que o Gerenciador de Tarefas mostra. Guarda, para não abrir o mesmo arquivo a cada leitura.
fn amigavel(pid: u32, nasceu: u64, exe: &str) -> String {
    static NOMES: Mutex<Vec<((u32, u64), String)>> = Mutex::new(Vec::new());
    let mut n = NOMES.lock().unwrap();
    if let Some(x) = n.iter().find(|x| x.0 == (pid, nasceu)) { return x.1.clone() }
    if n.len() > 200 { n.clear() }
    let s = crate::processos::nome_do_app(pid).unwrap_or_else(|| exe.into());
    n.push(((pid, nasceu), s.clone()));
    s
}

fn le_windows() -> Vec<Servico> {
    let con = conexoes();
    let pais = pais();
    let t = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    let hoje = (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
    let mut v: Vec<Servico> = Vec::new();
    for &(p, pid, _, rede) in con.iter().filter(|c| c.2) {
        if let Some(s) = v.iter_mut().find(|s| s.pid == pid) { if !s.portas.contains(&p) { s.portas.push(p) } s.rede |= rede; continue }
        let exe = pais.get(&pid).map_or("", |p| p.1.as_str());
        // O repasse do WSL repete aqui as portas que já aparecem do lado de lá.
        if exe.is_empty() || exe == "wslrelay.exe" || exe == "pc-island.exe" { continue }
        let sem = sem_ext(exe).to_string();
        let (linha, nasceu) = detalhes(pid).unwrap_or_default();
        let args = palavras(&linha);
        let onde = caminho(pid).unwrap_or_default().to_lowercase();
        let banco = BANCOS.contains(&sem.as_str());
        let compilado = ["\\target\\debug\\", "\\target\\release\\", "\\bin\\debug\\", "\\bin\\release\\"].iter().any(|p| onde.contains(p));
        let meu = (banco || compilado || RODAM.contains(&sem.as_str())) && !de_ferramenta(&format!("{sem} {linha} {onde}"));
        let mut s = Servico { lado: Lado::Windows, pid, nasceu, portas: vec![p], nome: String::new(), que: if meu { que_e(&args) } else { String::new() }, segundos: hoje.saturating_sub(nasceu) / 10_000_000 * (nasceu > 0) as u64, conexoes: 0, rede, claude: false, meu, banco, parar: match () {
            _ if meu => Parar::Processo,
            // O Windows não deixou nem consultar, ou é parte dele: algumas destas desligam o PC se caírem.
            _ if nasceu == 0 || onde.is_empty() || crate::processos::do_windows(&onde) => Parar::Nao,
            // "Todos os node.exe" incluiria os da pessoa.
            _ if RODAM.contains(&sem.as_str()) => Parar::Processo,
            _ => Parar::App(exe.into()),
        } };
        if meu { s.nome = projeto("", &args).unwrap_or_default() }
        if s.nome.is_empty() { s.nome = if s.que.is_empty() { amigavel(pid, nasceu, &sem) } else { std::mem::take(&mut s.que) } }
        // Quem abriu quem abriu: até achar o Claude, ou alguém que já fechou.
        let (mut p, mut vistos) = (pid, HashSet::new());
        while let Some((pai, nome)) = pais.get(&p) { if !vistos.insert(p) { break } if nome == "claude.exe" { s.claude = true; break } p = *pai }
        v.push(s);
    }
    for s in &mut v { s.conexoes = con.iter().filter(|c| !c.2 && c.1 == s.pid && s.portas.contains(&c.0)).count() }
    v
}

fn junta(mut v: Vec<Servico>) -> Vec<Servico> {
    for s in &mut v { s.portas.sort() }
    // Os mais antigos primeiro: são os que têm mais chance de estar esquecidos.
    v.sort_by_key(|s| (!s.meu, std::cmp::Reverse(s.segundos), s.portas[0]));
    v
}

/// Lê os dois lados fora da interface. Nunca liga o WSL.
pub fn le(s: &Saida) {
    let s = s.clone();
    std::thread::spawn(move || {
        let mut v = le_windows();
        let wsl = agora().map(|_| match le_wsl() { Some(w) => { v.extend(w); true } None => false });
        // Nos testes há cliques simulados: só entram os exemplos, para nenhum cair num serviço de verdade.
        if crate::som::SO.is_some() { v.retain(|s| format!("{s:?}").contains("exemplo")) }
        s.manda(Evento::Servicos(Lido { v: junta(v), wsl }));
    });
}

/// O nome do executável com as maiúsculas de verdade, como a lista de processos o mostra.
fn pelo_nome(exe: &str) -> String {
    crate::processos::Processos::default().le().into_iter().map(|g| g.exe).find(|e| e.eq_ignore_ascii_case(exe)).unwrap_or_else(|| exe.into())
}

/// Encerra um serviço, depois de conferir que o processo ainda é o mesmo.
fn para(x: &Servico) -> bool {
    match (&x.parar, x.lado) {
        (Parar::Nao | Parar::App(_), _) => false,
        (Parar::Unidade(u), _) => matches!(wsl_com(&["-u", "root", "--exec", "systemctl", "stop", u], b""), Some((0, _))),
        (Parar::Docker(n), _) => matches!(wsl_com(&["-u", "root", "--exec", "docker", "stop", "-t", "5", n], b""), Some((0, _))),
        (_, Lado::Wsl) => {
            let script = r#"v() { [ "$(cut -d')' -f2- /proc/$0/stat 2>/dev/null | cut -d' ' -f21)" = "$1" ]; }
v "$1" || exit 0; kill -TERM "$0"; for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do sleep 0.2; v "$1" || exit 0; done; kill -KILL "$0"; sleep 0.3; ! v "$1""#;
            x.nasceu > 0 && x.pid > 1 && matches!(wsl_com(&["-u", "root", "--exec", "sh", "-c", script, &x.pid.to_string(), &x.nasceu.to_string()], b""), Some((0, _)))
        }
        (_, Lado::Windows) => unsafe {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, x.pid).map(|h| Owned::new(h)) else { return false };
            if nascimento(*h) != x.nasceu { return true }
            TerminateProcess(*h, 1).is_ok() && WaitForSingleObject(*h, 3000) == WAIT_OBJECT_0
        },
    }
}

pub fn encerra(s: &Saida, x: Servico) {
    if let Parar::App(exe) = &x.parar { return crate::trabalho::encerra(s, crate::trabalho::Linha { nome: x.nome.clone(), exes: vec![pelo_nome(exe)], n: 1, mem: 0.0, cpu: 0.0, gpu: 0.0, protegido: false }) }
    let s = s.clone();
    std::thread::spawn(move || {
        let ok = para(&x);
        // Alguns têm um vigia que os abre de novo.
        std::thread::sleep(Duration::from_millis(600));
        s.manda(Evento::Aviso(if ok { format!("{} encerrado", x.nome) } else { format!("Não deu para encerrar {}", x.nome) }));
        le(&s);
    });
}

// ---- Esquecidos ----

/// De quanto em quanto tempo a ilha confere os serviços com a tela fechada.
pub const RONDA: Duration = Duration::from_secs(if crate::som::SO.is_some() { 1 } else { 600 });
/// Quantas rondas seguidas sem nenhuma conexão até avisar: três horas.
const RONDAS: u32 = 18;

#[derive(Default)]
pub struct Vigia { paradas: HashMap<Chave, u32>, avisados: HashSet<Chave> }
impl Vigia {
    /// Uma ronda. Devolve os que acabaram de completar três horas sem uso, uma vez só cada um.
    pub fn ronda<'a>(&mut self, v: &'a [Servico]) -> Vec<&'a Servico> {
        let vivos: HashSet<Chave> = v.iter().map(Servico::chave).collect();
        self.paradas.retain(|k, _| vivos.contains(k));
        self.avisados.retain(|k| vivos.contains(k));
        let mut r = Vec::new();
        // Banco de dados parado é normal.
        for s in v.iter().filter(|s| s.meu && !s.banco) {
            let n = self.paradas.entry(s.chave()).or_default();
            *n = if s.conexoes == 0 { *n + 1 } else { 0 };
            if *n >= RONDAS && self.avisados.insert(s.chave()) { r.push(s) }
        }
        r
    }
    /// A tela aberta também vê o uso, e zera a conta.
    pub fn usados(&mut self, v: &[Servico]) { for s in v.iter().filter(|s| s.conexoes > 0) { self.paradas.insert(s.chave(), 0); self.avisados.remove(&s.chave()); } }
    pub fn parado_ha(&self, s: &Servico) -> Option<Duration> { self.paradas.get(&s.chave()).filter(|n| **n >= 6).map(|n| RONDA * *n) }
}

/// "8 min", "3 h" ou "2 dias".
pub fn tempo(s: u64) -> String { match s { 0..=59 => "agora".into(), 60..=3599 => format!("{} min", s / 60), 3600..=172_799 => format!("{} h", s / 3600), _ => format!("{} dias", s / 86400) } }

#[cfg(test)]
mod testes {
    use super::*;
    fn a(s: &str) -> Vec<String> { palavras(s) }

    #[test]
    fn da_nome_ao_que_roda() {
        for (l, q) in [("node /home/x/p/loja/node_modules/.bin/vite --port 5173", "Vite"), ("next-server (v16.0)", "Next.js"), ("python3 -m http.server 8000", "Servidor de arquivos"), ("python manage.py runserver", "Django"), ("node dist/main.js", "main.js"), ("python3.12 app.py", "app.py"), ("\"C:\\Program Files\\nodejs\\node.exe\" \"C:\\p\\api\\server.js\"", "server.js"), ("/usr/bin/redis-server 127.0.0.1:6379", "Redis"), ("./meu-servidor", "meu-servidor"), ("", "")] { assert_eq!(que_e(&a(l)), q, "{l}") }
        assert_eq!(projeto("/home/x/p/loja", &[]), Some("loja".into()));
        assert_eq!(projeto("/home/x", &a("node /home/x/p/loja/node_modules/vite/bin/vite.js")), Some("loja".into()));
        assert_eq!(projeto("", &a("node \"C:\\meus projetos\\api\\server.js\"")), Some("api".into()));
        assert_eq!(projeto("", &a("node /home/x/p/api/dist/src/main.js")), Some("api".into()));
        for l in ["node server.js", "python3 /usr/bin/gunicorn app:app", "node /main.js"] { assert_eq!(projeto("", &a(l)), None, "{l}") }
    }
    #[test]
    fn da_nome_a_testes_e_compiladores() {
        for (l, q) in [
            ("node /home/x/p/loja/node_modules/.bin/jest --maxWorkers=6", "Jest"), ("node /home/x/p/loja/node_modules/jest-worker/build/workers/processChild.js", "Jest"),
            ("node (vitest 2)", "Vitest"), ("node /p/a/node_modules/vitest/dist/workers/forks.js", "Vitest"), ("node C:\\p\\a\\node_modules\\vitest\\vitest.mjs", "Vitest"),
            ("node /p/a/node_modules/.bin/playwright test", "Playwright"), ("node /p/a/node_modules/@playwright/test/cli.js test", "Playwright"), ("node /p/a/node_modules/playwright/lib/common/process.js", "Playwright"),
            ("node /p/a/node_modules/typescript/bin/tsc --watch", "TypeScript"), ("/p/a/node_modules/@esbuild/linux-x64/bin/esbuild --service=0.25", "esbuild"),
            ("/usr/bin/python3 -m pytest -x", "pytest"), ("/p/a/.venv/bin/python /p/a/.venv/bin/pytest", "pytest"),
            ("java -a -b -c -d -e -f -g -h -cp /x/gradle-launcher-8.5.jar org.gradle.launcher.daemon.bootstrap.GradleDaemon 8.5", "Gradle"), ("sh ./gradlew build", "Gradle"),
            // O que já tinha nome continua com ele.
            ("node /p/a/node_modules/vite/bin/vite.js", "Vite"), ("node /p/a/node_modules/tsx/dist/cli.mjs", "cli.mjs"),
        ] { assert_eq!(que_e(&a(l)), q, "{l}") }
    }

    #[test]
    fn o_gasto_no_wsl_tem_dono() {
        for (raiz, pasta, linha, d) in [
            ("/home/x/p/loja", "/home/x/p/loja/apps/api", "node dist/main.js", "loja"), ("", "/home/x/p/painel", "node a.js", "painel"),
            // A pasta pessoal pode ser um repositório, e não é um projeto.
            ("/home/x", "/home/x", "node /home/x/p/loja/node_modules/.bin/vite", "loja"),
            ("", "/home/x/.gradle/daemon/8.5", "java -cp /home/x/.gradle/lib/gradle.jar org.gradle.launcher.daemon.bootstrap.GradleDaemon 8.5", "Gradle"),
            ("", "/var/lib/postgresql/16/main", "/usr/lib/postgresql/16/bin/postgres -D /var/lib/postgresql/16/main", "PostgreSQL"),
            ("", "/tmp/claude-1000/algo/scratchpad", "node /tmp/a/b/teste.js", "teste.js"),
            ("", "/home/x", "/home/x/.antigravity-server/bin/language_server", "Antigravity"), ("", "/", "/usr/lib/systemd/systemd-journald", "systemd-journald"), ("", "", "", ""),
        ] { assert_eq!(dono(raiz, pasta, linha), d, "{pasta} {linha}") }

        let p = |t: &str| interpreta_peso(t).into_iter().map(|x| (x.0, x.1.round() as i32)).collect::<Vec<_>>();
        let n = |s: &str, v| (s.to_string(), v);
        assert_eq!(p("1000\n400\t/home/x/p/loja\t/home/x/p/loja/api\t\tnode a\n300\t\t/\tpainel\tpostgres: x\n200\t/home/x/p/loja\t/home/x/p/loja/web\t\tnode b\tc\n50\t\t/home/x/p/so\t\tsh\n"), [n("loja", 60), n("painel", 30)]);
        assert_eq!(p("100\n60\t\t/\t/banco\tredis-server\n29\t\t/home/x/p/loja\t\tnode a\n"), [n("banco", 60)], "o segundo não chega à metade");
        for t in ["", "0\ntotal", "sh: awk: not found\n", "100\n", "100\n19\t\t/home/x/p/loja\t\tnode a\n", "100\n90\tx\n", "100\n90\t\t\t\t\n"] { assert_eq!(p(t), [], "{t:?}") }
    }

    #[test]
    fn nao_culpa_o_que_nao_e_projeto() {
        // Aberto pelo Windows, o WSL começa na pasta de lá: "mais em c" ou o nome da pessoa não dizem nada.
        for pasta in ["/mnt/c", "/mnt/c/Users", "/mnt/c/Users/Fulano", "/mnt/c/WINDOWS/system32", "/mnt/c/Program Files/Algo"] { assert_eq!(dono("", pasta, "python3 conta.py"), "conta.py", "{pasta}") }
        assert_eq!(dono("", "/mnt/c/Users/Fulano/loja", "node a.js"), "loja");
        // Um pedaço do código escrito na linha de comando não é nome, e iria parar no disco.
        for (l, q) in [("python3 -c import os; x()", "python3"), ("node -e const senha='abc'", "node"), ("node --no-warnings --eval fetch('http://a/b')", "node"), ("python3 -u conta.py -c 3", "conta.py")] { assert_eq!(que_e(&a(l)), q, "{l}") }
    }

    /// Mede de verdade, só lendo, e mostra quanto demora. Os nomes não aparecem. Não roda sozinho.
    #[test]
    #[ignore]
    fn projetos_agora() {
        for (entre, prazo) in [("1", 5000), ("1", 5000), ("0.5", 2000), ("0.5", 2000)] {
            let t = std::time::Instant::now();
            let v = projetos(entre, Duration::from_millis(prazo));
            println!("PROJETOS com {entre} s em {:?}: {:?}", t.elapsed(), v.as_ref().map(|v| v.iter().map(|x| (x.0.chars().count(), x.1.round())).collect::<Vec<_>>()));
            assert!(v.is_some());
        }
    }
    #[test]
    fn separa_ferramentas_do_que_e_da_pessoa() {
        for f in ["node --import=file:///home/x/.gemini/antigravity/lib/a.js", "/home/x/.claude/remote/ccd-cli/2.1.358 --x", "claude --resume", "node /home/x/.vscode-server/bin/a.js", "npm exec forma-3d-mcp", "/home/x/.orca-remote/orcad/bin/orca-terminal-host --listen"] { assert!(de_ferramenta(f), "{f}") }
        for m in ["node /home/x/p/loja/.claude/worktrees/a1/node_modules/.bin/vite", "python -m http.server", "node dist/main.js", "/home/x/.nvm/versions/node/v22/bin/node server.js"] { assert!(!de_ferramenta(m), "{m}") }
    }

    const WSL: &str = "LISTEN 0 511 *:5173 *:* users:((\"node\",pid=100,fd=20))\nLISTEN 0 511 127.0.0.1:24678 0.0.0.0:* users:((\"node\",pid=100,fd=21))\nESTAB 0 0 127.0.0.1:5173 127.0.0.1:50000 users:((\"node\",pid=100,fd=22))\nLISTEN 0 5 0.0.0.0:8000 0.0.0.0:* users:((\"gunicorn\",pid=202,fd=5),(\"gunicorn\",pid=201,fd=5),(\"gunicorn\",pid=200,fd=5))\nLISTEN 0 5 127.0.0.53%lo:53 0.0.0.0:* users:((\"systemd-resolve\",pid=50,fd=5))\nLISTEN 0 5 0.0.0.0:5432 0.0.0.0:* users:((\"docker-proxy\",pid=300,fd=5))\nLISTEN 0 5 [::]:5432 [::]:* users:((\"docker-proxy\",pid=301,fd=5))\nLISTEN 0 5 127.0.0.1:39757 0.0.0.0:* users:((\"language_server\",pid=400,fd=5))\nLISTEN 0 5 127.0.0.1:9 0.0.0.0:*\n#ps\n    100      1   30000 node /home/x/p/loja/node_modules/.bin/vite\n    200     10     120 /usr/bin/python3 /usr/bin/gunicorn app:app\n    201    200     120 /usr/bin/python3 /usr/bin/gunicorn app:app\n    202    200     120 /usr/bin/python3 /usr/bin/gunicorn app:app\n     50      1   50000 /usr/lib/systemd/systemd-resolved\n    300      9     500 /usr/bin/docker-proxy -proto tcp -host-port 5432\n    301      9     500 /usr/bin/docker-proxy -proto tcp -host-port 5432\n    400      1    5000 /home/x/.antigravity-server/bin/language_server\n#pid\n100\t777\t/home/x/p/loja\t1\t0::/user.slice \n200\t888\t/home/x\t0\t0::/user.slice \n50\t5\t/\t0\t0::/system.slice/systemd-resolved.service \n300\t9\t/\t0\t0::/system.slice/docker.service \n400\t4\t/home/x\t0\t0::/user.slice \n#docker\nbanco-loja|postgres:17|0.0.0.0:5432->5432/tcp, [::]:5432->5432/tcp\n";
    #[test]
    fn le_a_resposta_do_wsl() {
        let v = junta(interpreta_wsl(WSL));
        let r: Vec<_> = v.iter().map(|s| (s.nome.as_str(), s.que.as_str(), s.portas.clone(), s.conexoes, s.claude, s.meu)).collect();
        assert_eq!(r[0], ("loja", "Vite", vec![5173, 24678], 1, true, true));
        assert_eq!((v[0].nasceu, &v[0].parar), (777, &Parar::Processo));
        assert_eq!(r[1], ("banco-loja", "Docker, postgres:17", vec![5432], 0, false, true));
        assert_eq!((v[1].banco, &v[1].parar), (true, &Parar::Docker("banco-loja".into())));
        assert_eq!((r[2].0, v[2].pid, r[2].2.clone(), r[2].5), ("Gunicorn", 200, vec![8000], true));
        assert!(v[3..].iter().all(|s| !s.meu) && v.len() == 5);
        assert_eq!([&v[3].parar, &v[4].parar], [&Parar::Unidade("systemd-resolved.service".into()), &Parar::Processo]);
        assert_eq!([v[0].cuidado(), v[3].cuidado()], ["", "É do sistema do WSL e volta quando ele reiniciar"]);
        assert_eq!([v[3].nome.as_str(), v[4].nome.as_str()], ["systemd-resolved", "Antigravity"]);
        assert!(interpreta_wsl("").is_empty());
    }
    #[test]
    fn busca_por_nome_porta_e_tipo() {
        let v = junta(interpreta_wsl(WSL));
        let acha = |b: &str| v.iter().filter(|s| s.combina(b)).map(|s| s.nome.as_str()).collect::<Vec<_>>();
        assert_eq!([acha("vite"), acha("LÓJA  vite"), acha("5173"), acha(":5432"), acha("docker"), acha("claude")], [vec!["loja"], vec!["loja"], vec!["loja"], vec!["banco-loja"], vec!["banco-loja"], vec!["loja"]]);
        assert_eq!((acha("loja"), acha("wsl").len(), acha("").len(), acha("steam").len()), (vec!["loja", "banco-loja"], 5, 5, 0));
    }
    #[test]
    fn avisa_uma_vez_do_esquecido() {
        let mut v = junta(interpreta_wsl(WSL));
        v[0].conexoes = 0;
        let mut g = Vigia::default();
        for _ in 1..RONDAS { assert!(g.ronda(&v).is_empty()) }
        assert_eq!(g.ronda(&v).iter().map(|s| s.nome.as_str()).collect::<Vec<_>>(), ["loja", "Gunicorn"], "o banco fica de fora");
        assert!(g.ronda(&v).is_empty());
        assert_eq!(g.parado_ha(&v[0]), Some(RONDA * 19));
        v[0].conexoes = 1;
        g.usados(&v);
        assert_eq!(g.parado_ha(&v[0]), None);
        v[0].conexoes = 0;
        for _ in 1..RONDAS { assert!(g.ronda(&v).is_empty()) }
        assert_eq!(g.ronda(&v).len(), 1, "usou e parou de novo: avisa outra vez");
        assert_eq!([tempo(5), tempo(480), tempo(7300), tempo(200_000)], ["agora", "8 min", "2 h", "2 dias"]);
    }
    /// Mostra o que há neste PC. Só lê.
    #[test]
    #[ignore]
    fn lista_agora() {
        let t = std::time::Instant::now();
        let w = le_windows();
        let tw = t.elapsed();
        let l = le_wsl();
        println!("SERVICOS windows em {tw:?}, wsl em {:?} ({})", t.elapsed() - tw, l.is_some());
        for s in junta(w.into_iter().chain(l.unwrap_or_default()).collect()) { println!("SERVICO {:?} meu={} {:?} {} | {} | {} | con={} claude={} rede={} {:?}", s.lado, s.meu, s.portas, s.nome, s.que, tempo(s.segundos), s.conexoes, s.claude, s.rede, s.parar) }
    }
}
