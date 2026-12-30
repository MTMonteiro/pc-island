//! PC Island: uma ilha no topo da tela com o uso do PC. Abre ao passar o mouse.
#![windows_subsystem = "windows"]
mod abas;
mod acordado;
mod atalhos;
mod atualiza;
mod claude;
mod config;
mod desenho;
mod foco;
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
mod sensores;
mod servicos;
mod som;
mod tema;
mod trabalho;

use config::Config;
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
const WM_FOTO: u32 = WM_APP + 9;
const T_LEITURA: usize = 1;
const T_ABRE: usize = 2;
const T_FECHA: usize = 3;
const T_ALERTA: usize = 4;
const T_AVISO: usize = 5;
const T_FORA: usize = 6;
const T_ABA: usize = 7;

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
pub enum TipoAlerta { #[default] Recurso, Memoria, Abas, Liberou, Lembrete(usize), FimFoco, FimPausa, Mic, Claude(u32), Versao, Atualizada, Servico, Limite, Placa }
/// O aviso que faz a ilha crescer sozinha.
#[derive(Default)]
pub struct Alerta { pub titulo: String, pub texto: String, pub tipo: TipoAlerta }
impl Alerta {
    /// Da direita para a esquerda; o primeiro é o principal.
    pub fn botoes(&self) -> Vec<(&'static str, Acao, bool)> {
        match self.tipo {
            TipoAlerta::Recurso => vec![("Ver", Acao::Ver, true)],
            TipoAlerta::Memoria => vec![("Liberar", Acao::Libera, true), ("Ver", Acao::Ver, false)],
            TipoAlerta::Abas | TipoAlerta::Liberou => vec![],
            TipoAlerta::Lembrete(_) => vec![("Ok", Acao::AvisoOk, true), ("Adiar 5 min", Acao::AvisoAdia, false)],
            TipoAlerta::Mic | TipoAlerta::Atualizada => vec![],
            TipoAlerta::Claude(n) => vec![("Abrir", Acao::ClaudeVai(n), true)],
            TipoAlerta::Placa => vec![("Ok", Acao::AvisoOk, true)],
            TipoAlerta::Limite => vec![("Ver", Acao::Aba(Vista::Claude), true), ("Ok", Acao::AvisoOk, false)],
            TipoAlerta::Servico => vec![("Ver", Acao::Aba(Vista::Servicos), true), ("Ok", Acao::AvisoOk, false)],
            TipoAlerta::Versao => vec![("Atualizar", Acao::Atualiza, true), ("Depois", Acao::AvisoOk, false)],
            TipoAlerta::FimFoco => vec![("Ok", Acao::AvisoOk, true)],
            TipoAlerta::FimPausa => vec![("Começar", Acao::AvisoComeca, true), ("Depois", Acao::AvisoOk, false)],
        }
    }
}

/// Um "Liberar memória" em andamento: a memória usada no começo e o que cada parte já respondeu.
pub struct Libera { ini: Instant, antes: f32, abas: Option<usize>, outros: Option<(usize, bool)>, para_jogo: bool }
/// Abas paradas há mais que isso descansam quando a pessoa pede memória na hora.
const ABAS_JA: u32 = 10;

/// Guia da extensão: navegadores deste PC, o escolhido e os passos já clicados.
#[derive(Default)]
pub struct Guia { pub navs: Vec<abas::Navegador>, pub qual: usize, pub feito: [bool; 2] }

#[derive(Default)]
struct Vigia { seguidas: u32, avisado: bool, ultimo: Option<Instant> }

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

impl App {
    fn mostra(&self, aberta: bool, i: usize) -> bool {
        let Some(it) = self.itens.get(i) else { return false };
        if aberta { &self.cfg.aberta } else { &self.cfg.repouso }.contains(&it.chave)
    }
    /// O item existe neste PC e está marcado?
    fn tem(&self, chave: &str, aberta: bool) -> bool { self.itens.iter().position(|i| i.chave == chave).is_some_and(|i| self.mostra(aberta, i)) }
    /// Cada estado precisa de pelo menos um item que esteja sempre lá, então o último deles fica travado.
    fn ultimo(&self, aberta: bool, i: usize) -> bool {
        let fixo = |c: &String| !["midia", "uso", "limites"].contains(&c.as_str()) && (aberta || c != "apps");
        self.mostra(aberta, i) && fixo(&self.itens[i].chave) && if aberta { &self.cfg.aberta } else { &self.cfg.repouso }.iter().filter(|c| fixo(c)).count() == 1
    }
    pub fn tem_wsl(&self) -> bool { self.distro.is_some() }
    fn wsl_gb(&self) -> Option<f32> { if let Wsl::Ligado(g) = self.wsl { Some(g) } else { None } }
    fn valor(&self, i: usize) -> f32 { match i { 0 => self.tot.cpu, 1 => self.tot.mem, i => self.gpus.get(i - 2).map_or(0.0, |g| g.uso) } }
    fn por(&self) -> Por { match self.rec { 0 => Por::Cpu, 1 => Por::Mem, i => Por::Gpu(self.gpus[i - 2].luid) } }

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
        self.frente.olha();
        self.fora_do_jogo = if self.frente.jogo { 0 } else { self.fora_do_jogo.saturating_add(1) };
        if self.cfg.jogo && self.frente.jogo && self.frente.pid() != self.jogo_pid {
            self.jogo_pid = self.frente.pid();
            // Com folga, mexer nos outros programas só os deixaria lentos à toa.
            if self.tot.mem >= 60.0 { self.comeca_libera(true) }
        }
        if self.claude.olha(&self.frente.exe) { self.fila.retain(|a| !matches!(a.tipo, TipoAlerta::Claude(_))) }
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
        self.grava_picos();
    }
    fn grava_picos(&mut self) { if let Some(t) = self.picos.a_gravar() { let _ = self.pede.send(Pedido::GravaPicos(t)); } }

