//! Leituras baratas, feitas o tempo todo: totais de CPU e memória e uso de cada GPU.
use crate::{Item, HIST};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::{FILETIME, LUID};
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

pub const GB: f32 = 1073741824.0;

#[derive(Default)]
pub struct Totais { idle: u64, total: u64, pub cpu: f32, pub mem: f32, pub usado: f32, pub cheio: f32 }

impl Totais {
    pub fn le(&mut self) {
        let (mut i, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        let f = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
        unsafe {
            if GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)).is_ok() {
                let (idle, total) = (f(i), f(k) + f(u)); // o tempo de kernel já inclui o ocioso
                let dt = total.saturating_sub(self.total);
                if self.total != 0 && dt > 0 {
                    self.cpu = dt.saturating_sub(idle.saturating_sub(self.idle)) as f32 * 100.0 / dt as f32;
                }
                self.idle = idle;
                self.total = total;
            }
            let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
            if GlobalMemoryStatusEx(&mut m).is_ok() {
                self.cheio = m.ullTotalPhys as f32 / GB;
                self.usado = (m.ullTotalPhys - m.ullAvailPhys) as f32 / GB;
                self.mem = self.usado * 100.0 / self.cheio;
            }
        }
    }
}

pub struct Gpu {
    pub nome: String,
    pub curto: String,
    pub dedicada: f32,
    pub uso: f32,
    pub vram: f32,
    pub luid: LUID,
    /// Respondeu na última leitura? A que não responde some da ilha, em vez de mostrar 0%.
    pub viva: bool,
    nos: Vec<i64>,
    segmentos: u32,
    antes: u64,
    vez: u32,
}

fn consulta(luid: LUID, tipo: D3DKMT_QUERYSTATISTICS_TYPE, id: u32) -> Option<D3DKMT_QUERYSTATISTICS_RESULT> {
    let mut q = D3DKMT_QUERYSTATISTICS { Type: tipo, AdapterLuid: luid, ..Default::default() };
    q.Anonymous.QueryNode = D3DKMT_QUERYSTATISTICS_QUERY_NODE { NodeId: id };
    // A API escreve o resultado na mesma estrutura, apesar de declarada `const`.
    let st = unsafe { D3DKMTQueryStatistics(&raw mut q as *const _) };
    (st.0 >= 0).then_some(q.QueryResult)
}

/// "NVIDIA GeForce RTX 5070 Ti Laptop GPU" vira ("RTX 5070 Ti", "RTX").
pub fn nome_curto(s: &str) -> (String, String) {
    let limpo = s.replace("(R)", "").replace("(TM)", "");
    let p: Vec<&str> = limpo.split_whitespace().filter(|w| !["NVIDIA", "GeForce", "AMD", "Laptop", "GPU", "Graphics"].contains(w)).collect();
    let curto = p.iter().find(|w| ["RTX", "GTX", "Arc", "RX", "Radeon", "Iris", "UHD"].contains(w)).copied().unwrap_or("GPU");
    (if p.is_empty() { "GPU".into() } else { p.join(" ") }, curto.into())
}

/// `None` se o Windows não respondeu, o que não quer dizer que não haja placa. Com um driver doente isto pode demorar:
/// depois que a ilha abriu, só fora da interface.
pub fn gpus() -> Option<Vec<Gpu>> {
    let mut v: Vec<Gpu> = Vec::new();
    let f = unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }.ok()?;
    let mut i = 0;
    while let Ok(a) = unsafe { f.EnumAdapters1(i) } {
        i += 1;
        let Ok(d) = (unsafe { a.GetDesc1() }) else { continue };
        if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 { continue }
        let fim = d.Description.iter().position(|&c| c == 0).unwrap_or(d.Description.len());
        let (nome, curto) = nome_curto(&String::from_utf16_lossy(&d.Description[..fim]));
        if v.iter().any(|g| g.nome == nome) || v.len() == 2 { continue }
        let Some(r) = consulta(d.AdapterLuid, D3DKMT_QUERYSTATISTICS_ADAPTER, 0) else { continue };
        let (nos, segmentos) = unsafe { (r.AdapterInformation.NodeCount, r.AdapterInformation.NbSegments) };
        v.push(Gpu { nome, curto, dedicada: d.DedicatedVideoMemory as f32 / GB, uso: 0.0, vram: 0.0, luid: d.AdapterLuid, viva: true, nos: vec![0; nos as usize], segmentos, antes: 0, vez: 0 });
    }
    arruma(&mut v);
    Some(v)
}

