//! Desenho da ilha, por software: ela é pequena e assim não carrega driver de GPU.
//! Cada quadro também devolve as zonas clicáveis, então o clique segue exatamente o que está na tela.
use crate::atalhos::{ABRIR, LIBERA, MIC};
use crate::config::{Traco, LEMBRETES_MAX, TAMANHOS};
use crate::foco::{Fase, Quando, CICLOS};
use crate::posicao::{lado, presa, Lado, Presa};
use crate::tema::*;
use crate::trabalho::{com_disco, frase_wsl, o_que_cai, Por};
use crate::disco::Etapa;
use crate::claude::Estado;
use crate::servicos::{tempo, Lado as De, Parar};
use crate::{num, App, TipoAlerta, Versao, Vista, Wsl, HIST, TELAS, faixa};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::Vector2;

pub const LARG: f32 = 468.0;
/// Raio da curva que liga a ilha à borda da tela, como num notch.
pub const CURVA: f32 = 10.0;
const MAR: f32 = 104.0; const CAB: f32 = 34.0; const LIN: f32 = 35.0; const WSL_H: f32 = 56.0; const PE_LARG: f32 = 48.0; const PE_ALT: f32 = 42.0; pub const ABAS: f32 = 34.0; const ENGRENAGEM: f32 = 44.0;
/// Quanto a área de um controle passa das pontas da barra: a bolinha sobra para fora em 0% e em 100%.
pub const FOLGA: f32 = 12.0;
/// Espaço entre a ilha flutuante e a borda da tela.
const VAO: f32 = 6.0;
const USO: f32 = 40.0; const REDE: f32 = 34.0; const DESCANSO: f32 = 42.0; const MIDIA: f32 = 58.0;
const FEITO: &str = "\u{E73E}"; const PERGUNTA: &str = "\u{E9CE}"; const ERRO: &str = "\u{E7BA}";
const CAMERA: &str = "\u{E722}"; const TRABALHA: &str = "\u{E895}"; const VOLTA: &str = "\u{E892}"; const TOCA: &str = "\u{E768}"; const PARA: &str = "\u{E769}"; const PULA: &str = "\u{E893}";
const PONTA: f32 = 74.0; const PASSO: f32 = 60.0;
const CLAUDE: f32 = 52.0; const LIM_CAB: f32 = 30.0; const LIM: f32 = 27.0; const LIM_FIM: f32 = 9.0; pub const SERV_MAX: usize = 7; pub const PICOS_MAX: usize = 4; const PORTA: f32 = 66.0; const BUSCA: f32 = 46.0; const LUPA: &str = "\u{E721}"; const XIS: &str = "\u{E711}"; const POMO: f32 = 112.0; const DURACAO: f32 = 42.0; const EDITA: f32 = 88.0; const DISP: f32 = 31.0; pub const SOM_MAX: usize = 8;
const CHAMADA: f32 = 18.0; const BRILHO: f32 = 40.0; const SOL: &str = "\u{E706}";
const ALTO: &str = "\u{E767}"; const MUDO: &str = "\u{E74F}"; const MICRO: &str = "\u{E720}"; const SEM_MIC: &str = "\u{F781}";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Acao { Rec(usize), Encerrar(usize), Confirma, Cancela, WslPara, WslConfirma, WslInicia, WslLibera, Editar, Pronto, Padrao, Sair, Marca(bool, usize), Desliza(Qual), Inicio, Esconde, Volta, Ver, Aba(Vista), Pct(usize), Mudo(usize), Lista(bool), Usa(bool, usize), Guia, Nav(usize), GuiaAbre, GuiaPasta, GuiaFim, CopiaExt,
    PomoVai, PomoPula, PomoZera, Passo(Campo, i8), SomAviso, LembLiga(usize), LembEdita(usize), LembNovo, LembTipo(bool), LembApaga, LembFim, Texto, AvisoOk, AvisoAdia, AvisoComeca,
    Tema(usize), Destaque(usize), Tamanho(u32), Formato(bool), AguaPilula, PadraoVisual,
    ClaudeVai(u32), Claude, VerPicos, Picos, Telas, Video, VideoSim, VideoNao, Limites, LimAvisa, Acordado, LimPilula(usize), Entra(usize), Servicos, ServAbre(u16), ServPara(u32, bool), ServConfirma, ServCancela, ServTodos, ServBusca, ServLimpa, Jogo, Versoes, Procura, Atualiza, MicMudo, MidiaVai, MidiaVolta, MidiaPula, AbasDescansa, AbasAuto, Libera, Grava(i32),
    /// Ir até a aba desta linha da tela Som.
    AbaVai(usize),
    /// A sobra do Docker: medir e perguntar, apagar, desistir.
    DiscoMede,
    DiscoApaga,
    DiscoNao,
    /// A tela do Windows que mostra o que ocupa o disco.
    DiscoVe,
    /// Manter a tela ligada por tantas horas; zero desliga.
    TelaLigada(u8),
    /// Quando a ilha fechada é só uma linha fina.
    Traco(Traco),
    /// O controle do brilho deste monitor.
    Brilho(usize),
    /// Não faz nada, mas também não deixa arrastar a ilha por ali.
    Nada }
/// Os controles deslizantes da aparência.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Qual { Repouso, Aberta, Cantos }
/// Os números que se ajustam com − e +.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Campo { Foco, Pausa, Cada, Hora, Minuto }

#[derive(Clone, Copy)]
pub enum F { N13, N15, N16, N30, T11, T12, T13, Icone, N44 }
#[derive(Clone, Copy, PartialEq)]
pub enum Em { Esq, Meio, Dir }

pub struct Desenho {
    fab: ID2D1Factory, rt: ID2D1DCRenderTarget, dw: IDWriteFactory, fontes: [IDWriteTextFormat; 9],
    dc: HDC, bmp: HBITMAP, cap: (i32, i32), bits: *const u32, pub esc: f32,
}

pub fn ret(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F { D2D_RECT_F { left: l, top: t, right: r, bottom: b } }
fn dentro(r: &D2D_RECT_F, p: (f32, f32)) -> bool { p.0 >= r.left && p.0 < r.right && p.1 >= r.top && p.1 < r.bottom }

impl Desenho {
    pub fn novo(esc: f32) -> Result<Self> {
        unsafe {
            let fab: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let rt = fab.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES { r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, ..Default::default() })?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let f = |nome: PCWSTR, t: f32, peso: DWRITE_FONT_WEIGHT| -> Result<IDWriteTextFormat> {
                let f = dw.CreateTextFormat(nome, None, peso, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, t, w!("pt-BR"))?;
                f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dw.CreateEllipsisTrimmingSign(&f)?)?;
                Ok(f)
            };
            // O Windows 10 não tem as fontes novas; a de ícones antiga usa os mesmos códigos.
            let mut c = None;
            dw.GetSystemFontCollection(&mut c, false)?;
            let tem = |f: PCWSTR| { let (mut i, mut ok) = (0, BOOL(0)); c.as_ref().is_some_and(|c| c.FindFamilyName(f, &mut i, &mut ok).is_ok()) && ok.as_bool() };
            let ou = |a: PCWSTR, b: PCWSTR| if tem(a) { a } else { b };
            let (n, t) = (w!("Bahnschrift"), ou(w!("Segoe UI Variable Text"), w!("Segoe UI")));
            let icones = ou(w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets"));
            let (g, m) = (DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD);
            let fontes = [f(n, 13.0, g)?, f(n, 15.0, m)?, f(n, 16.0, g)?, f(n, 30.0, m)?, f(t, 11.5, g)?, f(t, 12.5, g)?, f(t, 13.5, g)?, f(icones, 15.0, g)?, f(n, 44.0, m)?];
            Ok(Desenho { fab, rt, dw, fontes, dc: CreateCompatibleDC(None), bmp: HBITMAP::default(), cap: (0, 0), bits: std::ptr::null(), esc })
        }
    }

    /// Só nos testes: grava o último quadro, porque a ilha de teste não aparece na tela.
    pub fn fotografa(&self) { self.fotografa_em(&std::env::temp_dir().join("pc-island-quadro.bin")) }
    pub fn fotografa_em(&self, arquivo: &std::path::Path) {
        if self.bits.is_null() { return }
        let (w, h) = self.cap;
        let px = unsafe { std::slice::from_raw_parts(self.bits.cast::<u8>(), (w * h * 4) as usize) };
        let mut v = [w.to_le_bytes(), h.to_le_bytes()].concat();
        v.extend_from_slice(px);
        let _ = std::fs::write(arquivo, v);
    }

    pub fn larg(&self, s: &str, f: F) -> f32 {
        let u: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let mut m = DWRITE_TEXT_METRICS::default();
            match self.dw.CreateTextLayout(&u, &self.fontes[f as usize], 2000.0, 100.0) { Ok(l) if l.GetMetrics(&mut m).is_ok() => m.widthIncludingTrailingWhitespace, _ => 0.0 }
        }
    }

    /// Contorno da ilha. Cada canto depende das duas bordas que se encontram nele: presa às duas, é reto;
    /// a uma só, abre numa curva para fora, que a liga à borda; a nenhuma, é arredondado.
    fn forma(&self, r: D2D_RECT_F, raio: f32, curva: f32, p: Presa) -> Result<ID2D1PathGeometry> {
        // Cantos em sentido horário: posição, direção em que se chega, direção em que se sai, e as bordas dessas direções.
        let cantos = [
            ((r.left, r.top), (0.0, -1.0), (1.0, 0.0), p.esq, p.cima),
            ((r.right, r.top), (1.0, 0.0), (0.0, 1.0), p.cima, p.dir),
            ((r.right, r.bottom), (0.0, 1.0), (-1.0, 0.0), p.dir, p.baixo),
            ((r.left, r.bottom), (-1.0, 0.0), (0.0, -1.0), p.baixo, p.esq),
        ];
        unsafe {
            let g = self.fab.CreatePathGeometry()?;
            let s = g.Open()?;
            for (n, ((x, y), chega, sai, a, b)) in cantos.into_iter().enumerate() {
                // Andando pela borda presa a curva passa do canto (+); na arredondada, começa antes dele (-).
                let (antes, depois, q) = match (a, b) { (true, true) => (0.0, 0.0, 0.0), (true, false) => (curva, curva, curva), (false, true) => (-curva, -curva, curva), (false, false) => (-raio, raio, raio) };
                let de = Vector2 { X: x + chega.0 * antes, Y: y + chega.1 * antes };
                let ate = Vector2 { X: x + sai.0 * depois, Y: y + sai.1 * depois };
                if n == 0 { s.BeginFigure(de, D2D1_FIGURE_BEGIN_FILLED) } else { s.AddLine(de) }
                if q > 0.0 {
                    let sentido = if a || b { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_CLOCKWISE };
                    s.AddArc(&D2D1_ARC_SEGMENT { point: ate, size: D2D_SIZE_F { width: q, height: q }, rotationAngle: 0.0, sweepDirection: sentido, arcSize: D2D1_ARC_SIZE_SMALL });
                }
            }
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
            s.Close()?;
            Ok(g)
        }
    }

    /// Garante um bitmap do tamanho pedido; encolhe quando a ilha volta ao repouso.
    fn bitmap(&mut self, w: i32, h: i32, encolhe: bool) -> Result<()> {
        if self.cap.0 >= w && self.cap.1 >= h && !(encolhe && self.cap != (w, h)) { return Ok(()) }
        let (w, h) = if encolhe { (w, h) } else { (w.max(self.cap.0), h.max(self.cap.1)) };
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        unsafe {
            let mut p = std::ptr::null_mut();
            let b = CreateDIBSection(Some(self.dc), &bi, DIB_RGB_COLORS, &mut p, None, 0)?;
            SelectObject(self.dc, b.into());
            if !self.bmp.is_invalid() { let _ = DeleteObject(self.bmp.into()); }
            self.bmp = b;
            self.bits = p as *const u32;
        }
        self.cap = (w, h);
        Ok(())
    }
}

