//! A pílula que sai da frente: por um gesto, ou virando um traço, quando cobre uma janela ou quando a pessoa pede. As decisões
//! são contas, com testes; o que só o Windows sabe, a janela da frente e as teclas, chega por `frente`, `gesto` e `teclas`.
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RSHIFT, VK_RWIN, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::*;

/// A janela da frente mudou: a ilha confere se a pílula está em cima dela.
pub const WM_EMBAIXO: u32 = WM_APP + 8;
/// De quanto em quanto tempo ver se o cursor já saiu do lugar da pílula escondida, e quanto ele precisa ficar fora dele.
pub const OLHA: u32 = 100;
const FORA: Duration = Duration::from_millis(400);
/// Quanto o mouse precisa ficar no traço para abrir a ilha. É mais que na pílula: ali ele quase sempre só está de passagem.
pub const ABRE: u32 = 250;

/// O traço que fica no lugar da pílula: deitado, ou em pé nas laterais.
pub fn tam(em_pe: bool) -> (f32, f32) { if em_pe { (5.0, 64.0) } else { (64.0, 5.0) } }

#[derive(Default)]
pub struct Recua {
    /// O lugar da pílula que a pessoa mandou sair da frente, e desde quando o cursor está fora dele.
    gesto: Option<(RECT, Option<Instant>)>,
    /// A janela da ilha está escondida pelo gesto.
    pub escondeu: bool,
    /// A janela da frente passa por baixo da pílula, e a pessoa quer o traço.
    pub cobre: bool,
    ganchos: Vec<HWINEVENTHOOK>,
}

impl Recua {
    /// `beira` são as curvas que saem da pílula: quem para o mouse nelas também está em cima dela.
    pub fn comeca(&mut self, r: RECT, beira: i32) { self.gesto = Some((RECT { left: r.left - beira, top: r.top - beira, right: r.right + beira, bottom: r.bottom + beira }, None)) }
    pub fn larga(&mut self) { self.gesto = None }
    pub fn ativo(&self) -> bool { self.gesto.is_some() }
    /// Olha onde o cursor está. Devolve `true` quando a pílula pode voltar.
    pub fn passo(&mut self, p: POINT, agora: Instant) -> bool {
        let Some((r, fora)) = &mut self.gesto else { return true };
        if p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom { *fora = None; return false }
        if agora.saturating_duration_since(*fora.get_or_insert(agora)) < FORA { return false }
        self.gesto = None;
        true
    }

    /// Pede ao Windows que avise quando a janela da frente muda, para de ser arrastada ou é minimizada; ou deixa de pedir.
    pub fn vigia(&mut self, hwnd: HWND, liga: bool) {
        if cfg!(test) || crate::som::SO.is_some() { return }
        ILHA.store(hwnd.0 as isize, Relaxed);
        if liga != self.ganchos.is_empty() { return }
        self.troca_ganchos(liga);
    }
    fn troca_ganchos(&mut self, liga: bool) {
        unsafe {
            for g in self.ganchos.drain(..) { let _ = UnhookWinEvent(g); }
            if !liga { return }
            for (a, b) in [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND), (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND)] {
                let g = SetWinEventHook(a, b, None, Some(mudou), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
                if !g.is_invalid() { self.ganchos.push(g) }
            }
        }
    }
}

static ILHA: AtomicIsize = AtomicIsize::new(0);
unsafe extern "system" fn mudou(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) { confere() }
/// Pede à ilha que olhe de novo o que está embaixo dela, na próxima mensagem.
pub fn confere() {
    let h = ILHA.load(Relaxed);
    if h != 0 { unsafe { let _ = PostMessageW(Some(HWND(h as *mut _)), WM_EMBAIXO, WPARAM(0), LPARAM(0)); } }
}