/// A GPU dedicada fica por último, depois da integrada. Duas não podem ter o mesmo nome curto, que é a chave delas: quem
/// muda de nome é a mais forte, e não a que o Windows disse depois, porque a ordem dele muda com a tela principal.
fn arruma(v: &mut [Gpu]) {
    v.sort_by(|a, b| a.dedicada.total_cmp(&b.dedicada).then_with(|| a.nome.cmp(&b.nome)));
    for i in 1..v.len() {
        let (antes, resto) = v.split_at_mut(i);
        let usado = |c: &str| antes.iter().any(|g| g.curto == c);
        let mut n = 1;
        while usado(&resto[0].curto) { resto[0].curto = if n == 1 { "GPU".into() } else { format!("GPU {n}") }; n += 1 }
    }
}

/// Os itens que a ilha pode mostrar neste PC, e onde termina o que tem gráfico: CPU, memória e as placas.
pub fn itens(gpus: &[Gpu], wsl: bool, bateria: bool) -> (Vec<Item>, usize) {
    let item = |c: &str, n: &str, k: &str| Item { chave: c.into(), nome: n.into(), curto: k.into() };
    let mut v = vec![item("cpu", "CPU", "CPU"), item("mem", "Memória", "Mem")];
    v.extend(gpus.iter().map(|g| item(&g.chave(), &g.nome, &g.curto)));
    let i_apps = v.len();
    v.push(item("apps", "Apps mais pesados", ""));
    if wsl { v.push(item("wsl", "WSL", "WSL")) }
    v.extend([item("midia", "Música tocando", ""), item("uso", "Microfone e câmera em uso", ""), item("rede", "Internet", "")]);
    if bateria { v.push(item("bateria", "Bateria", "")) }
    v.push(item("limites", "Limites do Claude", "Claude"));
    (v, i_apps)
}

/// Uma placa que saiu e voltou é a mesma, mas com outro número (LUID), e pelo antigo ela não responde mais.
pub fn mudou(a: &[Gpu], b: &[Gpu]) -> bool { a.len() != b.len() || a.iter().zip(b).any(|(a, b)| a.nome != b.nome || a.luid != b.luid) }

/// Troca as placas pelas de agora. A que continua leva o histórico; o recurso escolhido vai junto com a dele, ou vira a
/// memória se a placa saiu. Devolve o histórico e o recurso, que são guardados pela posição.
pub fn troca(gpus: &mut Vec<Gpu>, novas: Vec<Gpu>, mut hist: Vec<VecDeque<f32>>, rec: usize) -> (Vec<VecDeque<f32>>, usize) {
    let mut antes: Vec<Option<Gpu>> = std::mem::take(gpus).into_iter().map(Some).collect();
    let mut fim: Vec<VecDeque<f32>> = (0..2).map(|i| hist.get_mut(i).map(std::mem::take).unwrap_or_default()).collect();
    let mut novo_rec = if rec < 2 { rec } else { 1 };
    for n in novas {
        let p = antes.iter().position(|a| a.as_ref().is_some_and(|a| a.nome == n.nome));
        fim.push(p.and_then(|p| hist.get_mut(p + 2)).map_or_else(|| VecDeque::with_capacity(HIST), std::mem::take));
        if p.is_some_and(|p| p + 2 == rec) { novo_rec = gpus.len() + 2 }
        // Com o mesmo número, segue a de antes: ela já tem a leitura anterior, de que o uso depende. O nome curto é o de
        // agora, senão poderia repetir o de uma que chegou.
        gpus.push(match p.and_then(|p| antes[p].take()) { Some(a) if a.luid == n.luid => Gpu { curto: n.curto, ..a }, _ => n });
    }
    (fim, novo_rec)
}

