//! Brilho dos monitores externos, pelo cabo de vídeo (DDC/CI). A tela do notebook fica com o Windows.
//!
//! Cada monitor tem a sua linha de execução, que só vive com a tela Som aberta: um que trave não leva os outros nem a ilha.
//! Nunca pergunta ao monitor o que ele sabe fazer (`GetMonitorCapabilities`): em alguns, ler essa lista derruba o Windows.
use crate::trabalho::{Evento, Saida};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::Duration;
use windows::core::BOOL;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;

/// Quantos monitores cabem na tela Som.
const MAX: usize = 2;
/// Mais escuro que isto, a pessoa pode não enxergar a barra para voltar.
const MENOR: f32 = 5.0;
/// Uma resposta normal leva uns 60 ms. Passou disto, desiste do monitor.
const PRAZO: Duration = Duration::from_secs(2);
/// A distância entre um envio e outro: o monitor é lento, e um arrasto manda dezenas.
const ENTRE: Duration = Duration::from_millis(100);

/// Um monitor que responde. `ordem` é o lugar dele, da esquerda para a direita, e não muda se outro sair da lista.
pub struct Tela { pub ordem: usize, pub nome: String, pub pct: f32, pede: Sender<f32> }

/// Os monitores que respondem, e o brilho de cada um. `vez` diz de qual abertura da tela Som é cada notícia; `resto` é o
/// pedaço de 1% que a roda já andou.
#[derive(Default)]
pub struct Brilho { pub telas: Vec<Tela>, vez: u32, resto: f32 }

/// O que um monitor respondeu.
pub enum Noticia { Achou(u32, Tela), Sumiu(u32, usize) }

impl Brilho {
    pub fn abre(&mut self, s: &Saida) {
        self.fecha();
        let (vez, s) = (self.vez, s.clone());
        if cfg!(test) || crate::som::SO.is_some() { return s.manda(Evento::Brilho(Noticia::Achou(vez, Tela { ordem: 0, nome: "Monitor de exemplo".into(), pct: 60.0, pede: channel().0 }))) }
        linha(move || for (ordem, m) in externos().into_iter().enumerate() {
            let s = s.clone();
            linha(move || guarda(vez, ordem, m.nome, PRAZO, move |p, r| conversa(&m.saida, m.h, p, r), |n| s.manda(Evento::Brilho(n))));
        });
    }

    /// Sem ninguém para pedir, as linhas de execução acabam sozinhas, depois de mandar o último valor.
    pub fn fecha(&mut self) { self.vez += 1; self.telas.clear() }

    pub fn chegou(&mut self, n: Noticia) {
        match n {
            // Ficam os da esquerda, não os que responderam primeiro: com três, a lista mudaria a cada abertura.
            Noticia::Achou(vez, t) if vez == self.vez => { let i = self.telas.partition_point(|x| x.ordem < t.ordem); self.telas.insert(i, t); self.telas.truncate(MAX) }
            Noticia::Sumiu(vez, ordem) if vez == self.vez => self.telas.retain(|t| t.ordem != ordem),
            _ => {}
        }
    }

    pub fn pct(&self, ordem: usize) -> Option<f32> { self.telas.iter().find(|t| t.ordem == ordem).map(|t| t.pct) }

    /// O touchpad manda a roda em pedaços pequenos, que sozinhos não chegam a 1%: junta.
    pub fn roda(&mut self, ordem: usize, passos: f32) {
        let Some(pct) = self.pct(ordem) else { return };
        self.resto += passos * 4.0;
        let anda = self.resto.trunc();
        self.resto -= anda;
        if anda != 0.0 { self.poe(ordem, pct + anda) }
    }

    pub fn poe(&mut self, ordem: usize, pct: f32) {
        let Some(t) = self.telas.iter_mut().find(|t| t.ordem == ordem) else { return };
        // Um monitor que já estava abaixo do mínimo não pula para cima.
        let pct = pct.round().clamp(MENOR.min(t.pct), 100.0);
        if pct == t.pct { return }
        t.pct = pct;
        let _ = t.pede.send(pct);
    }
}

