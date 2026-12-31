//! PC Island: uma ilha no topo da tela com o uso do PC. Abre ao passar o mouse.
#![windows_subsystem = "windows"]
mod abas;
mod acordado;
mod atalhos;
mod atualiza;
mod avisos;
mod brilho;
mod claude;
mod config;
mod desenho;
mod disco;
mod foco;
mod guarda;
mod inicio;
mod jogo;
mod json;
mod leitura;
mod limites;
mod midia;
mod monitor;
mod picos;
mod posicao;
mod processos;
mod recua;
mod sensores;
mod servicos;
mod som;
mod tema;
mod trabalho;

use config::{Config, Traco};
use desenho::{Acao, Campo, Desenho, Qual, FOLGA, LARG};
use leitura::{Gpu, Totais};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};
use som::{Alvo, Volume};
use trabalho::*;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use posicao::Tela;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetTickCount};
use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HEAP_FLAGS};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const HIST: usize = 40;
/// O nome da janela. A ilha de teste usa outro, para conviver com a de verdade.
pub const CLASSE: &str = if som::SO.is_some() { "PCIslandTeste" } else { "PCIsland" };
/// Um recado do Claude Code esperando na fila, e o pedido de foto dos testes.
const WM_RECADO: u32 = WM_APP + 2;
/// O programa foi aberto de novo: mostra onde a ilha está.
const WM_AQUI: u32 = WM_APP + 3;
const WM_FOTO: u32 = WM_APP + 9;
const T_LEITURA: usize = 1;
const T_ABRE: usize = 2;
const T_FECHA: usize = 3;
const T_ALERTA: usize = 4;
const T_AVISO: usize = 5;
const T_FORA: usize = 6;
const T_ABA: usize = 7;
const T_RECUA: usize = 8;
const T_SHIFT: usize = 9;
const T_PLACAS: usize = 20;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Vista { Repouso, Alerta, Aberta, Som, Foco, Claude, Servicos, Editor, Mostrar, Programar, Tema, Guia }
impl Vista { pub fn grande(self) -> bool { !matches!(self, Vista::Repouso | Vista::Alerta) } }
/// As abas do topo, na ordem em que aparecem. Tela nova: uma `Vista`, o desenho dela e uma linha aqui.
pub const TELAS: &[(Vista, &str)] = &[(Vista::Aberta, "Uso"), (Vista::Som, "Som"), (Vista::Foco, "Foco"), (Vista::Claude, "Claude"), (Vista::Servicos, "Serviços")];
/// Estas duas abas só existem para quem as ligou na engrenagem.
static COM_CLAUDE: AtomicBool = AtomicBool::new(false);
static COM_SERVICOS: AtomicBool = AtomicBool::new(false);
/// As abas da engrenagem.
pub const AJUSTES: &[(Vista, &str)] = &[(Vista::Editor, "Geral"), (Vista::Mostrar, "Mostrar"), (Vista::Programar, "Programar"), (Vista::Tema, "Aparência")];
/// As abas que aparecem numa vista; vazio se ela não tem nenhuma.
pub fn faixa(v: Vista) -> Vec<(Vista, &'static str)> {
    let ha = |t: &&(Vista, &str)| match t.0 { Vista::Claude => COM_CLAUDE.load(Relaxed), Vista::Servicos => COM_SERVICOS.load(Relaxed), _ => true };
    [TELAS, AJUSTES].into_iter().find(|f| f.iter().any(|t| t.0 == v)).unwrap_or(&[]).iter().filter(ha).copied().collect()
}
pub enum Wsl { Lendo, Ligado(f32), Parado, Ocupado(&'static str) }
const PARANDO: &str = "Parando o WSL…";
/// Em que pé está a busca por uma versão nova.
pub enum Versao { Nada, Procurando, Nova(atualiza::Nova), Baixando(atualiza::Nova) }
pub struct Item { pub chave: String, pub nome: String, pub curto: String }

/// Uma linha da lista de volumes: um app ou uma aba.
pub struct LinhaSom { pub nome: String, pub vol: Volume, pub alvo: Alvo, pub recuo: bool, pub tocando: bool }

/// Mudança de tamanho; com `troca`, o conteúdo novo também aparece aos poucos.
pub struct Anim { de: (f32, f32), ini: Instant, pub troca: bool }
impl Anim {
    const DUR: f32 = 0.24;
    pub fn t(&self) -> f32 { (self.ini.elapsed().as_secs_f32() / Self::DUR).min(1.0) }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum TipoAlerta { #[default] Recurso, Memoria, Abas, Liberou, Lembrete(usize), FimFoco, FimPausa, Mic, Claude(u32), Versao, Atualizada, Servico, Limite,
    /// `true` se o Windows acabou de tirar a placa por falha: este não espera a vez, nem num jogo.
    Placa(bool),
    /// O navegador ainda roda uma extensão que não sabe descansar abas sem perder nada.
    Extensao,
    /// O disco está quase cheio.
    Disco,
    /// O PC caiu ou reiniciou com sessões do Claude no meio do trabalho.
    Queda,
    /// Onde a ilha está, para quem abriu o programa e não a viu.
    Aqui,
    /// O fim de algo que a pessoa pediu numa tela que ela já fechou.
    Resultado }
impl TipoAlerta {
    /// Quanto o aviso fica na tela, em milissegundos. `None`: até a pessoa responder.
    fn dura(self) -> Option<u32> {
        Some(match self { Self::Recurso => 6000, Self::Mic => 1800, Self::Abas | Self::Liberou | Self::Atualizada | Self::Resultado | Self::Aqui => 5000, Self::Claude(_) => 8000, Self::Placa(_) => return None, _ => 12000 })
    }
    /// Avisa uma vez só: sem ninguém no PC, espera a pessoa voltar. O do processador ou o do microfone já não valeriam.
    fn espera(self) -> bool { matches!(self, Self::Lembrete(_) | Self::FimFoco | Self::FimPausa | Self::Claude(_) | Self::Servico | Self::Limite | Self::Versao | Self::Atualizada | Self::Extensao | Self::Disco | Self::Queda) }
}
/// O aviso que faz a ilha crescer sozinha.
#[derive(Default)]
pub struct Alerta { pub titulo: String, pub texto: String, pub tipo: TipoAlerta }
impl Alerta {
    /// Da direita para a esquerda; o primeiro é o principal.
    pub fn botoes(&self) -> Vec<(&'static str, Acao, bool)> {
        match self.tipo {
            TipoAlerta::Recurso => vec![("Ver", Acao::Ver, true)],
            TipoAlerta::Memoria => vec![("Liberar", Acao::Libera, true), ("Ver", Acao::Ver, false)],
            TipoAlerta::Abas | TipoAlerta::Liberou | TipoAlerta::Resultado => vec![],
            TipoAlerta::Lembrete(_) => vec![("Ok", Acao::AvisoOk, true), ("Adiar 5 min", Acao::AvisoAdia, false)],
            TipoAlerta::Mic | TipoAlerta::Atualizada | TipoAlerta::Aqui => vec![],
            TipoAlerta::Disco => vec![("Ver", Acao::Ver, true), ("Ok", Acao::AvisoOk, false)],
            TipoAlerta::Queda => vec![("Ver", Acao::Aba(Vista::Claude), true), ("Ok", Acao::AvisoOk, false)],
            TipoAlerta::Claude(n) => vec![("Abrir", Acao::ClaudeVai(n), true)],
            TipoAlerta::Placa(_) => vec![("Ok", Acao::AvisoOk, true)],
            TipoAlerta::Extensao => vec![("Ver", Acao::Aba(Vista::Som), true), ("Depois", Acao::AvisoOk, false)],
            TipoAlerta::Limite => vec![("Ver", Acao::Aba(Vista::Claude), true), ("Ok", Acao::AvisoOk, false)],
            TipoAlerta::Servico => vec![("Ver", Acao::Aba(Vista::Servicos), true), ("Ok", Acao::AvisoOk, false)],
            TipoAlerta::Versao => vec![("Atualizar", Acao::Atualiza, true), ("Depois", Acao::AvisoOk, false)],
            TipoAlerta::FimFoco => vec![("Ok", Acao::AvisoOk, true)],
            TipoAlerta::FimPausa => vec![("Começar", Acao::AvisoComeca, true), ("Depois", Acao::AvisoOk, false)],
        }
    }
}

/// Um "Liberar memória" em andamento: a memória usada no começo e o que cada parte já respondeu. `outros` são os programas
/// recolhidos e se o WSL devolveu cache, com `None` se ele nem respondeu.
pub struct Libera { ini: Instant, antes: f32, abas: Option<usize>, outros: Option<(usize, Option<bool>)>, para_jogo: bool }
/// Abas paradas há mais que isso descansam quando a pessoa pede memória na hora.
const ABAS_JA: u32 = 10;

/// Guia da extensão: navegadores deste PC, o escolhido e os passos já clicados.
#[derive(Default)]
pub struct Guia { pub navs: Vec<abas::Navegador>, pub qual: usize, pub feito: [bool; 2] }

#[derive(Default)]
struct Vigia { seguidas: u32, avisado: bool, ultimo: Option<Instant>,
    /// O número que fez avisar: até o culpado aparecer, o de agora já pode ter baixado.
    valor: f32 }

pub struct App {
    des: Desenho, cfg: Config, itens: Vec<Item>, i_apps: usize,
    vista: Vista, anim: Option<Anim>, animar: bool, oculta: bool, fixa: bool, inicio: bool,
    tela: Tela, pressionou: Option<POINT>, arrasta: bool,
    tot: Totais, gpus: Vec<Gpu>, hist: Vec<VecDeque<f32>>, vez: u32, ultima: String, apara: bool,
    rec: usize, linhas: Vec<Linha>, procs: usize, lendo: bool, aviso: String,
    conf: Option<usize>, conf_wsl: bool, wsl: Wsl, distro: Option<String>,
    alerta: Alerta, fila: Vec<Alerta>, pomo: foco::Pomodoro, contas: Vec<foco::Conta>, ultimo_tique: Instant,
    /// Lembrete em edição; `digitando` enquanto o teclado está com a ilha, e a janela que o tinha antes.
    edita: Option<usize>, digitando: bool, antes: HWND,
    vigia: [Vigia; 2],
    zonas: Vec<(windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F, Acao)>,
    mouse: Option<(f32, f32)>, apertou: Option<Acao>, sob: Option<usize>,
    som: som::Estado, som_lendo: bool, linhas_som: Vec<LinhaSom>, rola: usize, escolhe: Option<bool>, guia: Guia, ultima_vista: Vista,
    /// Aba sob o cursor, e o ponto da tela onde ele estava ao abrir (enquanto não andar pela faixa, nada troca).
    aba_sob: Option<Vista>, aba_ini: Option<i32>, aba_livre: bool,
    uso: sensores::Uso, mic_mudo: bool, mic_avisa: bool, rede: sensores::Rede, taxa: (f32, f32), bateria: Option<sensores::Bateria>,
    midia: Option<midia::Faixa>, pede_midia: Sender<midia::Pedido>, descansando: bool, contou: Option<Instant>, libera: Option<Libera>,
    /// Desde quando a memória está cheia para o descanso automático, e quando ele rodou pela última vez.
    cheia_ha: u32, auto_em: Option<Instant>, auto_espera: bool,
    /// Atalho que está sendo gravado, e quais o Windows recusou.
    grava: Option<i32>, atalho_ruim: [bool; 3],
    /// Serviços abertos: a última leitura, quando foi pedida e se ainda não voltou; os esquecidos; o que está para ser
    /// encerrado; e se os que não são da pessoa também aparecem.
    servicos: servicos::Lido, serv_em: Option<Instant>, serv_lendo: bool, serv_ronda: Instant, vigia_serv: servicos::Vigia, conf_serv: Option<servicos::Chave>, serv_todos: bool, rola_serv: usize, busca: String,
    /// Limites do Claude, e quando foram pedidos.
    limites: Vec<limites::Conta>, lim_em: Option<Instant>, lim_pergunta: Option<Instant>, entrando: Option<String>, vigia_lim: limites::Vigia, picos: picos::Picos, ver_picos: bool, rola_picos: usize, conf_video: bool, acordado: acordado::Acordado,
    claude: claude::Sessoes, versao: Versao, procura_em: Instant,
    /// A janela em uso; o último jogo visto, e há quantas leituras ele saiu da frente.
    frente: jogo::Frente, jogo_pid: u32, fora_do_jogo: u32,
    pede_som: Sender<som::Pedido>, abas: abas::Abas,
    pede: Sender<Pedido>, chega: Receiver<Evento>, saida: Saida,
    /// Quando o aviso da tela apareceu, na conta de tempo do Windows; e se ele espera alguém voltar ao PC.
    alerta_em: u32, espera: avisos::Espera,
    /// Quando apareceu a última pergunta de confirmação.
    perguntou: Option<Instant>,
    /// Quando apagar o executável da versão anterior.
    limpa_em: Option<Instant>,
    /// Limites do Claude: quando saiu a leitura que ainda não voltou, e a última pergunta que o WSL deixou sem resposta.
    lim_lendo: Option<Instant>, lim_wsl: Option<Instant>,
    /// Quanto o WSL usa do processador, na lista por processador.
    wsl_cpu: Option<f32>,
    placas: leitura::Ronda, avisos_placa: monitor::Avisos,
    /// Já pediu para recarregar a extensão? Uma vez basta: a tela Som continua dizendo.
    pediu_ext: bool,
    /// Até quando a pessoa pediu a tela acesa.
    tela_ate: Option<acordado::Prazo>,
    disco: disco::Disco,
    brilho: brilho::Brilho,
    recua: recua::Recua, shift: recua::DuasVezes,
    guarda: guarda::Guarda,
}
thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

/// Número com vírgula, como se escreve em português.
pub fn num(v: f32, casas: usize) -> String { format!("{v:.casas$}").replace('.', ",") }

/// Há um jogo ou vídeo em tela cheia no monitor da ilha?
fn tela_cheia(m: &RECT) -> bool {
    unsafe {
        let h = GetForegroundWindow();
        if h.is_invalid() || h == GetShellWindow() { return false }
        let mut c = [0u16; 32];
        let n = GetClassNameW(h, &mut c) as usize;
        if ["WorkerW", "Progman", "XamlExplorerHostIslandWindow"].contains(&String::from_utf16_lossy(&c[..n]).as_str()) { return false }
        // Uma janela só maximizada também pode cobrir o monitor quando a barra de tarefas se esconde.
        if IsZoomed(h).as_bool() && GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0 { return false }
        let mut r = RECT::default();
        GetWindowRect(h, &mut r).is_ok() && r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom
    }
}

/// O que liga a ilha a quem trabalha fora da interface.
struct Fora { pede: Sender<Pedido>, chega: Receiver<Evento>, saida: Saida, pede_som: Sender<som::Pedido>, pede_midia: Sender<midia::Pedido>, abas: abas::Abas }

impl App {
    /// A ilha fechada, sem nada para dizer ainda. `itens` vem com quantos deles são medidores.
    fn nova(cfg: Config, (itens, i_apps): (Vec<Item>, usize), gpus: Vec<Gpu>, distro: Option<String>, bateria: Option<sensores::Bateria>, f: Fora) -> Result<Self> {
        let tela = posicao::acha(&cfg.pos).no_tamanho(cfg.tamanho);
        let pomo = foco::Pomodoro::novo(cfg.foco);
        let Fora { pede, chega, saida, pede_som, pede_midia, abas } = f;
        Ok(App {
            des: Desenho::novo(tela.esc)?, cfg, hist: vec![VecDeque::with_capacity(HIST); i_apps], itens, i_apps,
            vista: Vista::Repouso, anim: None, animar: false, oculta: false, fixa: false, inicio: false,
            tela, pressionou: None, arrasta: false,
            tot: Totais::default(), gpus, vez: 0, ultima: String::new(), apara: false,
            rec: 1, linhas: Vec::new(), procs: 0, lendo: false, aviso: String::new(),
            conf: None, conf_wsl: false, wsl: Wsl::Lendo, distro,
            alerta: Default::default(), fila: Vec::new(), pomo,
            servicos: Default::default(), serv_em: None, serv_lendo: false, serv_ronda: Instant::now() + servicos::RONDA.min(Duration::from_secs(90)), vigia_serv: Default::default(), conf_serv: None, serv_todos: false, rola_serv: 0, busca: String::new(),
            limites: Vec::new(), lim_em: None, lim_pergunta: None, entrando: None, vigia_lim: Default::default(), picos: picos::Picos::le(), ver_picos: false, rola_picos: 0, conf_video: false, acordado: Default::default(),
            claude: Default::default(), versao: Versao::Nada, procura_em: Instant::now() + Duration::from_secs(60), frente: Default::default(), jogo_pid: 0, fora_do_jogo: 99, contas: Vec::new(), ultimo_tique: Instant::now(), edita: None, digitando: false, antes: HWND::default(),
            vigia: Default::default(),
            zonas: Vec::new(), mouse: None, apertou: None, sob: None, pede, chega, saida,
            som: Default::default(), som_lendo: false, linhas_som: Vec::new(), rola: 0, escolhe: None, guia: Guia::default(), ultima_vista: Vista::Aberta, aba_sob: None, aba_ini: None, aba_livre: false, pede_som, abas,
            uso: Default::default(), mic_mudo: false, mic_avisa: false, rede: Default::default(), taxa: (0.0, 0.0), bateria, midia: None, pede_midia, descansando: false, contou: None, libera: None, cheia_ha: 0, auto_em: None, auto_espera: false, grava: None, atalho_ruim: [false; 3],
            alerta_em: 0, espera: Default::default(),
            perguntou: None,
            limpa_em: None,
            lim_lendo: None, lim_wsl: None,
            wsl_cpu: None,
            placas: Default::default(), avisos_placa: Default::default(),
            pediu_ext: false,
            tela_ate: None,
            disco: Default::default(),
            brilho: Default::default(),
            recua: Default::default(), shift: Default::default(),
            guarda: Default::default(),
        })
    }

    fn mostra(&self, aberta: bool, i: usize) -> bool {
        let Some(it) = self.itens.get(i) else { return false };
        if aberta { &self.cfg.aberta } else { &self.cfg.repouso }.contains(&it.chave)
    }
    /// O item existe neste PC e está marcado?
    fn tem(&self, chave: &str, aberta: bool) -> bool { self.itens.iter().position(|i| i.chave == chave).is_some_and(|i| self.mostra(aberta, i)) }
    /// Cada estado precisa de pelo menos um item que esteja sempre lá, então o último deles fica travado.
    fn ultimo(&self, aberta: bool, i: usize) -> bool {
        config::ultimo(if aberta { &self.cfg.aberta } else { &self.cfg.repouso }, &self.itens, aberta, i)
    }
    /// Aparece agora? Diferente de estar marcado: uma placa que não responde some, e no lugar de nada entra a CPU.
    fn a_vista(&self, aberta: bool, i: usize) -> bool {
        let responde = |i: usize| i < 2 || i >= self.i_apps || self.gpus.get(i - 2).is_some_and(|g| g.viva);
        config::a_vista(if aberta { &self.cfg.aberta } else { &self.cfg.repouso }, &self.itens, aberta, i, responde)
    }
    pub fn tem_wsl(&self) -> bool { self.distro.is_some() }
    fn wsl_gb(&self) -> Option<f32> { if let Wsl::Ligado(g) = self.wsl { Some(g) } else { None } }
    fn valor(&self, i: usize) -> f32 { match i { 0 => self.tot.cpu, 1 => self.tot.mem, i => self.gpus.get(i - 2).map_or(0.0, |g| g.uso) } }
    fn por(&self) -> Por { match self.rec { 0 => Por::Cpu, 1 => Por::Mem, i => self.gpus.get(i - 2).map_or(Por::Mem, |g| Por::Gpu(g.luid)) } }

    fn tam_agora(&self) -> (f32, f32) {
        let para = self.tam(self.vista);
        let Some(a) = &self.anim else { return para };
        let f = 1.0 - (1.0 - a.t()).powi(4);
        (a.de.0 + (para.0 - a.de.0) * f, a.de.1 + (para.1 - a.de.1) * f)
    }

    pub fn tem_claude(&self) -> bool { !self.cfg.claude.is_empty() }
    fn jogando(&self) -> bool { self.cfg.jogo && self.jogo_pid != 0 && self.fora_do_jogo < 8 }

    /// Olha o que está na frente: um jogo que acabou de abrir ganha memória, e o app do Claude conta como avisos vistos.
    fn olha_a_frente(&mut self) {
        if !self.cfg.jogo && !self.tem_claude() { return }
        self.frente.olha(self.tem_claude());
        self.fora_do_jogo = if self.frente.jogo { 0 } else { self.fora_do_jogo.saturating_add(1) };
        if self.cfg.jogo && self.frente.jogo && self.frente.pid() != self.jogo_pid {
            self.jogo_pid = self.frente.pid();
            // Com folga, mexer nos outros programas só os deixaria lentos à toa.
            if self.tot.mem >= 60.0 { self.comeca_libera(true) }
        }
        self.claude.olha(&self.frente);
        // O aviso guardado de uma sessão já vista, ali ou por um clique, não tem mais o que dizer.
        self.fila.retain(|a| !matches!(a.tipo, TipoAlerta::Claude(n) if self.claude.acha(n).is_none_or(|s| !s.novo)));
        if !self.claude.alguma_caiu() { self.fila.retain(|a| a.tipo != TipoAlerta::Queda) }
    }

    /// A aba Claude existe se os avisos ou os limites estiverem ligados.
    fn aba_claude(&mut self) {
        let tem = self.tem_claude() || self.cfg.limites;
        COM_CLAUDE.store(tem, Relaxed);
        if !tem && self.ultima_vista == Vista::Claude { self.ultima_vista = Vista::Aberta }
    }
    /// Lembra os picos de processador e memória, e pede para medir os programas enquanto um acontece.
    fn olha_os_picos(&mut self) {
        if !self.cfg.picos { return }
        match self.picos.tique(self.tot.cpu, self.tot.mem, limites::hoje()) {
            picos::Passo::Amostra => { let _ = self.pede.send(Pedido::Picos); }
            picos::Passo::Solta => { let _ = self.pede.send(Pedido::SoltaPicos); }
            picos::Passo::Nada => {}
        }
        if let Some(t) = self.picos.quer_dentro() { let _ = self.pede.send(Pedido::Projetos(if t == picos::Tipo::Cpu { Por::Cpu } else { Por::Mem })); }
        self.grava_picos();
    }
    /// O que pesava no WSL, para o pico que está acontecendo.
    fn dentro_do_wsl(&mut self, por: Por, v: Vec<(String, f32)>) { self.picos.chegou_dentro(if por == Por::Mem { picos::Tipo::Memoria } else { picos::Tipo::Cpu }, v) }
    fn grava_picos(&mut self) { if let Some(t) = self.picos.a_gravar() { let _ = self.pede.send(Pedido::GravaPicos(t)); } }

    /// Guarda as sessões do Claude no disco, quando alguma mudou.
    fn guarda_sessoes(&mut self) {
        self.claude.vence(limites::hoje());
        if !std::mem::take(&mut self.claude.mudou) { return }
        if let Some(t) = self.guarda.a_gravar(self.claude.guarda(), limites::hoje()) { let _ = self.pede.send(Pedido::GravaSessoes(t)); }
    }
    /// O que fica no disco quando a ilha fecha.
    fn fecha(&mut self) {
        // Um pico em andamento também fica guardado.
        self.picos.encerra();
        if let Some(t) = self.picos.a_gravar() { picos::grava(&t) }
        guarda::grava(&guarda::tudo(self.pomo.guarda(Instant::now()), &self.claude.guarda(), limites::hoje()), true);
    }
    /// Continua de onde a ilha parou, com o que ela deixou no disco. `entrou` é a hora em que a pessoa entrou no Windows: se
    /// foi depois da gravação, o PC reiniciou.
    fn continua(&mut self, t: &str, entrou: Option<i64>, hoje: i64) {
        let (guarda, lido) = guarda::separa(t, hoje);
        self.guarda = guarda;
        if let Some(l) = lido {
            let agora = Instant::now();
            if let Some(p) = l.pomodoro.and_then(|(p, ha)| foco::Pomodoro::volta(p, Duration::from_secs(ha), agora)) { self.pomo = p }
            let reiniciou = entrou.filter(|e| *e > l.gravado);
            let (sessoes, paradas) = if self.tem_claude() { claude::Sessoes::volta(&l.sessoes, l.gravado, reiniciou, agora, hoje) } else { Default::default() };
            self.claude = sessoes;
            if let Some(r) = reiniciou.filter(|_| paradas > 0) { self.fila.push(Alerta { titulo: guarda::titulo(r, hoje, limites::fuso()), texto: guarda::texto(paradas), tipo: TipoAlerta::Queda }) }
        }
        // O que venceu, o pomodoro já devolvido e o aviso que já vai sair não podem voltar na próxima vez.
        self.claude.mudou = true;
        self.guarda_sessoes();
    }

    /// Avisa do limite que encheu ou renovou. Também sem leitura nova: é a hora que passa que renova.
    fn vigia_limites(&mut self) {
        if !self.cfg.limites || !self.cfg.limite_avisa { return }
        for r in self.vigia_lim.ve(&self.limites) { self.fila.push(Alerta { titulo: claude::corta(&r.titulo, 44), texto: claude::corta(&r.texto, 60), tipo: TipoAlerta::Limite }) }
    }
    /// Quem diz se o PC tem bateria é a lista de itens, feita ao abrir: uma leitura que o Windows não soube responder não
    /// pode ser a última, ou a tela ligada nunca mais saberia que a carga acabou.
    fn le_bateria(&mut self) { if self.itens.iter().any(|i| i.chave == "bateria") { self.bateria = sensores::bateria() } }
    /// Pouca bateria e fora da tomada: nada segura o PC nem a tela.
    fn bateria_no_fim(&self) -> bool { self.bateria.is_some_and(|b| b.pct <= 15 && !b.carregando) }
    /// Dois motivos, cada um com o seu fim: com uma sessão do Claude trabalhando, o PC não dorme; no prazo que a pessoa
    /// pediu, a tela também não apaga.
    fn motivos(&self) -> (bool, bool) { (self.cfg.acordado && !self.bateria_no_fim() && self.claude.trabalhando() > 0, self.tela_ate.is_some()) }
    fn segura_acordado(&mut self, hwnd: HWND) {
        if self.tela_ate.is_some_and(|p| p.acabou(Instant::now())) { self.tela_ate = None }
        if self.bateria_no_fim() && self.tela_ate.take().is_some() { self.avisa(hwnd, format!("{TELA_APAGA}: bateria em {}%", self.bateria.map_or(15, |b| b.pct))) }
        let (pc, tela) = self.motivos();
        if cfg!(test) || som::SO.is_some() { return }
        self.acordado.ajusta(pc, tela);
    }
    /// A linha da tela Foco sobre a tela ligada.
    fn frase_tela(&self) -> String {
        let na_bateria = self.bateria.is_some_and(|b| !b.carregando);
        match self.tela_ate {
            Some(p) if na_bateria => format!("Até {}. Na bateria, o Windows pode apagar antes", p.hora()),
            Some(p) => format!("Tela ligada até {}", p.hora()),
            None if self.bateria_no_fim() => "Carregue a bateria para manter a tela ligada".into(),
            None => "Manter a tela ligada".into(),
        }
    }
    /// Só lê o que alguém está vendo. Perguntar abre o Claude Code por um ou dois segundos, então é de vez em quando.
    fn le_limites(&mut self) {
        let aba = self.vista == Vista::Claude;
        if !self.cfg.limites || self.oculta || self.jogando() || !aba && !self.tem("limites", false) && !self.cfg.limite_avisa { return }
        let ha = |t: Option<Instant>| t.map(|t| t.elapsed().as_secs());
        let Some(l) = limites::o_que_ler(aba, ha(self.lim_lendo), ha(self.lim_wsl), ha(self.lim_pergunta), ha(self.lim_em)) else { return };
        self.lim_em = Some(Instant::now());
        self.lim_lendo = self.lim_em;
        if l == limites::Leitura::Tudo { self.lim_pergunta = self.lim_em }
        limites::le_tudo(&self.saida, l);
    }
    fn chegaram_limites(&mut self, l: limites::Lido) {
        self.lim_lendo = None;
        if !self.cfg.limites { return }
        if l.perguntou { self.lim_wsl = l.wsl.is_none().then(Instant::now) }
        let mut ordem = self.cfg.contas.clone();
        self.muda_tamanho(|a| a.limites = limites::junta(std::mem::take(&mut a.limites), l, &mut ordem));
        // Nos testes as contas são de mentira: não vão para as preferências por conta própria.
        if ordem != self.cfg.contas { self.cfg.contas = ordem; if som::SO.is_none() { self.cfg.salva() } }
        self.vigia_limites();
    }

    /// Um recado do Claude Code.
    fn recado(&mut self, hwnd: HWND, r: &str) {
        if !self.tem_claude() || claude::cai_com_o_pc(r, unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0) { return }
        let mut efeito = claude::Efeito::Nada;
        self.frente.olha(true);
        self.muda_tamanho(|a| { efeito = a.claude.chega(r); a.claude.repara(&a.frente) });
        if efeito == claude::Efeito::Nada { return }
        // Qualquer novidade de uma sessão aposenta o aviso anterior dela.
        let vale = |a: &Alerta, s: &claude::Sessoes| !matches!(a.tipo, TipoAlerta::Claude(n) if s.acha(n).is_none_or(|s| !s.novo)) && (a.tipo != TipoAlerta::Queda || s.alguma_caiu());
        self.fila.retain(|a| vale(a, &self.claude));
        if let claude::Efeito::Avisa(n) = efeito {
            self.fila.retain(|a| a.tipo != TipoAlerta::Claude(n));
            // Com ela à vista, basta o número na pílula: a pessoa já está vendo.
            let novo = self.claude.acha(n).filter(|_| self.claude.a_vista(&self.frente) != Some(n)).map(|s| {
                let titulo = match s.estado { claude::Estado::Espera => format!("{} espera você", s.nome), claude::Estado::Erro => format!("{} parou", s.nome), _ => format!("{} terminou", s.nome) };
                let texto = if s.estado == claude::Estado::Fim && !s.titulo.is_empty() { &s.titulo } else { &s.texto };
                Alerta { titulo: claude::corta(&titulo, 40), texto: claude::corta(texto, 52), tipo: TipoAlerta::Claude(n) }
            });
            let na_tela = self.vista == Vista::Alerta && self.alerta.tipo == TipoAlerta::Claude(n);
            match novo { Some(a) if na_tela => self.troca_aviso(hwnd, a), Some(a) => self.fila.push(a), None if na_tela => self.vai(hwnd, Vista::Repouso), None => {} }
        }
        if self.vista == Vista::Alerta && !vale(&self.alerta, &self.claude) { self.vai(hwnd, Vista::Repouso) }
        self.redesenha(hwnd);
    }

    /// Com a tela aberta, lê a cada poucos segundos; fechada, só faz a ronda dos esquecidos.
    fn le_servicos(&mut self) {
        if !self.cfg.servicos || self.serv_lendo && self.serv_em.is_some_and(|t| t.elapsed().as_secs() < 40) { return }
        let ronda = Instant::now() >= self.serv_ronda;
        if !ronda && (self.vista != Vista::Servicos || self.serv_em.is_some_and(|t| t.elapsed().as_secs() < 4)) { return }
        self.serv_em = Some(Instant::now());
        self.serv_lendo = true;
        servicos::le(&self.saida);
    }
    fn chegaram_servicos(&mut self, l: servicos::Lido) {
        self.serv_lendo = false;
        if Instant::now() >= self.serv_ronda {
            self.serv_ronda = Instant::now() + servicos::RONDA;
            let novos = self.vigia_serv.ronda(&l.v);
            if let Some(s) = novos.first() {
                let titulo = if novos.len() == 1 { format!("{} esquecido?", s.nome) } else { format!("{} serviços esquecidos?", novos.len()) };
                self.fila.retain(|a| a.tipo != TipoAlerta::Servico);
                self.fila.push(Alerta { titulo: claude::corta(&titulo, 40), texto: format!("Porta {}, sem uso há 3 h", s.portas[0]), tipo: TipoAlerta::Servico });
            }
        }
        self.vigia_serv.usados(&l.v);
        self.muda_tamanho(|a| {
            a.servicos = l;
            if !a.servicos.v.iter().any(|s| Some(s.chave()) == a.conf_serv) { a.conf_serv = None }
            a.rola_serv = a.rola_serv.min(a.servicos_a_vista().len().saturating_sub(desenho::SERV_MAX));
        });
    }
    /// Os da pessoa e, se ela pediu, os outros. A busca procura em todos.
    pub fn servicos_a_vista(&self) -> Vec<&servicos::Servico> {
        let busca = self.busca.trim();
        self.servicos.v.iter().filter(|s| if busca.is_empty() { s.meu || self.serv_todos } else { s.combina(busca) }).collect()
    }
    fn fim_busca(&mut self) {
        self.busca.clear();
        if std::mem::take(&mut self.digitando) { self.devolve_teclado() }
    }

    fn procura_versao(&mut self) {
        if !self.cfg.versoes || som::SO.is_some() || self.jogando() || Instant::now() < self.procura_em || !matches!(self.versao, Versao::Nada) { return }
        self.procura_em = Instant::now() + Duration::from_secs(24 * 3600);
        atualiza::procura(&self.saida, false);
    }

    fn redesenha(&mut self, hwnd: HWND) { if !self.oculta && !self.sumida() { let _ = self.pinta(hwnd); } }

    fn pede_lista(&self) { if self.mostra(true, self.i_apps) || self.tem_wsl() { let _ = self.pede.send(Pedido::Lista(self.por())); } }

    fn vai(&mut self, hwnd: HWND, v: Vista) {
        if v == self.vista { return }
        // Fora da tela Geral ninguém vê que um atalho está sendo gravado: a próxima combinação de teclas viraria atalho.
        self.fim_grava(hwnd);
        let de = self.tam_agora();
        let abria = self.vista.grande();
        if self.vista == Vista::Foco { let digitava = self.digitando; self.fim_edicao(); if digitava { self.devolve_teclado() } }
        if self.vista == Vista::Servicos { self.fim_busca() }
        // Entre abas só a altura anima: o conteúdo troca na hora.
        let entre_telas = faixa(v).iter().any(|t| t.0 == self.vista);
        if !entre_telas { (self.aba_sob, self.aba_ini, self.aba_livre) = (None, None, false) }
        if v == Vista::Som {
            self.som_lendo = self.som.saida.lista.is_empty();
            let _ = self.pede_som.send(som::Pedido::Abre);
            self.brilho.abre(&self.saida);
        } else if self.vista == Vista::Som {
            let _ = self.pede_som.send(som::Pedido::Fecha);
            self.brilho.fecha();
            (self.escolhe, self.rola) = (None, 0);
        }
        // O guia volta de onde parou se a pessoa arrastar a ilha no meio dele.
        if v == Vista::Guia || TELAS.iter().any(|t| t.0 == v) { self.ultima_vista = v }
        self.vista = v;
        self.anim = self.animar.then(|| Anim { de, ini: Instant::now(), troca: !entre_telas });
        self.conf = None;
        self.conf_wsl = false;
        self.disco.desiste();
        self.conf_serv = None;
        self.conf_video = false;
        self.sob = None;
        if v == Vista::Servicos { self.serv_em = None; self.rola_serv = 0; self.le_servicos() }
        self.le_limites();
        if v == Vista::Aberta && self.disco.vence(60) { disco::mede(&self.saida) }
        if v == Vista::Alerta && self.alerta.tipo == TipoAlerta::Disco && !self.cfg.disco_avisado { self.cfg.disco_avisado = true; self.cfg.salva() }
        let abre = v.grande();
        unsafe {
            let _ = KillTimer(Some(hwnd), T_ALERTA);
            let _ = KillTimer(Some(hwnd), T_FORA);
            let _ = KillTimer(Some(hwnd), T_ABA);
            SetCoalescableTimer(Some(hwnd), T_LEITURA, if abre { 1000 } else { 2000 }, None, if abre { 50 } else { 200 });
            if matches!(v, Vista::Editor | Vista::Mostrar | Vista::Programar | Vista::Tema) { self.inicio = inicio::ligado(); SetTimer(Some(hwnd), T_FORA, 80, None); }
            if v == Vista::Alerta {
                (self.alerta_em, self.espera) = (GetTickCount(), Default::default());
                if let Some(ms) = self.alerta.tipo.dura() { SetTimer(Some(hwnd), T_ALERTA, ms, None); }
            }
            if abre && !abria { self.shift = Default::default(); SetTimer(Some(hwnd), T_SHIFT, recua::PULSO, None); }
            if !abre { let _ = KillTimer(Some(hwnd), T_SHIFT); }
        }
        if abre && !abria {
            // Alguém pode ter mexido no mudo pelo Windows ou pelo próprio microfone.
            if self.uso.mic.is_some() { let _ = self.pede_som.send(som::Pedido::LeMic); }
            if !self.a_vista(true, self.rec) { self.rec = (0..self.i_apps).find(|&i| self.a_vista(true, i)).unwrap_or(1) }
            self.lendo = true;
            self.gpus.iter_mut().for_each(Gpu::le_vram);
            self.pede_lista();
        } else if !abre && abria {
            self.linhas = Vec::new();
            self.wsl_cpu = None;
            self.procs = 0;
            self.aviso.clear();
            self.ultima.clear();
            // Da próxima vez a tela Uso abre nos apps, que é o que se procura quando o PC está lento.
            (self.ver_picos, self.rola_picos) = (false, 0);
            self.apara = true;
            let _ = self.pede.send(Pedido::Solta);
            self.troca_placas(hwnd);
        }
        self.redesenha(hwnd);
        self.recolhe(hwnd);
    }

    /// Escondida pelo gesto? Só a pílula: um aviso que chegue nesse meio tempo aparece normal.
    fn sumida(&self) -> bool { self.recua.ativo() && self.vista == Vista::Repouso }
    /// A pessoa passou o mouse com o Ctrl apertado: a pílula sai da frente até o cursor sair do lugar dela.
    fn sai_da_frente(&mut self, hwnd: HWND) {
        if self.recua.ativo() && self.recua.escondeu { return }
        self.recua.comeca(self.lugar(), (desenho::CURVA * self.des.esc).round() as i32);
        unsafe { SetTimer(Some(hwnd), T_RECUA, recua::OLHA, None); }
        self.recolhe(hwnd);
    }
    /// Esconde ou devolve a janela, conforme o gesto e o que há para mostrar. Abrir a ilha acaba com o gesto.
    fn recolhe(&mut self, hwnd: HWND) {
        if self.vista.grande() && self.recua.ativo() { self.recua.larga(); unsafe { let _ = KillTimer(Some(hwnd), T_RECUA); } }
        let some = self.sumida();
        if some == std::mem::replace(&mut self.recua.escondeu, some) { return }
        if some { (self.anim, self.mouse, self.sob) = (None, None, None); unsafe { let _ = KillTimer(Some(hwnd), T_ABRE); } }
        if self.oculta { return }
        mostra_janela(hwnd, !some);
        if !some { unsafe { let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); } }
    }
    fn tique_recua(&mut self, hwnd: HWND, cursor: POINT, agora: Instant) {
        if !self.recua.passo(cursor, agora) { return }
        unsafe { let _ = KillTimer(Some(hwnd), T_RECUA); }
        self.redesenha(hwnd);
        self.recolhe(hwnd);
    }
    /// A janela da frente só interessa a quem quer o traço em cima de uma. Trocado pelo Shift, ela continua sendo
    /// acompanhada: é o que diz se a próxima troca devolve o comando à opção.
    fn na_frente(&self) -> recua::Frente { if self.cfg.encolhe { recua::frente() } else { recua::Frente::Passagem } }
    /// Confere se a ilha fechada deve ser um traço.
    fn confere_traco(&mut self, hwnd: HWND) { self.olha_embaixo(hwnd, self.na_frente()) }
    /// Com a ilha na mão ela aparece inteira; quem solta pede para olhar de novo.
    fn olha_embaixo(&mut self, hwnd: HWND, f: recua::Frente) {
        let sim = match self.cfg.quando_traco() { Traco::Nunca => false, Traco::Sempre => true, Traco::AoCobrir => recua::cobre(f, &self.lugar(), self.recua.cobre) };
        if !self.arrasta { self.vira_traco(hwnd, sim) }
    }
    /// Com a ilha aberta, Shift duas vezes. Quem escreve nela, grava um atalho ou segura uma barra usa o teclado e o mouse para
    /// outra coisa.
    fn tique_shift(&mut self, hwnd: HWND, shift: bool, outra: bool, agora: Instant) {
        let outra = outra || self.digitando || self.grava.is_some() || self.pressionou.is_some();
        if self.vista.grande() && self.shift.olha(shift, outra, agora) { self.troca_traco(hwnd, self.na_frente()) }
    }
    /// A ilha fechada passa de pílula a traço, ou o contrário, e fecha na hora para a pessoa ver. Vale até a próxima troca,
    /// mesmo em cima de uma janela; se a opção de virar traço ao cobrir uma daria no mesmo, é ela que volta a mandar.
    fn troca_traco(&mut self, hwnd: HWND, f: recua::Frente) {
        let quer = !self.recua.cobre;
        let sozinha = self.cfg.encolhe && recua::cobre(f, &self.lugar(), !quer);
        self.cfg.traco = (sozinha != quer).then_some(quer);
        self.recua.cobre = quer;
        self.cfg.salva();
        self.vai(hwnd, Vista::Repouso);
    }
    fn vira_traco(&mut self, hwnd: HWND, sim: bool) {
        if sim == self.recua.cobre { return }
        self.muda_tamanho(|a| a.recua.cobre = sim);
        if self.vista == Vista::Repouso { self.ultima.clear(); self.redesenha(hwnd) }
    }

    /// Põe no lugar as placas que chegaram, só com a ilha fechada: aberta, a pessoa clicaria numa coisa e pegaria outra.
    /// Itens, histórico e recurso escolhido são guardados pela posição, então trocam todos juntos.
    fn troca_placas(&mut self, hwnd: HWND) {
        if self.vista.grande() { return }
        let Some(novas) = self.placas.novas.take().filter(|n| leitura::mudou(&self.gpus, n)) else { return };
        self.muda_tamanho(|a| {
            (a.hist, a.rec) = leitura::troca(&mut a.gpus, novas, std::mem::take(&mut a.hist), a.rec);
            let bateria = a.itens.iter().any(|i| i.chave == "bateria");
            (a.itens, a.i_apps) = leitura::itens(&a.gpus, a.tem_wsl(), bateria);
            let agora: Vec<_> = a.gpus.iter().map(|g| (g.chave(), g.dedicada)).collect();
            if a.cfg.placas_novas(&agora) { a.cfg.salva() }
            (a.apertou, a.sob, a.conf) = (None, None, None);
            a.zonas.clear();
            a.linhas.clear();
        });
        self.ultima.clear();
        self.redesenha(hwnd);
    }

    /// A placa está caindo e o PC costuma travar em minutos: aparece na hora, por cima do que for. A que só está parada, com
    /// um problema que não muda, espera a vez dela como qualquer aviso.
    fn placa_falhou(&mut self, hwnd: HWND, nome: String, caiu: bool) {
        if !caiu {
            if monitor::falhou().is_none() { self.fila.push(Alerta { titulo: format!("{nome} não iniciou"), texto: "Reinicie o PC com ela ligada, sem mexer no cabo".into(), tipo: TipoAlerta::Placa(false) }) }
            return;
        }
        let titulo = format!("{nome} está falhando");
        let na_tela = self.vista == Vista::Alerta && self.alerta.tipo == TipoAlerta::Placa(true) && self.alerta.titulo == titulo;
        if na_tela || self.avisos_placa.quieta(&titulo, Instant::now()) { return }
        // Quem segurava uma barra soltaria a ilha noutro lugar, e o aviso fecharia na hora.
        (self.apertou, self.pressionou) = (None, None);
        self.tira_da_fila(&titulo);
        self.mostra_ja(hwnd, Alerta { titulo, texto: "Salve tudo e reinicie. Não mexa no cabo".into(), tipo: TipoAlerta::Placa(true) });
    }

    /// Um aviso de placa que esperava na fila repetiria o que vai aparecer agora, ou o que já teve Ok.
    fn tira_da_fila(&mut self, titulo: &str) { self.fila.retain(|a| !matches!(a.tipo, TipoAlerta::Placa(_)) || a.titulo != titulo) }

    fn tique(&mut self, hwnd: HWND) {
        self.tique_foco(hwnd);
        self.olha_a_frente();
        self.guarda_sessoes();
        self.procura_versao();
        self.le_servicos();
        self.le_limites();
        self.olha_o_disco();
        self.segura_acordado(hwnd);
        // Nos primeiros segundos ainda não se sabe se há uma chamada, e os navegadores estão se ligando à ilha.
        if self.vez > 5 && self.uso == Default::default() { self.abas.renova() }
        if self.vez % 15 == 0 { self.vigia_limites() }
        // Só depois de uns minutos aberta esta versão provou que funciona, e a anterior deixa de fazer falta.
        if self.limpa_em.is_some_and(|t| Instant::now() >= t) { self.limpa_em = None; std::thread::spawn(atualiza::limpa); }
        if self.vista == Vista::Repouso {
            if std::mem::take(&mut self.apara) {
                // Já fechada há uns segundos: devolve ao Windows os caches de texto e desenho.
                unsafe {
                    if let Ok(h) = GetProcessHeap() { HeapCompact(h, HEAP_FLAGS(0)); }
                    let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
                }
            }
            // Coberto por outro aviso, o da placa que caiu volta em seguida, até num jogo em tela cheia.
            if let Some(i) = self.fila.iter().position(|a| a.tipo == TipoAlerta::Placa(true)).filter(|_| !self.arrasta) { let a = self.fila.remove(i); return self.mostra_ja(hwnd, a) }
            let cheia = !self.arrasta && tela_cheia(&self.tela.toda);
            if cheia != self.oculta {
                self.oculta = cheia;
                unsafe {
                    mostra_janela(hwnd, !cheia && !self.sumida());
                    if !cheia { let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
                }
                self.ultima.clear();
            }
            if cheia {
                // Num jogo, nada é redesenhado; só a memória continua vigiada, de tempos em tempos.
                self.vez = self.vez.wrapping_add(1);
                // Numa apresentação ou num filme na bateria, é daqui que a ilha sabe que ela está acabando.
                if self.vez % 15 == 0 && self.motivos() != (false, false) { self.le_bateria() }
                if self.libera.is_some() || self.vez % 5 == 0 { self.tot.le(); self.olha_os_picos(); self.abas_sozinhas(); self.fim_libera(hwnd) }
                return;
            }
            self.confere_traco(hwnd);
            // Avisos que venceram com a ilha aberta, durante um jogo ou com o PC bloqueado esperam até aqui.
            if !self.fila.is_empty() && !self.jogando() && !self.arrasta && !jogo::ninguem() { self.alerta = self.fila.remove(0); return self.vai(hwnd, Vista::Alerta) }
        }
        let abre = self.vista.grande();
        self.tot.le();
        let mut parou = false;
        for g in &mut self.gpus { parou |= !g.le(); if abre { g.le_vram() } }
        if parou {
            if !self.a_vista(true, self.rec) { self.rec = (0..self.i_apps).find(|&i| self.a_vista(true, i)).unwrap_or(1) }
            if self.placas.falhou(Instant::now()) { unsafe { SetTimer(Some(hwnd), T_PLACAS, leitura::Ronda::ESPERA, None); } }
        }
        for i in 0..self.i_apps {
            let v = self.valor(i);
            if self.hist[i].len() == HIST { self.hist[i].pop_front(); }
            self.hist[i].push_back(v);
        }
        if abre { if self.vista == Vista::Aberta { self.pede_lista() } } else if self.tem("wsl", false) && self.vez % 5 == 0 { let _ = self.pede.send(Pedido::Wsl); }
        self.vez = self.vez.wrapping_add(1);
        self.abas_sozinhas();
        self.fim_libera(hwnd);
        self.vigia();
        self.olha_os_picos();
        // Em repouso, só redesenha se algum número mudou.
        if self.tem("rede", abre) { self.taxa = self.rede.le() }
        if abre || self.vez % 15 == 0 { self.le_bateria() }
        if self.vista == Vista::Aberta { self.conta_abas() }
        let agora = if abre { String::new() } else { self.assinatura() };
        if abre || agora != self.ultima { self.ultima = agora; self.redesenha(hwnd) }
    }

    /// Avisa uma vez quando a memória passa 6 s, ou a CPU 20 s, acima do limite. GPU cheia é normal num jogo.
    fn vigia(&mut self) {
        let limite = self.cfg.limite as f32;
        for (i, v, precisa) in [(0, self.tot.cpu, 10), (1, self.tot.mem, 3)] {
            // Um jogo usa o processador inteiro mesmo; memória cheia ainda vale o aviso.
            if i == 0 && self.jogando() { continue }
            let g = &mut self.vigia[i];
            g.seguidas = if v.round() >= limite { g.seguidas + 1 } else { 0 };
            if v < limite - 6.0 { g.avisado = false }
            if g.seguidas >= precisa && !g.avisado && g.ultimo.is_none_or(|t| t.elapsed() > Duration::from_secs(600)) && self.vista == Vista::Repouso {
                // As abas estão descansando por causa disso: só reclama se não bastar.
                if i == 1 && self.cfg.abas_auto && self.abas.pode_descansar() && self.auto_em.is_none_or(|t| t.elapsed().as_secs() < 60) { continue }
                g.avisado = true;
                g.ultimo = Some(Instant::now());
                g.valor = v;
                let _ = self.pede.send(Pedido::Alerta(if i == 0 { Por::Cpu } else { Por::Mem }));
            }
        }
    }

    fn eventos(&mut self, hwnd: HWND) {
        while let Ok(e) = self.chega.try_recv() {
            let abre = self.vista.grande();
            match e {
                Evento::Lista { por, linhas, procs, wsl } => {
                    if !abre { continue }
                    self.ajusta_wsl(wsl.map(|w| w.0));
                    self.wsl_cpu = wsl.filter(|_| por == Por::Cpu).map(|w| w.1);
                    self.procs = procs;
                    // Com uma confirmação na tela a lista fica parada, para o clique não cair em outro app.
                    if por == self.por() && self.conf.is_none() { self.linhas = linhas; self.lendo = false }
                }
                Evento::Alerta { por, culpado, dentro } => {
                    let resto = frase_dentro(&culpado, por, &dentro);
                    self.dentro_do_wsl(por, dentro);
                    let i = if por == Por::Cpu { 0 } else { 1 };
                    if self.vista != Vista::Repouso || self.oculta {
                        // Atrás de outro aviso ou de um jogo, ninguém o viu: se continuar cheio, avisa depois.
                        if !abre { (self.vigia[i].avisado, self.vigia[i].ultimo) = (false, None) }
                        continue;
                    }
                    self.rec = i;
                    self.alerta = Alerta { tipo: if i == 1 { TipoAlerta::Memoria } else { TipoAlerta::Recurso }, titulo:
                        format!("{} em {:.0}%", self.itens[i].nome, self.valor(i).max(self.vigia[i].valor)),
                        texto: frase_culpado(culpado, por) + &resto,
                    };
                    self.vai(hwnd, Vista::Alerta);
                }
                Evento::Wsl(w) => self.ajusta_wsl(w),
                Evento::WslFim(w, s) => {
                    self.wsl = Wsl::Parado;
                    if w.is_none() { self.claude.parou_o_wsl(); self.disco.desiste() }
                    self.ajusta_wsl(w);
                    self.avisa(hwnd, s)
                }
                // A leitura só vem quando algo muda: perdida num arrasto, a linha da chamada ficaria errada depois de soltar.
                Evento::Som(s) if matches!(self.apertou, Some(Acao::Pct(_))) => self.muda_tamanho(|a| a.som.chamada = s.chamada),
                // Durante um arrasto vale o que está sob o dedo, não a leitura que acabou de chegar.
                Evento::Som(_) | Evento::Abas if matches!(self.apertou, Some(Acao::Pct(_))) => {}
                Evento::Som(s) => { self.som_lendo = false; self.muda_tamanho(|a| { a.som = s; a.refaz_som() }) }
                Evento::Abas => {
                    let velha = self.abas.antiga() && !self.abas.pode_descansar();
                    if !velha { self.fila.retain(|a| a.tipo != TipoAlerta::Extensao) }
                    else if !std::mem::replace(&mut self.pediu_ext, true) { self.fila.push(Alerta { titulo: "Recarregue a extensão do navegador".into(), texto: "Até lá, as abas não descansam".into(), tipo: TipoAlerta::Extensao }) }
                    if let Some(n) = self.abas.descansadas() {
                        self.descansando = false;
                        let sozinhas = std::mem::take(&mut self.auto_espera);
                        if let Some(l) = &mut self.libera { l.abas = Some(n) } else if sozinhas {
                            if n > 0 { self.fila.push(Alerta { titulo: if n == 1 { "1 aba descansando".into() } else { format!("{n} abas descansando") }, texto: "A memória estava cheia".into(), tipo: TipoAlerta::Abas }) }
                        } else { self.avisa(hwnd, match n { 0 => "Nenhuma aba podia descansar agora".into(), 1 => "1 aba descansando".into(), n => format!("{n} abas descansando, voltam ao clicar nelas") }) }
                    }
                    self.fim_libera(hwnd);
                    self.muda_tamanho(|a| a.refaz_som());
                }
                Evento::Liberou { ini, apps, wsl } => { if let Some(l) = self.libera.as_mut().filter(|l| l.ini == ini) { l.outros = Some((apps, wsl)) } self.fim_libera(hwnd) }
                Evento::ClaudeMudou { liga, ok, texto } => {
                    // Aberta de outra pasta, a ilha refaz os ganchos sozinha: se deu certo, a pessoa não pediu nada e não há o que dizer.
                    let refez = liga && self.tem_claude() && texto.is_empty();
                    if ok || !liga {
                        self.cfg.claude = if liga { std::env::current_exe().map_or(String::new(), |e| e.display().to_string()) } else { String::new() };
                        self.cfg.salva();
                        if !liga { self.claude.esquece(); self.fila.retain(|a| a.tipo != TipoAlerta::Queda) }
                        self.aba_claude();
                    }
                    if !refez { self.avisa(hwnd, if texto.is_empty() { if liga { "Ligado nas sessões do Claude Code" } else { "Avisos do Claude Code desligados" }.into() } else { texto }) }
                }
                Evento::Versao { achou, pediu } => {
                    self.versao = Versao::Nada;
                    match achou {
                        Some(Some(n)) => {
                            if !pediu && self.cfg.avisada != n.versao {
                                self.cfg.avisada = n.versao.clone();
                                self.cfg.salva();
                                self.fila.push(Alerta { titulo: format!("Versão {} disponível", n.versao), texto: String::new(), tipo: TipoAlerta::Versao });
                            }
                            self.versao = Versao::Nova(n);
                        }
                        Some(None) => if pediu { self.avisa(hwnd, "Esta já é a versão mais nova".into()) },
                        None => if pediu { self.avisa(hwnd, "Não consegui falar com o GitHub".into()) } else { self.procura_em = Instant::now() + Duration::from_secs(3600) },
                    }
                }
                Evento::PlacaParada { nome, caiu } => self.placa_falhou(hwnd, nome, caiu),
                Evento::Placas(v) => { self.placas.chegou(v); self.troca_placas(hwnd) }
                // Sem a hora da última pergunta, a próxima sai em seguida, já com o login novo.
                Evento::Entrou => (self.entrando, self.lim_pergunta) = (None, None),
                Evento::Limites(l) => self.chegaram_limites(l),
                Evento::Servicos(l) => self.chegaram_servicos(l),
                Evento::Trocou(Ok(())) => unsafe { let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); },
                Evento::Trocou(Err(m)) => {
                    if let Versao::Baixando(n) = std::mem::replace(&mut self.versao, Versao::Nada) { self.versao = Versao::Nova(n) }
                    if abre { self.avisa(hwnd, m.into()) } else { self.fila.push(Alerta { titulo: "A ilha não atualizou".into(), texto: m.into(), tipo: TipoAlerta::Versao }) }
                }
                Evento::Picos(v) => self.picos.amostra(&v, limites::hoje()),
                Evento::Projetos(por, v) => self.dentro_do_wsl(por, v),
                Evento::Disco(n) => self.chegou_disco(hwnd, n),
                Evento::Brilho(n) => self.chegou_brilho(n),
                Evento::Midia(m) => self.muda_tamanho(|a| a.midia = m),
                Evento::Uso(u) => {
                    if u.mic.is_some() && self.uso.mic.is_none() { let _ = self.pede_som.send(som::Pedido::LeMic); }
                    self.muda_tamanho(|a| a.uso = u);
                }
                Evento::Mic(m, pedido) => {
                    self.mic_mudo = m;
                    // Pelo atalho a ilha costuma estar fechada: mostra como ficou, até por cima de um jogo.
                    if pedido && std::mem::take(&mut self.mic_avisa) && !self.vista.grande() {
                        self.mostra_ja(hwnd, Alerta { titulo: if m { "Microfone mudo" } else { "Microfone ligado" }.into(), texto: self.uso.mic.clone().unwrap_or_default(), tipo: TipoAlerta::Mic });
                    }
                }
                // Um fone ligado no meio da chamada: conta na hora, até por cima de um jogo.
                Evento::MicNovo(n) => if !self.vista.grande() { self.mostra_ja(hwnd, Alerta { titulo: "Microfone mudo".into(), texto: format!("{n} também"), tipo: TipoAlerta::Mic }) },
                Evento::Aviso(s) => { self.avisa(hwnd, s); if abre { self.pede_lista() } }
            }
            self.redesenha(hwnd);
        }
    }
    /// De tempos em tempos mede o disco, numa thread, e, com ele apertado e à vista, pergunta se há um Docker. Nunca liga o WSL.
    fn olha_o_disco(&mut self) {
        if self.disco.vence(600) { disco::mede(&self.saida) }
        if self.vista == Vista::Aberta && self.disco.tem_linha() && matches!(self.wsl, Wsl::Ligado(_)) && self.disco.vence_docker() { disco::tem_docker(&self.saida) }
    }
    fn chegou_disco(&mut self, hwnd: HWND, n: disco::Noticia) {
        use disco::{Etapa, Noticia};
        match n {
            Noticia::Medida(m) => { self.muda_tamanho(|a| a.disco.medida = Some(m)); self.avisa_do_disco(m) }
            Noticia::Docker(tem) => self.disco.docker = Some(tem),
            Noticia::Sobra(r) => {
                self.muda_tamanho(|a| a.disco.etapa = Etapa::Nada);
                let parou = matches!(self.wsl, Wsl::Parado | Wsl::Ocupado(PARANDO));
                match r {
                    // Quem saiu da tela, ou foi parar o WSL, desistiu.
                    Ok(gb) if self.vista == Vista::Aberta && !self.conf_wsl && !parou => (self.disco.etapa, self.perguntou) = (Etapa::Pergunta(gb), Some(Instant::now())),
                    Err(m) if !parou => self.avisa(hwnd, m.into()),
                    _ => {}
                }
            }
            Noticia::Limpou(s) => { self.muda_tamanho(|a| a.disco.etapa = Etapa::Nada); self.avisa(hwnd, s) }
        }
    }
    /// Avisa uma vez que o disco está no fim. Só volta a avisar depois de o espaço ter voltado, mesmo que a ilha feche. Conta
    /// como avisado quando aparece na tela: quem desliga o PC com o aviso ainda na fila o recebe da próxima vez.
    fn avisa_do_disco(&mut self, m: disco::Medida) {
        let Some(acaba) = m.acaba().filter(|a| !a || !self.cfg.disco_avisado) else { return };
        self.fila.retain(|a| a.tipo != TipoAlerta::Disco);
        if !acaba && std::mem::take(&mut self.cfg.disco_avisado) { self.cfg.salva() }
        if acaba { self.fila.push(Alerta { titulo: m.aviso(), texto: m.ocupa("O disco está quase cheio"), tipo: TipoAlerta::Disco }) }
    }
    /// Dá para limpar o Docker agora? `None` enquanto não se sabe, para o botão não trocar debaixo do mouse.
    fn docker_pronto(&self) -> Option<bool> {
        match &self.wsl { _ if !self.tem_wsl() => Some(false), Wsl::Ligado(_) => self.disco.docker, Wsl::Parado => Some(false), _ => None }
    }
    fn servicos_no_wsl(&self) -> usize { self.servicos.v.iter().filter(|s| self.cfg.servicos && s.meu && s.lado == servicos::Lado::Wsl).count() }
    /// A lista pode ser de minutos atrás: quem vai parar o WSL precisa da de agora.
    fn rele_servicos(&mut self) {
        if cfg!(test) || !self.cfg.servicos || self.serv_lendo { return }
        (self.serv_em, self.serv_lendo) = (Some(Instant::now()), true);
        servicos::le(&self.saida);
    }

    fn chegou_brilho(&mut self, n: brilho::Noticia) { self.muda_tamanho(|a| a.brilho.chegou(n)) }
    /// Um monitor entrou, saiu ou mudou para HDR com a tela Som aberta: procura de novo quem responde.
    fn refaz_brilho(&mut self) { if self.vista == Vista::Som { self.muda_tamanho(|a| a.brilho.abre(&a.saida)) } }

    fn ajusta_wsl(&mut self, w: Option<f32>) { if !matches!(self.wsl, Wsl::Ocupado(_)) { self.wsl = w.map_or(Wsl::Parado, Wsl::Ligado) } }
    /// Uma mensagem curta. Nem toda tela tem lugar para ela, e em Uso a pergunta de encerrar um app ocupa esse lugar: aí, ou
    /// com a ilha fechada, vira um aviso e aparece ao fechar.
    fn avisa(&mut self, hwnd: HWND, s: String) {
        let cabe = match self.vista { Vista::Aberta => self.mostra(true, self.i_apps) && self.conf.is_none(), Vista::Servicos | Vista::Editor | Vista::Programar => true, _ => false };
        // O "Encerrando…" de antes já não vale: quem o apagaria era esta mensagem.
        if !cabe { self.aviso.clear(); return self.fila.push(Alerta { titulo: s, texto: String::new(), tipo: TipoAlerta::Resultado }) }
        self.aviso = s;
        unsafe { SetTimer(Some(hwnd), T_AVISO, 5000, None); }
    }

    fn zona(&self) -> Option<usize> {
        let m = self.mouse?;
        self.zonas.iter().rposition(|(r, _)| m.0 >= r.left && m.0 < r.right && m.1 >= r.top && m.1 < r.bottom)
    }

    fn desliza(&mut self, qual: Qual) {
        let (Some(m), Some((r, _))) = (self.mouse, self.zonas.iter().find(|z| z.1 == Acao::Desliza(qual))) else { return };
        let f = ((m.0 - r.left - FOLGA) / (r.right - r.left - 2.0 * FOLGA)).clamp(0.0, 1.0);
        match qual {
            Qual::Repouso => self.cfg.tr = (f * 12.0).round() as u8 * 5,
            Qual::Aberta => self.cfg.ta = (f * 12.0).round() as u8 * 5,
            Qual::Cantos => self.cfg.cantos = (f * 10.0).round() as u32 * 10,
        }
    }

    fn clica(&mut self, hwnd: HWND, a: Acao) {
        match a {
            Acao::Confirma | Acao::WslConfirma | Acao::ServConfirma | Acao::VideoSim if avisos::cedo_demais(self.perguntou.map(|t| t.elapsed()), unsafe { GetDoubleClickTime() }) => return,
            Acao::DiscoApaga if avisos::cedo_demais(self.perguntou.map(|t| t.elapsed()), unsafe { GetDoubleClickTime() }) => return,
            // "Parar" e "4 h" nascem um no lugar do outro: um clique duplo desfaria o que o primeiro fez.
            Acao::TelaLigada(_) if avisos::cedo_demais(self.perguntou.map(|t| t.elapsed()), unsafe { GetDoubleClickTime() }) => return,
            Acao::TelaLigada(_) => self.perguntou = Some(Instant::now()),
            Acao::Encerrar(_) | Acao::WslPara | Acao::ServPara(..) | Acao::Video => self.perguntou = Some(Instant::now()),
            _ => {}
        }
        match a {
            Acao::Ver => { self.ver_picos = false; return self.vai(hwnd, Vista::Aberta) }
            Acao::Editar => return self.vai(hwnd, Vista::Editor),
            Acao::Pronto => return self.vai(hwnd, self.ultima_vista),
            Acao::Aba(v) => return self.vai(hwnd, v),
            Acao::Mudo(i) => if let Some((alvo, v)) = self.canal(i) { let (alvo, v) = (alvo, Volume { mudo: !v.mudo, ..v }); self.poe_volume(i, alvo, v, true) },
            Acao::Lista(mic) => self.muda_tamanho(|a| a.escolhe = if a.escolhe == Some(mic) { None } else { Some(mic) }),
            Acao::Usa(mic, n) => {
                let p = if mic { &mut self.som.entrada } else { &mut self.som.saida };
                p.atual = Some(n);
                if let Some(d) = p.lista.get(n) { let _ = self.pede_som.send(som::Pedido::Usa(d.id.clone())); }
                self.muda_tamanho(|a| a.escolhe = None);
            }
            Acao::Guia => return self.abre_guia(hwnd),
            Acao::GuiaFim => return self.vai(hwnd, Vista::Som),
            Acao::Nav(i) => (self.guia.qual, self.guia.feito) = (i, [false; 2]),
            Acao::GuiaAbre => if let Some(n) = self.guia.navs.get(self.guia.qual) {
                // O navegador não aceita abrir a página de extensões por fora: abre uma janela e deixa o endereço copiado.
                copia(n.endereco);
                if som::SO.is_none() { let _ = std::process::Command::new(&n.exe).spawn(); }
                self.guia.feito[0] = true;
            },
            Acao::GuiaPasta => if let Some(p) = abas::pasta_da_extensao() {
                copia(&p.display().to_string());
                self.guia.feito[1] = true;
            },
            Acao::MicMudo => { let _ = self.pede_som.send(som::Pedido::AlternaMic); }
            Acao::MidiaVai | Acao::MidiaVolta | Acao::MidiaPula => if som::SO.is_none() {
                let _ = self.pede_midia.send(match a { Acao::MidiaVai => midia::Pedido::Alterna, Acao::MidiaPula => midia::Pedido::Proxima, _ => midia::Pedido::Anterior });
            },
            Acao::ClaudeVai(n) => {
                if !self.claude.abre(n) {
                    // Na aba, a linha da própria sessão diz isso.
                    if self.vista == Vista::Claude { return self.redesenha(hwnd) }
                    self.fila.push(Alerta { titulo: claude::SEM_JANELA.into(), texto: String::new(), tipo: TipoAlerta::Resultado });
                }
                return self.vai(hwnd, Vista::Repouso)
            }
            Acao::Claude => { let liga = !self.tem_claude(); self.avisa(hwnd, if liga { "Ligando os avisos…" } else { "Desligando os avisos…" }.into()); claude::muda(&self.saida, liga) }
            Acao::Limites => { self.cfg.limites = !self.cfg.limites; self.cfg.salva(); (self.limites, self.lim_em, self.lim_pergunta, self.vigia_lim) = Default::default(); self.aba_claude() }
            // Estas duas dependem das de cima: ligar uma liga a outra.
            Acao::LimAvisa => {
                self.cfg.limite_avisa = !(self.cfg.limite_avisa && self.cfg.limites);
                self.vigia_lim = Default::default();
                self.cfg.salva();
                if self.cfg.limite_avisa && !self.cfg.limites { self.clica(hwnd, Acao::Limites) }
            }
            Acao::Acordado => {
                self.cfg.acordado = !(self.cfg.acordado && self.tem_claude());
                self.cfg.salva();
                if self.cfg.acordado && !self.tem_claude() { self.clica(hwnd, Acao::Claude) } else if self.cfg.acordado && self.bateria.is_some() { self.avisa(hwnd, "Na bateria, o Windows ainda pode suspender".into()) }
            }
            Acao::Entra(i) => if let Some(c) = self.limites.get(i).cloned() { self.entrando = Some(c.id.clone()); limites::entra(&self.saida, c) },
            // Marcar na ilha fechada também liga a leitura.
            Acao::LimPilula(i) => { if !self.cfg.limites && self.mostra(false, i) { self.cfg.limites = true; self.cfg.salva(); self.aba_claude() } else { let liga = !self.mostra(false, i); self.clica(hwnd, Acao::Marca(false, i)); if liga && !self.cfg.limites { self.clica(hwnd, Acao::Limites) } } }
            Acao::Servicos => {
                self.cfg.servicos = !self.cfg.servicos;
                self.cfg.salva();
                COM_SERVICOS.store(self.cfg.servicos, Relaxed);
                if !self.cfg.servicos { (self.servicos, self.vigia_serv, self.serv_em) = Default::default(); if self.ultima_vista == Vista::Servicos { self.ultima_vista = Vista::Aberta } }
            }
            Acao::ServAbre(p) => { if som::SO.is_none() { unsafe { windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), &HSTRING::from(format!("http://localhost:{p}")), None, None, SW_SHOWNORMAL); } } self.antes = HWND::default(); return self.vai(hwnd, Vista::Repouso) } // o teclado fica com o navegador
            Acao::ServPara(pid, wsl) => self.conf_serv = self.servicos.v.iter().find(|s| s.pid == pid && (s.lado == servicos::Lado::Wsl) == wsl).map(|s| s.chave()),
            Acao::ServConfirma => if let Some(x) = self.conf_serv.take().and_then(|k| self.servicos.v.iter().find(|s| s.chave() == k)).cloned() {
                self.avisa(hwnd, format!("Encerrando {}…", x.nome));
                servicos::encerra(&self.saida, x);
            },
            Acao::ServCancela => self.conf_serv = None,
            Acao::ServBusca => self.pede_teclado(hwnd),
            Acao::ServLimpa => self.muda_tamanho(|a| { a.fim_busca(); a.rola_serv = 0 }),
            Acao::ServTodos => self.muda_tamanho(|a| { a.serv_todos = !a.serv_todos; a.rola_serv = 0 }),
            Acao::Telas => {
                self.avisa(hwnd, "Procurando telas…".into());
                let s = self.saida.clone();
                std::thread::spawn(move || s.manda(Evento::Aviso(monitor::procura_e_conta())));
            }
            Acao::Video => self.conf_video = true,
            Acao::VideoNao => self.conf_video = false,
            Acao::VideoSim if monitor::falhou().is_some() => self.conf_video = false,
            Acao::VideoSim => {
                self.conf_video = false;
                let s = self.saida.clone();
                std::thread::spawn(move || if !monitor::reinicia_video() { s.manda(Evento::Aviso("Solte as teclas e tente de novo".into())) });
            }
            Acao::VerPicos => { self.ver_picos = !self.ver_picos; self.rola_picos = 0; self.conf = None }
            Acao::Picos => {
                self.cfg.picos = !self.cfg.picos;
                self.cfg.salva();
                if !self.cfg.picos { self.avisa(hwnd, "Lista apagada".into()); self.picos.esquece(); self.grava_picos(); let _ = self.pede.send(Pedido::SoltaPicos); self.ver_picos = false }
            }
            Acao::Jogo => { self.cfg.jogo = !self.cfg.jogo; self.cfg.salva() }
            Acao::Versoes => { self.cfg.versoes = !self.cfg.versoes; self.cfg.salva() }
            Acao::Procura => { self.versao = Versao::Procurando; atualiza::procura(&self.saida, true) }
            Acao::Atualiza => {
                if let Versao::Nova(n) = std::mem::replace(&mut self.versao, Versao::Nada) { atualiza::instala(&self.saida, n.clone()); self.versao = Versao::Baixando(n) }
                if self.vista == Vista::Alerta { return self.vai(hwnd, Vista::Repouso) }
            }
            Acao::AbasAuto => { self.cfg.abas_auto = !self.cfg.abas_auto; self.cfg.salva() }
            Acao::Libera => {
                self.comeca_libera(false);
                if self.vista == Vista::Alerta { return self.vai(hwnd, Vista::Repouso) }
            }
            Acao::AbasDescansa => { self.descansando = true; self.contou = Some(Instant::now()); self.abas.descansa(self.cfg.abas_min) }
            Acao::Grava(id) => if self.grava == Some(id) { self.fim_grava(hwnd) } else {
                self.fim_grava(hwnd);
                self.grava = Some(id);
                // Enquanto grava, os atalhos atuais ficam soltos: senão apertá-los faria o que já fazem.
                for id in atalhos::TODOS { atalhos::registra(hwnd, id, None); }
                self.pede_teclado(hwnd);
            },
            Acao::PomoVai => { self.pomo.alterna(Instant::now()); self.sem_fim_de_etapa() }
            // O aviso pode chegar atrasado: não pausa o foco que a pessoa já começou por conta própria.
            Acao::AvisoComeca => { if !self.pomo.correndo() { self.pomo.alterna(Instant::now()) } return self.vai(hwnd, Vista::Repouso) }
            Acao::PomoPula => { self.pomo.pula(self.cfg.foco, self.cfg.pausa, Instant::now()); self.sem_fim_de_etapa() }
            Acao::PomoZera => { self.pomo.zera(self.cfg.foco); self.sem_fim_de_etapa() }
            Acao::Passo(c, d) => self.passo_de(c, d as i32),
            Acao::SomAviso => { self.cfg.som_aviso = !self.cfg.som_aviso; self.cfg.salva(); self.toca() }
            // Quem mexe nesta caixa já viu o aviso dele, se houver um guardado.
            Acao::LembLiga(i) => { if let Some(l) = self.cfg.lembretes.get_mut(i) { l.ligado = !l.ligado } self.fila.retain(|a| a.tipo != TipoAlerta::Lembrete(i)); self.zera_conta(i); self.cfg.salva() }
            Acao::LembEdita(i) => {
                let digitava = self.digitando;
                self.muda_tamanho(|a| {
                    // Um lembrete vazio sai da lista ao fechar a edição, e os de baixo sobem uma linha.
                    let (n, j) = (a.cfg.lembretes.len(), a.edita);
                    a.fim_edicao();
                    let i = if a.cfg.lembretes.len() < n && j.is_some_and(|j| j < i) { i - 1 } else { i };
                    if i < a.cfg.lembretes.len() { a.edita = Some(i) }
                });
                if digitava { self.devolve_teclado() }
            }
            Acao::LembNovo => {
                self.muda_tamanho(|a| {
                    a.fim_edicao();
                    a.cfg.lembretes.push(foco::Lembrete { ligado: true, quando: foco::Quando::Cada(60), texto: String::new() });
                    a.edita = Some(a.cfg.lembretes.len() - 1);
                });
                self.pede_teclado(hwnd);
            }
            Acao::Texto => self.pede_teclado(hwnd),
            Acao::LembTipo(cada) => if let Some(i) = self.edita {
                self.cfg.lembretes[i].quando = if cada { foco::Quando::Cada(60) } else { let t = unsafe { GetLocalTime() }; foco::Quando::As((t.wHour as u32 + 1) % 24, 0) };
                self.zera_conta(i);
            },
            Acao::LembApaga => { self.muda_tamanho(|a| { if let Some(i) = a.edita { a.cfg.lembretes[i].texto.clear() } a.fim_edicao() }); self.devolve_teclado() }
            Acao::LembFim => { self.muda_tamanho(|a| a.fim_edicao()); self.devolve_teclado() }
            // Um toque na tela, ou um clique antes de a ilha abrir sozinha, também é para abrir.
            Acao::AvisoOk if self.alerta.tipo == TipoAlerta::Aqui => return self.vai(hwnd, Vista::Aberta),
            Acao::AvisoOk => { if matches!(self.alerta.tipo, TipoAlerta::Placa(_)) { let t = self.alerta.titulo.clone(); self.avisos_placa.ok(&t, Instant::now()); self.tira_da_fila(&t) } return self.vai(hwnd, Vista::Repouso) }
            Acao::AvisoAdia => {
                if let TipoAlerta::Lembrete(i) = self.alerta.tipo { if let Some(c) = self.contas.get_mut(i) { c.adia(Instant::now()) } }
                return self.vai(hwnd, Vista::Repouso);
            }
            Acao::CopiaExt => copia("chrome://extensions"),
            Acao::Rec(i) => {
                if self.rec != i { self.rec = i; self.linhas = Vec::new(); self.lendo = true }
                (self.conf, self.ver_picos) = (None, false);
                self.aviso.clear();
                self.pede_lista();
            }
            Acao::Encerrar(i) => { self.conf = Some(i); self.conf_wsl = false }
            Acao::Confirma => if let Some(l) = self.conf.take().and_then(|i| self.linhas.get(i)).cloned() {
                self.aviso = format!("Encerrando {}…", l.nome);
                encerra(&self.saida, l);
            },
            Acao::Cancela => { self.conf = None; self.conf_wsl = false }
            Acao::WslPara => { self.conf_wsl = true; self.conf = None; self.disco.desiste(); self.rele_servicos() }
            Acao::WslConfirma => { self.conf_wsl = false; self.wsl = Wsl::Ocupado(PARANDO); wsl_para(&self.saida) }
            Acao::WslInicia => { self.wsl = Wsl::Ocupado("Iniciando o WSL…"); wsl_inicia(&self.saida) }
            Acao::WslLibera => { self.wsl = Wsl::Ocupado("Liberando o cache…"); wsl_libera(&self.saida) }
            Acao::Marca(aberta, i) => {
                let liga = !self.mostra(aberta, i);
                let atual = if aberta { &mut self.cfg.aberta } else { &mut self.cfg.repouso };
                let nova = config::marca(atual, &self.itens, i, liga);
                if !nova.is_empty() { *atual = nova }
                if !aberta && self.itens[i].chave == "wsl" { let _ = self.pede.send(Pedido::Wsl); }
                self.cfg.salva();
            }
            // Só o que aparece na ilha: é o que esta tela mostra.
            Acao::Padrao => { let p = Config::padrao(&self.itens); self.cfg = Config { repouso: p.repouso, aberta: p.aberta, placas: p.placas, ..self.cfg.clone() }; self.cfg.salva() }
            Acao::Esconde => { self.cfg.esconde = !self.cfg.esconde; self.esconde_da_captura(hwnd); self.cfg.salva() }
            Acao::Volta => { self.cfg.pos = None; self.cfg.salva(); self.acha_tela() }
            Acao::Sair => unsafe { let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); },
            // Relê em vez de supor, para a caixa mostrar o que ficou gravado.
            Acao::Inicio => { inicio::muda(!self.inicio); self.inicio = inicio::ligado() }
            Acao::Tema(i) => { self.cfg.tema = i; self.cfg.salva() }
            Acao::Destaque(i) => { self.cfg.destaque = i; self.cfg.salva() }
            Acao::Tamanho(t) => { self.cfg.tamanho = t; self.acha_tela(); self.cfg.salva() }
            Acao::Formato(n) => { self.cfg.notch = n; self.cfg.salva() }
            Acao::AguaPilula => { self.cfg.agua = !self.cfg.agua; self.cfg.salva() }
            Acao::PadraoVisual => {
                let p = Config::padrao(&self.itens);
                self.cfg = Config { tr: p.tr, ta: p.ta, tema: p.tema, destaque: p.destaque, tamanho: p.tamanho, cantos: p.cantos, notch: p.notch, agua: p.agua, ..self.cfg.clone() };
                self.acha_tela();
                self.cfg.salva();
            }
            Acao::AbaVai(n) => if let Some(&Alvo::Aba(c, id)) = self.linhas_som.get(n).map(|l| &l.alvo) {
                self.abas.vai(c, id);
                self.antes = HWND::default(); // o teclado fica com o navegador
                return self.vai(hwnd, Vista::Repouso)
            },
            Acao::DiscoMede => { self.conf_wsl = false; self.disco.etapa = disco::Etapa::Medindo; disco::mede_sobra(&self.saida) }
            // Só depois da pergunta na tela.
            Acao::DiscoApaga => if matches!(self.disco.etapa, disco::Etapa::Pergunta(_)) { self.disco.etapa = disco::Etapa::Limpando; disco::limpa(&self.saida) },
            Acao::DiscoNao => self.disco.desiste(),
            Acao::DiscoVe => {
                if !cfg!(test) && som::SO.is_none() { unsafe { windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), w!("ms-settings:storagesense"), None, None, SW_SHOWNORMAL); } }
                self.antes = HWND::default(); // o teclado fica com a tela do Windows
                return self.vai(hwnd, Vista::Repouso)
            }
            Acao::TelaLigada(h) => {
                let t = unsafe { GetLocalTime() };
                // Ligada de novo, o aviso de que ela ia apagar, ainda na fila, seria mentira.
                if h > 0 { self.fila.retain(|a| !a.titulo.starts_with(TELA_APAGA)) }
                self.tela_ate = (h > 0).then(|| acordado::Prazo::novo(h as u32, Instant::now(), t.wHour as u32 * 60 + t.wMinute as u32));
                self.segura_acordado(hwnd);
            }
            Acao::Traco(t) => {
                (self.cfg.encolhe, self.cfg.traco) = (t == Traco::AoCobrir, (t == Traco::Sempre).then_some(true));
                self.recua.vigia(hwnd, self.cfg.encolhe);
                self.confere_traco(hwnd);
                self.cfg.salva();
            }
            Acao::Brilho(_) => {}
            Acao::Desliza(_) | Acao::Pct(_) | Acao::Nada => {}
        }
        self.redesenha(hwnd);
    }

    /// Aplica uma mudança e, se a ilha mudar de altura, anima até o tamanho novo.
    fn muda_tamanho(&mut self, f: impl FnOnce(&mut Self)) {
        let de = self.tam_agora();
        f(self);
        if self.animar && (self.vista == Vista::Repouso || TELAS.iter().any(|t| t.0 == self.vista)) && self.tam(self.vista) != de { self.anim = Some(Anim { de, ini: Instant::now(), troca: false }) }
    }

    /// Junta apps e abas: cada aba fica logo abaixo do navegador dela.
    fn refaz_som(&mut self) {
        let mut abas = self.abas.todas();
        let mut l = Vec::new();
        let aba = |a: abas::Aba, recuo| LinhaSom { nome: a.titulo, vol: a.vol, alvo: Alvo::Aba(a.conexao, a.id), recuo, tocando: a.tocando };
        for a in &self.som.apps {
            l.push(LinhaSom { nome: a.nome.clone(), vol: a.vol, alvo: Alvo::App(a.nome.clone()), recuo: false, tocando: a.tocando });
            while let Some(i) = abas.iter().position(|(n, _)| *n == a.nome || format!("{n} Browser") == a.nome) { l.extend(abas.remove(i).1.into_iter().map(|a| aba(a, true))) }
        }
        l.extend(abas.into_iter().flat_map(|(_, v)| v).map(|a| aba(a, false)));
        // A linha mudou de dono entre apertar e soltar: o clique levaria a uma aba que a pessoa não escolheu.
        if let Some(Acao::AbaVai(n)) = self.apertou { if self.linhas_som.get(n).map(|l| &l.alvo) != l.get(n).map(|l| &l.alvo) { self.apertou = Some(Acao::Nada) } }
        self.linhas_som = l;
        self.rola = self.rola.min(self.linhas_som.len().saturating_sub(desenho::SOM_MAX));
    }
    /// De tempos em tempos, com a tela aberta, pergunta aos navegadores quantas abas estão paradas.
    fn conta_abas(&mut self) {
        if !self.abas.conectado() { self.descansando = false; return }
        // O navegador pode ter fechado no meio: não espera para sempre.
        let espera = if self.descansando { 60 } else { 30 };
        if self.contou.is_some_and(|c| c.elapsed().as_secs() < espera) { return }
        self.descansando = false;
        self.contou = Some(Instant::now());
        self.abas.conta_paradas(self.cfg.abas_min);
    }

    /// Com a memória cheia, descansa as abas sem a pessoa pedir, no máximo a cada 10 minutos.
    fn abas_sozinhas(&mut self) {
        self.cheia_ha = if self.tot.mem.round() >= self.cfg.limite as f32 { self.cheia_ha + 1 } else { 0 };
        if !self.cfg.abas_auto || self.cheia_ha < 3 || !self.abas.pode_descansar() || self.libera.is_some() || self.descansando || self.auto_em.is_some_and(|t| t.elapsed().as_secs() < 600) { return }
        self.auto_em = Some(Instant::now());
        self.auto_espera = true;
        self.abas.descansa(self.cfg.abas_min);
    }

    fn comeca_libera(&mut self, para_jogo: bool) {
        if self.libera.is_some() { return }
        self.tot.le();
        let navegador = self.abas.pode_descansar();
        let ini = Instant::now();
        self.libera = Some(Libera { ini, antes: self.tot.usado, abas: if navegador { None } else { Some(0) }, outros: None, para_jogo });
        self.auto_espera = false;
        if navegador { self.abas.descansa(ABAS_JA) }
        libera(&self.saida, ini);
    }

    /// Quando todas as partes responderam, ou depois de um tempo, mede quanto a memória baixou de verdade e conta.
    fn fim_libera(&mut self, hwnd: HWND) {
        if self.libera.as_ref().is_none_or(|l| (l.abas.is_none() || l.outros.is_none()) && l.ini.elapsed().as_secs() < 50) { return }
        let Some(l) = self.libera.take() else { return };
        self.tot.le();
        self.contou = None;
        let ganho = l.antes - self.tot.usado;
        let (abas, (apps, wsl)) = (l.abas.unwrap_or(0), l.outros.unwrap_or((0, Some(false))));
        let conta = |n: usize, um: &str, mais: &str| (n > 0).then(|| if n == 1 { format!("1 {um}") } else { format!("{n} {mais}") });
        let partes: Vec<String> = [conta(abas, "aba", "abas"), conta(apps, "app parado", "apps parados"), match wsl { Some(true) => Some("cache do WSL".into()), Some(false) => None, None => Some("o WSL não respondeu".into()) }].into_iter().flatten().collect();
        let titulo = if ganho >= 0.1 { format!("{} GB liberados", num(ganho, 1)) } else if wsl.is_none() { TRAVADO.into() } else { "Não havia o que liberar".into() };
        let texto = if ganho >= 0.1 { partes.join(", ") } else { String::new() };
        // No jogo a pessoa não pediu nada: conta quando ela sair, e só se valeu a pena.
        if l.para_jogo { if ganho >= 0.1 { self.fila.push(Alerta { titulo: format!("{titulo} para o jogo"), texto, tipo: TipoAlerta::Liberou }) } return }
        if self.vista.grande() { self.avisa(hwnd, if texto.is_empty() { titulo } else { format!("{titulo}: {texto}") }); self.redesenha(hwnd) }
        else { self.mostra_ja(hwnd, Alerta { titulo, texto, tipo: TipoAlerta::Liberou }) }
    }

    /// Abriram o programa de novo. Com a ilha aberta não há o que mostrar: ela já está à vista.
    fn aqui(&mut self, hwnd: HWND) {
        if self.vista.grande() || self.arrasta { return }
        // O da primeira abertura ainda pode estar na fila: diria a mesma coisa duas vezes.
        self.fila.retain(|a| a.tipo != TipoAlerta::Aqui);
        self.mostra_ja(hwnd, aviso_aqui());
    }

    /// Mostra um aviso na hora, mesmo por cima de um jogo: só para o que a pessoa acabou de pedir.
    fn mostra_ja(&mut self, hwnd: HWND, a: Alerta) {
        self.aparece(hwnd);
        if self.vista.grande() { self.vai(hwnd, Vista::Repouso) }
        // O que estava na tela ainda não foi respondido: volta para a fila e aparece de novo depois deste.
        let antes = std::mem::replace(&mut self.alerta, a);
        let outro = antes.tipo != self.alerta.tipo || antes.titulo != self.alerta.titulo;
        if self.vista == Vista::Alerta && outro && (antes.tipo.espera() || antes.tipo.dura().is_none()) { self.fila.insert(0, antes) }
        self.vista = Vista::Repouso;
        self.vai(hwnd, Vista::Alerta);
    }
    /// Uma notícia mais nova sobre o mesmo assunto toma o lugar do aviso na tela, que já não é verdade, e o tempo recomeça.
    fn troca_aviso(&mut self, hwnd: HWND, a: Alerta) {
        self.alerta = a;
        self.vista = Vista::Repouso;
        self.vai(hwnd, Vista::Alerta);
    }
    /// Sai do aviso sem passar por ele: por um atalho, pelo botão direito ou arrastando a ilha. O que não fica escrito em
    /// nenhuma tela volta depois.
    fn larga_aviso(&mut self, hwnd: HWND, v: Vista) {
        let guarda = self.vista == Vista::Alerta && matches!(self.alerta.tipo, TipoAlerta::Placa(_) | TipoAlerta::Lembrete(_) | TipoAlerta::FimFoco | TipoAlerta::FimPausa);
        self.vai(hwnd, v);
        if guarda { self.fila.insert(0, std::mem::take(&mut self.alerta)) }
    }
    /// Acabou o tempo do aviso na tela.
    fn fim_do_aviso(&mut self, hwnd: HWND) {
        let passo = if !self.alerta.tipo.espera() { avisos::Passo::Fecha } else {
            let mexeu = som::SO.is_some() || unsafe { let mut l = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 }; !GetLastInputInfo(&mut l).as_bool() || l.dwTime.wrapping_sub(self.alerta_em) as i32 > 0 };
            self.espera.passo(mexeu, tela_cheia(&self.tela.toda), jogo::ninguem(), self.alerta.tipo.dura().unwrap_or(0))
        };
        match passo { avisos::Passo::Fica(ms) => unsafe { SetTimer(Some(hwnd), T_ALERTA, ms, None); }, avisos::Passo::Fecha => self.vai(hwnd, Vista::Repouso) }
    }
    /// A etapa mudou por outro caminho: o aviso de que a anterior acabou já não serve.
    fn sem_fim_de_etapa(&mut self) { self.fila.retain(|a| !matches!(a.tipo, TipoAlerta::FimFoco | TipoAlerta::FimPausa)) }

    fn liga_atalhos(&mut self, hwnd: HWND) {
        if som::SO.is_some() { return }
        self.atalho_ruim = [(atalhos::ABRIR, self.cfg.abrir), (atalhos::MIC, self.cfg.mic), (atalhos::LIBERA, self.cfg.libera)].map(|(id, a)| !atalhos::registra(hwnd, id, a));
    }
    fn fim_grava(&mut self, hwnd: HWND) {
        if self.grava.take().is_none() { return }
        self.digitando = false;
        self.liga_atalhos(hwnd);
        self.devolve_teclado();
    }
    /// Tecla apertada durante a gravação de um atalho. Esc desiste; Delete deixa sem atalho.
    fn tecla_do_atalho(&mut self, hwnd: HWND, vk: u32) {
        let Some(id) = self.grava else { return };
        let novo = match vk {
            0x1B => return { self.fim_grava(hwnd); self.redesenha(hwnd) },
            0x08 | 0x2E => None,
            vk => match atalhos::Atalho::apertado(vk) { Some(a) => Some(a), None => return }, // ainda só Ctrl, Alt...
        };
        *match id { atalhos::ABRIR => &mut self.cfg.abrir, atalhos::MIC => &mut self.cfg.mic, _ => &mut self.cfg.libera } = novo;
        self.cfg.salva();
        self.fim_grava(hwnd);
        self.redesenha(hwnd);
    }
    /// Mostra a ilha mesmo que um jogo em tela cheia a tenha escondido.
    fn aparece(&mut self, hwnd: HWND) {
        if std::mem::take(&mut self.oculta) { unsafe { mostra_janela(hwnd, true); let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); } }
    }
    fn atalho(&mut self, hwnd: HWND, id: i32) {
        if id == atalhos::MIC { self.mic_avisa = true; let _ = self.pede_som.send(som::Pedido::AlternaMic); return }
        if id == atalhos::LIBERA {
            if self.libera.is_some() { return }
            self.comeca_libera(false);
            if !self.vista.grande() { self.mostra_ja(hwnd, Alerta { titulo: "Liberando memória…".into(), texto: String::new(), tipo: TipoAlerta::Liberou }) }
            return self.redesenha(hwnd);
        }
        if self.vista.grande() { return self.vai(hwnd, Vista::Repouso) }
        self.aparece(hwnd);
        self.larga_aviso(hwnd, self.ultima_vista);
        // Aberta sem o mouse, ela fecha pelo mesmo atalho ou com um clique fora.
        unsafe { SetTimer(Some(hwnd), T_FORA, 80, None); }
    }

    fn pomo_resta(&self) -> f32 { self.pomo.resta(Instant::now()).as_secs_f32() }
    fn pomo_minutos(&self) -> u32 { (self.pomo_resta() / 60.0).ceil() as u32 }
    fn zera_conta(&mut self, i: usize) { if let Some(c) = self.contas.get_mut(i) { *c = Default::default() } }

    /// Conta o tempo do pomodoro e dos lembretes. Roda até com a ilha escondida por um jogo.
    fn tique_foco(&mut self, hwnd: HWND) {
        let agora = Instant::now();
        let passou = agora - std::mem::replace(&mut self.ultimo_tique, agora);
        let (parado, t) = unsafe {
            let mut l = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
            let ms = if GetLastInputInfo(&mut l).as_bool() { GetTickCount().wrapping_sub(l.dwTime) } else { 0 };
            (Duration::from_millis(ms as u64), GetLocalTime())
        };
        let (hora, dia) = (t.wHour as u32 * 60 + t.wMinute as u32, t.wMonth as u32 * 100 + t.wDay as u32);
        let mut novos = Vec::new();
        match self.pomo.tique(self.cfg.foco, self.cfg.pausa, agora) {
            Some(foco::Fim::Foco { pausa }) => novos.push(Alerta { titulo: "Foco concluído".into(), texto: format!("Pausa de {pausa} min"), tipo: TipoAlerta::FimFoco }),
            Some(foco::Fim::Pausa) => novos.push(Alerta { titulo: "Pausa encerrada".into(), texto: format!("Foco de {} min", self.cfg.foco), tipo: TipoAlerta::FimPausa }),
            None => {}
        }
        self.contas.resize(self.cfg.lembretes.len(), Default::default());
        for (i, (l, c)) in self.cfg.lembretes.iter().zip(&mut self.contas).enumerate() {
            if self.edita != Some(i) && c.tique(l, agora, passou, parado, hora, dia) {
                novos.push(Alerta { titulo: l.texto.clone(), texto: if let foco::Quando::As(h, m) = l.quando { format!("{h:02}:{m:02}") } else { String::new() }, tipo: TipoAlerta::Lembrete(i) });
            }
        }
        if novos.is_empty() { return }
        self.toca();
        for n in novos {
            let etapa = |t: TipoAlerta| matches!(t, TipoAlerta::FimFoco | TipoAlerta::FimPausa);
            if etapa(n.tipo) {
                self.sem_fim_de_etapa();
                if self.vista == Vista::Alerta && etapa(self.alerta.tipo) { self.troca_aviso(hwnd, n); continue }
            }
            self.fila.retain(|a| a.tipo != n.tipo);
            self.fila.push(n);
        }
    }

    /// O som de notificação do Windows, se a pessoa pediu.
    fn toca(&self) {
        use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
        if self.cfg.som_aviso && som::SO.is_none() { unsafe { let _ = PlaySoundW(w!("SystemNotification"), None, SND_ALIAS | SND_ASYNC | SND_NODEFAULT); } }
    }

    fn passo_de(&mut self, c: Campo, d: i32) {
        let soma = |v: u32, passo: i32, a: i32, b: i32| (v as i32 + d * passo).clamp(a, b) as u32;
        // Horas e minutos dão a volta; durações param no limite.
        let gira = |v: u32, passo: i32, n: i32| (v as i32 + d * passo).rem_euclid(n) as u32;
        match c {
            Campo::Foco => self.cfg.foco = soma(self.cfg.foco, 5, 5, 120),
            Campo::Pausa => self.cfg.pausa = soma(self.cfg.pausa, 1, 1, 30),
            _ => if let Some(l) = self.edita.and_then(|i| self.cfg.lembretes.get_mut(i)) {
                l.quando = match (c, l.quando) {
                    (Campo::Cada, foco::Quando::Cada(m)) => foco::Quando::Cada(soma(m, 5, 5, 240)),
                    (Campo::Hora, foco::Quando::As(h, m)) => foco::Quando::As(gira(h, 1, 24), m),
                    (Campo::Minuto, foco::Quando::As(h, m)) => foco::Quando::As(h, gira(m, 5, 60)),
                    (_, q) => q,
                };
            },
        }
        self.pomo.ajusta(self.cfg.foco, self.cfg.pausa);
        if let Some(i) = self.edita { self.zera_conta(i) }
        self.cfg.salva();
    }

    /// A ilha nunca rouba o teclado; só o pega quando a pessoa clica para escrever, e devolve no fim.
    fn pede_teclado(&mut self, hwnd: HWND) {
        if self.digitando { return }
        self.digitando = true;
        if som::SO.is_some() { return }
        unsafe {
            // Se a ilha já está com o teclado, a janela a quem devolver é a de antes.
            let na_frente = GetForegroundWindow();
            if na_frente != hwnd { self.antes = na_frente }
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
    }
    fn devolve_teclado(&mut self) {
        let antes = std::mem::take(&mut self.antes);
        if !antes.is_invalid() && som::SO.is_none() { unsafe { let _ = SetForegroundWindow(antes); } }
    }
    /// Fecha a edição e grava. Um lembrete sem texto não serve para nada: sai da lista.
    fn fim_edicao(&mut self) {
        self.digitando = false;
        let Some(i) = self.edita.take() else { return };
        let Some(l) = self.cfg.lembretes.get_mut(i) else { return };
        l.texto = l.texto.trim().to_string();
        if l.texto.is_empty() {
            self.cfg.lembretes.remove(i);
            if i < self.contas.len() { self.contas.remove(i); }
            // Os avisos guardam a posição do lembrete, e a dos que vinham depois deste acabou de mudar.
            self.fila.retain(|a| a.tipo != TipoAlerta::Lembrete(i));
            for a in &mut self.fila { if let TipoAlerta::Lembrete(n) = &mut a.tipo { if *n > i { *n -= 1 } } }
        }
        self.cfg.salva();
    }
    fn tecla(&mut self, hwnd: HWND, c: u32) {
        if self.vista == Vista::Servicos && self.digitando {
            self.muda_tamanho(|a| {
                match c {
                    8 => { a.busca.pop(); }
                    27 if !a.busca.is_empty() => a.busca.clear(),
                    127 => a.busca.clear(), // Ctrl+Backspace
                    13 | 27 => { a.digitando = false; a.devolve_teclado() }
                    _ => if let Some(c) = char::from_u32(c).filter(|c| !c.is_control() && a.busca.chars().count() < 40) { a.busca.push(c) },
                }
                (a.rola_serv, a.conf_serv) = (0, None);
            });
            // Com o mouse já fora, ninguém mais fecharia a ilha. Depois do Enter a lista fica, para ser usada, até um clique fora.
            if !self.digitando && self.mouse.is_none() { unsafe { if c == 13 { SetTimer(Some(hwnd), T_FORA, 80, None); } else { SetTimer(Some(hwnd), T_FECHA, 280, None); } } }
            return self.redesenha(hwnd);
        }
        let (true, Some(i)) = (self.digitando, self.edita) else { return };
        let Some(l) = self.cfg.lembretes.get_mut(i) else { return };
        match c {
            8 => { l.texto.pop(); }
            13 | 27 => { if self.mouse.is_none() { unsafe { SetTimer(Some(hwnd), T_FECHA, 280, None); } } return self.clica(hwnd, Acao::LembFim) }
            _ => if let Some(c) = char::from_u32(c).filter(|c| !c.is_control() && l.texto.chars().count() < foco::TEXTO_MAX) { l.texto.push(c) },
        }
        self.redesenha(hwnd);
    }

    fn abre_guia(&mut self, hwnd: HWND) {
        abas::prepara();
        let navs = abas::navegadores();
        // Começa pelo primeiro navegador que ainda não está conectado.
        let qual = navs.iter().position(|n| !self.abas.tem(n.marca)).unwrap_or(0);
        self.guia = Guia { navs, qual, feito: [false; 2] };
        self.vai(hwnd, Vista::Guia);
    }
    fn falta_extensao(&self) -> bool { !self.abas.conectado() }

    /// Os canais 0 e 1 são a saída e o microfone; os outros, as linhas da lista.
    fn canal(&self, i: usize) -> Option<(Alvo, Volume)> {
        match i { 0 => Some((Alvo::Saida, self.som.saida.vol)), 1 => Some((Alvo::Entrada, self.som.entrada.vol)), i => self.linhas_som.get(i - 2).map(|l| (l.alvo.clone(), l.vol)) }
    }
    fn poe_volume(&mut self, i: usize, alvo: Alvo, v: Volume, so_mudo: bool) {
        match i { 0 => self.som.saida.vol = v, 1 => self.som.entrada.vol = v, i => if let Some(l) = self.linhas_som.get_mut(i - 2) { l.vol = v } }
        match alvo {
            Alvo::Aba(c, id) => self.abas.pede(c, id, v, so_mudo),
            a => { let _ = self.pede_som.send(if so_mudo { som::Pedido::Mudo(a, v.mudo) } else { som::Pedido::Pct(a, v.pct) }); }
        }
    }
    fn poe_pct(&mut self, i: usize, pct: f32) {
        let Some((alvo, v)) = self.canal(i) else { return };
        let pct = pct.round().clamp(0.0, 100.0);
        if pct == v.pct { return }
        // Mexer no volume de algo mudo também tira o mudo, como no Windows.
        if v.mudo { self.poe_volume(i, alvo.clone(), Volume { mudo: false, ..v }, true) }
        self.poe_volume(i, alvo, Volume { pct, mudo: false }, false);
    }
    fn puxa(&mut self, i: usize) {
        let (Some(m), Some((r, _))) = (self.mouse, self.zonas.iter().find(|z| z.1 == Acao::Pct(i))) else { return };
        self.poe_pct(i, (m.0 - r.left - FOLGA) / (r.right - r.left - 2.0 * FOLGA) * 100.0);
    }

    fn puxa_brilho(&mut self, i: usize) {
        let (Some(m), Some((r, _))) = (self.mouse, self.zonas.iter().find(|z| z.1 == Acao::Brilho(i))) else { return };
        self.brilho.poe(i, (m.0 - r.left - FOLGA) / (r.right - r.left - 2.0 * FOLGA) * 100.0);
    }

    /// Troca de tela só de passar o mouse. A ilha abre com o cursor já na faixa, então primeiro ele precisa
    /// andar um pouco por ela, ou sair e voltar; e parar um instante, para não trocar quem só está de passagem.
    fn passa_na_aba(&mut self, hwnd: HWND, lp: LPARAM, aba: Option<Vista>) {
        let x = na_tela(hwnd, lp).x;
        let ini = *self.aba_ini.get_or_insert(x);
        let soltou = !self.aba_livre && (aba.is_none() || (x - ini).abs() as f32 >= 14.0 * self.des.esc);
        self.aba_livre |= soltou;
        if aba == self.aba_sob && !soltou { return }
        self.aba_sob = aba;
        unsafe {
            let _ = KillTimer(Some(hwnd), T_ABA);
            if self.aba_livre && self.pressionou.is_none() && aba.is_some_and(|v| v != self.vista) { SetTimer(Some(hwnd), T_ABA, 120, None); }
        }
    }

    /// Roda do mouse: rola a lista quando ela não cabe; senão, muda o volume do controle sob o cursor.
    fn roda(&mut self, hwnd: HWND, passos: f32) {
        if let Some(Acao::Passo(c, _)) = self.zona().map(|z| self.zonas[z].1) { self.passo_de(c, passos.signum() as i32); return self.redesenha(hwnd) }
        if self.vista == Vista::Aberta && self.ver_picos {
            let fim = self.picos.lista().len().saturating_sub(desenho::PICOS_MAX) as f32;
            self.rola_picos = (self.rola_picos as f32 - passos.signum() * passos.abs().ceil()).clamp(0.0, fim) as usize;
            return self.redesenha(hwnd);
        }
        if self.vista == Vista::Servicos {
            let fim = self.servicos_a_vista().len().saturating_sub(desenho::SERV_MAX) as f32;
            self.rola_serv = (self.rola_serv as f32 - passos.signum() * passos.abs().ceil()).clamp(0.0, fim) as usize;
            return self.redesenha(hwnd);
        }
        if self.vista != Vista::Som { return }
        match self.zona().map(|z| self.zonas[z].1) {
            Some(Acao::Brilho(i)) => self.brilho.roda(i, passos),
            Some(Acao::Pct(i)) if i < 2 || self.linhas_som.len() <= desenho::SOM_MAX => if let Some((_, v)) = self.canal(i) { self.poe_pct(i, v.pct + passos * 4.0) },
            _ => {
                let fim = self.linhas_som.len().saturating_sub(desenho::SOM_MAX) as f32;
                self.rola = (self.rola as f32 - passos.signum() * passos.abs().ceil()).clamp(0.0, fim) as usize;
            }
        }
        self.redesenha(hwnd);
    }

    /// Tira a ilha de compartilhamentos, gravações e capturas; quem está na frente do PC continua vendo.
    /// O Windows anterior à versão 2004 não sabe fazer isso: aí a opção volta a ficar desmarcada.
    fn esconde_da_captura(&mut self, hwnd: HWND) {
        unsafe {
            if self.cfg.esconde && !self.fixa { self.cfg.esconde = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).is_ok() }
            if !self.cfg.esconde { let _ = SetWindowDisplayAffinity(hwnd, WDA_NONE); }
        }
    }

    fn acha_tela(&mut self) {
        self.tela = posicao::acha(&self.cfg.pos).no_tamanho(self.cfg.tamanho);
        self.des.esc = self.tela.esc;
    }

    /// Segue o cursor enquanto o botão está apertado. Só vira arrasto depois de uns pontos de movimento, senão é clique.
    fn arrasta(&mut self, hwnd: HWND, p: POINT) {
        let Some(ini) = self.pressionou else { return };
        if !self.arrasta {
            let longe = 6.0 * self.des.esc;
            if matches!(self.apertou, Some(Acao::Brilho(_))) { return }
            if matches!(self.apertou, Some(Acao::Desliza(_) | Acao::Pct(_) | Acao::Nada | Acao::AbaVai(_))) || ((p.x - ini.x) as f32).hypot((p.y - ini.y) as f32) < longe { return }
            self.arrasta = true;
            self.apertou = None;
            // Pegar na ilha acaba com o gesto do Ctrl: senão ela some da mão.
            if self.recua.ativo() { self.recua.larga(); unsafe { let _ = KillTimer(Some(hwnd), T_RECUA); } }
            // Encolhe na hora: arrastar a pílula mostra onde ela vai ficar.
            self.larga_aviso(hwnd, Vista::Repouso);
            self.recua.cobre = false;
            self.anim = None;
            unsafe { let _ = LoadCursorW(None, IDC_SIZEALL).map(|c| SetCursor(Some(c))); }
        }
        let Some(t) = posicao::sob(p).map(|t| t.no_tamanho(self.cfg.tamanho)) else { return };
        self.cfg.pos = t.solta(p, self.tam_pilula(false), self.tam_pilula(true).1);
        self.des.esc = t.esc;
        self.tela = t;
        self.redesenha(hwnd);
    }

    fn solta(&mut self) {
        self.pressionou = None;
        self.apertou = None;
        if std::mem::take(&mut self.arrasta) { self.cfg.salva(); recua::confere() }
    }

    /// Passar o mouse abre a ilha? Um aviso não some por isso; o do processador leva a quem está pesando, e o que mostra
    /// onde a ilha está convida a fazer exatamente isso.
    fn abre_com_o_mouse(&self) -> bool { self.vista == Vista::Repouso || self.vista == Vista::Alerta && matches!(self.alerta.tipo, TipoAlerta::Recurso | TipoAlerta::Aqui) }

    fn move_mouse(&mut self, hwnd: HWND, lp: LPARAM) {
        let e = self.des.esc;
        let nova = self.mouse.is_none();
        self.mouse = Some(((lp.0 & 0xffff) as i16 as f32 / e, (lp.0 >> 16 & 0xffff) as i16 as f32 / e));
        unsafe {
            if nova {
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 });
                let _ = KillTimer(Some(hwnd), T_FECHA);
                // Com o mouse em cima, o aviso foi visto.
                if self.vista == Vista::Alerta { let _ = KillTimer(Some(hwnd), T_ALERTA); self.espera = Default::default() }
                // Um toque de atraso evita abrir quando o mouse só passa por cima.
                if self.pressionou.is_none() && self.abre_com_o_mouse() { SetTimer(Some(hwnd), T_ABRE, if self.recua.cobre && self.vista == Vista::Repouso { recua::ABRE } else { 110 }, None); }
            }
        }
        if let Some(Acao::Brilho(i)) = self.apertou { self.puxa_brilho(i); return self.redesenha(hwnd) }
        match self.apertou { Some(Acao::Desliza(a)) => { self.desliza(a); return self.redesenha(hwnd) } Some(Acao::Pct(i)) => { self.puxa(i); return self.redesenha(hwnd) } _ => {} }
        if matches!(self.vista, Vista::Repouso | Vista::Alerta) { return }
        let z = self.zona();
        self.passa_na_aba(hwnd, lp, z.and_then(|z| if let Acao::Aba(v) = self.zonas[z].1 { Some(v) } else { None }));
        // Uma linha de app também muda de cor, mesmo fora do botão.
        let linha = self.mouse.map_or(0, |m| (m.1 / 35.0) as usize);
        let marca = Some(z.map_or(1000 + linha, |z| z));
        if marca != self.sob { self.sob = marca; self.redesenha(hwnd) }
    }
}