/// Quando procurar as placas de novo, e as que chegaram com a ilha aberta e esperam ela fechar.
#[derive(Default)]
pub struct Ronda { marcada: bool, lendo: bool, ultima: Option<Instant>, pub novas: Option<Vec<Gpu>> }
impl Ronda {
    /// O driver leva uns segundos para ficar pronto depois que o Windows avisa que algo entrou ou saiu.
    pub const ESPERA: u32 = 5000;
    /// O Windows avisou de uma mudança: a espera recomeça.
    pub fn mexeu(&mut self) { self.marcada = true }
    /// Uma placa não respondeu. Diz se é para marcar uma leitura: se ela continuar assim, só de 30 em 30 s.
    pub fn falhou(&mut self, agora: Instant) -> bool {
        if self.marcada || self.lendo || self.ultima.is_some_and(|t| agora.duration_since(t) < Duration::from_secs(30)) { return false }
        self.marcada = true;
        true
    }
    /// Pode ler agora? Não, se a leitura anterior ainda está presa no driver.
    pub fn comeca(&mut self, agora: Instant) -> bool {
        if self.lendo { return false }
        (self.marcada, self.lendo, self.ultima) = (false, true, Some(agora));
        true
    }
    pub fn chegou(&mut self, v: Option<Vec<Gpu>>) { self.lendo = false; if v.is_some() { self.novas = v } }
}

impl Gpu {
    pub fn chave(&self) -> String { format!("gpu:{}", self.curto) }

    /// Uso é o motor mais ocupado da placa, como no Gerenciador de Tarefas. Devolve se ela respondeu.
    pub fn le(&mut self) -> bool {
        let agora = unsafe { GetTickCount64() };
        let dt = (agora - self.antes) as f32 * 10_000.0; // em unidades de 100 ns
        let mut maior = 0i64;
        // Uma placa tem dezenas de motores e quase todos nunca trabalham: esses só são revistos de vez em quando.
        let todos = self.vez % 15 == 0;
        self.vez = self.vez.wrapping_add(1);
        let (mut pediu, mut veio) = (false, false);
        for (i, antes) in self.nos.iter_mut().enumerate() {
            if *antes == 0 && !todos { continue }
            pediu = true;
            let Some(r) = consulta(self.luid, D3DKMT_QUERYSTATISTICS_NODE, i as u32) else { continue };
            veio = true;
            let t = unsafe { r.NodeInformation.GlobalInformation.RunningTime };
            if *antes != 0 { maior = maior.max(t - *antes) }
            *antes = t;
        }
        self.uso = if self.antes != 0 && dt > 0.0 { (maior as f32 * 100.0 / dt).clamp(0.0, 100.0) } else { 0.0 };
        self.antes = agora;
        // Quando nenhum motor é revisto, não há resposta nova: vale a última.
        if pediu { self.viva = veio }
        self.viva
    }

    /// Memória de vídeo em uso: a própria da placa, ou a compartilhada numa GPU integrada.
    pub fn le_vram(&mut self) {
        let mut b = 0u64;
        for i in 0..self.segmentos {
            let Some(r) = consulta(self.luid, D3DKMT_QUERYSTATISTICS_SEGMENT, i) else { continue };
            let s = unsafe { r.SegmentInformation };
            if (s.Aperture == 0) == self.tem_vram() { b += s.BytesResident }
        }
        self.vram = b as f32 / GB;
    }

    pub fn tem_vram(&self) -> bool { self.dedicada > 1.0 }
}