fn linha(f: impl FnOnce() + Send + 'static) { let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(f); }

/// Cuida de um monitor até a tela Som fechar. Quem fala com ele é `trabalha`, noutra linha de execução: se ela travar, esta
/// desiste e a linha some da tela. Cada pedido é um brilho novo, ou `None` para ler; a resposta é o brilho, ou `None` se falhou.
fn guarda(vez: u32, ordem: usize, nome: String, prazo: Duration, trabalha: impl FnOnce(Receiver<Option<f32>>, Sender<Option<f32>>) + Send + 'static, avisa: impl Fn(Noticia)) {
    let ((faz, pedidos), (responde, respostas)) = (channel(), channel());
    linha(move || trabalha(pedidos, responde));
    // Um erro solto é comum neste cabo: tenta mais uma vez. Sem resposta nenhuma, não insiste.
    let pede = |p: Option<f32>| {
        for _ in 0..2 {
            faz.send(p).ok()?;
            if let Some(v) = respostas.recv_timeout(prazo).ok()? { return Some(v) }
            std::thread::sleep(ENTRE);
        }
        None
    };
    let Some(pct) = pede(None) else { return };
    let (tx, rx) = channel();
    avisa(Noticia::Achou(vez, Tela { ordem, nome, pct, pede: tx }));
    while let Ok(mut p) = rx.recv() {
        // Do que se juntou enquanto o monitor respondia, só o último interessa.
        while let Ok(n) = rx.try_recv() { p = n }
        if pede(Some(p)).is_none() { return avisa(Noticia::Sumiu(vez, ordem)) }
        std::thread::sleep(ENTRE);
    }
}

// ---------------------------------------------------------------- o monitor de verdade

struct Externo { h: isize, saida: String, nome: String }

/// Os monitores acesos que não são a tela do notebook nem estão em HDR, da esquerda para a direita.
fn externos() -> Vec<Externo> {
    unsafe extern "system" fn junta(h: HMONITOR, _: HDC, _: *mut RECT, p: LPARAM) -> BOOL {
        if let Some(t) = crate::posicao::tela(h) { (*(p.0 as *mut Vec<(i32, isize, String)>)).push((t.toda.left, h.0 as isize, t.nome)) }
        true.into()
    }
    let mut v: Vec<(i32, isize, String)> = Vec::new();
    unsafe { let _ = EnumDisplayMonitors(None, None, Some(junta), LPARAM(&raw mut v as isize)); }
    v.sort();
    let nomes = crate::monitor::com_brilho();
    let mut e: Vec<Externo> = v.into_iter().filter_map(|(_, h, saida)| { let nome = nomes.iter().find(|n| n.0 == saida)?.1.clone(); Some(Externo { h, saida, nome }) }).collect();
    let nomes = numera(e.iter().map(|m| m.nome.clone()).collect());
    for (m, n) in e.iter_mut().zip(nomes) { m.nome = n }
    e
}

/// Dois monitores iguais têm o mesmo nome: ganham um número.
fn numera(v: Vec<String>) -> Vec<String> {
    v.iter().enumerate().map(|(i, n)| if v.iter().filter(|x| *x == n).count() < 2 { n.clone() } else { format!("{n} {}", v[..=i].iter().filter(|x| *x == n).count()) }).collect()
}

/// Cada monitor usa a própria escala; quase sempre de 0 a 100.
fn para_pct(v: u32, (min, max): (u32, u32)) -> f32 { (v.clamp(min, max) - min) as f32 / (max - min) as f32 * 100.0 }
fn de_pct(p: f32, (min, max): (u32, u32)) -> u32 { min + (p / 100.0 * (max - min) as f32).round() as u32 }

/// Os monitores com uma conversa em andamento. Um que travou fica aqui, e reabrir a tela Som não prende outra linha nele.
static OCUPADOS: Mutex<Vec<String>> = Mutex::new(Vec::new());
struct Vaga(String);
impl Vaga {
    fn pega(saida: &str) -> Option<Vaga> {
        let ini = std::time::Instant::now();
        // Quem fechou e reabriu a tela depressa espera o último brilho chegar lá.
        while ini.elapsed() < PRAZO {
            { let mut v = OCUPADOS.lock().ok()?; if !v.iter().any(|s| s == saida) { v.push(saida.into()); return Some(Vaga(saida.into())) } }
            std::thread::sleep(ENTRE / 2);
        }
        None
    }
}
impl Drop for Vaga { fn drop(&mut self) { if let Ok(mut v) = OCUPADOS.lock() { v.retain(|s| *s != self.0) } } }

/// Os aparelhos por trás de uma saída (mais de um, se ela estiver duplicada), e o que respondeu, com a escala dele.
struct Mao { v: Vec<PHYSICAL_MONITOR>, qual: Option<(HANDLE, (u32, u32))> }
impl Mao {
    unsafe fn abre(h: HMONITOR) -> Option<Mao> {
        let mut n = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(h, &mut n).ok()?;
        let mut v = vec![PHYSICAL_MONITOR::default(); n as usize];
        GetPhysicalMonitorsFromHMONITOR(h, &mut v).ok()?;
        Some(Mao { v, qual: None })
    }
    unsafe fn le(&mut self) -> Option<f32> {
        self.v.iter().map(|m| m.hPhysicalMonitor).find_map(|h| {
            let (mut min, mut v, mut max) = (0, 0, 0);
            if GetMonitorBrightness(h, &mut min, &mut v, &mut max) == 0 || max <= min { return None }
            self.qual = Some((h, (min, max)));
            Some(para_pct(v, (min, max)))
        })
    }
    unsafe fn poe(&self, p: f32) -> Option<f32> { let (h, escala) = self.qual?; (SetMonitorBrightness(h, de_pct(p, escala)) != 0).then_some(p) }
}
impl Drop for Mao { fn drop(&mut self) { unsafe { let _ = DestroyPhysicalMonitors(&self.v); } } }

fn conversa(saida: &str, h: isize, pedidos: Receiver<Option<f32>>, responde: Sender<Option<f32>>) {
    let Some(_vaga) = Vaga::pega(saida) else { return };
    let Some(mut m) = (unsafe { Mao::abre(HMONITOR(h as _)) }) else { return };
    while let Ok(p) = pedidos.recv() {
        let r = unsafe { match p { None => m.le(), Some(p) => m.poe(p) } };
        if responde.send(r).is_err() { return }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::sync::Arc;
    use std::time::Instant;

    /// Roda `guarda` com um monitor de mentira. Devolve as notícias dela, e um aviso quando ela acaba.
    fn com(prazo: Duration, monitor: impl FnMut(Option<f32>) -> Option<f32> + Send + 'static) -> (Receiver<Noticia>, Receiver<()>) {
        let ((tx, rx), (fim, acabou)) = (channel(), channel());
        let mut monitor = monitor;
        linha(move || {
            guarda(1, 0, "x".into(), prazo, move |p, r| while let Ok(p) = p.recv() { if r.send(monitor(p)).is_err() { return } }, |n| { let _ = tx.send(n); });
            let _ = fim.send(());
        });
        (rx, acabou)
    }
    const LOGO: Duration = Duration::from_secs(5);
    fn tela(ordem: usize, pct: f32) -> (Tela, Receiver<f32>) { let (pede, rx) = channel(); (Tela { ordem, nome: String::new(), pct, pede }, rx) }

    #[test]
    fn um_arrasto_manda_pouco_e_o_ultimo_sempre_vai() {
        let feitos = Arc::new(Mutex::new(Vec::new()));
        let f = feitos.clone();
        let (n, acabou) = com(LOGO, move |p| { if let Some(p) = p { f.lock().unwrap().push((Instant::now(), p)) } Some(p.unwrap_or(46.0)) });
        let Ok(Noticia::Achou(1, t)) = n.recv_timeout(LOGO) else { panic!("não respondeu") };
        assert_eq!(t.pct, 46.0);
        for i in 0..60 { t.pede.send(40.0 + i as f32 / 2.0).unwrap(); std::thread::sleep(Duration::from_millis(5)) }
        t.pede.send(12.0).unwrap();
        // A tela fecha logo depois de soltar a barra.
        drop(t);
        acabou.recv_timeout(LOGO).unwrap();
        let v = feitos.lock().unwrap();
        assert!(v.last().unwrap().1 == 12.0, "{v:?}");
        assert!(v.windows(2).all(|w| w[1].0 - w[0].0 >= ENTRE), "{v:?}");
    }

    #[test]
    fn desiste_do_monitor_que_trava_ou_para_de_responder() {
        let curto = Duration::from_millis(500);
        // Travou já na leitura: nem aparece.
        let (n, acabou) = com(curto, move |_| { std::thread::sleep(curto * 5); Some(1.0) });
        acabou.recv_timeout(LOGO).unwrap();
        assert!(n.try_recv().is_err());
        // Uma falha solta não conta; duas seguidas, ou travar ao mudar, tiram a linha.
        for trava in [false, true] {
            let mut vez = 0;
            let (n, acabou) = com(curto, move |p| { vez += 1; if p.is_none() { return (vez > 1).then_some(50.0) } if trava { std::thread::sleep(curto * 5) } None });
            let Ok(Noticia::Achou(1, t)) = n.recv_timeout(LOGO) else { panic!("não respondeu") };
            t.pede.send(30.0).unwrap();
            assert!(matches!(n.recv_timeout(LOGO), Ok(Noticia::Sumiu(1, 0))));
            acabou.recv_timeout(LOGO).unwrap();
        }
    }

    #[test]
    fn nao_escurece_demais_nem_repete() {
        let mut b = Brilho::default();
        let ((t, rx), (escuro, _r)) = (tela(0, 60.0), tela(1, 2.0));
        b.chegou(Noticia::Achou(0, t));
        b.chegou(Noticia::Achou(0, escuro));
        for p in [60.2, -30.0, 3.0, 140.0] { b.poe(0, p) }
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [5.0, 100.0]);
        b.poe(1, 1.0);
        assert_eq!(b.pct(1), Some(2.0));
        b.poe(1, 30.0);
        b.poe(1, 0.0);
        assert_eq!(b.pct(1), Some(5.0));
    }

    #[test]
    fn a_roda_do_touchpad_junta_os_pedacos() {
        let mut b = Brilho::default();
        let (t, rx) = tela(0, 60.0);
        b.chegou(Noticia::Achou(0, t));
        for _ in 0..8 { b.roda(0, 0.125) }
        assert_eq!(b.pct(0), Some(64.0));
        for _ in 0..4 { b.roda(0, -0.0625) }
        assert_eq!(b.pct(0), Some(63.0));
        b.roda(0, 1.0);
        b.roda(1, 1.0);
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [61.0, 62.0, 63.0, 64.0, 63.0, 67.0]);
    }

    #[test]
    fn so_valem_as_noticias_desta_abertura() {
        let mut b = Brilho::default();
        b.fecha();
        for (vez, ordem) in [(0, 0), (1, 2), (1, 1), (1, 3)] { b.chegou(Noticia::Achou(vez, tela(ordem, 50.0).0)) }
        assert_eq!(b.telas.iter().map(|t| t.ordem).collect::<Vec<_>>(), [1, 2]);
        // Com três, ficam sempre os da esquerda, em qualquer ordem de resposta.
        b.chegou(Noticia::Achou(1, tela(0, 50.0).0));
        assert_eq!(b.telas.iter().map(|t| t.ordem).collect::<Vec<_>>(), [0, 1]);
        b.chegou(Noticia::Sumiu(0, 1));
        assert_eq!(b.telas.len(), 2);
        b.chegou(Noticia::Sumiu(1, 1));
        assert_eq!(b.telas.iter().map(|t| t.ordem).collect::<Vec<_>>(), [0]);
        b.fecha();
        assert!(b.telas.is_empty());
    }

    #[test]
    fn contas_e_nomes() {
        assert_eq!((para_pct(46, (0, 100)), para_pct(30, (10, 50)), para_pct(5, (10, 50))), (46.0, 50.0, 0.0));
        assert_eq!((de_pct(46.0, (0, 100)), de_pct(5.0, (0, 255)), de_pct(100.0, (10, 50))), (46, 13, 50));
        assert_eq!(numera(["DELL", "LG", "DELL"].map(String::from).to_vec()), ["DELL 1", "LG", "DELL 2"]);
    }

    /// Só lê o brilho deste PC, uma vez. Não muda nada. Não roda sozinho.
    #[test]
    #[ignore]
    fn brilho_de_agora() {
        let t = Instant::now();
        let v = externos();
        println!("{} monitores externos em {:?}", v.len(), t.elapsed());
        for m in v {
            let (t, h, saida) = (Instant::now(), m.h, m.saida);
            let ((p, rp), (tr, r)) = (channel(), channel());
            linha(move || conversa(&saida, h, rp, tr));
            p.send(None).unwrap();
            println!("{}: {:?} em {:?}", m.nome, r.recv_timeout(PRAZO), t.elapsed());
        }
    }
}