const TELA_APAGA: &str = "A tela volta a apagar";
fn aviso_aqui() -> Alerta { Alerta { titulo: "A ilha fica aqui".into(), texto: "Passe o mouse para abrir".into(), tipo: TipoAlerta::Aqui } }
/// O que dizer ao abrir. Quem acabou de atualizar já conhece a ilha, mesmo sem nunca ter gravado uma preferência.
fn ao_abrir(trocou: bool, primeira: bool) -> Vec<Alerta> {
    if trocou { vec![Alerta { titulo: "PC Island atualizada".into(), texto: format!("Versão {}", atualiza::VERSAO), tipo: TipoAlerta::Atualizada }] } else if primeira { vec![aviso_aqui()] } else { Vec::new() }
}
/// Já havia uma ilha aberta: pede que ela apareça.
fn chama_a_primeira() { unsafe { if let Ok(h) = FindWindowW(&HSTRING::from(CLASSE), None) { let _ = PostMessageW(Some(h), WM_AQUI, WPARAM(0), LPARAM(0)); } } }

/// A ilha de teste existe, mas nunca aparece.
fn mostra_janela(hwnd: HWND, sim: bool) { if som::SO.is_none() { unsafe { let _ = ShowWindow(hwnd, if sim { SW_SHOWNOACTIVATE } else { SW_HIDE }); } } }
thread_local!(static RECADOS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) });