/// Ctrl e mais nada: com Alt ou Shift é um atalho, com um botão do mouse é um clique. `teclas` vem na mensagem do mouse.
fn so_ctrl(teclas: usize, outra: bool) -> bool { teclas == CTRL && !outra }
const CTRL: usize = 8;
/// O gesto de sair da frente. A mensagem do mouse já diz se o Ctrl está apertado, mas pode atrasar numa janela que nunca
/// recebe o teclado: por isso pergunta também ao Windows. Nos testes não, porque o teclado é de quem está no PC.
pub fn gesto(teclas: usize) -> bool {
    let baixo = |v: VIRTUAL_KEY| !cfg!(test) && crate::som::SO.is_none() && unsafe { GetAsyncKeyState(v.0 as i32) < 0 };
    so_ctrl(if baixo(VK_CONTROL) { teclas | CTRL } else { teclas }, [VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(baixo))
}

/// De quanto em quanto tempo olhar o Shift, só com a ilha aberta: um toque rápido dura uns 50 ms.
pub const PULSO: u32 = 15;
/// Até onde um toque é um toque, e quanto o segundo pode demorar.
const TOQUE: Duration = Duration::from_millis(350);
const ENTRE: Duration = Duration::from_millis(400);

/// Shift duas vezes, e mais nada. Quem escreve uma maiúscula aperta outra tecla junto, e não conta.
#[derive(Default)]
pub struct DuasVezes {
    olhou: bool,
    /// Desde quando ele está apertado, e se isso ainda pode ser um toque.
    baixo: Option<(Instant, bool)>,
    /// Quando o primeiro toque terminou.
    um: Option<Instant>,
}
impl DuasVezes {
    /// `outra`: há outra tecla apertada agora, ou um botão do mouse. Devolve `true` quando o segundo toque termina.
    pub fn olha(&mut self, shift: bool, outra: bool, agora: Instant) -> bool {
        let passou = |t: Instant| agora.saturating_duration_since(t);
        // Já apertado quando a ilha abriu, ele é de outra coisa.
        let livre = std::mem::replace(&mut self.olhou, true) && !outra;
        let Some((desde, vale)) = self.baixo else {
            if outra || self.um.is_some_and(|t| passou(t) > ENTRE) { self.um = None }
            if shift { self.baixo = Some((agora, livre)) }
            return false;
        };
        let vale = vale && !outra && passou(desde) <= TOQUE;
        if shift { self.baixo = Some((desde, vale)); return false }
        self.baixo = None;
        let segundo = self.um.take().is_some() && vale;
        if vale && !segundo { self.um = Some(agora) }
        segundo
    }
    /// Logo depois do primeiro toque, outra tecla ainda pode estragar o gesto.
    pub fn no_meio(&self) -> bool { self.um.is_some() }
}

/// O Shift está apertado agora? E alguma outra tecla, ou um botão do mouse? As outras só são olhadas com o Shift apertado ou
/// no meio do gesto. Nos testes não, porque o teclado é de quem está no PC.
pub fn teclas(no_meio: bool) -> (bool, bool) {
    if cfg!(test) || crate::som::SO.is_some() { return (false, false) }
    let baixo = |v: VIRTUAL_KEY| unsafe { GetAsyncKeyState(v.0 as i32) < 0 };
    let shift = baixo(VK_SHIFT);
    (shift, (shift || no_meio) && (1..255).map(VIRTUAL_KEY).any(|v| ![VK_SHIFT, VK_LSHIFT, VK_RSHIFT].contains(&v) && baixo(v)))
}

/// O que está na frente: uma janela, a área de trabalho, ou algo que só passa por ali, como o menu Iniciar ou o Alt+Tab.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Frente { Janela(RECT), Mesa, Passagem }

fn que_janela(classe: &str, nossa: bool, minimizada: bool, r: RECT) -> Frente {
    match classe {
        _ if nossa => Frente::Passagem,
        "WorkerW" | "Progman" => Frente::Mesa,
        "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "XamlExplorerHostIslandWindow" | "MultitaskingViewFrame" | "TaskSwitcherWnd" | "ForegroundStaging" | "Windows.UI.Core.CoreWindow" | "NotifyIconOverflowWindow" | "TopLevelWindowForOverflowXamlIsland" => Frente::Passagem,
        _ if minimizada => Frente::Mesa,
        _ => Frente::Janela(r),
    }
}

/// A pílula, em `lugar`, está em cima da janela da frente? O que só passa por ali não muda nada.
pub fn cobre(f: Frente, lugar: &RECT, antes: bool) -> bool {
    match f { Frente::Janela(r) => r.left < lugar.right && lugar.left < r.right && r.top < lugar.bottom && lugar.top < r.bottom, Frente::Mesa => false, Frente::Passagem => antes }
}

/// A janela da frente agora. Nos testes, a ilha invisível finge que há sempre uma cobrindo a tela.
pub fn frente() -> Frente {
    if cfg!(test) { return Frente::Passagem }
    if crate::som::SO.is_some() { return Frente::Janela(RECT { left: i32::MIN, top: i32::MIN, right: i32::MAX, bottom: i32::MAX }) }
    frente_de_verdade()
}
/// A última janela que esteve na frente, ou zero se depois dela veio a área de trabalho.
static ULTIMA: AtomicIsize = AtomicIsize::new(0);
fn frente_de_verdade() -> Frente {
    let h = unsafe { GetForegroundWindow() };
    let f = olha(h);
    if f == Frente::Passagem { let u = ULTIMA.load(Relaxed); return na_passagem((u != 0).then(|| olha(HWND(u as *mut _)))) }
    ULTIMA.store(if f == Frente::Mesa { 0 } else { h.0 as isize }, Relaxed);
    f
}
/// Fechada ou minimizada a última janela, o Windows pode deixar a barra de tarefas na frente, ou nada: sem olhar o que foi
/// feito da janela de antes, a pílula ficaria um traço sobre a mesa vazia. Sem janela de antes, a mesa já estava à vista.
fn na_passagem(antes: Option<Frente>) -> Frente { match antes { Some(j @ Frente::Janela(_)) => j, _ => Frente::Mesa } }
fn olha(h: HWND) -> Frente {
    unsafe {
        let (mut c, mut pid, mut r, mut noutra) = ([0u16; 64], 0, RECT::default(), 0u32);
        // Escondida na bandeja, ou em outra área de trabalho, ela não está embaixo de nada.
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut noutra).cast(), 4);
        if !IsWindowVisible(h).as_bool() || noutra != 0 { return Frente::Passagem }
        let n = GetClassNameW(h, &mut c) as usize;
        GetWindowThreadProcessId(h, Some(&mut pid));
        // O retângulo comum inclui uma borda invisível de uns 8 pixels, que encostaria na pílula sem nada embaixo dela.
        if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32).is_err() && GetWindowRect(h, &mut r).is_err() { return Frente::Passagem }
        que_janela(&String::from_utf16_lossy(&c[..n]), pid == GetCurrentProcessId(), IsIconic(h).as_bool(), r)
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    const PILULA: RECT = RECT { left: 1756, top: 0, right: 2242, bottom: 28 };
    fn ret(left: i32, top: i32, right: i32, bottom: i32) -> RECT { RECT { left, top, right, bottom } }

    #[test]
    fn so_com_ctrl_e_mais_nada() {
        assert!(so_ctrl(CTRL, false));
        for (t, outra) in [(0, false), (CTRL, true), (CTRL | 4, false), (CTRL | 1, false), (CTRL | 2, false), (1, false)] { assert!(!so_ctrl(t, outra), "{t} {outra}") }
        assert!(gesto(CTRL) && !gesto(0));
    }

    #[test]
    fn volta_quando_o_cursor_fica_fora_por_400_ms() {
        let (t, ms) = (Instant::now(), |n| Duration::from_millis(n));
        let (em, fora) = (POINT { x: 2000, y: 10 }, POINT { x: 2000, y: 28 });
        let mut r = Recua::default();
        r.comeca(PILULA, 0);
        assert!(!r.passo(em, t) && !r.passo(em, t + ms(9000)), "parado em cima, não volta");
        assert!(!r.passo(fora, t + ms(9100)) && !r.passo(fora, t + ms(9400)));
        // Quem volta para cima recomeça a conta.
        assert!(!r.passo(em, t + ms(9450)) && !r.passo(fora, t + ms(9500)) && !r.passo(fora, t + ms(9899)));
        assert!(r.ativo() && r.passo(fora, t + ms(9900)) && !r.ativo());
    }

    /// Aperta e solta como nas `partes`: o que está apertado (`S` é o Shift, `a` é outra tecla, `-` é nada) e por quantos ms.
    /// Olha a cada 15 ms, como a ilha aberta, e devolve quantas vezes o gesto valeu.
    fn aperta(partes: &[(&str, u64)]) -> usize {
        let (mut d, ini, mut ms, mut n) = (DuasVezes::default(), Instant::now(), 0, 0);
        let mut fim = 0;
        for (t, dura) in partes {
            fim += dura;
            while ms < fim { n += d.olha(t.contains('S'), t.contains('a'), ini + Duration::from_millis(ms)) as usize; ms += PULSO as u64 }
        }
        n
    }

    #[test]
    fn shift_duas_vezes_e_mais_nada() {
        assert_eq!(aperta(&[("-", 60), ("S", 80), ("-", 90), ("S", 80), ("-", 60)]), 1);
        assert_eq!(aperta(&[("-", 60), ("S", 30), ("-", 30), ("S", 30), ("-", 60)]), 1, "bem depressa");
        assert_eq!(aperta(&[("-", 60), ("S", 330), ("-", 380), ("S", 330), ("-", 60)]), 1, "bem devagar");
        assert_eq!(aperta(&[("-", 60), ("S", 80), ("-", 90), ("S", 80), ("-", 90), ("S", 80), ("-", 900)]), 1, "o terceiro começa outra conta");
        assert_eq!(aperta(&[("-", 60), ("S", 80), ("-", 90), ("S", 80), ("-", 90), ("S", 80), ("-", 90), ("S", 80), ("-", 60)]), 2);
        // Um toque só, dois espaçados, ou apertado demais.
        for p in [&[("-", 60), ("S", 80), ("-", 900)][..], &[("-", 60), ("S", 80), ("-", 480), ("S", 80), ("-", 60)], &[("-", 60), ("S", 700), ("-", 90), ("S", 80), ("-", 60)], &[("-", 60), ("S", 80), ("-", 90), ("S", 700), ("-", 60)]] { assert_eq!(aperta(p), 0, "{p:?}") }
    }

    #[test]
    fn quem_escreve_maiusculas_nao_troca_nada() {
        // "AB", com o Shift solto entre as duas; "Ab" e mais um Shift; Ctrl+Shift duas vezes; Shift com clique.
        for p in [&[("-", 60), ("S", 30), ("Sa", 60), ("S", 30), ("-", 60), ("S", 30), ("Sa", 60), ("a", 30), ("-", 60)][..], &[("-", 60), ("S", 80), ("-", 60), ("a", 60), ("-", 60), ("S", 80), ("-", 60)],
            &[("-", 60), ("a", 30), ("Sa", 80), ("a", 90), ("Sa", 80), ("a", 30), ("-", 60)], &[("-", 60), ("S", 80), ("-", 90), ("S", 30), ("Sa", 45), ("S", 30), ("-", 60)]] { assert_eq!(aperta(p), 0, "{p:?}") }
        // Depois de escrever, o gesto continua valendo.
        assert_eq!(aperta(&[("-", 60), ("S", 30), ("Sa", 60), ("-", 60), ("S", 80), ("-", 90), ("S", 80), ("-", 60)]), 1);
    }

    #[test]
    fn o_shift_que_ja_estava_apertado_ao_abrir_nao_conta() {
        assert_eq!(aperta(&[("S", 80), ("-", 90), ("S", 80), ("-", 60)]), 0);
        assert_eq!(aperta(&[("S", 80), ("-", 90), ("S", 80), ("-", 90), ("S", 80), ("-", 60)]), 1);
        assert!(!DuasVezes::default().no_meio() && teclas(true) == (false, false), "nos testes, o teclado de verdade fica de fora");
    }

    #[test]
    fn so_a_janela_embaixo_da_pilula_conta() {
        let j = |r| cobre(Frente::Janela(r), &PILULA, false);
        assert!(j(ret(1720, 0, 3440, 1392)), "o Chrome da direita, sem estar maximizado");
        assert!(j(ret(0, 0, 3440, 1392)) && j(ret(2241, 27, 2600, 400)));
        // Só encostar não é cobrir; noutro monitor também não.
        for r in [ret(2242, 0, 3440, 1392), ret(0, 0, 1756, 1392), ret(1000, 28, 3000, 900), ret(-1920, 0, 0, 1080)] { assert!(!j(r), "{r:?}") }
    }

    #[test]
    fn a_area_de_trabalho_solta_e_o_menu_iniciar_nao_muda_nada() {
        let r = ret(0, 0, 3440, 1392);
        let f = |c: &str, nossa, min| que_janela(c, nossa, min, r);
        assert_eq!([f("Progman", false, false), f("WorkerW", false, false), f("Chrome_WidgetWin_1", false, true)], [Frente::Mesa; 3]);
        assert_eq!([f("Shell_TrayWnd", false, false), f("Windows.UI.Core.CoreWindow", false, false), f("PCIsland", true, false)], [Frente::Passagem; 3]);
        assert_eq!(f("Chrome_WidgetWin_1", false, false), Frente::Janela(r));
        for antes in [true, false] { assert_eq!((cobre(Frente::Mesa, &PILULA, antes), cobre(Frente::Passagem, &PILULA, antes)), (false, antes)) }
    }

    #[test]
    fn a_janela_que_fechou_nao_deixa_o_traco_para_tras() {
        // Com a barra de tarefas na frente, vale o que foi feito da última janela: nenhuma, no lugar dela, minimizada, fechada.
        let r = ret(0, 0, 3440, 1392);
        assert_eq!([None, Some(Frente::Janela(r)), Some(Frente::Mesa), Some(Frente::Passagem)].map(na_passagem), [Frente::Mesa, Frente::Janela(r), Frente::Mesa, Frente::Mesa]);
        assert_eq!(na_passagem(Some(olha(HWND(1 as *mut _)))), Frente::Mesa, "uma janela que não existe mais");
    }

    /// O que está na frente agora, e se o Windows aceita avisar quando isso muda. Só lê, e solta tudo no fim.
    #[test]
    #[ignore]
    fn frente_agora() {
        let mut r = Recua::default();
        r.troca_ganchos(true);
        println!("FRENTE {:?}, {} ganchos", frente_de_verdade(), r.ganchos.len());
        assert_eq!(r.ganchos.len(), 3);
        r.troca_ganchos(false);
        assert!(r.ganchos.is_empty());
    }
}