/// Um pedaço da pílula. `icones` substitui o texto; `titulo` é um valor longo, que só cabe com ela deitada.
#[derive(Default)]
struct Celula { nome: String, valor: String, pct: f32, cheio: bool, larg: f32, icones: Vec<(&'static str, u32)>, titulo: bool,
    /// No lugar do nome, com o número ao lado.
    icone: Option<(&'static str, u32)> }

/// "850 KB/s" ou "2,4 MB/s".
fn taxa(b: f32) -> String { if b < 1e6 { format!("{:.0} KB/s", b / 1e3) } else { format!("{} MB/s", num(b / 1e6, 1)) } }

struct Quadro<'a> { d: &'a Desenho, p: ID2D1SolidColorBrush, t: Cores, alfa: f32, zonas: Vec<(D2D_RECT_F, Acao)>, mouse: (f32, f32) }

impl Quadro<'_> {
    fn cor(&self, c: u32, a: f32) { let c = self.t.de(c); unsafe { self.p.SetColor(&D2D1_COLOR_F { r: (c >> 16) as f32 / 255.0, g: (c >> 8 & 255) as f32 / 255.0, b: (c & 255) as f32 / 255.0, a }) } }
    fn caixa(&self, r: D2D_RECT_F, c: u32, a: f32) { self.cor(c, a); unsafe { self.d.rt.FillRectangle(&r, &self.p) } }
    fn redonda(&self, r: D2D_RECT_F, raio: f32, c: u32, a: f32) { self.cor(c, a); unsafe { self.d.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: raio, radiusY: raio }, &self.p) } }
    fn contorno(&self, r: D2D_RECT_F, raio: f32, c: u32, a: f32) {
        self.cor(c, a);
        let r = ret(r.left + 0.5, r.top + 0.5, r.right - 0.5, r.bottom - 0.5);
        unsafe { self.d.rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: raio, radiusY: raio }, &self.p, 1.0, None) }
    }
    fn traco(&self, a: (f32, f32), b: (f32, f32), c: u32, esp: f32) { self.cor(c, 1.0); unsafe { self.d.rt.DrawLine(Vector2 { X: a.0, Y: a.1 }, Vector2 { X: b.0, Y: b.1 }, &self.p, esp, None) } }

    /// Texto centrado na vertical em `r`.
    fn texto(&self, s: &str, f: F, r: D2D_RECT_F, c: u32, em: Em) {
        let u: Vec<u16> = s.encode_utf16().collect();
        let fmt = &self.d.fontes[f as usize];
        unsafe {
            let _ = fmt.SetTextAlignment(match em { Em::Esq => DWRITE_TEXT_ALIGNMENT_LEADING, Em::Meio => DWRITE_TEXT_ALIGNMENT_CENTER, Em::Dir => DWRITE_TEXT_ALIGNMENT_TRAILING });
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let escreve = |dy: f32, c: u32, a: f32| {
                self.cor(c, a);
                self.d.rt.DrawText(&u, fmt, &ret(r.left, r.top + dy, r.right, r.bottom + dy), &self.p, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
            };
            // Com transparência, uma sombra mantém o texto legível sobre janelas claras. As amostras de tema, que usam
            // cores soltas, têm fundo próprio e não precisam.
            if self.alfa < 1.0 && c != FUNDO && c >= FUNDO { escreve(1.0, FUNDO, 0.8); escreve(-0.5, FUNDO, 0.4) }
            escreve(0.0, c, 1.0);
        }
    }

    /// Controle deslizante entre `l` e `r`, na altura `m`.
    fn barra(&self, l: f32, r: f32, m: f32, f: f32, apagada: bool) {
        let x = l + (r - l) * f.clamp(0.0, 1.0);
        let c = if apagada { NEVOA } else { ESPUMA };
        self.redonda(ret(l, m - 2.0, r, m + 2.0), 2.0, BORDA, 1.0);
        self.redonda(ret(l, m - 2.0, x, m + 2.0), 2.0, c, 1.0);
        self.redonda(ret(x - 7.0, m - 7.0, x + 7.0, m + 7.0), 7.0, c, 1.0);
    }

    fn marca(&self, r: D2D_RECT_F, on: bool, trava: bool) {
        if !on { return self.contorno(r, 3.0, NEVOA, 1.0) }
        let (c, m) = (r.left + 8.0, r.top + 8.0);
        self.redonda(r, 3.0, ESPUMA, if trava { 0.45 } else { 1.0 });
        self.traco((c - 4.2, m + 0.1), (c - 1.2, m + 3.3), FUNDO, 2.0);
        self.traco((c - 1.2, m + 3.3), (c + 4.4, m - 3.7), FUNDO, 2.0);
    }

    fn sob(&self, r: &D2D_RECT_F) -> bool { dentro(r, self.mouse) }
    fn zona(&mut self, r: D2D_RECT_F, a: Acao) { self.zonas.push((r, a)) }

    /// Botão alinhado à direita em `dir`; devolve onde o próximo pode terminar.
    fn botao(&mut self, dir: f32, meio: f32, s: &str, forte: bool, a: Option<Acao>) -> f32 {
        let w = self.d.larg(s, F::T12) + 21.0;
        let r = ret((dir - w).round(), meio - 13.5, dir, meio + 13.5);
        if forte { self.redonda(r, 6.0, AREIA, 1.0) } else {
            self.contorno(r, 6.0, if a.is_some() && self.sob(&r) { AREIA } else { BORDA }, if a.is_some() { 1.0 } else { 0.5 });
        }
        self.texto(s, F::T12, r, if forte { FUNDO } else if a.is_some() { AREIA } else { NEVOA }, Em::Meio);
        if let Some(a) = a { self.zona(r, a) }
        r.left - 8.0
    }
}

impl App {
    fn recursos(&self) -> Vec<usize> { (0..self.i_apps).filter(|&i| self.a_vista(true, i)).collect() }

    pub fn tam(&self, v: Vista) -> (f32, f32) {
        let (w, h) = self.tam_vista(v);
        (w, if TELAS.iter().any(|t| t.0 == v) { h + self.alt_uso() } else { h })
    }

    /// Aviso de microfone ou câmera em uso, no alto de qualquer tela.
    fn alt_uso(&self) -> f32 { if self.tem("uso", true) && (self.uso.mic.is_some() || self.uso.camera.is_some()) { USO } else { 0.0 } }
    fn alt_rede(&self) -> f32 { if self.tem("rede", true) || self.tem("bateria", true) && self.bateria.is_some() { REDE } else { 0.0 } }
    fn alt_descanso(&self) -> f32 { if self.tem("apps", true) { DESCANSO } else { 0.0 } }

    fn tam_vista(&self, v: Vista) -> (f32, f32) {
        match v {
            Vista::Repouso if self.recua.cobre => crate::recua::tam(lado(&self.cfg.pos).is_some()),
            Vista::Repouso => self.tam_pilula(lado(&self.cfg.pos).is_some()),
            Vista::Alerta => {
                let botoes: f32 = self.alerta.botoes().iter().map(|b| self.des.larg(b.0, F::T13) + 34.0).sum();
                (self.des.larg(&self.alerta.titulo, F::N15) + self.des.larg(&self.alerta.texto, F::T13) + 48.0 + botoes, 40.0)
            }
            Vista::Aberta => {
                let mut h = ABAS;
                if !self.recursos().is_empty() { h += MAR }
                h += self.alt_rede() + self.alt_descanso();
                if self.mostra(true, self.i_apps) { h += CAB + LIN * 5.0 }
                if self.disco.tem_linha() { h += WSL_H }
                if self.tem("wsl", true) { h += WSL_H }
                // Nunca menor que a pílula em pé, senão o mouse ficaria de fora ao abrir.
                (LARG, if lado(&self.cfg.pos).is_some() { h.max(self.tam_pilula(true).1) } else { h })
            }
            Vista::Som => (LARG, self.alt_som()),
            Vista::Foco => (LARG, self.alt_foco()),
            Vista::Servicos => (LARG, ABAS + BUSCA + CLAUDE * self.servicos_a_vista().len().clamp(1, SERV_MAX) as f32 + 42.0),
            Vista::Claude => (LARG, ABAS + self.alt_limites() + if self.tem_claude() { CLAUDE * self.claude.v.len().clamp(1, crate::claude::MAX) as f32 } else { 0.0 }),
            Vista::Guia => (LARG, 44.0 + 42.0 + PASSO * 3.0 + 50.0),
            Vista::Mostrar => (LARG, ABAS + 8.0 + 31.0 * (self.itens.len() + 1) as f32 + 8.0 + 48.0),
            Vista::Editor => (LARG, ABAS + 39.0 * 14.0 + 48.0),
            Vista::Programar => (LARG, ABAS + 39.0 * 5.0 + 48.0),
            Vista::Tema => (LARG, ABAS + 34.0 + 106.0 + 40.0 + 101.0 + 120.0 + 48.0),
        }
    }

    /// Deitada, os itens ficam lado a lado; em pé, empilhados.
    pub fn tam_pilula(&self, em_pe: bool) -> (f32, f32) {
        let c = self.celulas(em_pe);
        if em_pe { (PE_LARG, c.len().max(1) as f32 * PE_ALT) } else { (c.iter().map(|c| c.larg).sum::<f32>().max(62.0), 28.0) }
    }

    /// Onde a pílula inteira fica na tela, mesmo enquanto ela é só um traço.
    pub fn lugar(&self) -> RECT { self.tela.lugar(&self.cfg.pos, self.tam_pilula(lado(&self.cfg.pos).is_some()), if self.cfg.notch { 0.0 } else { VAO }) }

    /// O que a novidade mais importante das sessões do Claude pede: responder, ver um erro ou só saber que acabou.
    fn novidade(&self) -> Option<Estado> {
        if !self.tem_claude() || self.claude.novas() == 0 { return None }
        Some([Estado::Espera, Estado::Erro].into_iter().find(|e| self.claude.v.iter().any(|s| s.novo && s.estado == *e)).unwrap_or(Estado::Fim))
    }

    /// Todas as contas do Claude numa célula só, na ordem da aba, com o nível da mais apertada. Com três ou mais, ou em pé,
    /// não cabem todas: fica só o pior número.
    fn celula_limites(&self, em_pe: bool) -> Option<Celula> {
        let v: Vec<(usize, f32)> = self.limites.iter().filter_map(|c| Some((c.n, crate::limites::principal(c)?))).collect();
        let pior = v.iter().map(|c| c.1).reduce(f32::max)?;
        let nome = if v.len() == 1 && !em_pe { crate::limites::rotulo(v[0].0, self.limites.len() > 1) } else { "Claude".into() };
        let (valor, larg) = match v[..] {
            [(_, a), (_, b)] if !em_pe && self.limites.len() == 2 => (format!("{a:.0} | {b:.0}"), if pior.round() < 100.0 { 104.0 } else { 114.0 }),
            _ => (format!("{pior:.0}"), if nome == "Claude" { 78.0 } else { 90.0 }),
        };
        Some(Celula { nome, valor, pct: pior, cheio: pior >= self.cfg.limite as f32, larg, ..Default::default() })
    }

    /// O que a pílula mostra: os itens escolhidos e, enquanto roda, os minutos do pomodoro.
    fn celulas(&self, em_pe: bool) -> Vec<Celula> {
        let texto = |nome: &str, valor: String, pct: f32, larg: f32| Celula { nome: nome.into(), valor, pct, larg, ..Default::default() };
        let mut v = Vec::new();
        for i in (0..self.itens.len()).filter(|&i| self.a_vista(false, i)) {
            let it = &self.itens[i];
            match it.chave.as_str() {
                _ if i < self.i_apps => { let p = self.valor(i); v.push(Celula { cheio: p.round() >= self.cfg.limite as f32, ..texto(&it.curto, format!("{p:.0}"), p, 62.0) }) }
                "wsl" => {
                    let gb = match self.wsl { Wsl::Ligado(g) => format!("{} GB", num(g, 1)), Wsl::Parado => "off".into(), _ => "…".into() };
                    v.push(texto("WSL", gb, self.wsl_gb().unwrap_or(0.0) * 100.0 / self.tot.cheio.max(1.0), 86.0));
                }
                "limites" => if self.cfg.limites { v.extend(self.celula_limites(em_pe)) },
                "rede" => v.push(texto("Net", taxa(self.taxa.0), 0.0, 92.0)),
                "bateria" => if let Some(b) = self.bateria { v.push(Celula { cheio: b.pct <= 15 && !b.carregando, ..texto("Bat", format!("{}%", b.pct), b.pct as f32, 72.0) }) },
                "uso" => {
                    let mut icones = Vec::new();
                    if self.uso.camera.is_some() { icones.push((CAMERA, ESPUMA)) }
                    if self.uso.mic.is_some() { icones.push(if self.mic_mudo { (SEM_MIC, ROSA) } else { (MICRO, ESPUMA) }) }
                    if !icones.is_empty() { v.push(Celula { larg: 14.0 + 20.0 * icones.len() as f32, icones, ..Default::default() }) }
                }
                // Parada, a música não ocupa a pílula.
                "midia" => if let Some(m) = self.midia.as_ref().filter(|m| m.tocando) {
                    v.push(Celula { titulo: true, ..texto("♪", m.titulo.clone(), 0.0, self.des.larg(&m.titulo, F::T12).min(130.0) + 34.0) });
                },
                _ => {}
            }
        }
        // "Liberar memória" leva uns 30 segundos: a pílula mostra que ainda está em andamento.
        if self.libera.is_some() { v.push(Celula { larg: 34.0, icones: vec![(TRABALHA, ESPUMA)], ..Default::default() }) }
        // Os ícones são os da aba Claude. Quem espera uma resposta ganha o fundo cheio, para não passar por só mais um número.
        if let Some(e) = self.novidade() {
            let (icone, pct) = match e { Estado::Espera => ((PERGUNTA, AREIA), 100.0), Estado::Erro => ((ERRO, ROSA), 0.0), _ => ((FEITO, ESPUMA), 0.0) };
            v.push(Celula { icone: Some(icone), ..texto("", self.claude.novas().to_string(), pct, 52.0) });
        }
        if self.pomo.andou() {
            let (resta, total) = (self.pomo_resta(), self.pomo.total(self.cfg.foco, self.cfg.pausa).as_secs_f32().max(1.0));
            v.push(texto(if self.pomo.fase == Fase::Foco { "Foco" } else { "Pausa" }, self.pomo_minutos().to_string(), resta * 100.0 / total, 74.0));
        }
        v
    }

    /// Muda quando a pílula precisa ser redesenhada.
    pub fn assinatura(&self) -> String {
        if self.recua.cobre { return format!("traço {:?}", self.novidade()) }
        self.celulas(lado(&self.cfg.pos).is_some()).iter().map(|c| format!("{}{}{:.0}{}{:?}{:?};", c.nome, c.valor, c.pct, c.cheio, c.icones, c.icone)).collect()
    }

