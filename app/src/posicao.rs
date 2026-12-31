//! Onde a ilha fica. A posição é guardada como fração do monitor, para valer mesmo se a resolução mudar.
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::*;

/// Distância mínima das bordas em que a ilha não está presa. Deixa lugar para a curva da junção.
pub const MARGEM: f32 = 14.0;
const IMA: f32 = 24.0;

#[derive(Clone, PartialEq, Debug)]
pub struct Pos { pub monitor: String, pub fx: f32, pub fy: f32 }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lado { Esq, Dir }

/// Encostada numa lateral (fração 0 ou 1), a pílula fica em pé.
pub fn lado(pos: &Option<Pos>) -> Option<Lado> {
    match pos.as_ref()?.fx { 0.0 => Some(Lado::Esq), 1.0 => Some(Lado::Dir), _ => None }
}

/// Bordas da tela em que a ilha está presa. Presa, ela nasce da borda; solta, é uma pílula.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Presa { pub cima: bool, pub baixo: bool, pub esq: bool, pub dir: bool }

pub fn presa(pos: &Option<Pos>) -> Presa {
    let (fy, l) = (pos.as_ref().map_or(0.0, |p| p.fy), lado(pos));
    Presa { cima: fy == 0.0, baixo: fy == 1.0, esq: l == Some(Lado::Esq), dir: l == Some(Lado::Dir) }
}

#[derive(Clone)]
pub struct Tela { pub nome: String, pub toda: RECT, pub util: RECT, pub esc: f32, pub principal: bool }

pub fn tela(h: HMONITOR) -> Option<Tela> {
    let mut m = MONITORINFOEXW::default();
    m.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    unsafe {
        GetMonitorInfoW(h, (&raw mut m).cast()).ok().ok()?;
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        let fim = m.szDevice.iter().position(|&c| c == 0).unwrap_or(m.szDevice.len());
        Some(Tela { nome: String::from_utf16_lossy(&m.szDevice[..fim]), toda: m.monitorInfo.rcMonitor, util: m.monitorInfo.rcWork, esc: x as f32 / 96.0, principal: m.monitorInfo.dwFlags & 1 == 1 })
    }
}

unsafe extern "system" fn junta(h: HMONITOR, _: HDC, _: *mut RECT, p: LPARAM) -> BOOL {
    if let Some(t) = tela(h) { (*(p.0 as *mut Vec<Tela>)).push(t) }
    true.into()
}

/// O monitor guardado, ou o principal enquanto aquele estiver desligado.
pub fn acha(pos: &Option<Pos>) -> Tela {
    let mut v: Vec<Tela> = Vec::new();
    unsafe { let _ = EnumDisplayMonitors(None, None, Some(junta), LPARAM(&raw mut v as isize)); }
    let i = pos.as_ref().and_then(|p| v.iter().position(|t| t.nome == p.monitor)).or(v.iter().position(|t| t.principal)).unwrap_or(0);
    if v.is_empty() { let r = RECT { left: 0, top: 0, right: 1920, bottom: 1080 }; return Tela { nome: String::new(), toda: r, util: r, esc: 1.0, principal: true } }
    v.swap_remove(i)
}

pub fn sob(p: POINT) -> Option<Tela> { tela(unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) }) }

impl Tela {
    /// O tamanho escolhido multiplica a escala do Windows.
    pub fn no_tamanho(mut self, pct: u32) -> Self { self.esc *= pct as f32 / 100.0; self }

    fn livre(&self, alt: f32) -> f32 { ((self.util.bottom - self.util.top) as f32 - (2.0 * MARGEM + alt) * self.esc).max(1.0) }

