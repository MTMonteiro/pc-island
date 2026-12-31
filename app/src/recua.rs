//! A pílula que sai da frente: por um gesto, ou sozinha quando cobre uma janela. As decisões são contas, com testes; o que
//! só o Windows sabe, a janela da frente e as teclas, chega por `frente` e por `gesto`.
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN};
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
        if cfg!(test) || crate::som::SO.is_some() || liga != self.ganchos.is_empty() { return }
        ILHA.store(hwnd.0 as isize, Relaxed);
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
/// feito da janela de antes, a pílula ficaria um traço sobre a mesa vazia.
fn na_passagem(antes: Option<Frente>) -> Frente { match antes { None | Some(Frente::Janela(_)) => antes.unwrap_or(Frente::Passagem), Some(_) => Frente::Mesa } }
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
        assert_eq!([None, Some(Frente::Janela(r)), Some(Frente::Mesa), Some(Frente::Passagem)].map(na_passagem), [Frente::Passagem, Frente::Janela(r), Frente::Mesa, Frente::Mesa]);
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