    pub fn pinta(&mut self, hwnd: HWND) -> Result<()> {
        let (w, h) = self.tam_agora();
        let e = self.des.esc;
        let px = |v: f32| (v * e).round() as i32;
        let encosta = lado(&self.cfg.pos);
        // Presa à borda, as curvas da junção saem para os lados da ilha, ao longo dessa borda. Flutuante, sobra um vão,
        // que também sente o mouse: basta jogar o cursor até o fim da tela.
        let borda = presa(&self.cfg.pos);
        let (p, vao) = if self.cfg.notch { (borda, 0.0) } else { (Presa::default(), VAO) };
        let redondo = self.cfg.cantos as f32 / 50.0;
        // No traço não cabe a curva inteira.
        let curva = (CURVA * redondo.min(1.0)).min(w.min(h) / 2.0);
        let sobra = |junto: bool, preso: bool, na_borda: bool| if junto && !preso { curva } else if na_borda { vao } else { 0.0 };
        let (deitada, em_pe) = (p.cima || p.baixo, p.esq || p.dir);
        let (esq, topo, dir, baixo) = (sobra(deitada, p.esq, borda.esq), sobra(em_pe, p.cima, borda.cima), sobra(deitada, p.dir, borda.dir), sobra(em_pe, p.baixo, borda.baixo));
        let (pw, ph) = (px(w + esq + dir), px(h + topo + baixo));
        self.des.bitmap(pw, ph, self.anim.is_none() && self.vista == Vista::Repouso)?;
        // Ajustando a transparência da ilha fechada, a tela inteira a mostra: é a prévia, sobre o fundo de verdade.
        let ajustando = self.apertou == Some(Acao::Desliza(Qual::Repouso));
        let transp = match self.vista { _ if ajustando => self.cfg.tr, Vista::Repouso => self.cfg.tr, Vista::Alerta => 0, _ => self.cfg.ta };
        let alfa = 1.0 - transp as f32 / 100.0;
        let conteudo = self.anim.as_ref().filter(|a| a.troca).map_or(1.0, |a| ((a.t() - 0.2) / 0.6).clamp(0.0, 1.0));
        let (vw, _) = self.tam(self.vista);
        let zonas = unsafe {
            let rt = &self.des.rt;
            rt.BindDC(self.des.dc, &RECT { left: 0, top: 0, right: pw, bottom: ph })?;
            rt.SetDpi(96.0 * e, 96.0 * e);
            rt.BeginDraw();
            rt.SetTransform(&windows_numerics::Matrix3x2::identity());
            rt.Clear(Some(&D2D1_COLOR_F::default()));
            let pincel = rt.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            // O conteúdo já é desenhado no tamanho final e a ilha cresce em volta dele.
            let dx = esq + match encosta { Some(Lado::Esq) => 0.0, Some(Lado::Dir) => ((w - vw) * e).round() / e, None => ((w - vw) / 2.0 * e).round() / e };
            let mut q = Quadro { d: &self.des, p: pincel, t: junta(self.cfg.tema, self.cfg.destaque), alfa, zonas: Vec::new(), mouse: (-1.0, -1.0) };
            if vao > 0.0 {
                let v = 1.0 / 255.0;
                if borda.cima { q.caixa(ret(esq, 0.0, esq + w, topo), FUNDO, v) }
                if borda.baixo { q.caixa(ret(esq, topo + h, esq + w, topo + h + baixo), FUNDO, v) }
                if borda.esq { q.caixa(ret(0.0, topo, esq, topo + h), FUNDO, v) }
                if borda.dir { q.caixa(ret(esq + w, topo, esq + w + dir, topo + h), FUNDO, v) }
            }
            // O raio cresce junto com a ilha.
            let base = (12.0 + (h - 28.0) * 0.05).clamp(if p == Presa::default() { 14.0 } else { 12.0 }, 20.0);
            let raio = (base * redondo).min(h / 2.0).min(w / 2.0);
            let corpo = ret(esq, topo, esq + w, topo + h);
            let forma = self.des.forma(corpo, raio, curva, p)?;
            // Magenta é só para problemas do PC; um lembrete vem na cor da água.
            q.cor(match (self.vista, self.alerta.tipo) { (Vista::Alerta, TipoAlerta::Mic) if self.mic_mudo => AVISO, (Vista::Alerta, TipoAlerta::Recurso | TipoAlerta::Memoria) => AVISO, (Vista::Alerta, _) => AGUA, _ => FUNDO }, alfa);
            rt.FillGeometry(&forma, &q.p, None);
            let mut camada = D2D1_LAYER_PARAMETERS { contentBounds: corpo, geometricMask: std::mem::ManuallyDrop::new(Some(forma.cast()?)), maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, maskTransform: windows_numerics::Matrix3x2::identity(), opacity: conteudo, ..Default::default() };
            rt.PushLayer(&camada, None);
            // Nas telas com abas, a faixa ocupa uma ponta e o conteúdo o resto.
            let telas = !faixa(self.vista).is_empty();
            let sob_abas = topo + if telas && self.abas_em_cima() { ABAS } else { 0.0 };
            let uso = if TELAS.iter().any(|t| t.0 == self.vista) { self.alt_uso() } else { 0.0 };
            let dy = sob_abas + uso;
            let vai = |q: &mut Quadro, y: f32| {
                rt.SetTransform(&windows_numerics::Matrix3x2::translation(dx, y));
                q.mouse = self.mouse.map_or((-1.0, -99.0), |m| (m.0 - dx, m.1 - y));
            };
            let solta = |q: &mut Quadro, y: f32| std::mem::take(&mut q.zonas).into_iter().map(|(r, a)| (ret(r.left + dx, r.top + y, r.right + dx, r.bottom + y), a)).collect::<Vec<_>>();
            vai(&mut q, dy);
            match self.vista {
                Vista::Repouso if self.recua.cobre => {}
                Vista::Repouso if encosta.is_some() => self.pilula_em_pe(&mut q),
                Vista::Repouso => self.pilula(&mut q, 0.0, 0.0),
                Vista::Alerta => self.d_alerta(&mut q, vw),
                Vista::Aberta => self.d_aberta(&mut q),
                Vista::Som => self.d_som(&mut q),
                Vista::Editor => self.d_editor(&mut q),
                Vista::Programar => self.d_programar(&mut q),
                Vista::Mostrar => self.d_mostrar(&mut q),
                Vista::Tema => self.d_tema(&mut q),
                Vista::Foco => self.d_foco(&mut q),
                Vista::Claude => self.d_claude(&mut q),
                Vista::Servicos => self.d_servicos(&mut q),
                Vista::Guia => self.d_guia(&mut q),
            }
            let mut z = solta(&mut q, dy);
            if uso > 0.0 { vai(&mut q, sob_abas); self.d_uso(&mut q); z.extend(solta(&mut q, sob_abas)) }
            if telas {
                let y = if self.abas_em_cima() { topo } else { topo + self.tam(self.vista).1 - ABAS };
                vai(&mut q, y);
                self.d_abas(&mut q);
                z.extend(solta(&mut q, y));
            }
            rt.SetTransform(&windows_numerics::Matrix3x2::identity());
            // O traço leva o miolo claro e a beirada escura: aparece sobre qualquer janela. Só o que pede a pessoa tem cor.
            if self.vista == Vista::Repouso && self.recua.cobre {
                let cor = match self.novidade() { Some(Estado::Espera) => ESPUMA, Some(Estado::Erro) => ROSA, _ => NEVOA };
                // Só no fim da animação: até lá ela ainda é grande, e a cor clara a encheria de uma vez.
                let forte = self.anim.as_ref().map_or(1.0, |a| ((a.t() - 0.6) / 0.4).clamp(0.0, 1.0));
                q.redonda(ret(esq + 1.0, topo + 1.0, esq + w - 1.0, topo + h - 1.0), 1.5, cor, forte);
            }
            rt.PopLayer();
            std::mem::ManuallyDrop::drop(&mut camada.geometricMask);
            // Presa, ela se funde com a borda; solta, um fio claro a separa de janelas escuras.
            if p == Presa::default() { q.contorno(corpo, raio, AREIA, 0.14 * alfa) }
            drop(q);
            rt.EndDraw(None, None)?;
            z
        };
        self.zonas = zonas;
        unsafe {
            let c = self.tela.canto(&self.cfg.pos, self.tam_pilula(encosta.is_some()).1, px(w), px(h), px(vao));
            let pos = POINT { x: c.x - px(esq), y: c.y - px(topo) };
            let sf = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            UpdateLayeredWindow(hwnd, None, Some(&pos), Some(&SIZE { cx: pw, cy: ph }), Some(self.des.dc), Some(&POINT::default()), COLORREF(0), Some(&sf), ULW_ALPHA)
        }
    }

    fn pilula_em_pe(&self, q: &mut Quadro) {
        let mut y = 0.0;
        for c in self.celulas(true) {
            let base = y + PE_ALT - 0.5;
            if self.cfg.agua || c.cheio || c.icone.is_some() { q.caixa(ret(0.0, base - (PE_ALT - 1.0) * c.pct / 100.0, PE_LARG, base), if c.cheio { AVISO } else { AGUA }, q.alfa) }
            if !c.icones.is_empty() || c.titulo {
                let n = c.icones.len().max(1) as f32;
                if c.titulo { q.texto(&c.nome, F::N16, ret(0.0, y, PE_LARG, y + PE_ALT), ESPUMA, Em::Meio) }
                for (i, (s, cor)) in c.icones.iter().enumerate() { let x = (PE_LARG - n * 20.0) / 2.0 + i as f32 * 20.0; q.texto(s, F::Icone, ret(x, y, x + 20.0, y + PE_ALT), *cor, Em::Meio) }
                y += PE_ALT;
                continue;
            }
            if let Some((s, cor)) = c.icone { q.texto(s, F::Icone, ret(0.0, y + 3.0, PE_LARG, y + 21.0), cor, Em::Meio) }
            q.texto(&c.nome, F::N13, ret(0.0, y + 4.0, PE_LARG, y + 21.0), if c.cheio || q.alfa < 1.0 { AREIA } else { NEVOA }, Em::Meio);
            q.texto(&c.valor, F::N13, ret(0.0, y + 20.0, PE_LARG, y + 38.0), AREIA, Em::Meio);
            y += PE_ALT;
        }
    }

    fn pilula(&self, q: &mut Quadro, mut x: f32, y: f32) {
        for c in self.celulas(false) {
            let w = c.larg;
            if self.cfg.agua || c.cheio || c.icone.is_some() { q.caixa(ret(x + 0.5, y + 28.0 - 0.28 * c.pct, x + w - 0.5, y + 28.0), if c.cheio { AVISO } else { AGUA }, q.alfa) }
            if !c.icones.is_empty() {
                for (i, (s, cor)) in c.icones.iter().enumerate() { let l = x + 7.0 + i as f32 * 20.0; q.texto(s, F::Icone, ret(l, y, l + 20.0, y + 28.0), *cor, Em::Meio) }
                x += w;
                continue;
            }
            if c.titulo {
                q.texto(&c.nome, F::T13, ret(x + 9.0, y, x + 24.0, y + 27.0), ESPUMA, Em::Esq);
                q.texto(&c.valor, F::T12, ret(x + 23.0, y, x + w - 7.0, y + 27.0), AREIA, Em::Esq);
                x += w;
                continue;
            }
            let (a, b) = (if c.icone.is_some() { 17.0 } else { q.d.larg(&c.nome, F::N13) }, q.d.larg(&c.valor, F::N13));
            let ini = x + (w - a - b - 4.0) / 2.0;
            if let Some((s, cor)) = c.icone { q.texto(s, F::Icone, ret(ini - 2.0, y, ini + 18.0, y + 28.0), cor, Em::Meio) }
            q.texto(&c.nome, F::N13, ret(ini, y + 1.0, ini + a + 2.0, y + 28.0), if c.cheio || q.alfa < 1.0 { AREIA } else { NEVOA }, Em::Esq);
            q.texto(&c.valor, F::N13, ret(ini + a + 4.0, y + 1.0, ini + a + b + 6.0, y + 28.0), AREIA, Em::Esq);
            x += w;
        }
    }

    fn d_alerta(&self, q: &mut Quadro, w: f32) {
        let a = q.d.larg(&self.alerta.titulo, F::N15);
        q.texto(&self.alerta.titulo, F::N15, ret(17.0, 1.0, 20.0 + a, 41.0), AREIA, Em::Esq);
        q.zona(ret(0.0, 0.0, w, 40.0), match self.alerta.tipo { TipoAlerta::Recurso | TipoAlerta::Memoria | TipoAlerta::Liberou | TipoAlerta::Disco => Acao::Ver, TipoAlerta::Mic | TipoAlerta::Extensao => Acao::Aba(Vista::Som), TipoAlerta::Claude(_) => Acao::Aba(Vista::Claude), TipoAlerta::Servico => Acao::Aba(Vista::Servicos), TipoAlerta::Limite | TipoAlerta::Queda => Acao::Aba(Vista::Claude), TipoAlerta::Placa(_) | TipoAlerta::Resultado | TipoAlerta::Atualizada | TipoAlerta::Aqui => Acao::AvisoOk, TipoAlerta::Versao => Acao::Editar, _ => Acao::Aba(Vista::Foco) });
        let mut fim = w - 6.0;
        for (s, acao, forte) in self.alerta.botoes() {
            let l = q.d.larg(s, F::T13) + 28.0;
            let r = ret(fim - l, 6.0, fim, 34.0);
            if forte { q.redonda(r, 14.0, AREIA, 1.0) } else { q.contorno(r, 14.0, AREIA, 0.6) }
            q.texto(s, F::T13, r, if forte { FUNDO } else { AREIA }, Em::Meio);
            q.zona(r, acao);
            fim -= l + 6.0;
        }
        q.texto(&self.alerta.texto, F::T13, ret(27.0 + a, 0.0, fim, 40.0), AREIA, Em::Esq);
    }

    fn alt_foco(&self) -> f32 {
        let n = self.cfg.lembretes.len();
        ABAS + POMO + 2.0 * DURACAO + CAB + n as f32 * LIN + if self.edita.is_some() { EDITA - LIN } else { 0.0 } + if n < LEMBRETES_MAX { LIN } else { 0.0 } + 6.0
    }

    /// "− 25 min +". Devolve onde termina.
    fn passo(&self, q: &mut Quadro, x: f32, m: f32, valor: &str, larg: f32, campo: Campo) -> f32 {
        for (l, d) in [(x, -1i8), (x + 26.0 + larg, 1)] {
            let r = ret(l, m - 13.0, l + 26.0, m + 13.0);
            q.contorno(r, 6.0, if q.sob(&r) { AREIA } else { BORDA }, 1.0);
            q.traco((l + 8.5, m), (l + 17.5, m), AREIA, 1.5);
            if d > 0 { q.traco((l + 13.0, m - 4.5), (l + 13.0, m + 4.5), AREIA, 1.5) }
            q.zona(r, Acao::Passo(campo, d));
        }
        q.texto(valor, F::N15, ret(x + 26.0, m - 13.0, x + 26.0 + larg, m + 15.0), AREIA, Em::Meio);
        x + 52.0 + larg
    }

