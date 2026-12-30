//! Ilha mínima para o comparativo. `--aberta` abre expandida, `--uma` sai após o primeiro
//! quadro (mede a abertura) e `--scan N` mede só a leitura dos processos.
#![windows_subsystem = "windows"]
mod scan;
use scan::{Scan, Totais};
use std::cell::RefCell;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

struct Ui {
    rt: ID2D1DCRenderTarget, dc: HDC, bmp: HBITMAP, bits: (i32, i32),
    num: IDWriteTextFormat, grande: IDWriteTextFormat, txt: IDWriteTextFormat,
    esc: f32, aberta: bool, fixa: bool, tot: Totais, scan: Scan,
}
thread_local!(static UI: RefCell<Option<Ui>> = const { RefCell::new(None) });

const FUNDO: u32 = 0x13222d; const AGUA: u32 = 0x1f566b; const AREIA: u32 = 0xf1e7cf; const NEVOA: u32 = 0xa3b5bd;
fn cor(c: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: (c >> 16) as f32 / 255.0, g: (c >> 8 & 255) as f32 / 255.0, b: (c & 255) as f32 / 255.0, a: 1.0 }
}
fn ret(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F { D2D_RECT_F { left: l, top: t, right: r, bottom: b } }

impl Ui {
    fn tam(&self) -> (f32, f32) { if self.aberta { (468.0, 300.0) } else { (124.0, 28.0) } }

    unsafe fn pinta(&mut self, hwnd: HWND) -> Result<()> {
        let (w, h) = self.tam();
        let (pw, ph) = ((w * self.esc).round() as i32, (h * self.esc).round() as i32);
        if self.bits != (pw, ph) {
            let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: pw, biHeight: -ph, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut p = std::ptr::null_mut();
            let novo = CreateDIBSection(Some(self.dc), &bi, DIB_RGB_COLORS, &mut p, None, 0)?;
            SelectObject(self.dc, novo.into());
            if !self.bmp.is_invalid() { let _ = DeleteObject(self.bmp.into()); }
            self.bmp = novo; self.bits = (pw, ph);
        }
        let rt = &self.rt;
        rt.BindDC(self.dc, &RECT { left: 0, top: 0, right: pw, bottom: ph })?;
        rt.SetDpi(96.0 * self.esc, 96.0 * self.esc);
        rt.BeginDraw();
        rt.Clear(Some(&D2D1_COLOR_F::default()));
        let pincel = rt.CreateSolidColorBrush(&cor(FUNDO), None)?;
        let raio = if self.aberta { 18.0 } else { 14.0 };
        rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: ret(0.0, 0.0, w, h), radiusX: raio, radiusY: raio }, &pincel);
        let texto = |s: &str, f: &IDWriteTextFormat, r: D2D_RECT_F, c: u32, fim: bool| {
            let u: Vec<u16> = s.encode_utf16().collect();
            pincel.SetColor(&cor(c));
            let _ = f.SetTextAlignment(if fim { DWRITE_TEXT_ALIGNMENT_TRAILING } else { DWRITE_TEXT_ALIGNMENT_LEADING });
            rt.DrawText(&u, f, &r, &pincel, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        };
        let agua = |x: f32, larg: f32, alt: f32, pct: u32| {
            pincel.SetColor(&cor(AGUA));
            rt.FillRectangle(&ret(x, alt - alt * pct as f32 / 100.0, x + larg, alt), &pincel);
        };
        if !self.aberta {
            agua(14.0, 48.0, 28.0, self.tot.cpu); agua(62.0, 48.0, 28.0, self.tot.mem);
            texto(&format!("CPU {}", self.tot.cpu), &self.num, ret(14.0, 6.0, 62.0, 28.0), AREIA, false);
            texto(&format!("Mem {}", self.tot.mem), &self.num, ret(64.0, 6.0, 120.0, 28.0), AREIA, false);
        } else {
            agua(18.0, 216.0, 104.0, self.tot.cpu); agua(234.0, 216.0, 104.0, self.tot.mem);
            texto("CPU", &self.txt, ret(20.0, 14.0, 200.0, 34.0), AREIA, false);
            texto(&format!("{}%", self.tot.cpu), &self.grande, ret(20.0, 34.0, 200.0, 74.0), AREIA, false);
            texto("Memória", &self.txt, ret(240.0, 14.0, 440.0, 34.0), AREIA, false);
            texto(&format!("{}%", self.tot.mem), &self.grande, ret(240.0, 34.0, 440.0, 74.0), AREIA, false);
            texto(&format!("{:.1} de {:.1} GB", self.tot.usado, self.tot.cheio), &self.txt, ret(240.0, 78.0, 440.0, 100.0), AREIA, false);
            for (i, a) in self.scan.top.iter().enumerate() {
                let y = 114.0 + i as f32 * 35.0;
                texto(&format!("{}  ({})", self.scan.nome(a), a.n), &self.txt, ret(20.0, y, 340.0, y + 24.0), if i == 0 { AREIA } else { NEVOA }, false);
                texto(&format!("{:.1} GB", a.mem as f32 / 1073741824.0), &self.num, ret(340.0, y, 448.0, y + 24.0), AREIA, true);
            }
        }
        rt.EndDraw(None, None)?;
        let tela = GetSystemMetrics(SM_CXSCREEN);
        let pos = POINT { x: (tela - pw) / 2, y: 6 };
        let sf = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        UpdateLayeredWindow(hwnd, None, Some(&pos), Some(&SIZE { cx: pw, cy: ph }), Some(self.dc), Some(&POINT::default()), COLORREF(0), Some(&sf), ULW_ALPHA)
    }

    unsafe fn muda(&mut self, hwnd: HWND, abre: bool) {
        self.aberta = abre;
        SetTimer(Some(hwnd), 1, if abre { 1000 } else { 2000 }, None);
        if !abre { self.scan.solta(); }
        self.tique(hwnd);
    }

    unsafe fn tique(&mut self, hwnd: HWND) {
        self.tot.le();
        if self.aberta && self.scan.captura() { self.scan.agrega(); }
        let _ = self.pinta(hwnd);
    }
}

