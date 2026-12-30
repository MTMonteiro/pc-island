//! Leitura do sistema. O algoritmo de `agrega` é o mesmo da versão em Blood:
//! tabela aberta de 1024 posições com FNV-1a sobre os bytes UTF-16 do nome.
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: u32, buf: *mut u8, len: u32, ret: *mut u32) -> i32;
}

#[derive(Clone, Copy, Default)]
pub struct App { pub hash: u64, pub off: usize, pub len: usize, pub mem: u64, pub n: u32 }

pub struct Scan { pub buf: Vec<u8>, pub used: usize, tab: Vec<App>, pub top: [App; 5], pub procs: u32 }

impl Scan {
    pub fn new() -> Self { Scan { buf: Vec::new(), used: 0, tab: Vec::new(), top: Default::default(), procs: 0 } }

    pub fn captura(&mut self) -> bool {
        if self.buf.is_empty() { self.buf = vec![0; 1 << 20]; self.tab = vec![App::default(); 1024]; }
        loop {
            let mut ret = 0u32;
            let st = unsafe { NtQuerySystemInformation(5, self.buf.as_mut_ptr(), self.buf.len() as u32, &mut ret) };
            if st as u32 == 0xC0000004 { let n = self.buf.len() * 2; self.buf.resize(n, 0); continue; }
            self.used = ret as usize;
            return st >= 0;
        }
    }

    pub fn agrega(&mut self) {
        let b = &self.buf[..self.used];
        let base = self.buf.as_ptr() as u64;
        let u16_ = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
        let u32_ = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let u64_ = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        self.tab.fill(App::default());
        self.procs = 0;
        let mut o = 0usize;
        loop {
            let len = u16_(o + 56) as usize;
            if len > 0 {
                let off = (u64_(o + 64) - base) as usize;
                let mut h = 0xcbf29ce484222325u64;
                for &c in &b[off..off + len] { h = (h ^ c as u64).wrapping_mul(0x100000001b3); }
                let mut i = (h & 1023) as usize;
                while self.tab[i].n != 0 && self.tab[i].hash != h { i = (i + 1) & 1023; }
                let e = &mut self.tab[i];
                if e.n == 0 { e.hash = h; e.off = off; e.len = len; }
                e.mem += u64_(o + 8);
                e.n += 1;
                self.procs += 1;
            }
            let next = u32_(o) as usize;
            if next == 0 { break; }
            o += next;
        }
        self.top = Default::default();
        for e in &self.tab {
            if e.mem <= self.top[4].mem { continue; }
            let mut k = 4;
            while k > 0 && self.top[k - 1].mem < e.mem { self.top[k] = self.top[k - 1]; k -= 1; }
            self.top[k] = *e;
        }
    }

    pub fn nome(&self, a: &App) -> String {
        let w: Vec<u16> = self.buf[a.off..a.off + a.len].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&w)
    }

    /// Devolve a memória ao fechar a ilha.
    pub fn solta(&mut self) { self.buf = Vec::new(); self.tab = Vec::new(); self.used = 0; }
}

#[derive(Default)]
pub struct Totais { idle: u64, total: u64, pub cpu: u32, pub mem: u32, pub usado: f32, pub cheio: f32 }

impl Totais {
    pub fn le(&mut self) {
        let (mut i, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        let f = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
        unsafe {
            let _ = GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u));
            let (idle, total) = (f(i), f(k) + f(u));
            let (di, dt) = (idle - self.idle, total - self.total);
            if self.total != 0 && dt > 0 { self.cpu = ((dt.saturating_sub(di)) * 100 / dt) as u32; }
            self.idle = idle; self.total = total;
            let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
            let _ = GlobalMemoryStatusEx(&mut m);
            self.mem = m.dwMemoryLoad;
            self.cheio = m.ullTotalPhys as f32 / 1073741824.0;
            self.usado = (m.ullTotalPhys - m.ullAvailPhys) as f32 / 1073741824.0;
        }
    }
}