    /// Posição para a pílula com o centro no cursor, já com o encaixe no centro e nas bordas.
    /// Recebe o tamanho dela deitada e a altura em pé, em pontos.
    pub fn solta(&self, p: POINT, (larg, deitada): (f32, f32), em_pe: f32) -> Option<Pos> {
        let (u, e) = (&self.util, self.esc);
        let total = (u.right - u.left) as f32;
        let metade = (larg / 2.0 + MARGEM) * e;
        let mut x = (p.x - u.left) as f32;
        if (x - total / 2.0).abs() < IMA * e { x = total / 2.0 }
        let mut alt = em_pe;
        if x < metade + IMA * e { x = 0.0 } else if x > total - metade - IMA * e { x = total } else { alt = deitada }
        let livre = self.livre(alt);
        let mut y = (p.y - u.top) as f32 - (MARGEM + alt / 2.0) * e;
        if y < IMA * e { y = 0.0 }
        if y > livre - IMA * e { y = livre }
        let pos = Pos { monitor: self.nome.clone(), fx: x / total, fy: y / livre };
        (!(self.principal && pos.fx == 0.5 && pos.fy == 0.0)).then_some(pos)
    }

    /// Canto superior esquerdo, em pixels, de uma ilha de `w` por `h` pixels.
    /// Ela cresce em volta da pílula: para baixo na metade de cima da tela, para cima na de baixo.
    /// `vao` é o espaço até a borda quando a ilha está presa a ela mas foi pedida flutuante.
    pub fn canto(&self, pos: &Option<Pos>, alt_pilula: f32, w: i32, h: i32, vao: i32) -> POINT {
        let (fx, fy) = pos.as_ref().map_or((0.5, 0.0), |p| (p.fx, p.fy));
        let u = &self.util;
        let m = (MARGEM * self.esc).round() as i32;
        let pil = (alt_pilula * self.esc).round() as i32;
        let cx = u.left as f32 + fx * (u.right - u.left) as f32;
        let p = presa(pos);
        let topo = u.top + m + (fy * self.livre(alt_pilula)).round() as i32;
        let limita = |v: i32, a: i32, b: i32| v.min(b).max(a);
        let y = if p.cima { u.top + vao } else if p.baixo { u.bottom - vao - h } else { limita(if fy > 0.5 { topo + pil - h } else { topo }, u.top + m, u.bottom - m - h) };
        let x = if p.esq { u.left + vao } else if p.dir { u.right - vao - w } else { limita((cx - w as f32 / 2.0).round() as i32, u.left + m, u.right - m - w) };
        POINT { x, y }
    }