unsafe extern "system" fn janela(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => UI.with_borrow_mut(|u| if let Some(u) = u { u.tique(hwnd) }),
        WM_MOUSEMOVE => UI.with_borrow_mut(|u| if let Some(u) = u {
            if !u.aberta {
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 });
                u.muda(hwnd, true);
            }
        }),
        WM_MOUSELEAVE => UI.with_borrow_mut(|u| if let Some(u) = u { if u.aberta && !u.fixa { u.muda(hwnd, false) } }),
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

fn mede_scan(n: u32) {
    let mut s = Scan::new();
    s.captura();
    let t = std::time::Instant::now();
    for _ in 0..20 { s.captura(); }
    let sys = t.elapsed().as_nanos() / 20;
    let t = std::time::Instant::now();
    let mut x = 0u64;
    for _ in 0..n { s.agrega(); x = x.wrapping_add(std::hint::black_box(s.top[0].mem)); }
    let ag = t.elapsed().as_nanos() / n as u128;
    let _ = std::fs::write("scan-rust.txt", format!("sys_ns={sys} agrega_ns={ag} procs={} bytes={} top={} x={x}\n", s.procs, s.used, s.nome(&s.top[0])));
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--scan") { mede_scan(args[i + 1].parse().unwrap()); return Ok(()); }
    let fixa = args.iter().any(|a| a == "--aberta");
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let inst = GetModuleHandleW(None)?;
        let wc = WNDCLASSW { lpfnWndProc: Some(janela), hInstance: inst.into(), lpszClassName: w!("PCIslandRust"), hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, wc.lpszClassName, w!("PC Island Rust"), WS_POPUP, 0, 0, 1, 1, None, None, Some(inst.into()), None)?;
        // Desenho por software: a ilha é pequena, então não vale carregar um driver de GPU.
        let d2: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let rt = d2.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES { r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, ..Default::default() })?;
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let fonte = |f: PCWSTR, t: f32| dw.CreateTextFormat(f, None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, t, w!("pt-BR"));
        let mut ui = Ui {
            rt, dc: CreateCompatibleDC(None), bmp: HBITMAP::default(), bits: (0, 0),
            num: fonte(w!("Bahnschrift"), 13.0)?, grande: fonte(w!("Bahnschrift"), 30.0)?, txt: fonte(w!("Segoe UI"), 13.5)?,
            esc: GetDpiForWindow(hwnd) as f32 / 96.0, aberta: false, fixa, tot: Totais::default(), scan: Scan::new(),
        };
        ui.muda(hwnd, fixa);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        if args.iter().any(|a| a == "--uma") { return Ok(()); }
        UI.set(Some(ui));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() { DispatchMessageW(&m); }
    }
    Ok(())
}