    fn d_foco(&self, q: &mut Quadro) {
        let (p, resta) = (&self.pomo, self.pomo_resta());
        // A maré baixa conforme o tempo passa.
        if p.andou() { q.caixa(ret(0.0, POMO - POMO * resta / p.total(self.cfg.foco, self.cfg.pausa).as_secs_f32().max(1.0), LARG, POMO), AGUA, q.alfa) }
        let nome = match p.fase { Fase::Foco => "Foco", Fase::Pausa if p.ciclo == CICLOS => "Pausa longa", Fase::Pausa => "Pausa" };
        q.texto(nome, F::T12, ret(14.0, 10.0, 200.0, 30.0), AREIA, Em::Esq);
        let s = resta.ceil() as u32;
        q.texto(&format!("{:02}:{:02}", s / 60, s % 60), F::N44, ret(13.0, 28.0, 200.0, 84.0), AREIA, Em::Esq);
        q.texto(&format!("Ciclo {} de {CICLOS}", p.ciclo), F::T12, ret(14.0, 82.0, 200.0, 102.0), AREIA, Em::Esq);
        let mut e = q.botao(LARG - 14.0, POMO / 2.0, if p.correndo() { "Pausar" } else if p.andou() { "Continuar" } else { "Começar" }, true, Some(Acao::PomoVai));
        if p.andou() || p.ativo {
            e = q.botao(e, POMO / 2.0, "Pular", false, Some(Acao::PomoPula));
            q.botao(e, POMO / 2.0, "Zerar", false, Some(Acao::PomoZera));
        }
        q.caixa(ret(0.0, POMO - 1.0, LARG, POMO), LINHA, 1.0);

        let mut y = POMO;
        let m = y + DURACAO / 2.0;
        q.texto("Foco", F::T12, ret(14.0, y, 60.0, y + DURACAO), NEVOA, Em::Esq);
        self.passo(q, 56.0, m, &format!("{} min", self.cfg.foco), 62.0, Campo::Foco);
        q.texto("Pausa", F::T12, ret(248.0, y, 300.0, y + DURACAO), NEVOA, Em::Esq);
        self.passo(q, 296.0, m, &format!("{} min", self.cfg.pausa), 62.0, Campo::Pausa);
        y += DURACAO;
        q.caixa(ret(0.0, y - 1.0, LARG, y), LINHA, 1.0);
        self.d_tela_ligada(q, y);
        y += DURACAO;
        q.caixa(ret(0.0, y - 1.0, LARG, y), LINHA, 1.0);

        q.texto("Lembretes", F::T12, ret(14.0, y + 7.0, 200.0, y + 29.0), NEVOA, Em::Esq);
        let r = ret(LARG - 160.0, y + 4.0, LARG, y + 32.0);
        q.texto("Avisar com som", F::T12, ret(r.left, y + 7.0, LARG - 38.0, y + 29.0), if q.sob(&r) { AREIA } else { NEVOA }, Em::Dir);
        q.marca(ret(LARG - 30.0, y + 10.0, LARG - 14.0, y + 26.0), self.cfg.som_aviso, false);
        q.zona(r, Acao::SomAviso);
        y += CAB;

        for (i, l) in self.cfg.lembretes.iter().enumerate() {
            if self.edita == Some(i) { self.d_edita(q, y); y += EDITA; continue }
            let r = ret(0.0, y, LARG, y + LIN);
            if q.sob(&r) { q.caixa(r, REALCE, q.alfa) }
            q.zona(r, Acao::LembEdita(i));
            q.marca(ret(14.0, y + 9.5, 30.0, y + 25.5), l.ligado, false);
            q.zona(ret(0.0, y, 40.0, y + LIN), Acao::LembLiga(i));
            let quando = l.frase();
            let w = q.d.larg(&quando, F::T12) + 2.0;
            q.texto(&quando, F::T12, ret(LARG - 14.0 - w, y, LARG - 14.0, y + LIN), NEVOA, Em::Dir);
            q.texto(&l.texto, F::T13, ret(42.0, y, LARG - 24.0 - w, y + LIN), if l.ligado { AREIA } else { NEVOA }, Em::Esq);
            y += LIN;
        }
        if self.cfg.lembretes.len() < LEMBRETES_MAX {
            let r = ret(0.0, y, LARG, y + LIN);
            let c = if q.sob(&r) { AREIA } else { NEVOA };
            q.traco((17.5, y + 17.5), (26.5, y + 17.5), c, 1.5);
            q.traco((22.0, y + 13.0), (22.0, y + 22.0), c, 1.5);
            q.texto("Novo lembrete", F::T13, ret(42.0, y, 300.0, y + LIN), c, Em::Esq);
            q.zona(r, Acao::LembNovo);
        }
    }

    fn d_tela_ligada(&self, q: &mut Quadro, y: f32) {
        let m = y + DURACAO / 2.0;
        let (texto, acabando) = (self.frase_tela(), self.bateria_no_fim());
        let mut e = LARG - 14.0;
        if self.tela_ate.is_some() { e = q.botao(e, m, "Parar", false, Some(Acao::TelaLigada(0))) }
        else { for (s, h) in [("4 h", 4), ("2 h", 2), ("1 h", 1)] { e = q.botao(e, m, s, false, (!acabando).then_some(Acao::TelaLigada(h))) } }
        q.texto(&texto, F::T12, ret(14.0, y, e, y + DURACAO), if self.tela_ate.is_some() { AREIA } else { NEVOA }, Em::Esq);
    }

    fn d_edita(&self, q: &mut Quadro, y: f32) {
        let Some(l) = self.edita.and_then(|i| self.cfg.lembretes.get(i)) else { return };
        q.caixa(ret(0.0, y, LARG, y + EDITA), REALCE, q.alfa);
        let r = ret(14.0, y + 9.0, LARG - 14.0, y + 38.0);
        q.redonda(r, 6.0, FUNDO, 1.0);
        q.contorno(r, 6.0, if self.digitando { ESPUMA } else { BORDA }, 1.0);
        if l.texto.is_empty() { q.texto("O que lembrar?", F::T13, ret(24.0, r.top, r.right, r.bottom), NEVOA, Em::Esq) } else { q.texto(&l.texto, F::T13, ret(24.0, r.top, r.right - 8.0, r.bottom), AREIA, Em::Esq) }
        if self.digitando { let x = 24.5 + q.d.larg(&l.texto, F::T13).min(r.right - 34.0); q.traco((x, r.top + 7.0), (x, r.bottom - 7.0), ESPUMA, 1.0) }
        q.zona(r, Acao::Texto);
        let m = y + 64.0;
        let cada = matches!(l.quando, Quando::Cada(_));
        let mut x = 14.0;
        for (s, on, a) in [("A cada", cada, true), ("Às", !cada, false)] {
            let w = q.d.larg(s, F::T12) + 20.0;
            let r = ret(x, m - 13.0, x + w, m + 13.0);
            if on { q.redonda(r, 6.0, AGUA, 1.0) } else { q.contorno(r, 6.0, if q.sob(&r) { AREIA } else { BORDA }, 1.0); q.zona(r, Acao::LembTipo(a)) }
            q.texto(s, F::T12, r, AREIA, Em::Meio);
            x += w + 6.0;
        }
        x += 6.0;
        match l.quando {
            Quando::Cada(n) => { self.passo(q, x, m, &format!("{n} min"), 62.0, Campo::Cada); }
            Quando::As(h, n) => { let x = self.passo(q, x, m, &format!("{h:02}"), 26.0, Campo::Hora); self.passo(q, x + 6.0, m, &format!("{n:02}"), 26.0, Campo::Minuto); }
        }
        let e = q.botao(LARG - 14.0, m, "Pronto", true, Some(Acao::LembFim));
        q.botao(e, m, "Apagar", false, Some(Acao::LembApaga));
    }