fn na_tela(hwnd: HWND, lp: LPARAM) -> POINT {
    let mut p = POINT { x: (lp.0 & 0xffff) as i16 as i32, y: (lp.0 >> 16 & 0xffff) as i16 as i32 };
    unsafe { let _ = ClientToScreen(hwnd, &mut p); }
    p
}

fn com<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    // Algumas chamadas do Windows voltam para cá no meio de outra mensagem; nesse caso não há o que fazer.
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

unsafe extern "system" fn janela(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => { com(|a| match wp.0 {
            T_LEITURA => a.tique(hwnd),
            // Um aviso pode ter surgido entre o mouse chegar e agora. O do processador não leva à última tela usada.
            T_ABRE => { let _ = KillTimer(Some(hwnd), T_ABRE); if a.mouse.is_some() && a.pressionou.is_none() && a.abre_com_o_mouse() { a.vai(hwnd, if a.vista == Vista::Alerta { Vista::Aberta } else { a.ultima_vista }) } }
            T_FECHA => { let _ = KillTimer(Some(hwnd), T_FECHA); if a.mouse.is_none() && TELAS.iter().any(|t| t.0 == a.vista) && !a.fixa && !a.digitando { a.vai(hwnd, Vista::Repouso) } }
            T_ALERTA => a.fim_do_aviso(hwnd),
            T_SHIFT => { let (shift, outra) = recua::teclas(a.shift.no_meio()); a.tique_shift(hwnd, shift, outra, Instant::now()) }
            T_RECUA => { let mut p = POINT { x: i32::MIN, y: i32::MIN }; let _ = GetCursorPos(&mut p); a.tique_recua(hwnd, p, Instant::now()) }
            T_ABA => { let _ = KillTimer(Some(hwnd), T_ABA); if let (Some(v), true, true, false) = (a.aba_sob, a.mouse.is_some(), a.pressionou.is_none(), a.digitando) { a.vai(hwnd, v) } }
            // Com a leitura anterior ainda presa no driver, o próprio relógio tenta de novo daqui a pouco.
            T_PLACAS => if a.placas.comeca(Instant::now()) {
                let _ = KillTimer(Some(hwnd), T_PLACAS);
                let s = a.saida.clone();
                std::thread::spawn(move || s.manda(Evento::Placas(leitura::gpus())));
            },
            T_AVISO => { let _ = KillTimer(Some(hwnd), T_AVISO); a.aviso.clear(); a.redesenha(hwnd) }
            // A edição fica aberta até "Pronto" ou um clique fora da ilha.
            // O teclado já é da janela em que a pessoa clicou.
            T_FORA => if a.mouse.is_none() && a.apertou.is_none() && !a.fixa && GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 { a.antes = HWND::default(); a.vai(hwnd, Vista::Repouso) },
            _ => {}
        }); }
        WM_EVENTO => { com(|a| a.eventos(hwnd)); }
        // Chega no meio de qualquer coisa, então só guarda; a ilha lê na próxima mensagem.
        WM_COPYDATA => {
            let Some(r) = claude::recebe(lp) else { return LRESULT(0) };
            RECADOS.with(|f| f.borrow_mut().push(r));
            let _ = PostMessageW(Some(hwnd), WM_RECADO, WPARAM(0), LPARAM(0));
            return LRESULT(1);
        }
        WM_RECADO => { let v = RECADOS.with(|f| f.take()); com(|a| for r in &v { a.recado(hwnd, r) }); }
        WM_AQUI => { com(|a| a.aqui(hwnd)); }
        WM_FOTO if som::SO.is_some() => { com(|a| a.des.fotografa()); }
        WM_MOUSEMOVE => { let p = na_tela(hwnd, lp); com(|a| {
            if a.sumida() || a.vista == Vista::Repouso && a.pressionou.is_none() && recua::gesto(wp.0) { return a.sai_da_frente(hwnd) }
            a.move_mouse(hwnd, lp);
            a.arrasta(hwnd, p)
        }); }
        recua::WM_EMBAIXO => { com(|a| a.confere_traco(hwnd)); }
        WM_MOUSELEAVE => { com(|a| {
            if a.fixa { return }
            let _ = KillTimer(Some(hwnd), T_ABA);
            a.aba_sob = None;
            a.mouse = None;
            a.sob = None;
            let _ = KillTimer(Some(hwnd), T_ABRE);
            if a.vista == Vista::Alerta && a.alerta.tipo.dura().is_some() { SetTimer(Some(hwnd), T_ALERTA, 3000, None); }
            if TELAS.iter().any(|t| t.0 == a.vista) && a.pressionou.is_none() { SetTimer(Some(hwnd), T_FECHA, 280, None); a.redesenha(hwnd) }
        }); }
        WM_LBUTTONDOWN => {
            let p = na_tela(hwnd, lp);
            com(|a| {
                a.pressionou = Some(p);
                let _ = KillTimer(Some(hwnd), T_ABRE);
                a.move_mouse(hwnd, lp);
                a.apertou = a.zona().map(|z| a.zonas[z].1);
                if let Some(Acao::Brilho(i)) = a.apertou { a.puxa_brilho(i); a.redesenha(hwnd) }
                match a.apertou { Some(Acao::Desliza(x)) => { a.desliza(x); a.redesenha(hwnd) } Some(Acao::Pct(i)) => { a.puxa(i); a.redesenha(hwnd) } _ => {} }
            });
            SetCapture(hwnd);
        }
        WM_LBUTTONUP => {
            com(|a| {
                a.move_mouse(hwnd, lp);
                if a.arrasta || a.pressionou.is_none() { return a.solta() }
                a.pressionou = None;
                if matches!(a.vista, Vista::Repouso) { a.apertou = None; return a.vai(hwnd, a.ultima_vista) }
                let solta = a.zona().map(|z| a.zonas[z].1);
                match a.apertou.take() { Some(Acao::Desliza(_)) => { a.cfg.salva(); a.redesenha(hwnd) } Some(Acao::Pct(_)) => {} Some(x) if Some(x) == solta => a.clica(hwnd, x), _ => {} }
            });
            let _ = ReleaseCapture();
        }
        // Outro programa tomou o mouse no meio do arrasto: a ilha fica onde está.
        WM_CAPTURECHANGED => { com(|a| a.solta()); }
        WM_MOUSEWHEEL => { com(|a| a.roda(hwnd, (wp.0 >> 16) as i16 as f32 / 120.0)); }
        WM_RBUTTONUP => { com(|a| a.larga_aviso(hwnd, Vista::Editor)); }
        WM_SETCURSOR => {
            let mao = com(|a| a.zona().is_some_and(|z| a.zonas[z].1 != Acao::Nada)).unwrap_or(false);
            let _ = LoadCursorW(None, if mao { IDC_HAND } else { IDC_ARROW }).map(|c| SetCursor(Some(c)));
            return LRESULT(1);
        }
        WM_HOTKEY => { com(|a| a.atalho(hwnd, wp.0 as i32)); }
        WM_KEYDOWN | WM_SYSKEYDOWN if com(|a| a.grava.is_some()) == Some(true) => { com(|a| a.tecla_do_atalho(hwnd, wp.0 as u32)); }
        WM_CHAR => { com(|a| a.tecla(hwnd, wp.0 as u32)); }
        // Clicou em outra janela no meio da escrita: guarda o que foi escrito e volta a fechar sozinha.
        WM_KILLFOCUS => { com(|a| if a.grava.is_some() { a.antes = HWND::default(); a.fim_grava(hwnd); a.redesenha(hwnd) } else if a.digitando { a.muda_tamanho(|a| a.fim_edicao()); a.antes = HWND::default(); a.redesenha(hwnd); if a.mouse.is_none() { SetTimer(Some(hwnd), T_FECHA, 280, None); } }); }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
            if msg == WM_DISPLAYCHANGE { com(|a| a.refaz_brilho()); }
            com(|a| if !a.arrasta { a.acha_tela(); a.redesenha(hwnd) });
        }
        // Algo entrou no PC ou saiu dele (DBT_DEVNODES_CHANGED): pode ter sido uma placa de vídeo.
        WM_DEVICECHANGE if wp.0 == 7 => { SetTimer(Some(hwnd), T_PLACAS, leitura::Ronda::ESPERA, None); com(|a| a.placas.mexeu()); }
        WM_DESTROY => PostQuitMessage(0),
        // O Windows vai desligar e não espera o fim do programa.
        WM_ENDSESSION if wp.0 != 0 => { com(App::fecha); config::termina() }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

