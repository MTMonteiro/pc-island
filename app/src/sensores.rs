//! Microfone e câmera em uso, velocidade da rede e bateria. Só leitura: nada aqui abre um dispositivo.
use crate::processos::nome_do_app;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::{IfOperStatusUp, NET_LUID_LH};
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

// ---------------------------------------------------------------- microfone e câmera

/// Qual app está usando o microfone e a câmera agora (nome amigável).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Uso { pub mic: Option<String>, pub camera: Option<String> }

/// De quanto em quanto tempo olha quem está gravando.
const RITMO: Duration = Duration::from_millis(2500);

/// Chama `avisa` uma vez no começo e depois a cada mudança, sempre na thread própria.
///
/// O Windows também anota esses usos no registro (ConsentStore), mas a partir do 26H2 parou de atualizá-lo e guarda num
/// banco fechado. Por isso a pergunta vai direto a quem sabe: o sistema de som e o monitor de câmeras.
pub fn vigia_uso(avisa: impl Fn(Uso) + Send + 'static) {
    let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(move || {
        unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
        let (tx, rx) = channel();
        // A câmera avisa sozinha; enquanto `_camera` existir, os avisos continuam.
        let _camera = unsafe { vigia_camera(tx.clone()) };
        let mut mic = Microfones::default();
        let (mut uso, mut antes) = (Uso::default(), None);
        loop {
            uso.mic = unsafe { mic.quem_grava() };
            if antes.as_ref() != Some(&uso) { avisa(uso.clone()); antes = Some(uso.clone()) }
            match rx.recv_timeout(RITMO) { Ok(c) => uso.camera = c, Err(RecvTimeoutError::Timeout) => {} Err(_) => return }
        }
    });
}

/// Guarda os objetos entre uma olhada e outra: criá-los é o que custa.
#[derive(Default)]
struct Microfones { en: Option<IMMDeviceEnumerator>, sessoes: Vec<IAudioSessionManager2>, vez: u32, ultimo: Option<(u32, String)> }

impl Microfones {
    unsafe fn quem_grava(&mut self) -> Option<String> {
        // Microfones são ligados e desligados: refaz a lista de vez em quando.
        if self.vez % 8 == 0 { self.sessoes = self.abre().unwrap_or_default() }
        self.vez = self.vez.wrapping_add(1);
        let pid = self.sessoes.iter().find_map(|g| {
            let e = g.GetSessionEnumerator().ok()?;
            (0..e.GetCount().ok()?).find_map(|i| {
                let c: IAudioSessionControl2 = e.GetSession(i).ok()?.cast().ok()?;
                (c.GetState().ok()? == AudioSessionStateActive).then(|| c.GetProcessId().ok())?.filter(|&p| p != 0 && p != std::process::id())
            })
        });
        let Some(pid) = pid else { self.ultimo = None; return None };
        if self.ultimo.as_ref().is_none_or(|u| u.0 != pid) { self.ultimo = Some((pid, nome(pid))) }
        self.ultimo.as_ref().map(|u| u.1.clone())
    }

    unsafe fn abre(&mut self) -> Result<Vec<IAudioSessionManager2>> {
        if self.en.is_none() { self.en = Some(CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?) }
        let Some(en) = &self.en else { return Ok(Vec::new()) };
        let c = en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        Ok((0..c.GetCount()?).filter_map(|i| c.Item(i).ok()?.Activate(CLSCTX_ALL, None).ok()).collect())
    }
}

fn nome(pid: u32) -> String { nome_do_app(pid).map(|n| limpa(&n)).filter(|n| !n.is_empty()).unwrap_or_else(|| "um app".into()) }

#[implement(IMFSensorActivitiesReportCallback)]
struct Camera(Sender<Option<String>>);
impl IMFSensorActivitiesReportCallback_Impl for Camera_Impl {
    fn OnActivitiesReport(&self, r: Ref<IMFSensorActivitiesReport>) -> Result<()> {
        let r = r.ok()?;
        let dono = unsafe {
            (0..r.GetCount()?).filter_map(|i| r.GetActivityReport(i).ok()).find_map(|c| {
                (0..c.GetProcessCount().ok()?).filter_map(|j| c.GetProcessActivity(j).ok()).find(|p| p.GetStreamingState().is_ok_and(|s| s.as_bool()))?.GetProcessId().ok()
            })
        };
        let _ = self.0.send(dono.map(nome));
        Ok(())
    }
}

