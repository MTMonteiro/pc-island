//! Leituras baratas, feitas o tempo todo: totais de CPU e memória e uso de cada GPU.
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

pub fn gpus() -> Vec<Gpu> {
    let mut v: Vec<Gpu> = Vec::new();
    let Ok(f) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return v };
    let mut i = 0;
    while let Ok(a) = unsafe { f.EnumAdapters1(i) } {
        i += 1;
        let Ok(d) = (unsafe { a.GetDesc1() }) else { continue };
        if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 { continue }
        let fim = d.Description.iter().position(|&c| c == 0).unwrap_or(d.Description.len());
        let (nome, mut curto) = nome_curto(&String::from_utf16_lossy(&d.Description[..fim]));
        if v.iter().any(|g| g.nome == nome) || v.len() == 2 { continue }
        if v.iter().any(|g| g.curto == curto) { curto = "GPU".into() }
        let Some(r) = consulta(d.AdapterLuid, D3DKMT_QUERYSTATISTICS_ADAPTER, 0) else { continue };
        let (nos, segmentos) = unsafe { (r.AdapterInformation.NodeCount, r.AdapterInformation.NbSegments) };
        v.push(Gpu { nome, curto, dedicada: d.DedicatedVideoMemory as f32 / GB, uso: 0.0, vram: 0.0, luid: d.AdapterLuid, nos: vec![0; nos as usize], segmentos, antes: 0, vez: 0 });
    }
    // A GPU dedicada fica por último, depois da integrada.
    v.sort_by(|a, b| a.dedicada.total_cmp(&b.dedicada));
    v
}

impl Gpu {
    /// Uso é o motor mais ocupado da placa, como no Gerenciador de Tarefas.
    pub fn le(&mut self) {
        let agora = unsafe { GetTickCount64() };
        let dt = (agora - self.antes) as f32 * 10_000.0; // em unidades de 100 ns
        let mut maior = 0i64;
        // Uma placa tem dezenas de motores e quase todos nunca trabalham: esses só são revistos de vez em quando.
        let todos = self.vez % 15 == 0;
        self.vez = self.vez.wrapping_add(1);
        for (i, antes) in self.nos.iter_mut().enumerate() {
            if *antes == 0 && !todos { continue }
            let Some(r) = consulta(self.luid, D3DKMT_QUERYSTATISTICS_NODE, i as u32) else { continue };
            let t = unsafe { r.NodeInformation.GlobalInformation.RunningTime };
            if *antes != 0 { maior = maior.max(t - *antes) }
            *antes = t;
        }
        self.uso = if self.antes != 0 && dt > 0.0 { (maior as f32 * 100.0 / dt).clamp(0.0, 100.0) } else { 0.0 };
        self.antes = agora;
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