    /// Avisa do limite que encheu ou renovou. Também sem leitura nova: é a hora que passa que renova.
    fn vigia_limites(&mut self) {
        if !self.cfg.limites || !self.cfg.limite_avisa { return }
        for r in self.vigia_lim.ve(&self.limites) { self.fila.push(Alerta { titulo: claude::corta(&r.titulo, 44), texto: claude::corta(&r.texto, 60), tipo: TipoAlerta::Limite }) }
    }
    /// Com uma sessão do Claude trabalhando, o PC não dorme; a não ser que a bateria esteja no fim.
    fn segura_acordado(&mut self) {
        let acabando = self.bateria.as_ref().is_some_and(|b| b.pct <= 15 && !b.carregando);
        self.acordado.ajusta(self.cfg.acordado && !acabando && self.claude.trabalhando() > 0);
    }
    /// Só lê o que alguém está vendo. Perguntar abre o Claude Code por um ou dois segundos, então é de vez em quando.
    fn le_limites(&mut self) {
        let aba = self.vista == Vista::Claude;
        if !self.cfg.limites || self.oculta || self.jogando() || !aba && !self.tem("limites", false) && !self.cfg.limite_avisa { return }
        let faz = |t: Option<Instant>, s: u64| t.is_none_or(|t| t.elapsed().as_secs() >= s);
        let pergunta = faz(self.lim_pergunta, if aba { 180 } else { 600 });
        if !pergunta && !(aba && faz(self.lim_em, 30)) { return }
        self.lim_em = Some(Instant::now());
        if pergunta { self.lim_pergunta = self.lim_em }
        limites::le_tudo(&self.saida, pergunta);
    }