/// Carrega a função só se existir: nas edições N do Windows ela falta, e ligada direto a ilha nem abriria.
unsafe fn vigia_camera(tx: Sender<Option<String>>) -> Option<IMFSensorActivityMonitor> {
    type Cria = unsafe extern "system" fn(*mut std::ffi::c_void, *mut *mut std::ffi::c_void) -> HRESULT;
    type Inicia = unsafe extern "system" fn(u32, u32) -> HRESULT;
    let abre = |n| LoadLibraryExW(n, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok();
    let dll = abre(w!("mfsensorgroup.dll"))?;
    // O monitor recusa (MF_E_PLATFORM_NOT_INITIALIZED) sem a plataforma de mídia ligada; esta é a forma leve dela.
    let inicia: Inicia = std::mem::transmute(GetProcAddress(abre(w!("mfplat.dll"))?, s!("MFStartup"))?);
    inicia(MF_VERSION, MFSTARTUP_LITE).ok().ok()?;
    let cria: Cria = std::mem::transmute(GetProcAddress(dll, s!("MFCreateSensorActivityMonitor"))?);
    let aviso: IMFSensorActivitiesReportCallback = Camera(tx).into();
    let mut p = std::ptr::null_mut();
    cria(aviso.as_raw(), &mut p).ok().ok()?;
    let m = IMFSensorActivityMonitor::from_raw(p);
    m.Start().ok()?;
    Some(m)
}

/// Tira marcas registradas e o ".exe", que alguns programas repetem na descrição.
fn limpa(s: &str) -> String {
    let s = ["(R)", "(TM)", "®", "™"].iter().fold(s.to_string(), |s, m| s.replace(m, ""));
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    match s.char_indices().rev().nth(3) { Some((i, _)) if i > 0 && s[i..].eq_ignore_ascii_case(".exe") => s[..i].to_string(), _ => s }
}

// ---------------------------------------------------------------- rede

#[derive(Clone, Copy, PartialEq, Debug)]
struct Placa { luid: u64, desce: u64, sobe: u64 }

/// Velocidade da rede, somando as placas físicas ligadas.
#[derive(Default)]
pub struct Rede { luids: Vec<u64>, antes: Vec<Placa>, quando: Option<Instant>, ultima: (f32, f32), vez: u32 }

impl Rede {
    /// Bytes por segundo (descida, subida) desde a chamada anterior; a primeira devolve zero.
    pub fn le(&mut self) -> (f32, f32) {
        let dt = self.quando.map_or(0.0, |q| q.elapsed().as_secs_f32());
        // Duas chamadas coladas dariam um pico falso.
        if self.quando.is_some() && dt < 0.1 { return self.ultima }
        // Descobrir as placas custa bem mais que ler os contadores de uma: só de vez em quando, ou se alguma sumiu.
        if self.vez % 5 == 0 || self.luids.len() != self.antes.len() || self.luids.is_empty() {
            if let Some(l) = placas() { self.luids = l }
        }
        self.vez = self.vez.wrapping_add(1);
        let agora: Vec<Placa> = self.luids.iter().filter_map(|&l| contadores(l)).collect();
        self.ultima = taxa(&self.antes, &agora, dt);
        self.antes = agora;
        self.quando = Some(Instant::now());
        self.ultima
    }
}

/// Placa nova ou contador que voltou para trás (a placa reiniciou) não contam nesta leitura, só a partir da próxima.
fn taxa(antes: &[Placa], agora: &[Placa], dt: f32) -> (f32, f32) {
    if dt <= 0.0 { return (0.0, 0.0) }
    let (d, s) = agora.iter().filter_map(|n| {
        let a = antes.iter().find(|a| a.luid == n.luid)?;
        Some((n.desce.checked_sub(a.desce)?, n.sobe.checked_sub(a.sobe)?))
    }).fold((0u64, 0u64), |t, x| (t.0.saturating_add(x.0), t.1.saturating_add(x.1)));
    (d as f32 / dt, s as f32 / dt)
}

/// Placa de verdade: fora o WSL, Hyper-V, VPN e os filtros, que repetem o tráfego da placa por onde passam. O asterisco no
/// nome é do próprio Windows, nas conexões que ele esconde: o ponto de acesso móvel repete o que já passou no Wi-Fi.
fn fisica(bits: u8, tipo: u32, nome: &[u16]) -> bool {
    const HARDWARE: u8 = 1;
    const FILTRO: u8 = 2;
    let nome = nome.split(|&c| c == 0).next().unwrap_or_default();
    bits & (HARDWARE | FILTRO) == HARDWARE && tipo != IF_TYPE_SOFTWARE_LOOPBACK && tipo != IF_TYPE_TUNNEL && !nome.contains(&(b'*' as u16))
}

fn placas() -> Option<Vec<u64>> {
    unsafe {
        let mut t = std::ptr::null_mut();
        // Sem as estatísticas a tabela sai umas quatro vezes mais rápido.
        if GetIfTable2Ex(MIB_IF_TABLE_LEVEL(2), &mut t) != NO_ERROR || t.is_null() { return None }
        let v = std::slice::from_raw_parts((&raw const (*t).Table).cast::<MIB_IF_ROW2>(), (*t).NumEntries as usize).iter()
            .filter(|r| r.OperStatus == IfOperStatusUp && fisica(r.InterfaceAndOperStatusFlags._bitfield, r.Type, &r.Alias))
            .map(|r| r.InterfaceLuid.Value).collect();
        FreeMibTable(t.cast());
        Some(v)
    }
}

fn contadores(luid: u64) -> Option<Placa> {
    let mut r = MIB_IF_ROW2 { InterfaceLuid: NET_LUID_LH { Value: luid }, ..Default::default() };
    let ok = unsafe { GetIfEntry2(&mut r) } == NO_ERROR && r.OperStatus == IfOperStatusUp;
    ok.then_some(Placa { luid, desce: r.InOctets, sobe: r.OutOctets })
}

// ---------------------------------------------------------------- bateria

/// `carregando` é estar na tomada, mesmo com a carga parada no limite de proteção. `resta_min` só existe fora dela.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bateria { pub pct: u8, pub carregando: bool, pub resta_min: Option<u32> }

/// `None` num PC sem bateria.
pub fn bateria() -> Option<Bateria> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).ok()? };
    interpreta(&s)
}