#[cfg(test)]
mod testes {
    use super::*;
    fn g(nome: &str, luid: u32, dedicada: f32) -> Gpu {
        let (nome, curto) = nome_curto(nome);
        Gpu { nome, curto, dedicada, uso: 0.0, vram: 0.0, luid: LUID { LowPart: luid, HighPart: 0 }, viva: true, nos: Vec::new(), segmentos: 0, antes: 0, vez: 0 }
    }
    fn arc() -> Gpu { g("Intel(R) Arc(TM) B390 GPU", 1, 0.1) }
    fn rtx(luid: u32) -> Gpu { g("NVIDIA GeForce RTX 5070 Ti", luid, 16.0) }
    /// Um histórico por item, com o número dele dentro.
    fn hist(n: usize) -> Vec<VecDeque<f32>> { (0..n).map(|i| VecDeque::from([i as f32])).collect() }
    fn valores(h: &[VecDeque<f32>]) -> Vec<Option<f32>> { h.iter().map(|h| h.front().copied()).collect() }

    #[test]
    fn itens_com_zero_uma_e_duas_placas() {
        let chaves = |g: &[Gpu], w, b| { let (v, n) = itens(g, w, b); (v.into_iter().map(|i| i.chave).collect::<Vec<_>>().join(","), n) };
        assert_eq!(chaves(&[], false, false), ("cpu,mem,apps,midia,uso,rede,limites".into(), 2));
        assert_eq!(chaves(&[arc()], true, false), ("cpu,mem,gpu:Arc,apps,wsl,midia,uso,rede,limites".into(), 3));
        assert_eq!(chaves(&[arc(), rtx(2)], true, true), ("cpu,mem,gpu:Arc,gpu:RTX,apps,wsl,midia,uso,rede,bateria,limites".into(), 4));
    }

    #[test]
    fn mesma_placa_com_outro_numero_guarda_historico_e_lugar() {
        let mut v = vec![arc(), rtx(2)];
        v[0].antes = 77;
        assert!(!mudou(&v, &[arc(), rtx(2)]) && mudou(&v, &[arc(), rtx(9)]));
        let (h, rec) = troca(&mut v, vec![arc(), rtx(9)], hist(4), 3);
        assert_eq!((valores(&h), rec), (vec![Some(0.0), Some(1.0), Some(2.0), Some(3.0)], 3));
        assert_eq!((v[1].luid.LowPart, v[0].antes), (9, 77), "a que não mudou segue com a leitura dela");
    }

    #[test]
    fn placa_escolhida_que_sai() {
        let mut v = vec![arc(), rtx(2)];
        assert!(mudou(&v, &[arc()]));
        let (h, rec) = troca(&mut v, vec![arc()], hist(4), 3);
        assert_eq!((valores(&h), rec, v.len()), (vec![Some(0.0), Some(1.0), Some(2.0)], 1, 1));
        // Saiu a de antes, e a escolhida mudou de posição.
        let mut v = vec![arc(), rtx(2)];
        let (h, rec) = troca(&mut v, vec![rtx(2)], hist(4), 3);
        assert_eq!((valores(&h), rec), (vec![Some(0.0), Some(1.0), Some(3.0)], 2));
        // Todas saem, e depois uma chega.
        let (h, rec) = troca(&mut v, vec![], h, rec);
        assert_eq!((h.len(), rec, v.len()), (2, 1, 0));
        let (h, rec) = troca(&mut v, vec![rtx(5)], h, rec);
        assert_eq!((valores(&h), rec, v.len()), (vec![Some(0.0), Some(1.0), None], 1, 1));
    }