    fn d_servicos(&self, q: &mut Quadro) {
        let v = self.servicos_a_vista();
        let procura = !self.busca.trim().is_empty();
        let r = ret(14.0, 8.0, LARG - 14.0, 38.0);
        q.redonda(r, 6.0, REALCE, 1.0);
        q.contorno(r, 6.0, if self.digitando { ESPUMA } else if q.sob(&r) { AREIA } else { BORDA }, 1.0);
        q.texto(LUPA, F::Icone, ret(20.0, r.top, 44.0, r.bottom), NEVOA, Em::Meio);
        if self.busca.is_empty() && !self.digitando { q.texto("Buscar por nome, porta ou tipo", F::T13, ret(50.0, r.top, r.right, r.bottom), NEVOA, Em::Esq) } else { q.texto(&self.busca, F::T13, ret(50.0, r.top, r.right - 36.0, r.bottom), AREIA, Em::Esq) }
        if self.digitando { let x = 50.5 + q.d.larg(&self.busca, F::T13).min(r.right - 90.0); q.traco((x, r.top + 7.0), (x, r.bottom - 7.0), ESPUMA, 1.0) }
        q.zona(r, Acao::ServBusca);
        if !self.busca.is_empty() {
            let x = ret(r.right - 32.0, r.top, r.right, r.bottom);
            q.texto(XIS, F::Icone, x, if q.sob(&x) { AREIA } else { NEVOA }, Em::Meio);
            q.zona(x, Acao::ServLimpa);
        }
        q.caixa(ret(0.0, BUSCA - 1.0, LARG, BUSCA), LINHA, 1.0);
        if v.is_empty() && procura {
            q.texto("Nada encontrado", F::T13, ret(14.0, BUSCA + 6.0, LARG - 14.0, BUSCA + 28.0), AREIA, Em::Esq);
            q.texto("A busca já olha todos, inclusive os do sistema e de programas", F::T12, ret(14.0, BUSCA + 26.0, LARG - 14.0, BUSCA + 46.0), NEVOA, Em::Esq);
        } else if v.is_empty() {
            let lendo = self.servicos.wsl.is_none() && self.servicos.v.is_empty();
            q.texto(if lendo { "Procurando…" } else { "Nenhum serviço seu aberto" }, F::T13, ret(14.0, BUSCA + 6.0, LARG - 14.0, BUSCA + 28.0), AREIA, Em::Esq);
            q.texto("Servidores e bancos que você ou uma IA deixar ligados aparecem aqui", F::T12, ret(14.0, BUSCA + 26.0, LARG - 14.0, BUSCA + 46.0), NEVOA, Em::Esq);
        }
        let n = v.len().clamp(1, SERV_MAX);
        for (i, s) in v.iter().skip(self.rola_serv).take(SERV_MAX).enumerate() {
            let y = BUSCA + i as f32 * CLAUDE;
            let r = ret(0.0, y, LARG, y + CLAUDE);
            if i > 0 { q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0) }
            if q.sob(&r) { q.caixa(ret(0.0, y + 1.0, LARG, y + CLAUDE), REALCE, q.alfa) }
            let m = y + CLAUDE / 2.0;
            if self.conf_serv == Some(s.chave()) {
                let e = q.botao(LARG - 8.0, m, "Encerrar", true, Some(Acao::ServConfirma));
                let e = q.botao(e, m, "Cancelar", false, Some(Acao::ServCancela));
                let c = s.cuidado();
                q.texto(&format!("Encerrar {}?", s.nome), F::T13, if c.is_empty() { ret(14.0, y, e, y + CLAUDE) } else { ret(14.0, y + 6.0, e, y + 28.0) }, AREIA, Em::Esq);
                q.texto(c, F::T12, ret(14.0, y + 25.0, e, y + 45.0), ROSA, Em::Esq);
                continue;
            }
            let mut e = if s.parar == Parar::Nao { LARG - 14.0 } else { q.botao(LARG - 8.0, m, "Encerrar", false, Some(Acao::ServPara(s.pid, s.lado == De::Wsl))) };
            if s.meu && !s.banco { e = q.botao(e, m, "Abrir", false, Some(Acao::ServAbre(s.portas[0]))) }
            q.texto(&s.portas[0].to_string(), F::N15, ret(14.0, y + 1.0, PORTA, y + CLAUDE), if s.conexoes > 0 { ESPUMA } else { NEVOA }, Em::Esq);
            q.texto(&s.nome, F::T13, ret(PORTA, y + 6.0, e, y + 28.0), AREIA, Em::Esq);
            let lado = if s.lado == De::Wsl { "WSL" } else { "Windows" };
            let uso = if let Some(p) = self.vigia_serv.parado_ha(s) { format!("Sem uso há {}", tempo(p.as_secs())) } else if s.nasceu == 0 { String::new() } else if s.segundos < 60 { "Aberto agora".into() } else { format!("Aberto há {}", tempo(s.segundos)) };
            let quem = match (s.claude, self.vigia_serv.parado_ha(s)) { (true, Some(_)) => ", aberto pelo Claude", (true, None) => " pelo Claude", _ => "" };
            let rede = if s.rede && s.meu { "visível na rede" } else { "" };
            let partes = [&format!("{uso}{quem}"), lado, s.que.as_str(), rede].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ");
            q.texto(&partes, F::T12, ret(PORTA, y + 25.0, e, y + 45.0), NEVOA, Em::Esq);
        }
        let y = BUSCA + n as f32 * CLAUDE;
        q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        let outros = self.servicos.v.iter().filter(|s| !s.meu).count();
        let e = if outros > 0 && !procura { q.botao(LARG - 8.0, y + 21.0, if self.serv_todos { "Só os meus" } else { "Mostrar todos" }, false, Some(Acao::ServTodos)) } else { LARG - 14.0 };
        let s = if !self.aviso.is_empty() { self.aviso.clone() } else if v.len() > SERV_MAX { format!("{} a {} de {}, role para ver mais", self.rola_serv + 1, self.rola_serv + SERV_MAX, v.len()) }
            else if procura { match v.len() { 0 => String::new(), 1 => "1 encontrado".into(), n => format!("{n} encontrados") } }
            else { match self.servicos.wsl { Some(false) => "Não consegui ler os do WSL".into(), None if self.tem_wsl() && !self.servicos.v.is_empty() => "O WSL está desligado".into(), _ if outros > 0 && !self.serv_todos => format!("Mais {outros} do sistema e de programas"), _ => String::new() } };
        q.texto(&s, F::T12, ret(14.0, y + 1.0, e, y + 42.0), NEVOA, Em::Esq);
    }

    fn alt_limites(&self) -> f32 {
        if !self.cfg.limites { 0.0 } else if self.limites.is_empty() { CLAUDE } else { self.limites.iter().map(|c| LIM_CAB + c.limites.len().max(1) as f32 * LIM + LIM_FIM).sum() }
    }

    fn d_limites(&self, q: &mut Quadro) {
        let mut y = 0.0;
        if self.limites.is_empty() {
            // Com duas ou três contas a leitura passa de uns segundos: enquanto não volta, não há o que mandar a pessoa fazer.
            if self.lim_lendo.is_some() || self.lim_em.is_none() { q.texto("Lendo os limites…", F::T13, ret(14.0, 0.0, LARG - 14.0, CLAUDE), AREIA, Em::Esq) } else {
                q.texto("Ainda não há limites para mostrar", F::T13, ret(14.0, 6.0, LARG - 14.0, 28.0), AREIA, Em::Esq);
                q.texto("Use /usage no Claude Code do terminal para ele guardar os números", F::T12, ret(14.0, 26.0, LARG - 14.0, 46.0), NEVOA, Em::Esq);
            }
            y = CLAUDE;
        }
        let folga = crate::limites::mais_folga(&self.limites).filter(|&i| crate::limites::hoje() - self.limites[i].lido <= 3600);
        for (n, c) in self.limites.iter().enumerate() {
            if n > 0 { q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0) }
            let s = (crate::limites::hoje() - c.lido).max(0) as u64;
            let ha = if c.limites.is_empty() { String::new() } else if s < 60 { "lido agora".into() } else { format!("lido há {}", tempo(s)) };
            let w = q.d.larg(&ha, F::T12) + 2.0;
            q.texto(&ha, F::T12, ret(LARG - 14.0 - w, y + 7.0, LARG - 14.0, y + 29.0), NEVOA, Em::Dir);
            q.texto(&format!("{}: {}{}", crate::limites::rotulo(c.n, self.limites.len() > 1), c.nome, if folga == Some(n) { ", com mais folga" } else { "" }), F::T12, ret(14.0, y + 7.0, LARG - 24.0 - w, y + 29.0), NEVOA, Em::Esq);
            y += LIM_CAB;
            if c.limites.is_empty() {
                let abrindo = self.entrando.as_ref() == Some(&c.id);
                let e = if self.entrando.is_none() { q.botao(LARG - 8.0, y + 11.0, "Entrar", true, Some(Acao::Entra(n))) } else { LARG - 14.0 };
                let s = if abrindo { "Termine o login na janela que abriu".into() } else { format!("Esta conta saiu do Claude Code do {}", c.onde) };
                q.texto(&s, F::T13, ret(14.0, y - 3.0, e, y + LIM - 3.0), AREIA, Em::Esq);
                y += LIM;
            }
            for l in &c.limites {
                let (pct, volta) = l.agora();
                let m = y + LIM / 2.0;
                q.texto(&l.nome, F::T13, ret(14.0, y, 124.0, y + LIM), AREIA, Em::Esq);
                let (e, d) = (128.0, 262.0);
                q.redonda(ret(e, m - 3.0, d, m + 3.0), 3.0, BORDA, 1.0);
                // Perto do fim a cor muda, para dar tempo de se organizar.
                if pct > 0.0 { q.redonda(ret(e, m - 3.0, e + (d - e) * (pct / 100.0).clamp(0.045, 1.0), m + 3.0), 3.0, if pct >= 80.0 { ROSA } else { ESPUMA }, 1.0) }
                q.texto(&format!("{pct:.0}%"), F::N15, ret(d, y + 1.0, d + 48.0, y + LIM + 1.0), AREIA, Em::Dir);
                q.texto(&volta, F::T12, ret(d + 56.0, y, LARG - 14.0, y + LIM), NEVOA, Em::Dir);
                y += LIM;
            }
            y += LIM_FIM;
        }
        if self.tem_claude() { q.caixa(ret(0.0, y - 1.0, LARG, y), LINHA, 1.0) }
    }

    fn d_claude(&self, q: &mut Quadro) {
        let topo = self.alt_limites();
        if self.cfg.limites { self.d_limites(q) }
        if !self.tem_claude() { return }
        let v = self.claude.ordem();
        if v.is_empty() {
            q.texto("Nenhuma sessão por enquanto", F::T13, ret(14.0, topo + 6.0, LARG - 14.0, topo + 28.0), AREIA, Em::Esq);
            q.texto("Elas aparecem quando você manda uma mensagem no Claude Code", F::T12, ret(14.0, topo + 26.0, LARG - 14.0, topo + 46.0), NEVOA, Em::Esq);
        }
        for (i, s) in v.into_iter().enumerate() {
            let y = topo + i as f32 * CLAUDE;
            let r = ret(0.0, y, LARG, y + CLAUDE);
            if i > 0 { q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0) }
            if q.sob(&r) { q.caixa(ret(0.0, y + 1.0, LARG, y + CLAUDE), REALCE, q.alfa) }
            q.zona(r, Acao::ClaudeVai(s.n));
            let (icone, cor) = match s.estado { Estado::Trabalha => (TRABALHA, NEVOA), Estado::Espera => (PERGUNTA, ESPUMA), Estado::Fim => (FEITO, if s.novo { ESPUMA } else { NEVOA }), Estado::Erro => (ERRO, ROSA) };
            q.texto(icone, F::Icone, ret(10.0, y, 36.0, y + CLAUDE), cor, Em::Meio);
            let min = s.min();
            let ha = if min == 0 { "agora".into() } else if min < 60 { format!("{min} min") } else { format!("{} h", min / 60) };
            let w = q.d.larg(&ha, F::T12) + 2.0;
            q.texto(&ha, F::T12, ret(LARG - 14.0 - w, y + 6.0, LARG - 14.0, y + 28.0), NEVOA, Em::Dir);
            let nome = if s.titulo.is_empty() { s.nome.clone() } else { format!("{}: {}", s.nome, s.titulo) };
            q.texto(&nome, F::T13, ret(44.0, y + 6.0, LARG - 24.0 - w, y + 28.0), AREIA, Em::Esq);
            q.texto(s.linha(), F::T12, ret(44.0, y + 25.0, LARG - 14.0, y + 45.0), NEVOA, Em::Esq);
        }
    }

    fn d_uso(&self, q: &mut Quadro) {
        q.caixa(ret(0.0, 0.0, LARG, USO), REALCE, q.alfa);
        q.caixa(ret(0.0, USO - 1.0, LARG, USO), LINHA, 1.0);
        let (mic, cam) = (self.uso.mic.as_deref(), self.uso.camera.as_deref());
        let quem = mic.or(cam).unwrap_or("");
        let s = match (mic, cam) { (Some(_), Some(_)) => "Microfone e câmera em uso", (Some(_), None) => "Microfone em uso", _ => "Câmera em uso" };
        let mut fim = LARG - 14.0;
        if mic.is_some() { fim = q.botao(LARG - 8.0, USO / 2.0, if self.mic_mudo { "Religar" } else { "Silenciar" }, self.mic_mudo, Some(Acao::MicMudo)) }
        let (icone, cor) = if mic.is_none() { (CAMERA, ESPUMA) } else if self.mic_mudo { (SEM_MIC, ROSA) } else { (MICRO, ESPUMA) };
        q.texto(icone, F::Icone, ret(10.0, 0.0, 34.0, USO), cor, Em::Meio);
        let t = if self.mic_mudo && mic.is_some() { format!("Microfone mudo, {quem} não ouve você") } else { format!("{s}: {quem}") };
        q.texto(&t, F::T13, ret(42.0, 0.0, fim, USO), AREIA, Em::Esq);
    }

    /// Internet e bateria, numa linha só.
    fn d_rede(&self, q: &mut Quadro, y: f32) {
        q.caixa(ret(0.0, y + REDE - 1.0, LARG, y + REDE), LINHA, 1.0);
        if self.tem("rede", true) {
            q.texto("Internet", F::T12, ret(14.0, y, 80.0, y + REDE), NEVOA, Em::Esq);
            for (x, desce, v) in [(72.0, true, self.taxa.0), (172.0, false, self.taxa.1)] {
                let (m, d) = (y + REDE / 2.0, if desce { 1.0 } else { -1.0 });
                q.traco((x, m - 5.0 * d), (x, m + 5.0 * d), ESPUMA, 1.5);
                q.traco((x - 3.5, m + 1.5 * d), (x, m + 5.0 * d), ESPUMA, 1.5);
                q.traco((x + 3.5, m + 1.5 * d), (x, m + 5.0 * d), ESPUMA, 1.5);
                q.texto(&taxa(v), F::N13, ret(x + 9.0, y + 1.0, x + 96.0, y + REDE), AREIA, Em::Esq);
            }
        }
        if let Some(b) = self.bateria.filter(|_| self.tem("bateria", true)) {
            let resto = if b.carregando { ", na tomada".to_string() } else { b.resta_min.map_or(String::new(), |m| if m >= 60 { format!(", {} h {:02}", m / 60, m % 60) } else { format!(", {m} min") }) };
            q.texto(&format!("Bateria {}%{resto}", b.pct), F::T12, ret(270.0, y, LARG - 14.0, y + REDE), if b.pct <= 15 && !b.carregando { ROSA } else { AREIA }, Em::Dir);
        }
    }

    fn d_descanso(&self, q: &mut Quadro, y: f32) {
        q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        let n = self.abas.paradas().unwrap_or(0);
        let tempo = if self.cfg.abas_min % 60 == 0 { format!("{} h", self.cfg.abas_min / 60) } else { format!("{} min", self.cfg.abas_min) };
        let m = y + DESCANSO / 2.0;
        let ocupada = if self.libera.is_some() { Some("Liberando memória…") } else if self.descansando { Some("Descansando as abas…") } else { None };
        if let Some(o) = ocupada {
            let e = q.botao(LARG - 8.0, m, "Aguarde", false, None);
            return q.texto(o, F::T13, ret(14.0, y, e, y + DESCANSO), AREIA, Em::Esq);
        }
        // Com a memória cheia, o botão vira o principal da tela.
        let mut e = q.botao(LARG - 8.0, m, "Liberar memória", self.tot.mem.round() >= self.cfg.limite as f32, Some(Acao::Libera));
        let s = if n > 0 {
            e = q.botao(e, m, "Descansar", false, Some(Acao::AbasDescansa));
            format!("Até {n} aba{} parada{} há {tempo}", if n == 1 { "" } else { "s" }, if n == 1 { "" } else { "s" })
        } else { "Precisa de memória agora?".into() };
        q.texto(&s, F::T13, ret(14.0, y, e, y + DESCANSO), AREIA, Em::Esq);
    }

    /// O que está tocando, com os controles.
    fn d_midia(&self, q: &mut Quadro) {
        let Some(m) = &self.midia else { return };
        q.caixa(ret(0.0, MIDIA - 1.0, LARG, MIDIA), LINHA, 1.0);
        let mut x = LARG - 14.0;
        for (s, pode, a) in [(PULA, m.pode_pular, Acao::MidiaPula), (if m.tocando { PARA } else { TOCA }, true, Acao::MidiaVai), (VOLTA, m.pode_voltar, Acao::MidiaVolta)] {
            let r = ret(x - 32.0, MIDIA / 2.0 - 16.0, x, MIDIA / 2.0 + 16.0);
            let meio = a == Acao::MidiaVai;
            if meio { q.redonda(r, 16.0, AREIA, 1.0) } else if pode && q.sob(&r) { q.contorno(r, 16.0, BORDA, 1.0) }
            q.texto(s, F::Icone, r, if meio { FUNDO } else if pode { AREIA } else { BORDA }, Em::Meio);
            if pode { q.zona(r, a) }
            x -= 36.0;
        }
        let sub = match (m.artista.is_empty(), m.app.is_empty()) { (false, false) => format!("{}, no {}", m.artista, m.app), (false, true) => m.artista.clone(), (true, false) => m.app.clone(), _ => String::new() };
        q.texto(&m.titulo, F::T13, ret(14.0, 9.0, x - 6.0, 30.0), AREIA, Em::Esq);
        q.texto(&sub, F::T12, ret(14.0, 28.0, x - 6.0, 48.0), NEVOA, Em::Esq);
    }

    fn d_aberta(&self, q: &mut Quadro) {
        let mut y = 0.0;
        let rec = self.recursos();
        if !rec.is_empty() {
            let w = LARG / rec.len() as f32;
            for (n, &i) in rec.iter().enumerate() { self.trecho(q, i, ret(n as f32 * w, 0.0, (n + 1) as f32 * w, MAR), n > 0) }
            q.caixa(ret(0.0, MAR - 1.0, LARG, MAR), LINHA, 1.0);
            y += MAR;
            if let Some(n) = rec.iter().position(|&i| i == self.rec).filter(|_| self.mostra(true, self.i_apps)) { q.caixa(ret(n as f32 * w, MAR - 3.0, (n + 1) as f32 * w, MAR), AREIA, 1.0) }
        }
        if self.alt_rede() > 0.0 { self.d_rede(q, y); y += REDE }
        if self.mostra(true, self.i_apps) { self.d_apps(q, y); y += CAB + LIN * 5.0 }
        if self.alt_descanso() > 0.0 { self.d_descanso(q, y); y += DESCANSO }
        if self.disco.tem_linha() { self.d_disco(q, y); y += WSL_H }
        if self.tem("wsl", true) { self.d_wsl(q, y) }
    }

    /// As abas ficam do lado em que a ilha está presa: assim não fogem do mouse quando a altura muda.
    pub fn abas_em_cima(&self) -> bool { self.cfg.pos.as_ref().is_none_or(|p| p.fy <= 0.5) }

    fn d_abas(&self, q: &mut Quadro) {
        let cima = self.abas_em_cima();
        let w = (LARG - ENGRENAGEM) / faixa(self.vista).len() as f32;
        q.caixa(if cima { ret(0.0, ABAS - 1.0, LARG, ABAS) } else { ret(0.0, 0.0, LARG, 1.0) }, LINHA, 1.0);
        for (n, (v, s)) in faixa(self.vista).iter().enumerate() {
            let r = ret(n as f32 * w, 0.0, (n + 1) as f32 * w, ABAS);
            let on = self.vista == *v;
            q.texto(s, F::T13, r, if on || q.sob(&r) { AREIA } else { NEVOA }, Em::Meio);
            if on { q.caixa(if cima { ret(r.left, ABAS - 3.0, r.right, ABAS) } else { ret(r.left, 0.0, r.right, 3.0) }, ESPUMA, 1.0) }
            q.zona(r, Acao::Aba(*v));
        }
        let r = ret(LARG - ENGRENAGEM, 0.0, LARG, ABAS);
        // Engrenagem nas telas; nos ajustes, um X para voltar.
        let ajustes = !TELAS.iter().any(|t| t.0 == self.vista);
        q.texto(if ajustes { "\u{E711}" } else { "\u{E713}" }, F::Icone, r, if q.sob(&r) { AREIA } else { NEVOA }, Em::Meio);
        q.zona(r, if ajustes { Acao::Pronto } else { Acao::Editar });
    }

    fn alt_som(&self) -> f32 {
        let abertos = match self.escolhe { Some(true) => self.som.entrada.lista.len(), Some(false) => self.som.saida.lista.len(), None => 0 };
        let linhas = self.linhas_som.len().clamp(1, SOM_MAX) as f32;
        ABAS + if self.midia.is_some() { MIDIA } else { 0.0 } + PONTA * 2.0 + abertos as f32 * DISP + CAB + linhas * LIN + 6.0
            + if self.som.chamada.is_empty() { 0.0 } else { CHAMADA } + if self.escolhe.is_some() { 0.0 } else { self.brilho.telas.len() as f32 * BRILHO }
            + if self.falta_extensao() || self.abas.antiga() { 42.0 } else { 0.0 }
    }

    /// Ícone de mudo, controle e porcentagem de uma linha.
    fn d_volume(&self, q: &mut Quadro, i: usize, v: crate::som::Volume, x: f32, y: f32, alt: f32, icones: (&str, &str)) {
        let m = y + alt / 2.0;
        let r = ret(x - 6.0, y, x + 24.0, y + alt);
        q.texto(if v.mudo { icones.1 } else { icones.0 }, F::Icone, r, if v.mudo { ROSA } else if q.sob(&r) { AREIA } else { NEVOA }, Em::Meio);
        let (l, d) = (if i < 2 { 46.0 } else { 262.0 }, LARG - 66.0);
        q.barra(l, d, m, v.pct / 100.0, v.mudo);
        q.texto(&format!("{:.0}%", v.pct), F::N15, ret(LARG - 60.0, y + 1.0, LARG - 14.0, y + alt + 1.0), if v.mudo { NEVOA } else { AREIA }, Em::Dir);
        q.zona(ret(0.0, y, LARG, y + alt), Acao::Nada);
        q.zona(ret(l - FOLGA, y, d + FOLGA, y + alt), Acao::Pct(i));
        q.zona(r, Acao::Mudo(i));
    }

    fn d_brilho(&self, q: &mut Quadro, t: &crate::brilho::Tela, y: f32) {
        q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        let (l, d, b) = (262.0, LARG - 66.0, y + BRILHO);
        q.texto(SOL, F::Icone, ret(10.0, y, 40.0, b), NEVOA, Em::Meio);
        q.texto(&format!("Brilho, {}", t.nome), F::T13, ret(42.0, y, 248.0, b), AREIA, Em::Esq);
        q.barra(l, d, y + BRILHO / 2.0, t.pct / 100.0, false);
        q.texto(&format!("{:.0}%", t.pct), F::N15, ret(LARG - 60.0, y + 1.0, LARG - 14.0, b + 1.0), AREIA, Em::Dir);
        q.zona(ret(0.0, y, LARG, b), Acao::Nada);
        q.zona(ret(l - FOLGA, y, d + FOLGA, b), Acao::Brilho(t.ordem));
    }

    fn d_som(&self, q: &mut Quadro) {
        self.d_midia(q);
        let mut y = if self.midia.is_some() { MIDIA } else { 0.0 };
        for (i, (p, titulo, icones)) in [(&self.som.saida, "Saída", (ALTO, MUDO)), (&self.som.entrada, "Microfone", (MICRO, SEM_MIC))].into_iter().enumerate() {
            let mic = i == 1;
            let aberta = self.escolhe == Some(mic);
            let chamada = if mic && !self.som.chamada.is_empty() { CHAMADA } else { 0.0 };
            let r = ret(0.0, y, LARG, y + 38.0 + chamada);
            if q.sob(&r) { q.caixa(r, REALCE, q.alfa) }
            q.texto(titulo, F::T12, ret(14.0, y + 2.0, 90.0, y + 38.0), NEVOA, Em::Esq);
            let nome = p.atual.map_or(if self.som_lendo { "Lendo…" } else { "Nenhum dispositivo" }, |n| p.lista[n].nome.as_str());
            q.texto(nome, F::T13, ret(88.0, y + 2.0, LARG - 40.0, y + 38.0), AREIA, Em::Esq);
            if p.lista.len() > 1 {
                let (c, m, d) = (LARG - 24.0, y + 20.0, if aberta { -2.5 } else { 2.5 });
                q.traco((c - 5.0, m - d), (c, m + d), NEVOA, 1.5);
                q.traco((c, m + d), (c + 5.0, m - d), NEVOA, 1.5);
                q.zona(r, Acao::Lista(mic));
            }
            y += 38.0;
            if chamada > 0.0 {
                q.texto(&format!("A chamada usa: {}", self.som.chamada), F::T12, ret(88.0, y - 8.0, LARG - 14.0, y + CHAMADA - 8.0), ROSA, Em::Esq);
                y += CHAMADA;
            }
            if aberta {
                for (n, d) in p.lista.iter().enumerate() {
                    let r = ret(0.0, y, LARG, y + DISP);
                    if q.sob(&r) { q.caixa(r, REALCE, q.alfa) }
                    let (c, m) = (96.0, y + DISP / 2.0);
                    q.contorno(ret(c - 7.0, m - 7.0, c + 7.0, m + 7.0), 7.0, if p.atual == Some(n) { ESPUMA } else { NEVOA }, 1.0);
                    if p.atual == Some(n) { q.redonda(ret(c - 3.5, m - 3.5, c + 3.5, m + 3.5), 3.5, ESPUMA, 1.0) }
                    q.texto(&d.nome, F::T13, ret(112.0, y, LARG - 14.0, y + DISP), AREIA, Em::Esq);
                    q.zona(r, Acao::Usa(mic, n));
                    y += DISP;
                }
            }
            if p.atual.is_some() { self.d_volume(q, i, p.vol, 16.0, y - 4.0, 34.0, icones) }
            y += PONTA - 38.0;
            q.caixa(ret(0.0, y - 1.0, LARG, y), LINHA, 1.0);
        }
        q.texto("Volume dos apps", F::T12, ret(14.0, y + 7.0, LARG - 14.0, y + 29.0), NEVOA, Em::Esq);
        y += CAB;
        if self.linhas_som.is_empty() { q.texto(if self.som_lendo { "Lendo os apps…" } else { "Nenhum app com som agora." }, F::T13, ret(14.0, y, LARG, y + LIN), NEVOA, Em::Esq) }
        for (n, l) in self.linhas_som.iter().enumerate().skip(self.rola).take(SOM_MAX) {
            let r = ret(0.0, y, LARG, y + LIN);
            if q.sob(&r) { q.caixa(r, REALCE, q.alfa) }
            let x = if l.recuo { 38.0 } else { 16.0 };
            self.d_volume(q, n + 2, l.vol, x, y, LIN, (ALTO, MUDO));
            let f = if l.recuo { F::T12 } else { F::T13 };
            let mut cor = if l.tocando { AREIA } else { NEVOA };
            if matches!(l.alvo, crate::som::Alvo::Aba(c, _) if self.abas.leva(c)) {
                let nome = ret(x + 26.0, y, (x + 26.0 + q.d.larg(&l.nome, f)).min(248.0), y + LIN);
                if q.sob(&nome) { cor = ESPUMA }
                q.zona(nome, Acao::AbaVai(n));
            }
            q.texto(&l.nome, f, ret(x + 26.0, y, 248.0, y + LIN), cor, Em::Esq);
            y += LIN;
        }
        if self.linhas_som.is_empty() { y += LIN }
        if self.linhas_som.len() > SOM_MAX {
            // Marca de rolagem: use a roda do mouse.
            let (t, h) = (y - LIN * SOM_MAX as f32, LIN * SOM_MAX as f32);
            let k = h / self.linhas_som.len() as f32;
            q.redonda(ret(LARG - 5.0, t + k * self.rola as f32, LARG - 2.0, t + k * (self.rola + SOM_MAX) as f32), 1.5, BORDA, 1.0);
        }
        y += 6.0;
        // Com a lista de aparelhos aberta, a tela ficaria alta demais.
        if self.escolhe.is_none() { for t in &self.brilho.telas { self.d_brilho(q, t, y); y += BRILHO } }
        if self.falta_extensao() {
            q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
            q.texto("Volume de cada aba do navegador", F::T13, ret(14.0, y + 1.0, 300.0, y + 42.0), AREIA, Em::Esq);
            q.botao(LARG - 8.0, y + 21.0, "Instalar extensão", false, Some(Acao::Guia));
        } else if self.abas.antiga() {
            q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
            q.texto("Extensão atualizada: recarregue em chrome://extensions", F::T12, ret(14.0, y + 1.0, LARG - 80.0, y + 42.0), AREIA, Em::Esq);
            q.botao(LARG - 8.0, y + 21.0, "Copiar", false, Some(Acao::CopiaExt));
        }
    }

    fn trecho(&self, q: &mut Quadro, i: usize, r: D2D_RECT_F, divide: bool) {
        let h = &self.hist[i];
        let v = self.valor(i);
        let cheio = v.round() >= self.cfg.limite as f32;
        let passo = (r.right - r.left) / (HIST - 1) as f32;
        let y = |p: f32| MAR - MAR * p.clamp(1.0, 100.0) / 100.0;
        unsafe {
            if let Ok(g) = q.d.fab.CreatePathGeometry() {
                if let Ok(s) = g.Open() {
                    // Enquanto o histórico enche, a água começa onde começaram as medidas.
                    let falta = HIST - h.len();
                    s.BeginFigure(Vector2 { X: r.left + falta as f32 * passo, Y: MAR }, D2D1_FIGURE_BEGIN_FILLED);
                    for (n, p) in h.iter().enumerate() { s.AddLine(Vector2 { X: r.left + (n + falta) as f32 * passo, Y: y(*p) }) }
                    s.AddLine(Vector2 { X: r.right, Y: MAR });
                    s.EndFigure(D2D1_FIGURE_END_CLOSED);
                    if s.Close().is_ok() { q.cor(if cheio { AVISO } else { AGUA }, q.alfa); q.d.rt.FillGeometry(&g, &q.p, None) }
                }
            }
        }
        if divide { q.caixa(ret(r.left, 0.0, r.left + 1.0, MAR), LINHA, 1.0) }
        let x = r.left + 13.0;
        q.texto(&self.itens[i].nome, F::T12, ret(x, 10.0, r.right - 4.0, 30.0), AREIA, Em::Esq);
        let n = format!("{v:.0}");
        let w = q.d.larg(&n, F::N30);
        q.texto(&n, F::N30, ret(x, 30.0, r.right, 68.0), AREIA, Em::Esq);
        q.texto("%", F::N16, ret(x + w + 1.0, 40.0, r.right, 68.0), AREIA, Em::Esq);
        let d = match i {
            0 if self.procs > 0 => format!("{} processos", self.procs),
            0 => String::new(),
            1 => format!("{} de {} GB", num(self.tot.usado, 1), num(self.tot.cheio, 1)),
            _ => { let g = &self.gpus[i - 2]; if g.tem_vram() { format!("{} de {} GB", num(g.vram, 1), num(g.dedicada, 0)) } else { format!("{} GB em uso", num(g.vram, 1)) } }
        };
        q.texto(&d, F::T11, ret(x, 74.0, r.right - 2.0, 94.0), AREIA, Em::Esq);
        q.zona(r, Acao::Rec(i));
    }

    /// No lugar dos apps: o que pesou nos últimos dias, do mais novo para o mais velho.
    fn d_picos(&self, q: &mut Quadro, y: f32) {
        let v = self.picos.lista();
        let s = if !self.aviso.is_empty() { self.aviso.clone() } else if v.len() > PICOS_MAX { format!("O que pesou, {} a {} de {}", self.rola_picos + 1, self.rola_picos + PICOS_MAX, v.len()) } else { "O que pesou nos últimos 7 dias".into() };
        let e = q.botao(LARG - 8.0, y + 18.0, "Ver apps", false, Some(Acao::VerPicos));
        q.texto(&s, F::T12, ret(14.0, y + 7.0, e, y + 29.0), NEVOA, Em::Esq);
        let y = y + CAB;
        if v.is_empty() {
            q.texto("Nenhum pico até agora", F::T13, ret(14.0, y + 6.0, LARG - 14.0, y + 28.0), AREIA, Em::Esq);
            return q.texto("Processador ou memória no limite por mais de 20 segundos aparecem aqui", F::T12, ret(14.0, y + 26.0, LARG - 14.0, y + 46.0), NEVOA, Em::Esq);
        }
        let alt = LIN * 5.0 / PICOS_MAX as f32;
        for (i, p) in v.iter().skip(self.rola_picos).take(PICOS_MAX).enumerate() {
            let t = y + i as f32 * alt;
            q.caixa(ret(0.0, t, LARG, t + 1.0), LINHA, 1.0);
            q.texto(&p.hora(), F::T12, ret(14.0, t + 3.0, 106.0, t + 24.0), NEVOA, Em::Esq);
            q.texto(&p.titulo(), F::T13, ret(108.0, t + 3.0, LARG - 14.0, t + 24.0), AREIA, Em::Esq);
            q.texto(&p.detalhe(), F::T12, ret(108.0, t + 21.0, LARG - 14.0, t + 41.0), NEVOA, Em::Esq);
        }
    }

    fn d_apps(&self, q: &mut Quadro, y: f32) {
        if self.ver_picos { return self.d_picos(q, y) }
        let titulo = if self.conf.is_some() { "O que não foi salvo nesse app se perde".into() } else if self.aviso.is_empty() { format!("Usando mais {}", match self.rec { 0 => "CPU".into(), 1 => "memória".into(), i => format!("a {}", self.itens[i].nome) }) } else { self.aviso.clone() };
        let fim = if self.cfg.picos && self.conf.is_none() { q.botao(LARG - 8.0, y + 18.0, "Ver picos", false, Some(Acao::VerPicos)) } else { LARG - 14.0 };
        q.texto(&titulo, F::T12, ret(14.0, y + 7.0, fim, y + 29.0), NEVOA, Em::Esq);
        if self.linhas.is_empty() {
            let s = if self.lendo { "Lendo os processos…" } else { "Nenhum app usando este recurso agora." };
            return q.texto(s, F::T13, ret(14.0, y + CAB, LARG - 14.0, y + CAB + LIN), NEVOA, Em::Esq);
        }
        let por = self.por();
        for (i, l) in self.linhas.iter().enumerate() {
            let t = y + CAB + i as f32 * LIN;
            let r = ret(0.0, t, LARG, t + LIN);
            let meio = t + LIN / 2.0;
            let conf = self.conf == Some(i);
            if conf || (q.sob(&r) && !l.protegido) { q.caixa(r, REALCE, q.alfa) }
            if conf {
                let e = q.botao(LARG - 8.0, meio, "Encerrar", true, Some(Acao::Confirma));
                let e = q.botao(e, meio, "Cancelar", false, Some(Acao::Cancela));
                let s = format!("Encerrar {}?", l.nome);
                let w = q.d.larg(&s, F::T13).min(e - 20.0);
                q.texto(&s, F::T13, ret(14.0, t, 15.0 + w, t + LIN), AREIA, Em::Esq);
                continue;
            }
            // O espaço do botão fica reservado mesmo sem ele, para os números não dançarem.
            let bot = 76.0 + 16.0;
            if l.protegido { q.texto("Protegido", F::T12, ret(LARG - 8.0 - 76.0, t, LARG - 8.0, t + LIN), NEVOA, Em::Meio) } else { q.botao(LARG - 8.0, meio, "Encerrar", false, Some(Acao::Encerrar(i))); }
            let v = if por == Por::Mem { format!("{} GB", num(l.mem, 1)) } else { format!("{}%", num(l.valor(por), 1)) };
            q.texto(&v, F::N15, ret(LARG - bot - 90.0, t + 1.0, LARG - bot, t + LIN + 1.0), AREIA, Em::Dir);
            let fim = LARG - bot - 74.0;
            let ps = format!("{} processo{}", l.n, if l.n == 1 { "" } else { "s" });
            let wp = q.d.larg(&ps, F::T12) + 2.0;
            let w = q.d.larg(&l.nome, F::T13).min(fim - 14.0 - wp - 7.0) + 1.0;
            q.texto(&l.nome, F::T13, ret(14.0, t, 14.0 + w, t + LIN), AREIA, Em::Esq);
            q.texto(&ps, F::T12, ret(21.0 + w, t, 21.0 + w + wp, t + LIN), NEVOA, Em::Esq);
        }
    }

    /// O disco apertado, e o que dá para fazer com ele.
    fn d_disco(&self, q: &mut Quadro, y: f32) {
        let Some(d) = self.disco.medida else { return };
        q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        let (m, dir) = (y + WSL_H / 2.0, LARG - 8.0);
        let (a, b, e) = match self.disco.etapa {
            Etapa::Pergunta(gb) => {
                let e = q.botao(dir, m, "Apagar", true, Some(Acao::DiscoApaga));
                let e = q.botao(e, m, "Cancelar", false, Some(Acao::DiscoNao));
                (format!("Apagar até {} GB de sobra do Docker?", crate::disco::gb(gb)), format!("Imagens, bancos e volumes ficam. O {}: não sobe agora", d.letra), e)
            }
            Etapa::Medindo => ("Medindo a sobra do Docker…".into(), d.titulo(), q.botao(dir, m, "Aguarde", false, None)),
            Etapa::Limpando => ("Limpando o Docker…".into(), d.titulo(), q.botao(dir, m, "Aguarde", false, None)),
            Etapa::Nada => (d.titulo(), d.ocupa("Quase cheio"), match self.docker_pronto() {
                Some(true) => q.botao(dir, m, "Limpar Docker", false, Some(Acao::DiscoMede)),
                Some(false) => q.botao(dir, m, "Ver o que ocupa", false, Some(Acao::DiscoVe)),
                None => dir,
            }),
        };
        q.texto(&a, F::T13, ret(14.0, y + 9.0, e, y + 29.0), AREIA, Em::Esq);
        // A frase da pergunta usa quase todo o vão até o botão.
        q.texto(&b, F::T12, ret(14.0, y + 28.0, e + 6.0, y + 47.0), NEVOA, Em::Esq);
    }

    fn d_wsl(&self, q: &mut Quadro, y: f32) {
        q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        let (m, dir) = (y + WSL_H / 2.0, LARG - 8.0);
        // Com o disco apertado, ele já tem a própria linha.
        let resta = self.disco.medida.filter(|_| !self.disco.tem_linha()).map(|d| d.resta());
        let cai = if self.conf_wsl { o_que_cai(self.claude.no_wsl(), self.servicos_no_wsl()) } else { None };
        let cor = if cai.is_some() { ROSA } else { NEVOA };
        let distro = self.distro.as_deref().unwrap_or("");
        let (a, b) = if self.conf_wsl {
            let e = q.botao(dir, m, "Parar", true, Some(Acao::WslConfirma));
            q.botao(e, m, "Cancelar", false, Some(Acao::Cancela));
            ("Parar o WSL?".to_string(), cai.unwrap_or_else(|| "Fecha terminais e servidores que rodam nele".into()))
        } else {
            match &self.wsl {
                Wsl::Ligado(g) => {
                    let e = q.botao(dir, m, "Parar", false, Some(Acao::WslPara));
                    let e = if *g > 2.0 { q.botao(e, m, "Liberar cache", false, Some(Acao::WslLibera)) } else { e };
                    let (cpu, cabe) = (self.wsl_cpu.filter(|_| self.rec == 0), |s: &str| q.d.larg(s, F::T12) <= e.min(310.0) - 14.0);
                    ("WSL ligado".into(), com_disco(frase_wsl(distro, *g, cpu, cabe), resta.filter(|_| self.rec != 0), cabe))
                }
                Wsl::Parado => { q.botao(dir, m, "Iniciar", false, Some(Acao::WslInicia)); ("WSL parado".into(), com_disco(format!("{distro}, sem usar memória"), resta, |s| q.d.larg(s, F::T12) <= 296.0)) }
                Wsl::Lendo => ("WSL".into(), distro.into()),
                Wsl::Ocupado(s) => { q.botao(dir, m, "Aguarde", false, None); (s.to_string(), distro.into()) }
            }
        };
        q.texto(&a, F::T13, ret(14.0, y + 9.0, 290.0, y + 29.0), AREIA, Em::Esq);
        q.texto(&b, F::T12, ret(14.0, y + 28.0, 310.0, y + 47.0), cor, Em::Esq);
    }

    /// Passo a passo para instalar a extensão. Fica aberto enquanto a pessoa mexe no navegador.
    fn d_guia(&self, q: &mut Quadro) {
        q.texto("Volume por aba: instalar a extensão", F::T13, ret(14.0, 4.0, LARG - 14.0, 44.0), AREIA, Em::Esq);
        q.caixa(ret(0.0, 43.0, LARG, 44.0), LINHA, 1.0);
        let mut y = 44.0;
        let Some(nav) = self.guia.navs.get(self.guia.qual) else {
            q.texto("Instale o Chrome, o Edge ou o Brave para usar este recurso.", F::T13, ret(14.0, y, LARG - 10.0, y + 42.0), AREIA, Em::Esq);
            q.botao(LARG - 8.0, y + 42.0 + PASSO * 3.0 + 25.0, "Fechar", false, Some(Acao::GuiaFim));
            return;
        };
        q.texto("Navegador", F::T12, ret(14.0, y, 100.0, y + 42.0), NEVOA, Em::Esq);
        let mut x = 88.0;
        for (i, n) in self.guia.navs.iter().enumerate() {
            let w = q.d.larg(n.nome, F::T13) + 26.0;
            let r = ret(x, y + 7.0, x + w, y + 35.0);
            let on = i == self.guia.qual;
            if on { q.redonda(r, 6.0, AGUA, 1.0) } else { q.contorno(r, 6.0, if q.sob(&r) { AREIA } else { BORDA }, 1.0) }
            q.texto(n.nome, F::T13, r, AREIA, Em::Meio);
            if !on { q.zona(r, Acao::Nav(i)) }
            x += w + 8.0;
        }
        y += 42.0;
        let edge = nav.nome == "Edge";
        let ligado = self.abas.tem(nav.marca);
        let passos: [(&str, String, bool, Option<(&str, Acao)>); 3] = [
            ("Abra a página de extensões", format!("Cole {} no endereço e tecle Enter", nav.endereco), self.guia.feito[0], Some(("Abrir e copiar", Acao::GuiaAbre))),
            ("Ligue o Modo do desenvolvedor", if edge { "A chave fica no menu da esquerda" } else { "A chave fica no canto de cima, à direita" }.into(), false, None),
            (if edge { "Clique para carregar uma extensão sem pacote" } else { "Clique em Carregar sem compactação" }, "Cole o caminho no campo Pasta e confirme".into(), self.guia.feito[1], Some(("Copiar caminho", Acao::GuiaPasta))),
        ];
        for (i, (titulo, sub, feito, botao)) in passos.into_iter().enumerate() {
            q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
            let c = ret(14.0, y + 18.0, 38.0, y + 42.0);
            if feito || ligado {
                q.redonda(c, 12.0, ESPUMA, 1.0);
                q.traco((20.5, y + 30.2), (24.6, y + 34.4), FUNDO, 2.0);
                q.traco((24.6, y + 34.4), (32.0, y + 25.2), FUNDO, 2.0);
            } else {
                q.contorno(c, 12.0, NEVOA, 1.0);
                q.texto(&(i + 1).to_string(), F::N13, ret(c.left, c.top + 1.0, c.right, c.bottom + 1.0), AREIA, Em::Meio);
            }
            let fim = botao.map_or(LARG - 14.0, |(s, a)| q.botao(LARG - 8.0, y + PASSO / 2.0, s, false, Some(a)));
            q.texto(titulo, F::T13, ret(50.0, y + 10.0, fim, y + 31.0), AREIA, Em::Esq);
            q.texto(&sub, F::T12, ret(50.0, y + 30.0, fim, y + 50.0), NEVOA, Em::Esq);
            y += PASSO;
        }
        q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        if ligado { q.caixa(ret(0.0, y + 1.0, LARG, y + 50.0), AGUA, 1.0) }
        let e = q.botao(LARG - 8.0, y + 25.0, if ligado { "Concluir" } else { "Fechar" }, ligado, Some(Acao::GuiaFim));
        q.texto(&if ligado { format!("Pronto, {} conectado", nav.nome) } else { "Esperando a extensão conectar…".into() }, F::T13, ret(14.0, y + 1.0, e, y + 50.0), if ligado { AREIA } else { NEVOA }, Em::Esq);
    }

    /// Botões de escolha, um ao lado do outro; devolve onde o próximo começa.
    fn escolha(&self, q: &mut Quadro, x: f32, m: f32, s: &str, on: bool, a: Acao) -> f32 {
        let w = q.d.larg(s, F::T12) + 20.0;
        let r = ret(x, m - 13.0, x + w, m + 13.0);
        if on { q.redonda(r, 6.0, AGUA, 1.0) } else { q.contorno(r, 6.0, if q.sob(&r) { AREIA } else { BORDA }, 1.0); q.zona(r, a) }
        q.texto(s, F::T12, r, AREIA, Em::Meio);
        x + w + 6.0
    }

    fn d_tema(&self, q: &mut Quadro) {
        let mut y = 0.0;
        q.texto("Tema", F::T12, ret(14.0, y + 7.0, 200.0, y + 29.0), NEVOA, Em::Esq);
        y += 34.0;
        const W: f32 = (LARG - 28.0 - 24.0) / 4.0;
        for (i, t) in TEMAS.iter().enumerate() {
            let (x, t0) = (14.0 + (i % 4) as f32 * (W + 8.0), y + (i / 4) as f32 * 50.0);
            let r = ret(x, t0, x + W, t0 + 42.0);
            // Cada amostra usa as cores do próprio tema, com um pouco da água dele.
            q.redonda(r, 8.0, t.cores.de(FUNDO), 1.0);
            q.redonda(ret(x + 8.0, t0 + 9.0, x + 14.0, t0 + 33.0), 3.0, t.cores.de(AGUA), 1.0);
            q.redonda(ret(x + 8.0, t0 + 20.0, x + 14.0, t0 + 33.0), 3.0, t.cores.de(ESPUMA), 1.0);
            q.texto(t.nome, F::T13, ret(x + 22.0, t0, x + W - 4.0, t0 + 42.0), t.cores.de(AREIA), Em::Esq);
            if i == self.cfg.tema { q.contorno(ret(r.left - 2.0, r.top - 2.0, r.right + 2.0, r.bottom + 2.0), 10.0, AREIA, 1.0); q.contorno(ret(r.left - 1.0, r.top - 1.0, r.right + 1.0, r.bottom + 1.0), 9.0, AREIA, 1.0) } else { q.contorno(r, 8.0, if q.sob(&r) { AREIA } else { BORDA }, 1.0); q.zona(r, Acao::Tema(i)) }
        }
        y += 106.0;
        q.caixa(ret(0.0, y - 1.0, LARG, y), LINHA, 1.0);
        let m = y + 20.0;
        q.texto("Destaque", F::T13, ret(14.0, y, 118.0, y + 40.0), AREIA, Em::Esq);
        let mut x = self.escolha(q, 120.0, m, "Do tema", self.cfg.destaque == 0, Acao::Destaque(0)) + 8.0;
        for i in 1..DESTAQUES.len() {
            let r = ret(x, m - 11.0, x + 22.0, m + 11.0);
            q.redonda(r, 11.0, junta(self.cfg.tema, i).de(ESPUMA), 1.0);
            if i == self.cfg.destaque { q.contorno(ret(x - 4.0, m - 15.0, x + 26.0, m + 15.0), 15.0, AREIA, 1.0) } else { q.zona(ret(x - 5.0, m - 16.0, x + 27.0, m + 16.0), Acao::Destaque(i)) }
            x += 36.0;
        }
        y += 40.0;
        q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        y += 4.0;
        for (qual, s, v, max) in [(Qual::Repouso, "Transparência", self.cfg.tr as f32, 60.0), (Qual::Aberta, "Transp. aberta", self.cfg.ta as f32, 60.0), (Qual::Cantos, "Cantos", self.cfg.cantos as f32, 100.0)] {
            q.texto(s, F::T13, ret(14.0, y, 118.0, y + 31.0), AREIA, Em::Esq);
            let (l, r) = (120.0, LARG - 66.0);
            q.barra(l, r, y + 15.5, v / max, false);
            q.texto(&format!("{v:.0}%"), F::N15, ret(LARG - 60.0, y + 1.0, LARG - 14.0, y + 32.0), AREIA, Em::Dir);
            q.zona(ret(0.0, y, LARG, y + 31.0), Acao::Nada);
            q.zona(ret(l - FOLGA, y, r + FOLGA, y + 31.0), Acao::Desliza(qual));
            y += 31.0;
        }
        y += 4.0;
        for linha in 0..3 {
            q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
            let m = y + 20.0;
            let rotulo = ret(14.0, y, 118.0, y + 40.0);
            match linha {
                0 => {
                    q.texto("Tamanho", F::T13, rotulo, AREIA, Em::Esq);
                    let mut x = 120.0;
                    for t in TAMANHOS { x = self.escolha(q, x, m, &format!("{t}%"), self.cfg.tamanho == t, Acao::Tamanho(t)) }
                }
                1 => {
                    q.texto("Formato", F::T13, rotulo, AREIA, Em::Esq);
                    let x = self.escolha(q, 120.0, m, "Presa à borda", self.cfg.notch, Acao::Formato(true));
                    self.escolha(q, x, m, "Flutuante", !self.cfg.notch, Acao::Formato(false));
                }
                _ => {
                    let l = ret(0.0, y + 1.0, LARG, y + 40.0);
                    if q.sob(&l) { q.caixa(l, REALCE, q.alfa) }
                    q.texto("Nível de água na pílula", F::T13, ret(14.0, y, 300.0, y + 40.0), AREIA, Em::Esq);
                    q.marca(ret(LARG - 54.0, y + 12.0, LARG - 38.0, y + 28.0), self.cfg.agua, false);
                    q.zona(l, Acao::AguaPilula);
                }
            }
            y += 40.0;
        }
        q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        let m = y + 24.0;
        let e = q.botao(LARG - 8.0, m, "Pronto", true, Some(Acao::Pronto));
        q.botao(e, m, "Restaurar aparência", false, Some(Acao::PadraoVisual));
    }

    fn d_mostrar(&self, q: &mut Quadro) {
        const COL: [f32; 2] = [LARG - 138.0, LARG - 46.0];
        let mut y = 8.0;
        q.texto("Mostrar", F::T12, ret(14.0, y, 200.0, y + 31.0), NEVOA, Em::Esq);
        for (c, s) in COL.iter().zip(["Em repouso", "Aberta"]) { q.texto(s, F::T12, ret(c - 46.0, y, c + 46.0, y + 31.0), NEVOA, Em::Meio) }
        for (i, it) in self.itens.iter().enumerate() {
            y += 31.0;
            let l = ret(0.0, y, LARG, y + 31.0);
            if q.sob(&l) { q.caixa(l, REALCE, q.alfa) }
            q.texto(&it.nome, F::T13, ret(14.0, y, 260.0, y + 31.0), AREIA, Em::Esq);
            for (aberta, c) in [(false, COL[0]), (true, COL[1])] {
                if !aberta && i == self.i_apps { continue }
                // Aberta, os limites têm a própria chave em Geral e ficam na aba Claude.
                if it.chave == "limites" {
                    if aberta { continue }
                    q.marca(ret(c - 8.0, y + 7.5, c + 8.0, y + 23.5), self.mostra(false, i) && self.cfg.limites, false);
                    q.zona(ret(c - 46.0, y, c + 46.0, y + 31.0), Acao::LimPilula(i));
                    continue;
                }
                let (on, trava) = (self.mostra(aberta, i), self.ultimo(aberta, i));
                let r = ret(c - 8.0, y + 7.5, c + 8.0, y + 23.5);
                q.marca(r, on, trava);
                if !trava { q.zona(ret(c - 46.0, y, c + 46.0, y + 31.0), Acao::Marca(aberta, i)) }
            }
        }
        y += 39.0;
        q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        let e = q.botao(LARG - 8.0, y + 24.0, "Pronto", true, Some(Acao::Pronto));
        q.botao(e, y + 24.0, "Restaurar padrão", false, Some(Acao::Padrao));
    }

    /// Opções de ligar e desligar, uma por linha. Devolve onde a próxima parte começa.
    fn opcoes(&self, q: &mut Quadro, mut y: f32, v: &[(&str, bool, Acao)]) -> f32 {
        for &(s, on, a) in v {
            let l = ret(0.0, y + 1.0, LARG, y + 39.0);
            if q.sob(&l) { q.caixa(l, REALCE, q.alfa) }
            q.texto(s, F::T13, ret(14.0, l.top, LARG - 62.0, l.bottom), AREIA, Em::Esq);
            q.marca(ret(LARG - 54.0, y + 12.0, LARG - 38.0, y + 28.0), on, false);
            q.zona(l, a);
            y += 39.0;
            q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        }
        y
    }

    fn d_programar(&self, q: &mut Quadro) {
        let c = &self.cfg;
        let y = self.opcoes(q, 0.0, &[("Avisos do Claude Code", self.tem_claude(), Acao::Claude), ("Manter o PC acordado enquanto o Claude trabalha", c.acordado && self.tem_claude(), Acao::Acordado),
            ("Limites de uso do Claude", c.limites, Acao::Limites), ("Avisar quando um limite passar de 80% ou renovar", c.limite_avisa && c.limites, Acao::LimAvisa), ("Serviços abertos no Windows e no WSL", c.servicos, Acao::Servicos)]);
        let e = q.botao(LARG - 8.0, y + 24.0, "Pronto", true, Some(Acao::Pronto));
        q.texto(&self.aviso, F::T12, ret(14.0, y + 1.0, e, y + 48.0), NEVOA, Em::Esq);
    }

    fn d_editor(&self, q: &mut Quadro) {
        let mut y = self.opcoes(q, 0.0, &[("Iniciar com o Windows", self.inicio, Acao::Inicio), ("Esconder ao compartilhar a tela", self.cfg.esconde, Acao::Esconde), ("Descansar abas quando a memória encher", self.cfg.abas_auto, Acao::AbasAuto),
            ("Num jogo, liberar memória e segurar avisos", self.cfg.jogo, Acao::Jogo), ("Lembrar o que deixou o PC lento", self.cfg.picos, Acao::Picos), ("Avisar quando sair versão nova", self.cfg.versoes, Acao::Versoes)]);
        let (m, quando) = (y + 20.0, self.cfg.quando_traco());
        let opcoes = [("Nunca", Traco::Nunca), ("Ao cobrir uma janela", Traco::AoCobrir), ("Sempre", Traco::Sempre)];
        let mut x = LARG - 2.0 - opcoes.iter().map(|o| q.d.larg(o.0, F::T12) + 26.0).sum::<f32>();
        q.texto("Virar linha fina", F::T13, ret(14.0, y + 2.0, x, y + 22.0), AREIA, Em::Esq);
        q.texto("Shift 2 vezes com a ilha aberta", F::T12, ret(14.0, y + 19.0, x, y + 37.0), NEVOA, Em::Esq);
        for (s, t) in opcoes { x = self.escolha(q, x, m, s, quando == t, Acao::Traco(t)) }
        y += 39.0;
        q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        for (id, nome, a) in [(ABRIR, "Abrir e fechar a ilha", self.cfg.abrir), (MIC, "Silenciar o microfone", self.cfg.mic), (LIBERA, "Liberar memória", self.cfg.libera)] {
            let m = y + 20.0;
            let s = if self.grava == Some(id) { "Aperte as teclas…".into() } else { a.map_or("Nenhum".into(), |a| a.nome()) };
            let e = q.botao(LARG - 8.0, m, &s, self.grava == Some(id), Some(Acao::Grava(id)));
            q.texto(nome, F::T13, ret(14.0, y + 1.0, 200.0, y + 39.0), AREIA, Em::Esq);
            if self.atalho_ruim[id as usize - 1] { q.texto("em uso por outro app", F::T12, ret(160.0, y + 1.0, e, y + 39.0), ROSA, Em::Dir) }
            y += 39.0;
            q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        }
        let m = y + 20.0;
        q.botao(LARG - 8.0, m, "Instalar extensão", false, Some(Acao::Guia));
        q.texto("Volume por aba do navegador", F::T13, ret(14.0, y + 1.0, 300.0, y + 39.0), AREIA, Em::Esq);
        y += 39.0;
        q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        let m = y + 20.0;
        // Com uma placa falhando, reiniciar o vídeo pode derrubar o PC.
        let falhou = crate::monitor::falhou().is_some();
        if self.conf_video && !falhou {
            let e = q.botao(LARG - 8.0, m, "Reiniciar", true, Some(Acao::VideoSim));
            let e = q.botao(e, m, "Cancelar", false, Some(Acao::VideoNao));
            q.texto("As telas piscam por uns segundos", F::T13, ret(14.0, y + 1.0, e, y + 39.0), AREIA, Em::Esq);
        } else {
            let e = if falhou { LARG - 8.0 } else { q.botao(LARG - 8.0, m, "Reiniciar o vídeo", false, Some(Acao::Video)) };
            let e = q.botao(e, m, "Procurar telas", false, Some(Acao::Telas));
            q.texto("Monitor sem imagem", F::T13, ret(14.0, y + 1.0, e, y + 39.0), AREIA, Em::Esq);
        }
        y += 39.0;
        q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        let m = y + 20.0;
        let fora = self.cfg.pos.is_some();
        let e = q.botao(LARG - 8.0, m, "Restaurar posição", false, fora.then_some(Acao::Volta));
        q.texto(if fora { "Ilha fora do lugar original" } else { "Arraste a ilha para mudar de lugar" }, F::T13, ret(14.0, y + 1.0, e, y + 39.0), AREIA, Em::Esq);
        y += 39.0;
        q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        let m = y + 20.0;
        let (s, a) = match &self.versao { Versao::Nova(n) => (format!("Atualizar para {}", n.versao), Some(Acao::Atualiza)), Versao::Baixando(_) => ("Atualizando…".into(), None), Versao::Procurando => ("Procurando…".into(), None), _ => ("Procurar versão nova".into(), Some(Acao::Procura)) };
        // Um aviso comprido fica com a linha toda pelos segundos em que aparece.
        let e = if q.d.larg(&self.aviso, F::T13) > LARG - 8.0 - q.d.larg(&s, F::T12) - 43.0 { LARG - 14.0 } else { q.botao(LARG - 8.0, m, &s, matches!(self.versao, Versao::Nova(_)), a) };
        // Avisos rápidos das opções acima também aparecem aqui, a única linha com espaço sobrando.
        q.texto(&if self.aviso.is_empty() { format!("Versão {}", crate::atualiza::VERSAO) } else { self.aviso.clone() }, F::T13, ret(14.0, y + 1.0, e, y + 39.0), AREIA, Em::Esq);
        y += 39.0;
        q.caixa(ret(0.0, y, LARG, y + 1.0), LINHA, 1.0);
        let m = y + 24.0;
        q.botao(LARG - 8.0, m, "Pronto", true, Some(Acao::Pronto));
        q.botao(14.0 + q.d.larg("Fechar o app", F::T12) + 21.0, m, "Fechar o app", false, Some(Acao::Sair));
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn a_linha_da_tela_ligada_cabe() {
        let d = Desenho::novo(1.0).unwrap();
        let botao = |s: &str| d.larg(s, F::T12) + 21.0 + 8.0;
        assert!(d.larg("Até 23:40. Na bateria, o Windows pode apagar antes", F::T12) <= LARG - 28.0 - botao("Parar"));
        assert!(d.larg("Carregue a bateria para manter a tela ligada", F::T12) <= LARG - 28.0 - botao("1 h") - botao("2 h") - botao("4 h"));
    }
    /// Mede com as fontes deste PC, sem abrir janela. Não roda sozinho.
    #[test]
    #[ignore]
    fn textos_da_placa_cabem() {
        let d = Desenho::novo(1.0).unwrap();
        let s = "RTX 5070 Ti falhou: salve tudo e reinicie com ela ligada";
        println!("LARGURA {} de {}; botão {}", d.larg(s, F::T13), LARG - 28.0, d.larg("Procurar versão nova", F::T12) + 21.0);
        println!("AVISO {}", d.larg("RTX 5070 Ti está falhando", F::N15) + d.larg("Salve tudo e reinicie. Não mexa no cabo", F::T13) + 48.0 + d.larg("Ok", F::T13) + 34.0);
        assert!(d.larg(s, F::T13) <= LARG - 28.0);
    }

    /// Mede as linhas do disco e do WSL com as fontes deste PC. Não roda sozinho.
    #[test]
    #[ignore]
    fn textos_do_disco_cabem() {
        let d = Desenho::novo(1.0).unwrap();
        let botoes = |v: &[&str]| LARG - 8.0 - 14.0 - v.iter().map(|s| d.larg(s, F::T12) + 29.0).sum::<f32>();
        let mut ok = true;
        for (s, f, cabe) in [
            ("Apagar até 77 GB de sobra do Docker?", F::T13, botoes(&["Apagar", "Cancelar"])), ("Imagens, bancos e volumes ficam. O C: não sobe agora", F::T12, botoes(&["Apagar", "Cancelar"]) + 6.0),
            ("Disco C: 81 GB livres de 920", F::T13, botoes(&["Ver o que ocupa"])), ("O WSL ocupa 271 GB", F::T12, botoes(&["Ver o que ocupa"])), ("Medindo a sobra do Docker…", F::T13, botoes(&["Aguarde"])),
            ("77 GB de sobra apagados. O WSL reusa antes de crescer", F::T12, botoes(&["Ver picos"])),
            ("Ubuntu, 3,8 GB de memória, restam 120 GB no C:", F::T12, botoes(&["Parar", "Liberar cache"]).min(296.0)), ("Ubuntu, sem usar memória, restam 120 GB no C:", F::T12, 296.0),
            ("12 conversas do Claude e 10 serviços vão cair", F::T12, 296.0), ("12 conversas do Claude vão parar no meio", F::T12, 296.0),
        ] { println!("{:.0} de {cabe:.0}: {s}", d.larg(s, f)); ok &= d.larg(s, f) <= cabe }
        assert!(ok);
    }
}