    /// O retângulo da pílula de `w` por `h` pontos na tela, com o vão até a borda, que também sente o mouse.
    pub fn lugar(&self, pos: &Option<Pos>, (w, h): (f32, f32), vao: f32) -> RECT {
        let px = |v: f32| (v * self.esc).round() as i32;
        let (c, p, v) = (self.canto(pos, h, px(w), px(h), px(vao)), presa(pos), px(vao));
        let se = |b: bool| if b { v } else { 0 };
        RECT { left: c.x - se(p.esq), top: c.y - se(p.cima), right: c.x + px(w) + se(p.dir), bottom: c.y + px(h) + se(p.baixo) }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    fn t(esc: f32) -> Tela {
        let toda = RECT { left: 1920, top: 0, right: 1920 + 3440, bottom: 1440 };
        Tela { nome: "M".into(), toda, util: RECT { bottom: 1392, ..toda }, esc, principal: true }
    }
    const PIL: (f32, f32) = (186.0, 28.0);
    const PE: (f32, f32) = (46.0, 126.0);
    fn pilula(p: &Option<Pos>) -> (f32, f32) { if lado(p).is_some() { PE } else { PIL } }

    #[test]
    fn centro_no_topo_e_a_posicao_original() {
        for e in [1.0, 1.5, 2.0] { assert_eq!(t(e).solta(POINT { x: 1920 + 1720 + 15, y: 10 }, PIL, PE.1), None) }
        let mut outro = t(1.0);
        outro.principal = false;
        assert!(outro.solta(POINT { x: 1920 + 1720, y: 10 }, PIL, PE.1).is_some());
    }

    #[test]
    fn nunca_sai_da_area_util() {
        for e in [1.0f32, 1.25, 1.5, 2.0] {
            let t = t(e);
            for (x, y) in [(0, -50), (1920, 0), (5360, 0), (5360, 1440), (1920, 1440), (3000, 700), (3000, 720), (9000, 9000)] {
                let p = t.solta(POINT { x, y }, PIL, PE.1);
                for (w, h) in [pilula(&p), (356.0, 40.0), (468.0, 401.0), (468.0, 515.0)] {
                    let (w, h) = ((w * e).round() as i32, (h * e).round() as i32);
                    let c = t.canto(&p, pilula(&p).1, w, h, 0);
                    assert!(c.x >= t.util.left && c.x + w <= t.util.right && c.y >= t.util.top && c.y + h <= t.util.bottom, "{e} {x},{y} {w}x{h} -> {c:?}");
                }
            }
        }
    }

    #[test]
    fn a_ilha_aberta_cobre_o_lugar_da_pilula() {
        // Senão ela fugiria do mouse ao abrir e fecharia em seguida.
        let t = t(1.0);
        for y in (0..1440).step_by(37) { for x in (1920..5360).step_by(91) {
            let p = t.solta(POINT { x, y }, PIL, PE.1);
            let (w, h) = pilula(&p);
            let (a, b) = (t.canto(&p, h, w as i32, h as i32, 0), t.canto(&p, h, 468, 401, 0));
            assert!(b.x <= a.x && b.x + 468 >= a.x + w as i32 && b.y <= a.y && b.y + 401 >= a.y + h as i32, "{x},{y}: {a:?} {b:?}");
        } }
    }

    #[test]
    fn solta_onde_o_cursor_esta() {
        let t = t(1.0);
        let p = t.solta(POINT { x: 2500, y: 600 }, PIL, PE.1);
        let c = t.canto(&p, 28.0, 186, 28, 0);
        assert!((c.x + 93 - 2500).abs() <= 1 && (c.y + 14 - 600).abs() <= 1, "{c:?}");
    }

    #[test]
    fn encostada_na_lateral_fica_em_pe() {
        let t = t(1.0);
        for (x, l) in [(1920, Some(Lado::Esq)), (2045, Some(Lado::Esq)), (2060, None), (3640, None), (5220, None), (5235, Some(Lado::Dir)), (5359, Some(Lado::Dir))] {
            let p = t.solta(POINT { x, y: 700 }, PIL, PE.1);
            assert_eq!(lado(&p), l, "{x}");
            let c = t.canto(&p, pilula(&p).1, 46, 126, 0);
            match l { Some(Lado::Esq) => assert_eq!(c.x, 1920), Some(Lado::Dir) => assert_eq!(c.x + 46, 5360), None => {} }
        }
    }

    #[test]
    fn presa_encosta_e_solta_nao() {
        let t = t(1.0);
        let c = |x, y| { let p = t.solta(POINT { x, y }, PIL, PE.1); let (w, h) = pilula(&p); (presa(&p), t.canto(&p, h, w as i32, h as i32, 0), t.canto(&p, h, 468, 401, 0)) };
        let (p, a, b) = c(3640, 5);
        assert!(p.cima && !p.baixo && !p.esq && !p.dir && a.y == 0 && b.y == 0);
        let (p, a, b) = c(3000, 1390);
        assert!(p.baixo && a.y + 28 == 1392 && b.y + 401 == 1392);
        let (p, a, _) = c(1921, 2);
        assert!(p.esq && p.cima && (a.x, a.y) == (1920, 0));
        let (p, a, b) = c(3000, 700);
        assert!(p == Presa::default() && a.y > 600 && b.y >= 14 && b.y + 401 <= 1392 - 14);
    }

    #[test]
    fn o_lugar_da_pilula_inclui_o_vao_ate_a_borda() {
        let t = t(1.5);
        let l = |x, y, vao| { let p = t.solta(POINT { x, y }, PIL, PE.1); let r = t.lugar(&p, pilula(&p), vao); (r.left, r.top, r.right, r.bottom) };
        assert_eq!(l(3640, 0, 0.0), (3501, 0, 3780, 42));
        assert_eq!((l(3640, 0, 6.0).1, l(3640, 0, 6.0).3), (0, 42 + 9), "em cima");
        assert_eq!((l(3000, 1390, 6.0).1, l(3000, 1390, 6.0).3), (1392 - 42 - 9, 1392), "embaixo");
        assert_eq!((l(1920, 700, 6.0).0, l(1920, 700, 6.0).2), (1920, 1920 + 69 + 9), "à esquerda");
        let (solto, com) = (l(3000, 700, 0.0), l(3000, 700, 6.0));
        assert_eq!(solto, com, "longe das bordas não há vão");
    }
}