    /// Duas da mesma família: cada uma com a sua chave, seja qual for a ordem em que o Windows as diz.
    #[test]
    fn duas_placas_de_mesmo_nome_curto() {
        let (fraca, forte) = (|| g("AMD Radeon 780M", 1, 0.5), || g("AMD Radeon RX 7600", 2, 8.0));
        let chaves = |v: &[Gpu]| v.iter().map(Gpu::chave).collect::<Vec<_>>();
        let le = |mut v: Vec<Gpu>| { arruma(&mut v); v };
        for novas in [le(vec![fraca(), forte()]), le(vec![forte(), fraca()])] {
            assert_eq!(chaves(&novas), ["gpu:Radeon", "gpu:GPU"]);
            assert_eq!(novas[0].luid.LowPart, 1, "a mais fraca primeiro");
        }
        // A outra chega depois, seja qual for a que já estava.
        for antes in [fraca(), forte()] {
            let mut v = le(vec![antes]);
            let (h, _) = troca(&mut v, le(vec![forte(), fraca()]), hist(3), 0);
            assert_eq!((chaves(&v), h.len()), (vec!["gpu:Radeon".to_string(), "gpu:GPU".into()], 4));
            // Desmarcar uma não mexe na outra.
            let (it, _) = itens(&v, false, false);
            let l: Vec<String> = ["cpu", "gpu:Radeon", "gpu:GPU"].map(String::from).into();
            assert_eq!(crate::config::marca(&l, &it, 2, false), ["cpu", "gpu:GPU"]);
        }
        assert_eq!(chaves(&le(vec![forte(), fraca(), forte()])), ["gpu:Radeon", "gpu:GPU", "gpu:GPU 2"]);
        // Com a mesma memória, a ordem também não depende do Windows.
        let (a, b) = (|| g("Intel(R) Arc(TM) A", 1, 0.1), || g("Intel(R) Arc(TM) B", 2, 0.1));
        assert!(!mudou(&le(vec![a(), b()]), &le(vec![b(), a()])));
    }

    /// O recurso escolhido sempre aponta para algo que existe, venha o que vier.
    #[test]
    fn o_escolhido_nunca_aponta_para_fora() {
        let caso = |n: usize| match n { 0 => vec![], 1 => vec![arc()], 2 => vec![rtx(2)], 3 => vec![rtx(7)], _ => vec![arc(), rtx(7)] };
        for a in 0..5 { for b in 0..5 { for rec in 0..caso(a).len() + 2 {
            let mut v = caso(a);
            let (h, rec) = troca(&mut v, caso(b), hist(caso(a).len() + 2), rec);
            assert!(rec < v.len() + 2 && h.len() == v.len() + 2 && !mudou(&v, &caso(b)), "{a} {b}");
            assert_eq!(h.len(), itens(&v, false, false).1);
        } } }
    }

    #[test]
    fn quando_procurar_de_novo() {
        let (mut r, t) = (Ronda::default(), Instant::now());
        let s = |n| t + Duration::from_secs(n);
        assert!(r.falhou(t) && !r.falhou(t), "uma marcada basta");
        assert!(r.comeca(s(5)) && !r.comeca(s(6)) && !r.falhou(s(6)), "a anterior ainda não voltou");
        r.chegou(Some(vec![arc()]));
        assert!(r.novas.is_some() && !r.falhou(s(34)) && r.falhou(s(35)));
        // O aviso do Windows vale a qualquer hora, e uma leitura que falhou não apaga a que esperava.
        r.mexeu();
        assert!(r.comeca(s(36)));
        r.chegou(None);
        assert!(r.novas.is_some());
    }

    /// Só lê: as placas de agora respondem, e um número que não existe não. Não roda sozinho.
    #[test]
    #[ignore]
    fn placas_deste_pc() {
        let t = Instant::now();
        let mut v = gpus().unwrap();
        println!("{} placas em {:?}", v.len(), t.elapsed());
        for g in &mut v { let ok = g.le(); println!("{} {} {:.1} GB responde={ok}", g.chave(), g.nome, g.dedicada); assert!(ok) }
        let g = v.last_mut().unwrap();
        g.luid.LowPart ^= 0x00f0_0000;
        g.vez = 0;
        assert!(!g.le() && !g.viva);
    }
}