fn interpreta(s: &SYSTEM_POWER_STATUS) -> Option<Bateria> {
    const CARREGANDO: u8 = 8;
    const SEM_BATERIA: u8 = 128;
    // 255 é "não sei", nos dois campos.
    if s.BatteryFlag == 255 || s.BatteryFlag & SEM_BATERIA != 0 || s.BatteryLifePercent == 255 { return None }
    let carregando = s.ACLineStatus == 1 || s.BatteryFlag & CARREGANDO != 0;
    Some(Bateria { pct: s.BatteryLifePercent.min(100), carregando, resta_min: (!carregando && s.BatteryLifeTime != u32::MAX).then_some(s.BatteryLifeTime / 60) })
}

#[cfg(test)]
mod testes {
    use super::*;
    fn p(luid: u64, desce: u64, sobe: u64) -> Placa { Placa { luid, desce, sobe } }

    #[test]
    fn taxa_sem_picos() {
        assert_eq!(taxa(&[], &[p(1, 5000, 900)], 0.0), (0.0, 0.0), "primeira leitura");
        assert_eq!(taxa(&[p(1, 1000, 100)], &[p(1, 5000, 300)], 2.0), (2000.0, 100.0));
        assert_eq!(taxa(&[p(1, 1000, 0)], &[p(1, 2000, 0), p(2, 9_000_000_000, 7)], 1.0), (1000.0, 0.0), "placa nova");
        assert_eq!(taxa(&[p(1, 1000, 0), p(2, 50, 50)], &[p(2, 60, 50)], 1.0), (10.0, 0.0), "placa que sumiu");
        assert_eq!(taxa(&[p(1, 9000, 9000)], &[p(1, 10, 9500)], 1.0), (0.0, 0.0), "contador zerado");
        assert_eq!(taxa(&[p(1, 0, 0), p(2, 0, 0)], &[p(1, 10, 1), p(2, 20, 2)], 1.0), (30.0, 3.0), "soma");
    }

    #[test]
    fn so_placa_fisica() {
        let f = |bits, tipo, nome: &str| fisica(bits, tipo, &nome.encode_utf16().chain([0, 42]).collect::<Vec<_>>());
        assert!(f(0b101, 71, "Wi-Fi") && f(0b101, 6, "Ethernet"));
        assert!(!f(0b010, 71, "Wi-Fi-QoS Packet Scheduler-0000"), "filtro");
        assert!(!f(0, 6, "vEthernet (WSL)") && !f(0, 53, "Tailscale") && !f(0, 24, "Loopback"));
        assert!(!f(0b101, 71, "Conexão Local* 2"), "ponto de acesso");
        assert!(!f(0b101, 131, "Túnel"));
    }

    #[test]
    fn bateria_do_windows() {
        let s = |ac, flag, pct, seg| interpreta(&SYSTEM_POWER_STATUS { ACLineStatus: ac, BatteryFlag: flag, BatteryLifePercent: pct, BatteryLifeTime: seg, ..Default::default() });
        assert_eq!(s(0, 1, 79, 5400), Some(Bateria { pct: 79, carregando: false, resta_min: Some(90) }));
        assert_eq!(s(0, 1, 79, u32::MAX), Some(Bateria { pct: 79, carregando: false, resta_min: None }));
        assert_eq!(s(1, 9, 80, u32::MAX), Some(Bateria { pct: 80, carregando: true, resta_min: None }));
        assert_eq!(s(1, 128, 255, u32::MAX), None);
        assert_eq!(s(1, 255, 255, u32::MAX), None);
    }

    #[test]
    fn nomes_limpos() {
        for (a, b) in [("Google Chrome", "Google Chrome"), ("Foo(R)  Bar™", "Foo Bar"), ("Discord.exe", "Discord"), (".exe", ".exe"), ("", "")] { assert_eq!(limpa(a), b) }
    }

    /// Só lê, por 6 segundos: quem usa o microfone e a câmera, e quanto custa olhar. Não roda sozinho.
    #[test]
    #[ignore]
    fn ao_vivo() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let mut m = Microfones::default();
            for _ in 0..4 { let t = Instant::now(); let q = m.quem_grava(); println!("microfone {q:?} em {:?}", t.elapsed()) }
            let (tx, rx) = channel();
            let c = vigia_camera(tx);
            println!("monitor de câmera ligado: {}; primeiro aviso: {:?}", c.is_some(), rx.recv_timeout(Duration::from_secs(3)));
        }
        let t = Instant::now();
        vigia_uso(move |u| println!("{:>5} ms {u:?}", t.elapsed().as_millis()));
        std::thread::sleep(Duration::from_secs(3));
    }
}