    /// Um recado do Claude Code.
    fn recado(&mut self, hwnd: HWND, r: &str) {
        if !self.tem_claude() { return }
        let mut efeito = claude::Efeito::Nada;
        self.muda_tamanho(|a| efeito = a.claude.chega(r));
        if efeito == claude::Efeito::Nada { return }
        // Qualquer novidade de uma sessão aposenta o aviso anterior dela.
        let vale = |a: &Alerta, s: &claude::Sessoes| !matches!(a.tipo, TipoAlerta::Claude(n) if s.acha(n).is_none_or(|s| !s.novo));
        self.fila.retain(|a| vale(a, &self.claude));
        if let claude::Efeito::Avisa(n) = efeito {
            self.fila.retain(|a| a.tipo != TipoAlerta::Claude(n));
            self.frente.olha();
            // Com o app dela na frente, basta o número na pílula: a pessoa já está vendo.
            if let Some(s) = self.claude.acha(n).filter(|s| !s.na_frente(&self.frente.exe)) {
                let titulo = match s.estado { claude::Estado::Espera => format!("{} espera você", s.nome), claude::Estado::Erro => format!("{} parou", s.nome), _ => format!("{} terminou", s.nome) };
                let texto = if s.estado == claude::Estado::Fim && !s.titulo.is_empty() { &s.titulo } else { &s.texto };
                self.fila.push(Alerta { titulo: claude::corta(&titulo, 40), texto: claude::corta(texto, 52), tipo: TipoAlerta::Claude(n) });
            }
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

    fn redesenha(&mut self, hwnd: HWND) { if !self.oculta { let _ = self.pinta(hwnd); } }

    fn pede_lista(&self) { if self.mostra(true, self.i_apps) || self.tem_wsl() { let _ = self.pede.send(Pedido::Lista(self.por())); } }

    fn vai(&mut self, hwnd: HWND, v: Vista) {
        if v == self.vista { return }
        let de = self.tam_agora();
        let abria = self.vista.grande();
        if self.vista == Vista::Foco { self.fim_edicao() }
        if self.vista == Vista::Servicos { self.fim_busca() }
        // Entre abas só a altura anima: o conteúdo troca na hora.
        let entre_telas = faixa(v).iter().any(|t| t.0 == self.vista);
        if !entre_telas { (self.aba_sob, self.aba_ini, self.aba_livre) = (None, None, false) }
        if v == Vista::Som {
            self.som_lendo = self.som.saida.lista.is_empty();
            let _ = self.pede_som.send(som::Pedido::Abre);
        } else if self.vista == Vista::Som {
            let _ = self.pede_som.send(som::Pedido::Fecha);
            (self.escolhe, self.rola) = (None, 0);
        }
        // O guia volta de onde parou se a pessoa arrastar a ilha no meio dele.
        if v == Vista::Guia || TELAS.iter().any(|t| t.0 == v) { self.ultima_vista = v }
        self.vista = v;
        self.anim = self.animar.then(|| Anim { de, ini: Instant::now(), troca: !entre_telas });
        self.conf = None;
        self.conf_wsl = false;
        self.conf_serv = None;
        self.conf_video = false;
        self.sob = None;
        if v == Vista::Servicos { self.serv_em = None; self.rola_serv = 0; self.le_servicos() }
        self.le_limites();
        let abre = v.grande();
        unsafe {
            let _ = KillTimer(Some(hwnd), T_ALERTA);
            let _ = KillTimer(Some(hwnd), T_FORA);
            let _ = KillTimer(Some(hwnd), T_ABA);
            SetCoalescableTimer(Some(hwnd), T_LEITURA, if abre { 1000 } else { 2000 }, None, if abre { 50 } else { 200 });
            if matches!(v, Vista::Editor | Vista::Mostrar | Vista::Programar | Vista::Tema) { self.inicio = inicio::ligado(); SetTimer(Some(hwnd), T_FORA, 80, None); }
            if v == Vista::Alerta { SetTimer(Some(hwnd), T_ALERTA, match self.alerta.tipo { TipoAlerta::Recurso => 6000, TipoAlerta::Mic => 1800, TipoAlerta::Abas | TipoAlerta::Liberou | TipoAlerta::Atualizada => 5000, TipoAlerta::Claude(_) => 8000, TipoAlerta::Placa => 30000, _ => 12000 }, None); }
        }
        if abre && !abria {
            // Alguém pode ter mexido no mudo pelo Windows ou pelo próprio microfone.
            if self.uso.mic.is_some() { let _ = self.pede_som.send(som::Pedido::LeMic); }
            if !self.mostra(true, self.rec) { self.rec = (0..self.i_apps).find(|&i| self.mostra(true, i)).unwrap_or(1) }
            self.lendo = true;
            self.gpus.iter_mut().for_each(Gpu::le_vram);
            self.pede_lista();
        } else if !abre && abria {
            self.linhas = Vec::new();
            self.procs = 0;
            self.aviso.clear();
            self.ultima.clear();
            self.apara = true;
            let _ = self.pede.send(Pedido::Solta);
        }
        self.redesenha(hwnd);
    }

    fn tique(&mut self, hwnd: HWND) {
        self.tique_foco();
        self.olha_a_frente();
        self.procura_versao();
        self.le_servicos();
        self.le_limites();
        self.segura_acordado();
        if self.vez % 15 == 0 { self.vigia_limites() }
        if self.vista == Vista::Repouso {
            if std::mem::take(&mut self.apara) {
                // Já fechada há uns segundos: devolve ao Windows os caches de texto e desenho.
                unsafe {
                    if let Ok(h) = GetProcessHeap() { HeapCompact(h, HEAP_FLAGS(0)); }
                    let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
                }
            }
            let cheia = !self.arrasta && tela_cheia(&self.tela.toda);
            if cheia != self.oculta {
                self.oculta = cheia;
                unsafe {
                    mostra_janela(hwnd, !cheia);
                    if !cheia { let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE); }
                }
                self.ultima.clear();
            }
            if cheia {
                // Num jogo, nada é redesenhado; só a memória continua vigiada, de tempos em tempos.
                self.vez = self.vez.wrapping_add(1);
                if self.libera.is_some() || self.vez % 5 == 0 { self.tot.le(); self.olha_os_picos(); self.abas_sozinhas(); self.fim_libera(hwnd) }
                return;
            }
            // Avisos que venceram com a ilha aberta, ou durante um jogo, esperam até aqui.
            if !self.fila.is_empty() && !self.jogando() { self.alerta = self.fila.remove(0); return self.vai(hwnd, Vista::Alerta) }
        }
        let abre = self.vista.grande();
        self.tot.le();
        for g in &mut self.gpus { g.le(); if abre { g.le_vram() } }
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
        if self.bateria.is_some() && (abre || self.vez % 15 == 0) { self.bateria = sensores::bateria() }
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
                if i == 1 && self.cfg.abas_auto && self.abas.conectado() && self.auto_em.is_none_or(|t| t.elapsed().as_secs() < 60) { continue }
                g.avisado = true;
                g.ultimo = Some(Instant::now());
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
                    self.ajusta_wsl(wsl);
                    self.procs = procs;
                    // Com uma confirmação na tela a lista fica parada, para o clique não cair em outro app.
                    if por == self.por() && self.conf.is_none() { self.linhas = linhas; self.lendo = false }
                }
                Evento::Alerta { por, linha } => {
                    if self.vista != Vista::Repouso || self.oculta { continue }
                    let i = if por == Por::Cpu { 0 } else { 1 };
                    self.rec = i;
                    self.alerta = Alerta { tipo: if i == 1 { TipoAlerta::Memoria } else { TipoAlerta::Recurso }, titulo:
                        format!("{} em {:.0}%", self.itens[i].nome, self.valor(i)),
                        texto: linha.map_or(String::new(), |l| format!("{} usa {}", l.nome, if i == 1 { format!("{} GB", num(l.mem, 1)) } else { format!("{}%", num(l.cpu, 0)) })),
                    };
                    self.vai(hwnd, Vista::Alerta);
                }
                Evento::Wsl(w) => self.ajusta_wsl(w),
                Evento::WslFim(w, s) => { self.wsl = Wsl::Parado; self.ajusta_wsl(w); self.avisa(hwnd, s) }
                // Durante um arrasto vale o que está sob o dedo, não a leitura que acabou de chegar.
                Evento::Som(_) | Evento::Abas if matches!(self.apertou, Some(Acao::Pct(_))) => {}
                Evento::Som(s) => { self.som_lendo = false; self.muda_tamanho(|a| { a.som = s; a.refaz_som() }) }
                Evento::Abas => {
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
                Evento::Liberou { apps, wsl } => { if let Some(l) = &mut self.libera { l.outros = Some((apps, wsl)) } self.fim_libera(hwnd) }
                Evento::ClaudeMudou { liga, ok, texto } => {
                    if ok || !liga {
                        self.cfg.claude = if liga { std::env::current_exe().map_or(String::new(), |e| e.display().to_string()) } else { String::new() };
                        self.cfg.salva();
                        if !liga { self.claude = Default::default() }
                        self.aba_claude();
                    }
                    self.avisa(hwnd, if texto.is_empty() { if liga { "Ligado nas sessões do Claude Code" } else { "Avisos do Claude Code desligados" }.into() } else { texto });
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
                Evento::PlacaParada(p) => self.fila.push(Alerta { titulo: format!("{p} não iniciou"), texto: "Reinicie o PC com ela ligada, sem mexer no cabo".into(), tipo: TipoAlerta::Placa }),
                Evento::Entrou => self.entrando = None,
                Evento::Limites(l) => if self.cfg.limites { self.muda_tamanho(|a| a.limites = limites::junta(std::mem::take(&mut a.limites), l)); self.vigia_limites() },
                Evento::Servicos(l) => self.chegaram_servicos(l),
                Evento::Trocou(Ok(())) => unsafe { let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); },
                Evento::Trocou(Err(m)) => {
                    if let Versao::Baixando(n) = std::mem::replace(&mut self.versao, Versao::Nada) { self.versao = Versao::Nova(n) }
                    if abre { self.avisa(hwnd, m.into()) } else { self.fila.push(Alerta { titulo: "A ilha não atualizou".into(), texto: m.into(), tipo: TipoAlerta::Versao }) }
                }
                Evento::Picos(v) => self.picos.amostra(&v, limites::hoje()),
                Evento::Midia(m) => self.muda_tamanho(|a| a.midia = m),
                Evento::Uso(u) => {
                    if u.mic.is_some() && self.uso.mic.is_none() { let _ = self.pede_som.send(som::Pedido::LeMic); }
                    self.muda_tamanho(|a| a.uso = u);
                }
                Evento::Mic(m) => {
                    self.mic_mudo = m;
                    // Pelo atalho a ilha costuma estar fechada: mostra como ficou, até por cima de um jogo.
                    if std::mem::take(&mut self.mic_avisa) && !self.vista.grande() {
                        self.mostra_ja(hwnd, Alerta { titulo: if m { "Microfone mudo" } else { "Microfone ligado" }.into(), texto: self.uso.mic.clone().unwrap_or_default(), tipo: TipoAlerta::Mic });
                    }
                }
                Evento::Aviso(s) => { self.avisa(hwnd, s); if abre { self.pede_lista() } }
            }
            self.redesenha(hwnd);
        }
    }
    fn ajusta_wsl(&mut self, w: Option<f32>) { if !matches!(self.wsl, Wsl::Ocupado(_)) { self.wsl = w.map_or(Wsl::Parado, Wsl::Ligado) } }
    fn avisa(&mut self, hwnd: HWND, s: String) { self.aviso = s; unsafe { SetTimer(Some(hwnd), T_AVISO, 5000, None); } }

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
            Acao::Ver => return self.vai(hwnd, Vista::Aberta),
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
            Acao::ClaudeVai(n) => { if !self.claude.abre(n) { self.avisa(hwnd, "Não achei a janela dessa sessão".into()) } return self.vai(hwnd, Vista::Repouso) }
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
                if self.cfg.acordado && !self.tem_claude() { self.clica(hwnd, Acao::Claude) }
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
            Acao::VideoSim => {
                self.conf_video = false;
                let s = self.saida.clone();
                std::thread::spawn(move || if !monitor::reinicia_video() { s.manda(Evento::Aviso("Solte as teclas e tente de novo".into())) });
            }
            Acao::VerPicos => { self.ver_picos = !self.ver_picos; self.rola_picos = 0; self.conf = None }
            Acao::Picos => {
                self.cfg.picos = !self.cfg.picos;
                self.cfg.salva();
                if !self.cfg.picos { self.picos.encerra(); self.grava_picos(); let _ = self.pede.send(Pedido::SoltaPicos); self.ver_picos = false }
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
            Acao::PomoVai | Acao::AvisoComeca => {
                self.pomo.alterna(Instant::now());
                if a == Acao::AvisoComeca { return self.vai(hwnd, Vista::Repouso) }
            }
            Acao::PomoPula => self.pomo.pula(self.cfg.foco, self.cfg.pausa, Instant::now()),
            Acao::PomoZera => self.pomo.zera(self.cfg.foco),
            Acao::Passo(c, d) => self.passo_de(c, d as i32),
            Acao::SomAviso => { self.cfg.som_aviso = !self.cfg.som_aviso; self.cfg.salva(); self.toca() }
            Acao::LembLiga(i) => { if let Some(l) = self.cfg.lembretes.get_mut(i) { l.ligado = !l.ligado } self.zera_conta(i); self.cfg.salva() }
            Acao::LembEdita(i) => self.muda_tamanho(|a| { a.fim_edicao(); if i < a.cfg.lembretes.len() { a.edita = Some(i) } }),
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
            Acao::LembApaga => self.muda_tamanho(|a| { if let Some(i) = a.edita { a.cfg.lembretes[i].texto.clear() } a.fim_edicao() }),
            Acao::LembFim => { self.muda_tamanho(|a| a.fim_edicao()); self.devolve_teclado() }
            Acao::AvisoOk => return self.vai(hwnd, Vista::Repouso),
            Acao::AvisoAdia => {
                if let TipoAlerta::Lembrete(i) = self.alerta.tipo { if let Some(c) = self.contas.get_mut(i) { c.adia(Instant::now()) } }
                return self.vai(hwnd, Vista::Repouso);
            }
            Acao::CopiaExt => copia("chrome://extensions"),
            Acao::Rec(i) => {
                if self.rec != i { self.rec = i; self.linhas = Vec::new(); self.lendo = true }
                self.conf = None;
                self.aviso.clear();
                self.pede_lista();
            }
            Acao::Encerrar(i) => { self.conf = Some(i); self.conf_wsl = false }
            Acao::Confirma => if let Some(l) = self.conf.take().and_then(|i| self.linhas.get(i)).cloned() {
                self.aviso = format!("Encerrando {}…", l.nome);
                encerra(&self.saida, l);
            },
            Acao::Cancela => { self.conf = None; self.conf_wsl = false }
            Acao::WslPara => { self.conf_wsl = true; self.conf = None }
            Acao::WslConfirma => { self.conf_wsl = false; self.wsl = Wsl::Ocupado("Parando o WSL…"); wsl_para(&self.saida) }
            Acao::WslInicia => { self.wsl = Wsl::Ocupado("Iniciando o WSL…"); wsl_inicia(&self.saida) }
            Acao::WslLibera => { self.wsl = Wsl::Ocupado("Liberando o cache…"); wsl_libera(&self.saida) }
            Acao::Marca(aberta, i) => {
                let liga = !self.mostra(aberta, i);
                let atual = if aberta { &mut self.cfg.aberta } else { &mut self.cfg.repouso };
                // Refaz na ordem dos itens, para a pílula não depender da ordem dos cliques.
                let nova: Vec<String> = self.itens.iter().enumerate().filter(|(n, it)| if *n == i { liga } else { atual.contains(&it.chave) }).map(|(_, it)| it.chave.clone()).collect();
                if !nova.is_empty() { *atual = nova }
                if !aberta && self.itens[i].chave == "wsl" { let _ = self.pede.send(Pedido::Wsl); }
                self.cfg.salva();
            }
            // Só o que aparece na ilha: é o que esta tela mostra.
            Acao::Padrao => { let p = Config::padrao(&self.itens); self.cfg = Config { repouso: p.repouso, aberta: p.aberta, ..self.cfg.clone() }; self.cfg.salva() }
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
        if !self.cfg.abas_auto || self.cheia_ha < 3 || !self.abas.conectado() || self.libera.is_some() || self.descansando || self.auto_em.is_some_and(|t| t.elapsed().as_secs() < 600) { return }
        self.auto_em = Some(Instant::now());
        self.auto_espera = true;
        self.abas.descansa(self.cfg.abas_min);
    }

    fn comeca_libera(&mut self, para_jogo: bool) {
        if self.libera.is_some() { return }
        self.tot.le();
        let navegador = self.abas.conectado();
        self.libera = Some(Libera { ini: Instant::now(), antes: self.tot.usado, abas: if navegador { None } else { Some(0) }, outros: None, para_jogo });
        self.auto_espera = false;
        if navegador { self.abas.descansa(ABAS_JA) }
        libera(&self.saida);
    }

    /// Quando todas as partes responderam, ou depois de um tempo, mede quanto a memória baixou de verdade e conta.
    fn fim_libera(&mut self, hwnd: HWND) {
        if self.libera.as_ref().is_none_or(|l| (l.abas.is_none() || l.outros.is_none()) && l.ini.elapsed().as_secs() < 50) { return }
        let Some(l) = self.libera.take() else { return };
        self.tot.le();
        self.contou = None;
        let ganho = l.antes - self.tot.usado;
        let (abas, (apps, wsl)) = (l.abas.unwrap_or(0), l.outros.unwrap_or((0, false)));
        let conta = |n: usize, um: &str, mais: &str| (n > 0).then(|| if n == 1 { format!("1 {um}") } else { format!("{n} {mais}") });
        let partes: Vec<String> = [conta(abas, "aba", "abas"), conta(apps, "app parado", "apps parados"), wsl.then(|| "cache do WSL".into())].into_iter().flatten().collect();
        let titulo = if ganho >= 0.1 { format!("{} GB liberados", num(ganho, 1)) } else { "Não havia o que liberar".into() };
        let texto = if ganho >= 0.1 { partes.join(", ") } else { String::new() };
        // No jogo a pessoa não pediu nada: conta quando ela sair, e só se valeu a pena.
        if l.para_jogo { if ganho >= 0.1 { self.fila.push(Alerta { titulo: format!("{titulo} para o jogo"), texto, tipo: TipoAlerta::Liberou }) } return }
        if self.vista.grande() { self.avisa(hwnd, if texto.is_empty() { titulo } else { format!("{titulo}: {texto}") }); self.redesenha(hwnd) }
        else { self.mostra_ja(hwnd, Alerta { titulo, texto, tipo: TipoAlerta::Liberou }) }
    }

    /// Mostra um aviso na hora, mesmo por cima de um jogo: só para o que a pessoa acabou de pedir.
    fn mostra_ja(&mut self, hwnd: HWND, a: Alerta) {
        self.aparece(hwnd);
        self.alerta = a;
        self.vista = Vista::Repouso;
        self.vai(hwnd, Vista::Alerta);
    }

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
        self.vai(hwnd, self.ultima_vista);
        // Aberta sem o mouse, ela fecha pelo mesmo atalho ou com um clique fora.
        unsafe { SetTimer(Some(hwnd), T_FORA, 80, None); }
    }

    fn pomo_resta(&self) -> f32 { self.pomo.resta(Instant::now()).as_secs_f32() }
    fn pomo_minutos(&self) -> u32 { (self.pomo_resta() / 60.0).ceil() as u32 }
    fn zera_conta(&mut self, i: usize) { if let Some(c) = self.contas.get_mut(i) { *c = Default::default() } }

    /// Conta o tempo do pomodoro e dos lembretes. Roda até com a ilha escondida por um jogo.
    fn tique_foco(&mut self) {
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
        for n in novos { self.fila.retain(|a| a.tipo != n.tipo); self.fila.push(n) }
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
            self.antes = GetForegroundWindow();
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
            // Os avisos guardam a posição do lembrete, que acabou de mudar.
            self.fila.retain(|a| !matches!(a.tipo, TipoAlerta::Lembrete(_)));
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
            return self.redesenha(hwnd);
        }
        let (true, Some(i)) = (self.digitando, self.edita) else { return };
        let Some(l) = self.cfg.lembretes.get_mut(i) else { return };
        match c {
            8 => { l.texto.pop(); }
            13 | 27 => return self.clica(hwnd, Acao::LembFim),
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
            if matches!(self.apertou, Some(Acao::Desliza(_) | Acao::Pct(_) | Acao::Nada)) || ((p.x - ini.x) as f32).hypot((p.y - ini.y) as f32) < longe { return }
            self.arrasta = true;
            self.apertou = None;
            // Encolhe na hora: arrastar a pílula mostra onde ela vai ficar.
            self.vai(hwnd, Vista::Repouso);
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
        if std::mem::take(&mut self.arrasta) { self.cfg.salva() }
    }

    fn move_mouse(&mut self, hwnd: HWND, lp: LPARAM) {
        let e = self.des.esc;
        let nova = self.mouse.is_none();
        self.mouse = Some(((lp.0 & 0xffff) as i16 as f32 / e, (lp.0 >> 16 & 0xffff) as i16 as f32 / e));
        unsafe {
            if nova {
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 });
                let _ = KillTimer(Some(hwnd), T_FECHA);
                if self.vista == Vista::Alerta { let _ = KillTimer(Some(hwnd), T_ALERTA); }
                // Um toque de atraso evita abrir quando o mouse só passa por cima.
                if self.pressionou.is_none() && (self.vista == Vista::Repouso || self.vista == Vista::Alerta && self.alerta.tipo == TipoAlerta::Recurso) { SetTimer(Some(hwnd), T_ABRE, 110, None); }
            }
        }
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
            T_ABRE => { let _ = KillTimer(Some(hwnd), T_ABRE); if a.mouse.is_some() && a.pressionou.is_none() { a.vai(hwnd, a.ultima_vista) } }
            T_FECHA => { let _ = KillTimer(Some(hwnd), T_FECHA); if a.mouse.is_none() && TELAS.iter().any(|t| t.0 == a.vista) && !a.fixa && !a.digitando { a.vai(hwnd, Vista::Repouso) } }
            T_ALERTA => a.vai(hwnd, Vista::Repouso),
            T_ABA => { let _ = KillTimer(Some(hwnd), T_ABA); if let (Some(v), true, true) = (a.aba_sob, a.mouse.is_some(), a.pressionou.is_none()) { a.vai(hwnd, v) } }
            T_AVISO => { let _ = KillTimer(Some(hwnd), T_AVISO); a.aviso.clear(); a.redesenha(hwnd) }
            // A edição fica aberta até "Pronto" ou um clique fora da ilha.
            T_FORA => if a.mouse.is_none() && a.apertou.is_none() && !a.fixa && GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 { a.vai(hwnd, Vista::Repouso) },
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
        WM_FOTO if som::SO.is_some() => { com(|a| a.des.fotografa()); }
        WM_MOUSEMOVE => { let p = na_tela(hwnd, lp); com(|a| { a.move_mouse(hwnd, lp); a.arrasta(hwnd, p) }); }
        WM_MOUSELEAVE => { com(|a| {
            if a.fixa { return }
            let _ = KillTimer(Some(hwnd), T_ABA);
            a.aba_sob = None;
            a.mouse = None;
            a.sob = None;
            let _ = KillTimer(Some(hwnd), T_ABRE);
            if a.vista == Vista::Alerta { SetTimer(Some(hwnd), T_ALERTA, 3000, None); }
            if TELAS.iter().any(|t| t.0 == a.vista) && a.pressionou.is_none() { SetTimer(Some(hwnd), T_FECHA, 280, None); a.redesenha(hwnd) }
        }); }
        WM_LBUTTONDOWN => {
            let p = na_tela(hwnd, lp);
            com(|a| {
                a.pressionou = Some(p);
                let _ = KillTimer(Some(hwnd), T_ABRE);
                a.move_mouse(hwnd, lp);
                a.apertou = a.zona().map(|z| a.zonas[z].1);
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
                match a.apertou.take() { Some(Acao::Desliza(_)) => { a.cfg.salva(); a.redesenha(hwnd) } Some(Acao::Pct(i)) => if let Some((Alvo::Aba(c, id), _)) = a.canal(i) { a.abas.diagnostica(c, id) } Some(x) if Some(x) == solta => a.clica(hwnd, x), _ => {} }
            });
            let _ = ReleaseCapture();
        }
        // Outro programa tomou o mouse no meio do arrasto: a ilha fica onde está.
        WM_CAPTURECHANGED => { com(|a| a.solta()); }
        WM_MOUSEWHEEL => { com(|a| a.roda(hwnd, (wp.0 >> 16) as i16 as f32 / 120.0)); }
        WM_RBUTTONUP => { com(|a| a.vai(hwnd, Vista::Editor)); }
        WM_SETCURSOR => {
            let mao = com(|a| a.zona().is_some_and(|z| a.zonas[z].1 != Acao::Nada)).unwrap_or(false);
            let _ = LoadCursorW(None, if mao { IDC_HAND } else { IDC_ARROW }).map(|c| SetCursor(Some(c)));
            return LRESULT(1);
        }
        WM_HOTKEY => { com(|a| a.atalho(hwnd, wp.0 as i32)); }
        WM_KEYDOWN | WM_SYSKEYDOWN if com(|a| a.grava.is_some()) == Some(true) => { com(|a| a.tecla_do_atalho(hwnd, wp.0 as u32)); }
        WM_CHAR => { com(|a| a.tecla(hwnd, wp.0 as u32)); }
        // Clicou em outra janela no meio da escrita: guarda o que foi escrito e volta a fechar sozinha.
        WM_KILLFOCUS => { com(|a| if a.grava.is_some() { a.fim_grava(hwnd); a.redesenha(hwnd) } else if a.digitando { a.muda_tamanho(|a| a.fim_edicao()); a.antes = HWND::default(); a.redesenha(hwnd); if a.mouse.is_none() { SetTimer(Some(hwnd), T_FECHA, 280, None); } }); }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => { com(|a| if !a.arrasta { a.acha_tela(); a.redesenha(hwnd) }); }
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