/// Tudo que a ilha faz para abrir, menos aparecer. Quem pergunta é a versão em uso, antes de dar o lugar a esta. Um driver
/// de vídeo travado não responde: aí a troca fica para depois.
pub fn confere() -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (itens, _) = leitura::itens(&leitura::gpus().unwrap_or_default(), true, true);
        let cfg = Config::le(&itens);
        let _ = (picos::Picos::le(), posicao::acha(&cfg.pos));
        let (hoje, guardado) = (limites::hoje(), guarda::le());
        if let Some(l) = guarda::separa(&guardado, hoje).1 { claude::Sessoes::volta(&l.sessoes, l.gravado, guarda::entrou(), Instant::now(), hoje); }
        let _ = tx.send(Desenho::novo(1.0).is_ok());
    });
    rx.recv_timeout(Duration::from_secs(10)).unwrap_or(false)
}

/// Solta os objetos de desenho aqui: depois do `main`, as bibliotecas do Windows já estão sendo descarregadas.
fn fim() -> Result<()> {
    if let Some(mut a) = APP.take() { a.fecha() }
    config::termina();
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if abas::eh_ponte(&args) { abas::ponte(); return Ok(()) }
    if claude::eh_gancho(&args) { claude::gancho(&args); return Ok(()) }
    if let Some(c) = atualiza::no_comeco(&args) { std::process::exit(c) }
    let trocou = args.get(1).is_some_and(|a| a == "--troca");
    unsafe {
        let _um = CreateMutexW(None, false, &HSTRING::from(format!("Local\\{CLASSE}")))?;
        if GetLastError() == ERROR_ALREADY_EXISTS { if !trocou { chama_a_primeira() } return Ok(()) }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let inst = GetModuleHandleW(None)?;
        let classe = HSTRING::from(CLASSE);
        let wc = WNDCLASSW { lpfnWndProc: Some(janela), hInstance: inst.into(), lpszClassName: PCWSTR(classe.as_ptr()), ..Default::default() };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, wc.lpszClassName, w!("PC Island"), WS_POPUP, 0, 0, LARG as i32, 1, None, None, Some(inst.into()), None)?;

        let gpus = leitura::gpus().unwrap_or_default();
        let distro = distro();
        let bateria = sensores::bateria();
        let (itens, i_apps) = leitura::itens(&gpus, distro.is_some(), bateria.is_some());

        let mut anima = BOOL(1);
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut anima).cast()), Default::default());
        let (pede, chega, saida) = inicia(hwnd);
        let abas = abas::Abas::default();
        if som::SO.is_none() { abas::atualiza() }
        abas::atende(abas.clone(), saida.clone());
        let s3 = saida.clone();
        monitor::vigia(move |nome, caiu| s3.manda(Evento::PlacaParada { nome, caiu }));
        let pede_som = som::inicia(saida.clone());
        let (s1, s2) = (saida.clone(), saida.clone());
        let pede_midia = midia::inicia(move |m| if som::SO.is_none() { s1.manda(Evento::Midia(m)) });
        // Nos testes, um uso de mentira: não dá para ligar o microfone de quem está no PC.
        if som::SO.is_some() { s2.manda(Evento::Uso(sensores::Uso { mic: Some("Google Chrome".into()), camera: Some("Google Chrome".into()) })) } else { sensores::vigia_uso(move |u| s2.manda(Evento::Uso(u))) }
        let primeira = config::primeira_vez();
        let mut cfg = Config::le(&itens);
        // Gravado já na primeira vez, o arquivo é o que impede as boas-vindas de se repetirem.
        if cfg.placas_novas(&gpus.iter().map(|g| (g.chave(), g.dedicada)).collect::<Vec<_>>()) || primeira { cfg.salva() }
        COM_CLAUDE.store(!cfg.claude.is_empty() || cfg.limites, Relaxed);
        COM_SERVICOS.store(cfg.servicos, Relaxed);
        // O programa mudou de pasta: os ganchos ainda chamam o lugar antigo.
        if !cfg.claude.is_empty() && std::env::current_exe().is_ok_and(|e| !e.display().to_string().eq_ignore_ascii_case(&cfg.claude)) { claude::muda(&saida, true) }
        let mut a = App {
            animar: anima.as_bool(), fixa: args.iter().any(|a| a == "--fixa"),
            fila: ao_abrir(trocou, primeira),
            limpa_em: som::SO.is_none().then(|| Instant::now() + Duration::from_secs(180)),
            ..App::nova(cfg, (itens, i_apps), gpus, distro, bateria, Fora { pede, chega, saida, pede_som, pede_midia, abas })?
        };
        // Desligado numa versão antiga, ou logo antes de a ilha fechar: a lista ainda pode estar no disco.
        if !a.cfg.picos { a.picos.esquece(); a.grava_picos() }
        let guardado = guarda::le();
        if !guardado.is_empty() { a.continua(&guardado, guarda::entrou(), limites::hoje()) }
        a.tot.le();
        a.esconde_da_captura(hwnd);
        a.liga_atalhos(hwnd);
        a.recua.vigia(hwnd, a.cfg.encolhe);
        a.confere_traco(hwnd);
        a.pinta(hwnd)?;
        APP.set(Some(a));
        mostra_janela(hwnd, true);
        SetTimer(Some(hwnd), T_LEITURA, 300, None);
        let mut lento = true;

        let mut m = MSG::default();
        loop {
            // Enquanto anima, um quadro por atualização da tela; fora disso, dorme até a próxima mensagem.
            let animando = com(|a| a.anim.is_some()).unwrap_or(false);
            if animando {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    if m.message == WM_QUIT { return fim() }
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                com(|a| { if a.anim.as_ref().is_some_and(|x| x.t() >= 1.0) { a.anim = None } a.redesenha(hwnd) });
                let _ = DwmFlush();
                continue;
            }
            if !GetMessageW(&mut m, None, 0, 0).as_bool() { return fim() }
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
            // A primeira leitura vem logo; depois entra o ritmo normal.
            if lento && m.message == WM_TIMER { lento = false; SetCoalescableTimer(Some(hwnd), T_LEITURA, 2000, None, 200); }
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    const H: HWND = HWND(std::ptr::null_mut());

    /// A ilha inteira em memória, com os avisos do Claude ligados: sem janela, e sem ninguém atendendo ao que ela pede.
    fn ilha() -> App {
        fn mudo<T: 'static>() -> Sender<T> { let (t, r) = std::sync::mpsc::channel(); std::mem::forget(r); t }
        let itens = leitura::itens(&[], false, false);
        let mut cfg = Config::padrao(&itens.0);
        (cfg.versoes, cfg.picos, cfg.claude) = (false, false, "x".into());
        let (_, chega, saida) = inicia(H);
        App::nova(cfg, itens, vec![], None, None, Fora { pede: mudo(), chega, saida, pede_som: mudo(), pede_midia: mudo(), abas: Default::default() }).unwrap()
    }
    fn aviso(titulo: &str, tipo: TipoAlerta) -> Alerta { Alerta { titulo: titulo.into(), texto: String::new(), tipo } }
    fn na_ilha(a: Alerta) -> App { let mut i = ilha(); i.alerta = a; i.vai(H, Vista::Alerta); i }
    /// O aviso na tela, se houver, e os que esperam a vez.
    fn avisos(a: &App) -> (Option<&str>, Vec<&str>) { ((a.vista == Vista::Alerta).then_some(a.alerta.titulo.as_str()), a.fila.iter().map(|f| f.titulo.as_str()).collect()) }

    #[test]
    fn a_noticia_nova_toma_o_lugar_do_aviso_da_mesma_sessao() {
        let r = |evento: &str, tipo: &str, texto: &str| [evento, "a", "loja", "cli", "", "", "", tipo, texto, ""].join("\u{1f}");
        let mut a = ilha();
        a.recado(H, &r("Stop", "", "Primeira resposta"));
        assert_eq!(avisos(&a), (None, vec!["loja terminou"]));
        a.alerta = a.fila.remove(0);
        a.vai(H, Vista::Alerta);
        a.recado(H, &r("Stop", "", "Segunda resposta"));
        assert_eq!((avisos(&a), a.alerta.texto.as_str()), ((Some("loja terminou"), vec![]), "Segunda resposta"));
        a.recado(H, &r("Notification", "permission_prompt", ""));
        assert_eq!(avisos(&a), (Some("loja espera você"), vec![]));
        a.recado(H, &r("UserPromptSubmit", "", ""));
        assert_eq!(avisos(&a), (None, vec![]), "a pessoa respondeu");
    }

    #[test]
    fn o_fim_da_pausa_toma_o_lugar_do_fim_do_foco() {
        let mut a = ilha();
        (a.cfg.foco, a.cfg.pausa, a.pomo) = (0, 0, foco::Pomodoro::novo(0)); // cada etapa acaba na hora
        a.pomo.alterna(Instant::now());
        a.tique_foco(H);
        a.alerta = a.fila.remove(0);
        a.vai(H, Vista::Alerta);
        assert_eq!(avisos(&a), (Some("Foco concluído"), vec![]));
        a.tique_foco(H);
        assert_eq!(avisos(&a), (Some("Pausa encerrada"), vec![]));
    }

    #[test]
    fn o_que_ninguem_respondeu_volta_depois() {
        for (tipo, volta) in [(TipoAlerta::Lembrete(0), true), (TipoAlerta::Placa(false), true), (TipoAlerta::FimFoco, true), (TipoAlerta::Claude(1), false)] {
            let espera = if volta { vec!["x"] } else { vec![] };
            let mut a = na_ilha(aviso("x", tipo));
            a.atalho(H, atalhos::ABRIR);
            assert_eq!((a.vista, avisos(&a)), (Vista::Aberta, (None, espera.clone())), "pelo atalho, {tipo:?}");
            let mut a = na_ilha(aviso("x", tipo));
            a.larga_aviso(H, Vista::Editor);
            assert_eq!(avisos(&a), (None, espera.clone()), "pelo botão direito, {tipo:?}");
            // Com a ilha na mão, ele não aparece de novo.
            let mut a = na_ilha(aviso("x", tipo));
            a.pressionou = Some(POINT { x: 100, y: 10 });
            a.arrasta(H, POINT { x: 160, y: 10 });
            a.tique(H);
            assert_eq!((a.arrasta, avisos(&a)), (true, (None, espera.clone())), "arrastando, {tipo:?}");
        }
    }

    /// O mouse chega à pílula, e o aviso surge antes de ela abrir.
    #[test]
    fn o_aviso_que_acabou_de_surgir_nao_some_ao_abrir() {
        for (tipo, fica) in [(TipoAlerta::Lembrete(0), true), (TipoAlerta::Placa(true), true), (TipoAlerta::Recurso, false)] {
            let mut a = ilha();
            a.move_mouse(H, LPARAM(5 | 5 << 16));
            a.alerta = aviso("x", tipo);
            a.vai(H, Vista::Alerta);
            APP.set(Some(a));
            unsafe { janela(H, WM_TIMER, WPARAM(T_ABRE), LPARAM(0)); }
            assert_eq!(APP.take().unwrap().vista, if fica { Vista::Alerta } else { Vista::Aberta }, "{tipo:?}");
        }
    }

    #[test]
    fn a_placa_que_falha_enquanto_a_pessoa_segura_uma_barra() {
        let mut a = ilha();
        a.vai(H, Vista::Tema);
        (a.pressionou, a.apertou) = (Some(POINT { x: 100, y: 10 }), Some(Acao::Desliza(Qual::Aberta)));
        a.arrasta(H, POINT { x: 160, y: 10 });
        a.placa_falhou(H, "RTX 5070 Ti".into(), true);
        a.arrasta(H, POINT { x: 162, y: 10 });
        assert_eq!((avisos(&a), a.arrasta, a.cfg.pos.is_none()), ((Some("RTX 5070 Ti está falhando"), vec![]), false, true));
    }

    #[test]
    fn coberto_num_jogo_o_aviso_da_placa_volta_e_os_outros_esperam() {
        let mut a = ilha();
        (a.cfg.jogo, a.jogo_pid, a.fora_do_jogo) = (true, 1, 0);
        a.placa_falhou(H, "RTX 5070 Ti".into(), true);
        a.fila.push(aviso("Remédio", TipoAlerta::Lembrete(0)));
        a.mostra_ja(H, aviso("Microfone mudo", TipoAlerta::Mic));
        assert_eq!(avisos(&a), (Some("Microfone mudo"), vec!["RTX 5070 Ti está falhando", "Remédio"]));
        a.fim_do_aviso(H);
        a.tique(H);
        assert_eq!(avisos(&a), (Some("RTX 5070 Ti está falhando"), vec!["Remédio"]));
        // Duas placas ao mesmo tempo: a segunda não apaga a primeira. O Ok é de cada uma.
        a.placa_falhou(H, "Arc".into(), true);
        assert_eq!(avisos(&a), (Some("Arc está falhando"), vec!["RTX 5070 Ti está falhando", "Remédio"]));
        a.clica(H, Acao::AvisoOk);
        a.tique(H);
        a.clica(H, Acao::AvisoOk);
        a.placa_falhou(H, "RTX 5070 Ti".into(), true);
        assert_eq!(avisos(&a), (None, vec!["Remédio"]), "com Ok, ela não repete");
    }

    #[test]
    fn o_resultado_nao_se_perde_atras_da_pergunta() {
        let l = |n: &str| Linha { nome: n.into(), exes: vec![], n: 1, mem: 1.0, cpu: 0.0, gpu: 0.0, protegido: false };
        let mut a = ilha();
        a.vai(H, Vista::Aberta);
        // A pessoa mandou encerrar A e, antes da resposta, clicou em Encerrar B.
        (a.linhas, a.conf, a.aviso) = (vec![l("A"), l("B")], Some(1), "Encerrando A…".into());
        a.saida.manda(Evento::Aviso("Parte de A continua aberta".into()));
        a.eventos(H);
        assert_eq!((a.aviso.as_str(), avisos(&a)), ("", (None, vec!["Parte de A continua aberta"])));
        a.clica(H, Acao::Cancela);
        a.saida.manda(Evento::Aviso("C encerrado".into()));
        a.eventos(H);
        assert_eq!((a.aviso.as_str(), a.fila.len()), ("C encerrado", 1), "sem pergunta, aparece ali mesmo");
    }

    #[test]
    fn o_alerta_e_o_pico_dizem_o_que_pesou_no_wsl() {
        let chega = |a: &mut App, por, v: f32, dentro: &[(&str, f32)]| {
            a.vai(H, Vista::Repouso);
            a.saida.manda(Evento::Alerta { por, culpado: Some(("WSL".into(), v)), dentro: dentro.iter().map(|d| (d.0.into(), d.1)).collect() });
            a.eventos(H);
            (a.vista, a.alerta.texto.clone())
        };
        let mut a = ilha();
        assert_eq!(chega(&mut a, Por::Cpu, 54.0, &[("loja", 60.0)]), (Vista::Alerta, "WSL usa 54%, mais em loja".into()));
        assert_eq!(chega(&mut a, Por::Cpu, 54.0, &[]), (Vista::Alerta, "WSL usa 54%".into()), "o WSL não respondeu a tempo");
        assert_eq!(chega(&mut a, Por::Mem, 12.6, &[("cache", 9.1)]), (Vista::Alerta, "WSL usa 12,6 GB, 9 são cache".into()));

        // Um pico de verdade, com a resposta chegando pela fila da ilha.
        let t = limites::hoje() - 60;
        for i in 0..16 { if a.picos.tique(99.0, 50.0, t + i * 2) == picos::Passo::Amostra { a.picos.amostra(&[("WSL".into(), 64.0, 9.0)], t + i * 2) } }
        assert_eq!(a.picos.quer_dentro(), Some(picos::Tipo::Cpu));
        a.saida.manda(Evento::Projetos(Por::Cpu, vec![("loja".into(), 60.0), ("painel".into(), 32.0)]));
        a.eventos(H);
        assert_eq!(a.picos.lista()[0].detalhe(), "WSL (loja e painel), 64%");
    }

    #[test]
    fn o_alerta_que_esperou_o_wsl_nao_mente_nem_some() {
        let alerta = |a: &mut App| { a.saida.manda(Evento::Alerta { por: Por::Cpu, culpado: Some(("WSL".into(), 54.0)), dentro: vec![] }); a.eventos(H) };
        let cheio = || { let mut a = ilha(); a.tot.cpu = 97.0; for _ in 0..10 { a.vigia() } assert!(a.vigia[0].avisado); a };
        // Nos 2 s da pergunta, o processador já baixou: o título continua com o número que fez avisar.
        let mut a = cheio();
        a.tot.cpu = 35.0;
        alerta(&mut a);
        assert_eq!((a.vista, a.alerta.titulo.as_str()), (Vista::Alerta, "CPU em 97%"));
        // Nesse meio tempo entrou outro aviso: este fica para depois, e não para daqui a 10 minutos.
        let mut a = cheio();
        a.alerta = aviso("loja terminou", TipoAlerta::Placa(true));
        a.vai(H, Vista::Alerta);
        alerta(&mut a);
        assert_eq!(a.alerta.titulo, "loja terminou");
        assert!(!a.vigia[0].avisado, "o aviso não saiu");
        a.vai(H, Vista::Repouso);
        a.vigia();
        assert!(a.vigia[0].avisado, "pergunta de novo");
        alerta(&mut a);
        assert_eq!(a.alerta.titulo, "CPU em 97%");
    }

    #[test]
    fn o_lembrete_que_sai_nao_leva_o_aviso_dos_outros() {
        let mut a = ilha();
        a.vai(H, Vista::Foco);
        a.cfg.lembretes = ["um", "", "três"].map(|t| foco::Lembrete { ligado: true, quando: foco::Quando::Cada(60), texto: t.into() }).to_vec();
        a.edita = Some(1);
        a.fila = ["um", "vazio", "três"].iter().enumerate().map(|(i, t)| aviso(t, TipoAlerta::Lembrete(i))).collect();
        a.vai(H, Vista::Repouso);
        assert_eq!(a.fila.iter().map(|a| (a.titulo.as_str(), a.tipo)).collect::<Vec<_>>(), [("um", TipoAlerta::Lembrete(0)), ("três", TipoAlerta::Lembrete(1))]);
        assert_eq!(a.cfg.lembretes.len(), 2);
    }

    /// Guardado ao abrir a ilha pelo atalho, o aviso de um lembrete que a pessoa desliga não volta.
    #[test]
    fn o_lembrete_desligado_nao_volta() {
        let mut a = na_ilha(aviso("Beber água", TipoAlerta::Lembrete(1)));
        a.atalho(H, atalhos::ABRIR);
        a.fila.push(aviso("Pausa", TipoAlerta::Lembrete(0)));
        a.clica(H, Acao::LembLiga(1));
        assert_eq!(avisos(&a), (None, vec!["Pausa"]));
    }

    #[test]
    fn a_tela_ligada_soma_com_o_claude_e_para_sozinha() {
        let bat = |pct, carregando| Some(sensores::Bateria { pct, carregando, resta_min: None });
        let mut a = ilha();
        a.vai(H, Vista::Foco);
        assert_eq!((a.motivos(), a.frase_tela().as_str()), ((false, false), "Manter a tela ligada"));
        let clica = |a: &mut App, h| { a.perguntou = None; a.clica(H, Acao::TelaLigada(h)) };
        clica(&mut a, 2);
        a.clica(H, Acao::TelaLigada(0));
        assert!(a.motivos() == (false, true) && a.frase_tela().starts_with("Tela ligada até "), "o segundo clique de um clique duplo não para");
        a.cfg.acordado = true;
        a.recado(H, &["UserPromptSubmit", "a", "loja", "cli", "", "", "", "", "", ""].join("\u{1f}"));
        assert_eq!(a.motivos(), (true, true));
        clica(&mut a, 0);
        assert_eq!(a.motivos(), (true, false), "parar a tela não solta o Claude");
        // O prazo que venceu acaba sem dizer nada: a pessoa sabia a hora.
        a.tela_ate = Some(acordado::Prazo::novo(0, Instant::now(), 0));
        a.segura_acordado(H);
        assert_eq!((a.motivos(), a.fila.len()), ((true, false), 0));
        clica(&mut a, 1);
        a.bateria = bat(15, true);
        a.segura_acordado(H);
        assert!(a.motivos() == (true, true) && a.frase_tela().starts_with("Tela ligada até "), "na tomada, a carga não importa");
        a.bateria = bat(16, false);
        a.segura_acordado(H);
        assert!(a.motivos() == (true, true) && a.frase_tela().ends_with(". Na bateria, o Windows pode apagar antes"));
        a.bateria = bat(15, false);
        for _ in 0..2 { a.segura_acordado(H) }
        assert_eq!((a.motivos(), avisos(&a)), ((false, false), (None, vec!["A tela volta a apagar: bateria em 15%"])), "avisa uma vez");
        assert_eq!(a.frase_tela(), "Carregue a bateria para manter a tela ligada");
        // De volta à tomada e ligada outra vez, com o aviso ainda na fila.
        a.bateria = bat(15, true);
        clica(&mut a, 4);
        assert_eq!((a.motivos(), avisos(&a)), ((true, true), (None, vec![])), "o aviso antigo já não é verdade");
    }

    #[test]
    fn uma_leitura_que_falhou_nao_e_a_ultima_da_bateria() {
        let mut a = ilha();
        a.le_bateria();
        assert!(a.bateria.is_none(), "num PC sem bateria, nada é lido");
        (a.itens, a.i_apps) = leitura::itens(&[], false, true);
        a.le_bateria();
        assert_eq!(a.bateria.is_some(), sensores::bateria().is_some());
    }

    #[test]
    fn abrir_de_novo_mostra_onde_a_ilha_esta() {
        let chama = |a: App| { APP.set(Some(a)); unsafe { janela(H, WM_AQUI, WPARAM(0), LPARAM(0)); } APP.take().unwrap() };
        let mut a = chama(ilha());
        assert_eq!((avisos(&a), a.alerta.texto.as_str()), ((Some("A ilha fica aqui"), vec![]), "Passe o mouse para abrir"));
        // O mouse abre, como o aviso promete.
        a.move_mouse(H, LPARAM(5 | 5 << 16));
        APP.set(Some(a));
        unsafe { janela(H, WM_TIMER, WPARAM(T_ABRE), LPARAM(0)); }
        let a = chama(APP.take().unwrap());
        assert_eq!((a.vista, a.fila.len()), (Vista::Aberta, 0), "já aberta, fica como está");
        // Um lembrete na tela não se perde, e abrir muitas vezes não empilha avisos.
        let a = chama(chama(na_ilha(aviso("Remédio", TipoAlerta::Lembrete(0)))));
        assert_eq!(avisos(&a), (Some("A ilha fica aqui"), vec!["Remédio"]));
        // Clicar ou tocar no aviso também abre.
        let mut a = chama(ilha());
        a.clica(H, Acao::AvisoOk);
        assert_eq!(a.vista, Vista::Aberta);
        // Aberto duas vezes seguidas na primeira vez: um aviso só.
        let mut a = ilha();
        a.fila = ao_abrir(false, true);
        assert_eq!(avisos(&chama(a)), (Some("A ilha fica aqui"), vec![]));
        // Na primeira abertura de todas ele aparece sozinho, menos logo depois de uma atualização.
        let tipos = |trocou, primeira| ao_abrir(trocou, primeira).iter().map(|a| a.tipo).collect::<Vec<_>>();
        assert_eq!([tipos(false, true), tipos(false, false), tipos(true, true)], [vec![TipoAlerta::Aqui], vec![], vec![TipoAlerta::Atualizada]]);
    }

    #[test]
    fn a_extensao_antiga_pede_para_recarregar_uma_vez() {
        let chega = |a: &mut App| { for _ in 0..2 { a.saida.manda(Evento::Abas) } a.eventos(H); a.fila.len() };
        for (versoes, n) in [(&["1.5"][..], 1), (&["1.6"], 0), (&["1.5", "1.6"], 0), (&[], 0)] {
            let mut a = ilha();
            a.abas = abas::Abas::com(versoes);
            assert_eq!(chega(&mut a), n, "{versoes:?}");
            // Recarregada antes de o aviso aparecer, ele não tem mais o que dizer.
            a.abas = abas::Abas::com(&["1.6"]);
            assert_eq!(chega(&mut a), 0, "{versoes:?}");
        }
    }

    /// Uma ilha com WSL ligado e o disco com tantos GB livres de 920.
    fn com_wsl(livre: f32) -> App {
        let mut a = ilha();
        a.distro = Some("Ubuntu".into());
        (a.itens, a.i_apps) = leitura::itens(&[], true, false);
        a.cfg.aberta.push("wsl".into());
        a.wsl = Wsl::Ligado(3.8);
        a.chegou_disco(H, medida(livre));
        a
    }
    fn medida(livre: f32) -> disco::Noticia { disco::Noticia::Medida(disco::Medida { letra: 'C', livre, total: 920.0, wsl: Some(271.0) }) }
    /// Espera a resposta de uma ação de mentira.
    fn ate(a: &mut App, pronto: impl Fn(&App) -> bool) { for _ in 0..60 { a.eventos(H); if pronto(a) { return } std::thread::sleep(Duration::from_millis(50)) } panic!("não respondeu") }

    #[test]
    fn o_disco_apertado_ganha_uma_linha_e_avisa_uma_vez() {
        let mut a = com_wsl(120.0);
        let alta = |a: &App| a.tam(Vista::Aberta).1;
        let normal = alta(&a);
        a.chegou_disco(H, medida(81.0));
        assert_eq!((alta(&a) - normal, a.fila.len()), (56.0, 0));
        // Enquanto espera a vez, ele acompanha o disco e ainda não conta como dado: o PC pode desligar antes.
        for (livre, n) in [(45.0, 1), (40.0, 1), (48.0, 1), (120.0, 0), (44.0, 1)] {
            a.chegou_disco(H, medida(livre));
            assert_eq!((a.fila.len(), a.cfg.disco_avisado), (n, false), "{livre}");
        }
        assert_eq!((a.fila[0].titulo.as_str(), a.fila[0].texto.as_str()), ("Restam 44 GB no disco C:", "O WSL ocupa 271 GB"));
        a.alerta = a.fila.remove(0);
        a.vai(H, Vista::Alerta);
        assert!(a.cfg.disco_avisado, "apareceu");
        for (livre, n, avisado) in [(43.0, 0, true), (48.0, 0, true), (120.0, 0, false), (42.0, 1, false)] {
            a.chegou_disco(H, medida(livre));
            assert_eq!((a.fila.len(), a.cfg.disco_avisado), (n, avisado), "depois de visto, {livre}");
        }
        // Coberto por outro aviso, o que voltou para a fila não some na medida seguinte.
        a.cfg.disco_avisado = true;
        a.chegou_disco(H, medida(41.0));
        assert_eq!(a.fila.len(), 1);
        // Guardado nas preferências: a ilha que abre de novo não repete.
        let mut b = com_wsl(120.0);
        b.cfg.disco_avisado = true;
        b.chegou_disco(H, medida(47.0));
        assert!(b.fila.is_empty());
    }

    #[test]
    fn limpar_o_docker_mede_pergunta_e_so_entao_apaga() {
        use disco::Etapa;
        let mut a = com_wsl(81.0);
        assert_eq!(a.docker_pronto(), None, "ainda não perguntou");
        a.chegou_disco(H, disco::Noticia::Docker(true));
        assert_eq!(a.docker_pronto(), Some(true));
        a.vai(H, Vista::Aberta);
        // Sem a pergunta na tela, apagar não faz nada.
        a.clica(H, Acao::DiscoApaga);
        assert_eq!(a.disco.etapa, Etapa::Nada);
        a.clica(H, Acao::DiscoMede);
        ate(&mut a, |a| a.disco.etapa == Etapa::Pergunta(77.0));
        a.clica(H, Acao::DiscoApaga);
        assert_eq!(a.disco.etapa, Etapa::Pergunta(77.0), "o segundo clique de um clique duplo");
        a.clica(H, Acao::DiscoNao);
        assert_eq!(a.disco.etapa, Etapa::Nada);
        (a.disco.etapa, a.perguntou) = (Etapa::Pergunta(77.0), Some(Instant::now() - Duration::from_secs(5)));
        a.clica(H, Acao::DiscoApaga);
        assert_eq!(a.disco.etapa, Etapa::Limpando);
        ate(&mut a, |a| a.disco.etapa == Etapa::Nada);
        assert_eq!(a.fila.iter().map(|f| f.titulo.as_str()).chain([a.aviso.as_str()]).find(|s| !s.is_empty()), Some("77 GB de sobra apagados. O WSL reusa antes de crescer"));
        // Sair da tela desiste da pergunta, e a que chega tarde não aparece.
        a.disco.etapa = Etapa::Pergunta(77.0);
        a.vai(H, Vista::Repouso);
        assert_eq!(a.disco.etapa, Etapa::Nada);
        a.chegou_disco(H, disco::Noticia::Sobra(Ok(77.0)));
        assert_eq!(a.disco.etapa, Etapa::Nada);
        // Quem foi parar o WSL no meio da medida não ganha uma segunda pergunta, nem a que sobra depois de ele parar.
        a.vai(H, Vista::Aberta);
        a.clica(H, Acao::WslPara);
        a.chegou_disco(H, disco::Noticia::Sobra(Ok(77.0)));
        assert_eq!((a.disco.etapa, a.conf_wsl), (Etapa::Nada, true));
        // Confirmada a parada, também não; mas liberar o cache no meio não desiste da limpeza.
        for (faz, pergunta) in [(PARANDO, false), ("Liberando o cache…", true)] {
            (a.conf_wsl, a.wsl, a.aviso) = (false, Wsl::Ocupado(faz), String::new());
            a.chegou_disco(H, disco::Noticia::Sobra(Ok(77.0)));
            assert_eq!(a.disco.etapa == Etapa::Pergunta(77.0), pergunta, "{faz}");
            a.chegou_disco(H, disco::Noticia::Sobra(Err("não deu")));
            assert_eq!(a.aviso == "não deu", pergunta, "{faz}");
        }
        a.wsl = Wsl::Ligado(3.8);
        (a.conf_wsl, a.disco.etapa) = (false, Etapa::Pergunta(77.0));
        a.saida.manda(Evento::WslFim(None, "WSL parado".into()));
        ate(&mut a, |a| matches!(a.wsl, Wsl::Parado));
        assert_eq!(a.disco.etapa, Etapa::Nada);
        a.chegou_disco(H, disco::Noticia::Sobra(Ok(77.0)));
        assert_eq!(a.disco.etapa, Etapa::Nada);
        assert_eq!(a.docker_pronto(), Some(false), "parado, só ver o que ocupa");
    }

    #[test]
    fn parar_o_wsl_conta_o_que_cai_e_marca_as_conversas() {
        let mut a = com_wsl(120.0);
        let r = |id: &str, wsl: &str| ["UserPromptSubmit", id, "loja", "cli", "", "", "", "", "", "", wsl].join("\u{1f}");
        for (id, wsl) in [("a", "1"), ("b", "")] { a.recado(H, &r(id, wsl)) }
        a.vai(H, Vista::Aberta);
        a.clica(H, Acao::WslPara);
        assert_eq!(o_que_cai(a.claude.no_wsl(), a.servicos_no_wsl()).as_deref(), Some("1 conversa do Claude vai parar no meio"));
        a.perguntou = None;
        a.clica(H, Acao::WslConfirma);
        ate(&mut a, |a| matches!(a.wsl, Wsl::Parado));
        assert_eq!(a.claude.v.iter().map(|s| s.linha()).collect::<Vec<_>>(), ["Parou junto com o WSL", "Trabalhando"]);
        assert_eq!(a.claude.novas(), 0);
    }

    #[test]
    fn a_queda_avisa_uma_vez_e_a_conversa_que_volta_aposenta_o_aviso() {
        let hoje = limites::hoje();
        let linha = |estado: &str, id: &str| format!("{estado}\t0\t{0}\t{0}\t{0}\tterminal\t{id}\tloja\t\n", hoje - 700);
        let arquivo = |n: usize| format!("gravado\t{}\npomodoro\tfoco\t2\t900\t1\t1\n{}{}", hoje - 600, linha("fim", "z"), ["a", "b", "c"][..n].iter().map(|i| linha("trabalha", i)).collect::<String>());
        let abre = |n, entrou| { let mut a = ilha(); a.continua(&arquivo(n), entrou, hoje); a };
        // Só a ilha fechou.
        let a = abre(1, Some(hoje - 9000));
        assert_eq!((avisos(&a), a.claude.trabalhando(), a.claude.v.len(), a.pomo.andou()), ((None, vec![]), 1, 2, false));
        // Sem saber a hora da entrada, não inventa uma queda.
        assert_eq!(avisos(&abre(1, None)), (None, vec![]));
        assert_eq!(avisos(&abre(0, Some(hoje - 60))), (None, vec![]), "ninguém estava no meio");
        assert_eq!(abre(3, Some(hoje - 60)).fila[0].texto, "3 conversas do Claude pararam no meio");
        let mut a = abre(1, Some(hoje - 60));
        let titulo = guarda::titulo(hoje - 60, hoje, limites::fuso());
        assert_eq!((avisos(&a), a.fila[0].texto.as_str(), a.claude.trabalhando()), ((None, vec![titulo.as_str()]), "1 conversa do Claude parou no meio", 0));
        a.alerta = a.fila.remove(0);
        a.vai(H, Vista::Alerta);
        assert_eq!(a.alerta.botoes().iter().map(|b| (b.0, b.1)).collect::<Vec<_>>(), [("Ver", Acao::Aba(Vista::Claude)), ("Ok", Acao::AvisoOk)]);
        a.recado(H, &["UserPromptSubmit", "a", "loja", "cli", "", "", "", "", "", ""].join("\u{1f}"));
        assert_eq!((avisos(&a), a.claude.trabalhando()), ((None, vec![]), 1));
        // Já vista na aba, a conversa não precisa mais do aviso que esperava; e desligar os avisos leva o dele.
        let mut a = abre(1, Some(hoje - 60));
        a.clica(H, Acao::ClaudeVai(a.claude.v.iter().find(|s| s.caiu).unwrap().n));
        a.cfg.jogo = false;
        a.olha_a_frente();
        assert_eq!(avisos(&a), (None, vec![]));
        let mut a = abre(1, Some(hoje - 60));
        a.saida.manda(Evento::ClaudeMudou { liga: false, ok: true, texto: String::new() });
        a.eventos(H);
        assert!(!a.fila.iter().any(|a| a.tipo == TipoAlerta::Queda));
        // Com os avisos desligados, nada volta, e o arquivo sai do disco.
        let mut a = ilha();
        let (pede, chega) = std::sync::mpsc::channel();
        (a.pede, a.cfg.claude) = (pede, String::new());
        a.continua(&arquivo(1), Some(hoje - 60), hoje);
        assert!(a.claude.v.is_empty() && a.fila.is_empty() && matches!(chega.try_recv(), Ok(Pedido::GravaSessoes(t)) if t.is_empty()));
    }

    #[test]
    fn as_sessoes_vao_para_o_disco_so_quando_mudam() {
        let mut a = ilha();
        let (pede, chega) = std::sync::mpsc::channel();
        a.pede = pede;
        let gravou = |a: &mut App| { a.guarda_sessoes(); chega.try_iter().filter_map(|p| if let Pedido::GravaSessoes(t) = p { Some(t) } else { None }).collect::<Vec<_>>() };
        assert!(gravou(&mut a).is_empty());
        a.recado(H, &["UserPromptSubmit", "a", "loja", "cli", "", "", "", "", "", ""].join("\u{1f}"));
        let t = gravou(&mut a);
        assert!(t.len() == 1 && t[0].starts_with("gravado\t") && t[0].contains("\ntrabalha\t0\t"), "{t:?}");
        assert!(gravou(&mut a).is_empty(), "parada, não escreve");
        a.saida.manda(Evento::ClaudeMudou { liga: false, ok: true, texto: String::new() });
        a.eventos(H);
        assert_eq!(gravou(&mut a), [""], "desligar apaga o arquivo");
    }

    /// O brilho na tela Som, com o monitor de exemplo: a roda e o arrasto mudam, a lista de aparelhos esconde, sair solta.
    #[test]
    fn o_brilho_do_monitor_na_tela_som() {
        let mut a = ilha();
        let vazia = a.tam(Vista::Som).1;
        a.vai(H, Vista::Som);
        a.eventos(H);
        assert_eq!((a.brilho.telas.len(), a.brilho.pct(0)), (1, Some(60.0)));
        assert!(a.tam(Vista::Som).1 > vazia);
        let r = a.zonas.iter().find(|z| z.1 == Acao::Brilho(0)).expect("a linha não apareceu").0;
        let em = |a: &mut App, f: f32| a.mouse = Some((r.left + FOLGA + (r.right - r.left - 2.0 * FOLGA) * f, (r.top + r.bottom) / 2.0));
        em(&mut a, 0.5);
        a.roda(H, 1.0);
        assert_eq!(a.brilho.pct(0), Some(64.0));
        for (f, p) in [(0.25, 25.0), (-1.0, 5.0), (2.0, 100.0)] { em(&mut a, f); a.puxa_brilho(0); assert_eq!(a.brilho.pct(0), Some(p)) }
        // Um arrasto na barra não leva a ilha junto.
        (a.apertou, a.pressionou) = (Some(Acao::Brilho(0)), Some(POINT { x: 0, y: 0 }));
        a.arrasta(H, POINT { x: 300, y: 0 });
        assert!(!a.arrasta);
        a.solta();
        a.escolhe = Some(true);
        a.redesenha(H);
        assert!(!a.zonas.iter().any(|z| z.1 == Acao::Brilho(0)));
        assert_eq!(a.tam(Vista::Som).1, vazia);
        // Mudou alguma tela do PC: o que valia antes sai na hora, e a lista vem de novo.
        a.escolhe = None;
        a.refaz_brilho();
        assert!(a.brilho.telas.is_empty());
        a.eventos(H);
        assert_eq!(a.brilho.pct(0), Some(60.0));
        a.vai(H, Vista::Foco);
        assert!(a.brilho.telas.is_empty());
        a.refaz_brilho();
        a.eventos(H);
        assert!(a.brilho.telas.is_empty(), "fora da tela Som não fala com monitor nenhum");
        // Uma resposta que chega com a tela já fechada não vale.
        a.vai(H, Vista::Som);
        a.vai(H, Vista::Foco);
        a.eventos(H);
        assert!(a.brilho.telas.is_empty());
    }

    /// A chamada começa e acaba com a pessoa segurando uma barra de volume.
    #[test]
    fn o_microfone_da_chamada_nao_se_perde_num_arrasto() {
        let mut a = ilha();
        a.vai(H, Vista::Som);
        a.eventos(H);
        let (alta, vol) = (a.tam(Vista::Som).1, a.som.saida.vol);
        for (chamada, sobra) in [("Fone", 18.0), ("", 0.0)] {
            a.apertou = Some(Acao::Pct(0));
            a.saida.manda(Evento::Som(som::Estado { chamada: chamada.into(), saida: som::Ponta { vol: Volume { pct: 1.0, mudo: true }, ..Default::default() }, ..Default::default() }));
            a.eventos(H);
            assert_eq!((a.som.chamada.as_str(), a.tam(Vista::Som).1 - alta), (chamada, sobra));
            assert_eq!(a.som.saida.vol, vol, "a barra continua com quem a segura");
        }
    }

    #[test]
    fn o_nome_da_aba_leva_ate_ela() {
        let nomes = |a: &App| a.zonas.iter().filter_map(|(r, z)| if let Acao::AbaVai(n) = z { Some((*n, r.right)) } else { None }).collect::<Vec<_>>();
        let linha = |nome: &str, alvo| LinhaSom { nome: nome.into(), vol: Volume { pct: 100.0, mudo: false }, alvo, recuo: false, tocando: true };
        let mut a = ilha();
        a.abas = abas::Abas::com(&["1.6", "1.7"]);
        a.vai(H, Vista::Som);
        a.linhas_som = vec![linha("Navegador", Alvo::App("Navegador".into())), linha("Antiga", Alvo::Aba(0, 7)), linha("Oi", Alvo::Aba(1, 8)), linha(&"Um título bem comprido ".repeat(5), Alvo::Aba(1, 9))];
        a.redesenha(H);
        let z = nomes(&a);
        assert_eq!(z.iter().map(|z| z.0).collect::<Vec<_>>(), [2, 3], "programas e extensão antiga ficam como estão");
        assert!(z[0].1 < 80.0 && (240.0..=258.0).contains(&z[1].1), "só em cima do nome: {z:?}");
        a.antes = HWND(1 as _);
        a.clica(H, Acao::AbaVai(0));
        a.clica(H, Acao::AbaVai(9));
        assert_eq!(a.vista, Vista::Som);
        a.clica(H, Acao::AbaVai(2));
        assert_eq!((a.vista, a.antes), (Vista::Repouso, HWND::default()));
    }

    #[test]
    fn a_lista_que_muda_no_meio_do_clique_nao_leva_a_outra_aba() {
        let mut a = ilha();
        let poe = |a: &mut App, ids: &[i64]| { a.abas = abas::Abas::com_abas("1.7", ids); a.refaz_som() };
        a.vai(H, Vista::Som);
        poe(&mut a, &[7, 8]);
        a.apertou = Some(Acao::AbaVai(1));
        poe(&mut a, &[7, 8, 9]);
        assert_eq!(a.apertou, Some(Acao::AbaVai(1)), "a mesma aba na mesma linha");
        poe(&mut a, &[8, 9]);
        assert_eq!(a.apertou, Some(Acao::Nada), "ali agora está a 9");
    }

    #[test]
    fn liberar_memoria_conta_que_o_wsl_nao_respondeu() {
        let mut a = ilha();
        let mut fim = |antes, wsl| { a.libera = Some(Libera { ini: Instant::now(), antes, abas: Some(0), outros: Some((3, wsl)), para_jogo: false }); a.fim_libera(H); (a.alerta.titulo.clone(), a.alerta.texto.clone()) };
        assert_eq!(fim(0.0, None), (TRAVADO.into(), String::new()));
        assert_eq!(fim(0.0, Some(true)), ("Não havia o que liberar".into(), String::new()));
        assert_eq!([fim(1e4, None).1, fim(1e4, Some(true)).1, fim(1e4, Some(false)).1], ["3 apps parados, o WSL não respondeu", "3 apps parados, cache do WSL", "3 apps parados"]);
    }

    fn com_contas(v: &[Option<f32>], em_pe: bool) -> App {
        let mut a = ilha();
        (a.cfg.limites, a.cfg.repouso, a.limites) = (true, ["limites".to_string()].into(), v.iter().enumerate().map(|(n, p)| limites::conta_de_teste(n, *p)).collect());
        if em_pe { a.cfg.pos = Some(posicao::Pos { monitor: String::new(), fx: 0.0, fy: 0.3 }) }
        a
    }
    fn recado_de(id: &str, evento: &str, tipo: &str) -> String { [evento, id, "loja", "cli", "", "", "", tipo, "texto", ""].join("\u{1f}") }
    const EM_CIMA: LPARAM = LPARAM(5 | 5 << 16);
    const TELA: recua::Frente = recua::Frente::Janela(RECT { left: i32::MIN, top: i32::MIN, right: i32::MAX, bottom: i32::MAX });

    #[test]
    fn as_contas_do_claude_ocupam_uma_celula_so() {
        let diz = |v: &[Option<f32>], em_pe| com_contas(v, em_pe).assinatura().split(';').nth(1).unwrap().trim_end_matches("[]None").to_string();
        // Depois do processador, que está sempre lá: nome, valor, nível e se está no limite.
        assert_eq!(diz(&[Some(42.0)], false), "Claude4242false");
        assert_eq!(diz(&[Some(42.0), Some(87.0)], false), "Claude42 | 8787false");
        assert_eq!(diz(&[Some(95.0), Some(12.0)], false), "Claude95 | 1295true", "o alerta é o da pior");
        assert_eq!(diz(&[Some(42.0), Some(87.0), Some(3.0)], false), "Claude8787false");
        assert_eq!(diz(&[Some(42.0), Some(87.0)], true), "Claude8787false", "em pé");
        assert_eq!(diz(&[Some(42.0), None, Some(87.0)], false), "Claude8787false", "com uma de três fora do login, dois números não diriam de quem são");
        // Só uma tem números: o nome diz qual.
        assert_eq!([diz(&[Some(42.0), None], false), diz(&[None, Some(42.0)], false), diz(&[None, Some(42.0)], true)], ["Claude 14242false", "Claude 24242false", "Claude4242false"]);
        assert_eq!(com_contas(&[Some(42.0), Some(87.0)], false).tam_pilula(false).0, com_contas(&[Some(1.0), Some(9.0)], false).tam_pilula(false).0, "a pílula não treme com os números");
    }

    #[test]
    fn o_icone_do_aviso_e_o_do_mais_importante() {
        let mut a = ilha();
        let tem = |a: &App, i: &str| a.assinatura().contains(&format!("{i:?}"));
        let (pergunta, erro, feito) = ("\u{E9CE}", "\u{E7BA}", "\u{E73E}");
        assert!(!tem(&a, feito));
        a.recado(H, &recado_de("a", "Stop", ""));
        assert!(tem(&a, feito));
        a.recado(H, &recado_de("b", "StopFailure", "rate_limit"));
        assert!(tem(&a, erro) && !tem(&a, feito));
        a.recado(H, &recado_de("c", "Notification", "permission_prompt"));
        assert!(tem(&a, pergunta) && !tem(&a, erro) && a.claude.novas() == 3);
        a.recado(H, &recado_de("c", "UserPromptSubmit", ""));
        assert!(tem(&a, erro), "respondida, sobra o erro");
    }

    /// Um aviso aparece com a pílula escondida pelo Ctrl, e a pessoa o arrasta: a ilha segue a mão, e o gesto acaba ali.
    #[test]
    fn arrastar_um_aviso_acaba_com_o_gesto() {
        let mut a = ilha();
        a.sai_da_frente(H);
        assert!(a.sumida());
        let l = a.lugar();
        a.alerta = aviso("x", TipoAlerta::Lembrete(0));
        a.vai(H, Vista::Alerta);
        a.pressionou = Some(POINT { x: l.left + 5, y: l.top + 5 });
        a.arrasta(H, POINT { x: l.left + 45, y: l.top + 25 });
        assert!(a.arrasta && !a.sumida() && !a.recua.ativo() && a.fila.len() == 1);
    }

    #[test]
    fn com_ctrl_a_pilula_sai_da_frente_e_volta() {
        let manda = |a: App, msg, w| { APP.set(Some(a)); unsafe { janela(H, msg, WPARAM(w), EM_CIMA); } APP.take().unwrap() };
        let t = Instant::now();
        let l = ilha().lugar();
        let (em, fora) = (POINT { x: l.left + 5, y: l.top + 5 }, POINT { x: l.left - 50, y: l.top + 5 });
        let mut a = manda(ilha(), WM_MOUSEMOVE, 8);
        assert!(a.sumida() && a.recua.escondeu && a.mouse.is_none());
        // Uma mensagem atrasada do mouse não abre a ilha escondida.
        a = manda(manda(a, WM_MOUSEMOVE, 0), WM_TIMER, T_ABRE);
        assert!(a.sumida() && a.mouse.is_none() && a.vista == Vista::Repouso);
        // Um aviso aparece normal, e depois dele ela continua fora da frente.
        a.fila.push(aviso("Remédio", TipoAlerta::Lembrete(0)));
        a.alerta = a.fila.remove(0);
        a.vai(H, Vista::Alerta);
        assert!(!a.recua.escondeu);
        a.tique_recua(H, em, t);
        a.clica(H, Acao::AvisoOk);
        assert!(a.recua.escondeu);
        a.tique_recua(H, fora, t);
        a.tique_recua(H, fora, t + Duration::from_millis(300));
        assert!(a.recua.escondeu);
        a.tique_recua(H, fora, t + Duration::from_millis(400));
        assert!(!a.recua.escondeu && !a.recua.ativo());
        // Aberta pelo atalho, o gesto acabou: ao fechar, a pílula está lá.
        let mut a = manda(a, WM_MOUSEMOVE, 8);
        a.atalho(H, atalhos::ABRIR);
        assert!(!a.recua.escondeu && a.vista == Vista::Aberta);
        a.vai(H, Vista::Repouso);
        assert!(!a.recua.escondeu);
        // A curva que liga a pílula à borda também é dela: com o mouse parado ali, ela não volta para baixo dele.
        let mut a = manda(ilha(), WM_MOUSEMOVE, 8);
        for ms in [0, 500, 1000] { a.tique_recua(H, POINT { x: l.left - 5, y: l.top }, t + Duration::from_millis(ms)) }
        assert!(a.recua.escondeu);
        // Com outra tecla junto, ou com o botão apertado, vale o de sempre.
        assert!(!manda(ilha(), WM_MOUSEMOVE, 8 | 4).recua.escondeu && !manda(ilha(), WM_MOUSEMOVE, 0).recua.escondeu);
        let mut a = ilha();
        a.pressionou = Some(POINT::default());
        assert!(!manda(a, WM_MOUSEMOVE, 8).recua.escondeu);
    }

    #[test]
    fn a_pilula_vira_traco_so_em_cima_de_uma_janela() {
        let mut a = ilha();
        let inteira = a.tam(Vista::Repouso);
        a.olha_embaixo(H, TELA);
        assert_eq!(a.tam(Vista::Repouso), inteira, "desligada de fábrica");
        a.cfg.encolhe = true;
        a.olha_embaixo(H, TELA);
        assert_eq!((a.tam(Vista::Repouso), a.tam_pilula(false)), ((64.0, 5.0), inteira));
        // O menu Iniciar passa por cima; a área de trabalho e uma janela longe dali devolvem a pílula.
        a.olha_embaixo(H, recua::Frente::Passagem);
        assert_eq!(a.tam(Vista::Repouso), (64.0, 5.0));
        a.olha_embaixo(H, recua::Frente::Mesa);
        assert_eq!(a.tam(Vista::Repouso), inteira);
        a.olha_embaixo(H, TELA);
        // Um aviso aparece normal e depois ela volta a ser traço.
        a.alerta = aviso("Remédio", TipoAlerta::Lembrete(0));
        a.vai(H, Vista::Alerta);
        assert_eq!(a.tam(a.vista).1, 40.0);
        a.clica(H, Acao::AvisoOk);
        assert_eq!(a.tam(a.vista), (64.0, 5.0));
        // Com o mouse parado nele, abre a ilha.
        APP.set(Some(a));
        unsafe { for (msg, w) in [(WM_MOUSEMOVE, 0), (WM_TIMER, T_ABRE)] { janela(H, msg, WPARAM(w), LPARAM(5 | 2 << 16)); } }
        let mut a = APP.take().unwrap();
        assert_eq!(a.vista, Vista::Aberta);
        (a.mouse, a.ultima_vista) = (None, Vista::Aberta);
        a.vai(H, Vista::Repouso);
        assert_eq!(a.tam(a.vista), (64.0, 5.0));
        // Na mão, aparece inteira; solta, confere de novo.
        let l = a.lugar();
        a.pressionou = Some(POINT { x: l.left + 5, y: l.top + 2 });
        a.arrasta(H, POINT { x: l.left + 5, y: l.top + 500 });
        a.olha_embaixo(H, TELA);
        assert_eq!((a.arrasta, a.tam(a.vista)), (true, inteira));
        a.arrasta = false;
        a.olha_embaixo(H, TELA);
        assert_eq!(a.tam(a.vista), (64.0, 5.0));
        // Parado, o traço só é redesenhado quando há algo novo para dizer.
        let antes = a.assinatura();
        a.tot.cpu = 77.0;
        assert_eq!(a.assinatura(), antes);
        a.recado(H, &recado_de("a", "StopFailure", "rate_limit"));
        assert_ne!(a.assinatura(), antes);
        a.cfg.encolhe = false;
        a.olha_embaixo(H, recua::Frente::Passagem);
        assert_eq!(a.tam(a.vista).1, inteira.1, "desligar devolve na hora");
    }

    /// Aperta o Shift duas vezes, com a ilha aberta, e devolve o tamanho dela depois de fechar.
    fn shift_duas(a: &mut App, f: recua::Frente) -> (f32, f32) {
        a.vai(H, Vista::Aberta);
        a.olha_embaixo(H, f);
        a.troca_traco(H, f);
        assert_eq!(a.vista, Vista::Repouso, "fecha já trocada");
        // O relógio da ilha não desfaz a escolha.
        a.olha_embaixo(H, f);
        a.tam(a.vista)
    }

    #[test]
    fn shift_duas_vezes_troca_a_pilula_pelo_traco() {
        let (mesa, linha) = (recua::Frente::Mesa, (64.0, 5.0));
        let mut a = ilha();
        let inteira = a.tam(Vista::Repouso);
        // Sem a opção de encolher: vira traço em qualquer lugar, até na área de trabalho, e volta.
        assert_eq!([shift_duas(&mut a, mesa), { a.olha_embaixo(H, TELA); a.tam(a.vista) }], [linha; 2]);
        assert_eq!((a.cfg.quando_traco(), shift_duas(&mut a, TELA)), (Traco::Sempre, inteira));
        assert_eq!((a.cfg.traco, a.cfg.quando_traco()), (None, Traco::Nunca));
        // Com ela, em cima de uma janela a ilha já é um traço: a troca a deixa inteira ali.
        a.cfg.encolhe = true;
        assert_eq!((shift_duas(&mut a, TELA), a.cfg.quando_traco()), (inteira, Traco::Nunca));
        a.olha_embaixo(H, mesa);
        a.olha_embaixo(H, TELA);
        assert_eq!(a.tam(a.vista), inteira, "outra janela não desfaz");
        // A segunda troca devolve o comando à opção.
        assert_eq!((shift_duas(&mut a, TELA), a.cfg.quando_traco()), (linha, Traco::AoCobrir));
        a.olha_embaixo(H, mesa);
        assert_eq!(a.tam(a.vista), inteira);
        // Na área de trabalho ela está inteira, e a troca a faz traço também ali.
        assert_eq!((shift_duas(&mut a, mesa), a.cfg.quando_traco()), (linha, Traco::Sempre));
        assert_eq!((shift_duas(&mut a, mesa), a.cfg.quando_traco()), (inteira, Traco::AoCobrir));
    }

    #[test]
    fn o_shift_so_vale_com_a_ilha_aberta_e_sem_escrever() {
        // Dois toques de 80 ms, um depois do outro.
        let toca = |a: &mut App| { let t = Instant::now(); for (ms, s) in [(0, false), (20, true), (100, false), (200, true), (280, false)] { a.tique_shift(H, s, false, t + Duration::from_millis(ms)) } a.recua.cobre };
        let aberta = |v| { let mut a = ilha(); a.vai(H, v); a };
        for v in [Vista::Aberta, Vista::Som, Vista::Claude, Vista::Editor, Vista::Tema] { assert!(toca(&mut aberta(v)), "{v:?}") }
        assert!(!toca(&mut ilha()), "fechada");
        assert!(!toca(&mut na_ilha(aviso("Remédio", TipoAlerta::Lembrete(0)))), "num aviso");
        let mut a = aberta(Vista::Servicos);
        a.digitando = true;
        assert!(!toca(&mut a) && a.vista == Vista::Servicos, "escrevendo na busca");
        let mut a = aberta(Vista::Editor);
        a.grava = Some(atalhos::MIC);
        assert!(!toca(&mut a) && a.vista == Vista::Editor, "gravando um atalho");
        let mut a = aberta(Vista::Som);
        a.pressionou = Some(POINT::default());
        assert!(!toca(&mut a), "com a barra na mão");
        // Fechada pela troca, um relógio atrasado não faz mais nada.
        let mut a = aberta(Vista::Aberta);
        assert!(toca(&mut a) && toca(&mut a) && a.vista == Vista::Repouso);
        // Aberta de novo, o gesto começa do zero.
        a.vai(H, Vista::Aberta);
        assert!(!toca(&mut a) && a.vista == Vista::Repouso);
    }

    #[test]
    fn a_escolha_do_traco_em_geral() {
        let mut a = ilha();
        let inteira = a.tam(Vista::Repouso);
        a.vai(H, Vista::Editor);
        for (t, encolhe, traco) in [(Traco::AoCobrir, true, None), (Traco::Sempre, false, Some(true)), (Traco::Nunca, false, None), (Traco::Sempre, false, Some(true)), (Traco::AoCobrir, true, None)] {
            a.clica(H, Acao::Traco(t));
            assert_eq!((a.cfg.encolhe, a.cfg.traco, a.cfg.quando_traco(), a.vista), (encolhe, traco, t, Vista::Editor));
        }
        // "Sempre" sobrevive ao Shift, em cima de uma janela e na área de trabalho.
        for f in [TELA, recua::Frente::Mesa] {
            a.vai(H, Vista::Editor);
            a.clica(H, Acao::Traco(Traco::AoCobrir));
            a.clica(H, Acao::Traco(Traco::Sempre));
            assert_eq!((shift_duas(&mut a, f), a.cfg.quando_traco()), (inteira, Traco::Nunca));
            for g in [TELA, recua::Frente::Mesa] { a.olha_embaixo(H, g); assert_eq!(a.tam(a.vista), inteira) }
            assert_eq!((shift_duas(&mut a, f), a.cfg.quando_traco()), ((64.0, 5.0), Traco::Sempre));
            for g in [TELA, recua::Frente::Mesa] { a.olha_embaixo(H, g); assert_eq!(a.tam(a.vista), (64.0, 5.0)) }
        }
        // Na mão ela aparece inteira; solta, volta a ser traço no primeiro olhar.
        a.vai(H, Vista::Repouso);
        let l = a.lugar();
        a.pressionou = Some(POINT { x: l.left + 5, y: l.top + 2 });
        a.arrasta(H, POINT { x: l.left + 5, y: l.top + 500 });
        a.confere_traco(H);
        assert_eq!((a.arrasta, a.tam(a.vista)), (true, inteira));
        a.solta();
        a.confere_traco(H);
        assert_eq!(a.tam(a.vista), (64.0, 5.0));
        a.clica(H, Acao::Traco(Traco::Nunca));
        assert_eq!(a.tam(a.vista).1, inteira.1);
    }

    /// Quantos pontos claros há no quadro desenhado.
    fn claros(a: &App, nome: &str) -> usize {
        let arq = std::env::temp_dir().join(format!("pc-island-{nome}-{}.bin", std::process::id()));
        a.des.fotografa_em(&arq);
        let v = std::fs::read(&arq).unwrap();
        let _ = std::fs::remove_file(&arq);
        v[8..].chunks(4).filter(|p| p[1] > 110).count()
    }

    #[test]
    fn a_ilha_que_encolhe_ate_o_traco_nao_pisca_clara() {
        let mut a = ilha();
        (a.cfg.encolhe, a.recua.cobre, a.vista) = (true, true, Vista::Repouso);
        let _ = a.pinta(H);
        let parado = claros(&a, "parado");
        assert!(parado > 0);
        // No começo da animação ela ainda tem o tamanho de antes: o da pílula, ou o da ilha aberta.
        for de in [(240.0, 28.0), (468.0, 600.0)] {
            a.anim = Some(Anim { de, ini: Instant::now() + Duration::from_secs(60), troca: false });
            let _ = a.pinta(H);
            let n = claros(&a, "comeco");
            assert!(n <= parado, "{n} pontos claros, contra {parado} no traço parado");
        }
    }

    /// Fotos da pílula fechada em todos os jeitos, em `%TEMP%\pc-island-fotos`: contas, avisos, em pé, transparência e traço.
    #[test]
    #[ignore]
    fn fotos_da_pilula() {
        let pasta = std::env::temp_dir().join("pc-island-fotos");
        std::fs::create_dir_all(&pasta).unwrap();
        let contas: [&[Option<f32>]; 5] = [&[Some(42.0)], &[Some(42.0), Some(87.0)], &[Some(100.0), Some(100.0)], &[Some(42.0), Some(87.0), Some(3.0)], &[None, Some(42.0)]];
        let avisos = [("", ""), ("Stop", ""), ("StopFailure", "rate_limit"), ("Notification", "permission_prompt")];
        for (em_pe, tr, notch, traco) in [(false, 0, true, false), (false, 40, true, false), (false, 0, false, false), (true, 0, true, false), (true, 40, true, false), (false, 40, true, true), (false, 0, false, true), (true, 0, true, true)] {
            for (i, v) in contas.iter().enumerate() { for (j, (evento, tipo)) in avisos.iter().enumerate() {
                if traco && i > 0 || i > 1 && j > 0 { continue }
                let mut a = com_contas(v, em_pe);
                (a.cfg.repouso, a.cfg.tr, a.cfg.notch, a.des.esc) = (["cpu", "mem", "limites"].map(String::from).into_iter().collect(), tr, notch, 2.0);
                (a.tot.cpu, a.tot.mem, a.recua.cobre, a.animar) = (17.0, 64.0, traco, false);
                if !evento.is_empty() { a.recado(H, &recado_de("a", evento, tipo)) }
                let _ = a.pinta(H);
                a.des.fotografa_em(&pasta.join(format!("{}-{}-{tr}-{}-{}contas-{}.bin", if traco { "traco" } else { "pilula" }, if em_pe { "pe" } else { "deitada" }, if notch { "presa" } else { "solta" }, i + 1, ["nada", "pronto", "erro", "espera"][j])));
            } }
        }
        let a = ilha();
        for s in ["Claude 42 | 87", "Claude 100 | 100", "Claude 2 87", "Claude 2 100", "Claude 100"] { println!("LARGURA {s}: {:.1}", a.des.larg(s, desenho::F::N13)) }
        println!("LARGURA da opção: {:.1}", a.des.larg("Virar uma linha fina quando cobrir uma janela", desenho::F::T13));
    }
}