/// Solta os objetos de desenho aqui: depois do `main`, as bibliotecas do Windows já estão sendo descarregadas.
fn fim() -> Result<()> {
    // Um pico em andamento também fica guardado.
    if let Some(mut a) = APP.take() { a.picos.encerra(); if let Some(t) = a.picos.a_gravar() { picos::grava(&t) } }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if abas::eh_ponte(&args) { abas::ponte(); return Ok(()) }
    if claude::eh_gancho(&args) { claude::gancho(&args); return Ok(()) }
    if let Some(c) = atualiza::no_comeco(&args) { std::process::exit(c) }
    unsafe {
        let _um = CreateMutexW(None, false, &HSTRING::from(format!("Local\\{CLASSE}")))?;
        if GetLastError() == ERROR_ALREADY_EXISTS { return Ok(()) }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let inst = GetModuleHandleW(None)?;
        let classe = HSTRING::from(CLASSE);
        let wc = WNDCLASSW { lpfnWndProc: Some(janela), hInstance: inst.into(), lpszClassName: PCWSTR(classe.as_ptr()), ..Default::default() };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, wc.lpszClassName, w!("PC Island"), WS_POPUP, 0, 0, LARG as i32, 1, None, None, Some(inst.into()), None)?;

        let gpus = leitura::gpus();
        let distro = distro();
        let item = |c: &str, n: &str, k: &str| Item { chave: c.into(), nome: n.into(), curto: k.into() };
        let mut itens = vec![item("cpu", "CPU", "CPU"), item("mem", "Memória", "Mem")];
        itens.extend(gpus.iter().map(|g| item(&format!("gpu:{}", g.curto), &g.nome, &g.curto)));
        let i_apps = itens.len();
        itens.push(item("apps", "Apps mais pesados", ""));
        if distro.is_some() { itens.push(item("wsl", "WSL", "WSL")) }
        let bateria = sensores::bateria();
        itens.extend([item("midia", "Música tocando", ""), item("uso", "Microfone e câmera em uso", ""), item("rede", "Internet", "")]);
        if bateria.is_some() { itens.push(item("bateria", "Bateria", "")) }
        itens.push(item("limites", "Limites do Claude", "Claude"));

        let mut anima = BOOL(1);
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut anima).cast()), Default::default());
        let (pede, chega, saida) = inicia(hwnd);
        let abas = abas::Abas::default();
        if som::SO.is_none() { abas::atualiza(); atualiza::limpa() }
        abas::atende(abas.clone(), saida.clone());
        let s3 = saida.clone();
        monitor::vigia(move |p| s3.manda(Evento::PlacaParada(p)));
        let pede_som = som::inicia(saida.clone());
        let (s1, s2) = (saida.clone(), saida.clone());
        let pede_midia = midia::inicia(move |m| if som::SO.is_none() { s1.manda(Evento::Midia(m)) });
        // Nos testes, um uso de mentira: não dá para ligar o microfone de quem está no PC.
        if som::SO.is_some() { s2.manda(Evento::Uso(sensores::Uso { mic: Some("Google Chrome".into()), camera: Some("Google Chrome".into()) })) } else { sensores::vigia_uso(move |u| s2.manda(Evento::Uso(u))) }
        let cfg = Config::le(&itens);
        let tela = posicao::acha(&cfg.pos).no_tamanho(cfg.tamanho);
        COM_CLAUDE.store(!cfg.claude.is_empty() || cfg.limites, Relaxed);
        COM_SERVICOS.store(cfg.servicos, Relaxed);
        // O programa mudou de pasta: os ganchos ainda chamam o lugar antigo.
        if !cfg.claude.is_empty() && std::env::current_exe().is_ok_and(|e| !e.display().to_string().eq_ignore_ascii_case(&cfg.claude)) { claude::muda(&saida, true) }
        let trocou = args.get(1).is_some_and(|a| a == "--troca");
        let pomo = foco::Pomodoro::novo(cfg.foco);
        let mut a = App {
            des: Desenho::novo(tela.esc)?, cfg, hist: vec![VecDeque::with_capacity(HIST); i_apps], itens, i_apps,
            vista: Vista::Repouso, anim: None, animar: anima.as_bool(), oculta: false, fixa: args.iter().any(|a| a == "--fixa"), inicio: false,
            tela, pressionou: None, arrasta: false,
            tot: Totais::default(), gpus, vez: 0, ultima: String::new(), apara: false,
            rec: 1, linhas: Vec::new(), procs: 0, lendo: false, aviso: String::new(),
            conf: None, conf_wsl: false, wsl: Wsl::Lendo, distro,
            alerta: Default::default(), fila: if trocou { vec![Alerta { titulo: "PC Island atualizada".into(), texto: format!("Versão {}", atualiza::VERSAO), tipo: TipoAlerta::Atualizada }] } else { Vec::new() }, pomo,
            servicos: Default::default(), serv_em: None, serv_lendo: false, serv_ronda: Instant::now() + servicos::RONDA.min(Duration::from_secs(90)), vigia_serv: Default::default(), conf_serv: None, serv_todos: false, rola_serv: 0, busca: String::new(),
            limites: Vec::new(), lim_em: None, lim_pergunta: None, entrando: None, vigia_lim: Default::default(), picos: picos::Picos::le(), ver_picos: false, rola_picos: 0, conf_video: false, acordado: Default::default(),
            claude: Default::default(), versao: Versao::Nada, procura_em: Instant::now() + Duration::from_secs(60), frente: Default::default(), jogo_pid: 0, fora_do_jogo: 99, contas: Vec::new(), ultimo_tique: Instant::now(), edita: None, digitando: false, antes: HWND::default(),
            vigia: Default::default(),
            zonas: Vec::new(), mouse: None, apertou: None, sob: None, pede, chega, saida,
            som: Default::default(), som_lendo: false, linhas_som: Vec::new(), rola: 0, escolhe: None, guia: Guia::default(), ultima_vista: Vista::Aberta, aba_sob: None, aba_ini: None, aba_livre: false, pede_som, abas,
            uso: Default::default(), mic_mudo: false, mic_avisa: false, rede: Default::default(), taxa: (0.0, 0.0), bateria, midia: None, pede_midia, descansando: false, contou: None, libera: None, cheia_ha: 0, auto_em: None, auto_espera: false, grava: None, atalho_ruim: [false; 3],
        };
        a.tot.le();
        a.esconde_da_captura(hwnd);
        a.liga_atalhos(hwnd);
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
