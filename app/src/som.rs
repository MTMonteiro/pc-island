//! Som do Windows: dispositivos padrão, volume geral, do microfone e de cada app.
//! Vive numa thread própria, que só trabalha enquanto a tela Som está aberta.
use crate::processos::nome_do_app;
use crate::trabalho::{Evento, Saida};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

#[derive(Clone, PartialEq, Debug)]
pub struct Dispositivo { pub id: String, pub nome: String }
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Volume { pub pct: f32, pub mudo: bool }
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Ponta { pub lista: Vec<Dispositivo>, pub atual: Option<usize>, pub vol: Volume }
#[derive(Clone, PartialEq, Debug)]
pub struct AppSom { pub nome: String, pub vol: Volume, pub tocando: bool }
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Estado { pub saida: Ponta, pub entrada: Ponta, pub apps: Vec<AppSom> }

#[derive(Clone, PartialEq, Debug)]
pub enum Alvo { Saida, Entrada, App(String), Aba(u32, i64) }
/// `AlternaMic` e `LeMic` valem também com a tela Som fechada.
pub enum Pedido { AlternaMic, LeMic, Abre, Fecha, Pct(Alvo, f32), Mudo(Alvo, bool), Usa(String) }

/// Nos testes o build só enxerga este app e não mexe em nada do usuário: dispositivos de som, navegador,
/// extensão ou área de transferência.
pub const SO: Option<&str> = option_env!("PC_ISLAND_SOM_TESTE");

pub fn inicia(s: Saida) -> Sender<Pedido> {
    let (tx, rx) = channel();
    let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(move || laco(rx, s));
    tx
}

fn laco(rx: Receiver<Pedido>, s: Saida) {
    unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
    let (mut nomes, mut calados) = (HashMap::new(), Vec::new());
    while let Ok(p) = rx.recv() {
        if !matches!(p, Pedido::Abre | Pedido::AlternaMic | Pedido::LeMic) { continue }
        let Ok(m) = (unsafe { Mesa::nova() }) else { continue };
        if !matches!(p, Pedido::Abre) { unsafe { m.mic(&s, matches!(p, Pedido::AlternaMic), &mut calados) } continue }
        let (mut ultimo, mut ordem) = (None, Vec::new());
        loop {
            // Relê duas vezes por segundo: apps começam e param de tocar, e o volume muda por fora.
            let mut e = unsafe { m.le(&mut nomes) };
            ordena(&mut e.apps, &mut ordem);
            if ultimo.as_ref() != Some(&e) { s.manda(Evento::Som(e.clone())); ultimo = Some(e) }
            let mut p = match rx.recv_timeout(Duration::from_millis(500)) { Ok(p) => p, Err(RecvTimeoutError::Timeout) => continue, Err(_) => return };
            let mut fim = false;
            loop {
                match p { Pedido::Fecha => { fim = true; break } Pedido::Abre => ultimo = None, Pedido::AlternaMic | Pedido::LeMic => unsafe { m.mic(&s, matches!(p, Pedido::AlternaMic), &mut calados) }, p => unsafe { m.aplica(p, &mut nomes) } }
                // Num arrasto chegam dezenas de pedidos: aplica todos antes de reler.
                match rx.recv_timeout(Duration::from_millis(60)) { Ok(n) => p = n, Err(_) => break }
            }
            if fim { break }
        }
        nomes.clear();
    }
}

/// Ao abrir, quem está tocando vem primeiro. Depois a ordem não muda mais, para a linha não fugir do mouse.
fn ordena(apps: &mut [AppSom], ordem: &mut Vec<String>) {
    apps.sort_by_key(|a| (a.nome == "Sons do sistema", !a.tocando, a.nome.to_lowercase()));
    for a in apps.iter() { if !ordem.contains(&a.nome) { ordem.push(a.nome.clone()) } }
    apps.sort_by_key(|a| ordem.iter().position(|o| *o == a.nome));
}

struct Mic { id: String, padrao: bool, gravando: bool, vol: IAudioEndpointVolume }

unsafe fn cala(mics: &[Mic], calados: &mut Vec<String>) {
    for m in mics.iter().filter(|m| m.vol.GetMute().is_ok_and(|b| !b.as_bool())) {
        if m.vol.SetMute(true, std::ptr::null()).is_ok() && !calados.contains(&m.id) { calados.push(m.id.clone()) }
    }
}
unsafe fn religa(mics: &[Mic], calados: &mut Vec<String>) {
    for m in mics.iter().filter(|m| calados.contains(&m.id)) { let _ = m.vol.SetMute(false, std::ptr::null()); }
    calados.clear();
}

struct Mesa { en: IMMDeviceEnumerator }

unsafe fn id_de(d: &IMMDevice) -> Result<String> {
    let p = d.GetId()?;
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0.cast()));
    Ok(s)
}

impl Mesa {
    unsafe fn nova() -> Result<Self> { Ok(Mesa { en: CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? }) }

    unsafe fn padrao(&self, f: EDataFlow) -> Result<IMMDevice> { self.en.GetDefaultAudioEndpoint(f, eMultimedia) }

    unsafe fn dispositivos(&self, f: EDataFlow) -> Vec<IMMDevice> {
        let Ok(c) = self.en.EnumAudioEndpoints(f, DEVICE_STATE_ACTIVE) else { return Vec::new() };
        (0..c.GetCount().unwrap_or(0)).filter_map(|i| c.Item(i).ok()).collect()
    }

    unsafe fn ponta(&self, f: EDataFlow) -> Ponta {
        let nome = |d: &IMMDevice| d.OpenPropertyStore(STGM_READ).and_then(|p| p.GetValue(&PKEY_Device_FriendlyName)).map(|v| v.to_string()).unwrap_or_default();
        let lista: Vec<_> = self.dispositivos(f).iter().enumerate().filter_map(|(i, d)| Some(Dispositivo { id: id_de(d).ok()?, nome: if SO.is_some() { format!("Aparelho {}", i + 1) } else { nome(d) } })).collect(); // sem os nomes reais, as capturas dos testes podem ser publicadas
        let Ok(d) = self.padrao(f) else { return Ponta { lista, ..Default::default() } };
        let id = id_de(&d).unwrap_or_default();
        let vol = d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).and_then(|v| Ok(Volume { pct: v.GetMasterVolumeLevelScalar()? * 100.0, mudo: v.GetMute()?.as_bool() })).unwrap_or_default();
        Ponta { atual: lista.iter().position(|x| x.id == id), lista, vol }
    }

    /// Todas as sessões de som, em qualquer saída, já com o nome do app.
    unsafe fn sessoes(&self, nomes: &mut HashMap<u32, String>) -> Vec<(String, bool, ISimpleAudioVolume)> {
        let mut v = Vec::new();
        for d in self.dispositivos(eRender) {
            let Ok(e) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None).and_then(|g| g.GetSessionEnumerator()) else { continue };
            for i in 0..e.GetCount().unwrap_or(0) {
                let Ok(c) = e.GetSession(i).and_then(|c| c.cast::<IAudioSessionControl2>()) else { continue };
                let (st, sistema) = (c.GetState().unwrap_or(AudioSessionStateExpired), c.IsSystemSoundsSession() == HRESULT(0));
                if st == AudioSessionStateExpired { continue }
                let pid = c.GetProcessId().unwrap_or(0);
                let nome = if sistema { "Sons do sistema".to_string() } else { nomes.entry(pid).or_insert_with(|| nome_do_app(pid).unwrap_or_default()).clone() };
                if nome.is_empty() || SO.is_some_and(|s| s != nome) { continue }
                if let Ok(a) = c.cast() { v.push((nome, st == AudioSessionStateActive, a)) }
            }
        }
        v
    }

    unsafe fn le(&self, nomes: &mut HashMap<u32, String>) -> Estado {
        let mut apps: Vec<AppSom> = Vec::new();
        for (nome, tocando, v) in self.sessoes(nomes) {
            let vol = Volume { pct: v.GetMasterVolume().unwrap_or(1.0) * 100.0, mudo: v.GetMute().unwrap_or_default().as_bool() };
            match apps.iter_mut().find(|a| a.nome == nome) {
                // Um app com várias sessões aparece uma vez, com o volume da que está tocando.
                Some(a) => if tocando && !a.tocando { *a = AppSom { nome, vol, tocando } },
                None => apps.push(AppSom { nome, vol, tocando }),
            }
        }
        Estado { saida: self.ponta(eRender), entrada: self.ponta(eCapture), apps }
    }

    /// Lê ou inverte o mudo do microfone, e conta como ficou.
    ///
    /// Cada programa escolhe o próprio microfone, e muitas vezes não é o padrão do Windows. Então silenciar vale para
    /// todos os que estiverem ligados. `calados` guarda os que a ilha calou: religar não mexe nos que já estavam mudos.
    unsafe fn mic(&self, s: &Saida, alterna: bool, calados: &mut Vec<String>) {
        let mics = self.mics();
        // O que importa é o microfone que alguém está ouvindo; sem ninguém gravando, o padrão.
        let ouvidos: Vec<&Mic> = if mics.iter().any(|m| m.gravando) { mics.iter().filter(|m| m.gravando).collect() } else { mics.iter().filter(|m| m.padrao).collect() };
        if ouvidos.is_empty() { return }
        let mudo = |v: &[&Mic]| v.iter().all(|m| m.vol.GetMute().is_ok_and(|b| b.as_bool()));
        let mut agora = mudo(&ouvidos);
        if alterna && SO.is_none() {
            if agora { religa(&mics, calados); for m in &ouvidos { let _ = m.vol.SetMute(false, std::ptr::null()); } } else { cala(&mics, calados) }
            // Um fone Bluetooth leva um instante para confirmar o mudo novo.
            let quer = !agora;
            for _ in 0..20 { agora = mudo(&ouvidos); if agora == quer { break } std::thread::sleep(Duration::from_millis(15)) }
        }
        s.manda(Evento::Mic(agora));
    }

    unsafe fn mics(&self) -> Vec<Mic> {
        let padroes: Vec<String> = [eCommunications, eMultimedia].into_iter().filter_map(|r| self.en.GetDefaultAudioEndpoint(eCapture, r).and_then(|d| id_de(&d)).ok()).collect();
        self.dispositivos(eCapture).iter().filter_map(|d| {
            let id = id_de(d).ok()?;
            let gravando = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None).and_then(|g| g.GetSessionEnumerator()).is_ok_and(|e| {
                (0..e.GetCount().unwrap_or(0)).any(|i| e.GetSession(i).and_then(|c| c.GetState()).is_ok_and(|s| s == AudioSessionStateActive))
            });
            Some(Mic { padrao: padroes.contains(&id), id, gravando, vol: d.Activate(CLSCTX_ALL, None).ok()? })
        }).collect()
    }

    unsafe fn aplica(&self, p: Pedido, nomes: &mut HashMap<u32, String>) {
        let geral = |f| self.padrao(f).and_then(|d| d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None));
        let nada = std::ptr::null();
        if SO.is_some() && matches!(p, Pedido::Usa(_) | Pedido::Pct(Alvo::Saida | Alvo::Entrada, _) | Pedido::Mudo(Alvo::Saida | Alvo::Entrada, _)) { return }
        match p {
            Pedido::Pct(Alvo::Saida, v) => { let _ = geral(eRender).and_then(|g| g.SetMasterVolumeLevelScalar(v / 100.0, nada)); }
            Pedido::Pct(Alvo::Entrada, v) => { let _ = geral(eCapture).and_then(|g| g.SetMasterVolumeLevelScalar(v / 100.0, nada)); }
            Pedido::Mudo(Alvo::Saida, m) => { let _ = geral(eRender).and_then(|g| g.SetMute(m, nada)); }
            Pedido::Mudo(Alvo::Entrada, m) => { let _ = geral(eCapture).and_then(|g| g.SetMute(m, nada)); }
            Pedido::Pct(Alvo::App(n), v) => for (_, _, a) in self.sessoes(nomes).iter().filter(|s| s.0 == n) { let _ = a.SetMasterVolume(v / 100.0, nada); },
            Pedido::Mudo(Alvo::App(n), m) => for (_, _, a) in self.sessoes(nomes).iter().filter(|s| s.0 == n) { let _ = a.SetMute(m, nada); },
            // Mídia e chamadas juntas: escolher um dispositivo aqui vale para tudo.
            Pedido::Usa(id) => for r in [eConsole, eMultimedia, eCommunications] { let _ = define_padrao(&id, r); },
            _ => {}
        }
    }
}

/// O Windows não documenta como trocar o dispositivo padrão. Esta é a interface que o painel de som usa,
/// estável desde o Windows 7 e a mesma de programas como o EarTrumpet e o SoundSwitch.
unsafe fn define_padrao(id: &str, papel: ERole) -> Result<()> {
    const CLASSE: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const POLICY: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
    type Define = unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR, ERole) -> HRESULT;
    let u: IUnknown = CoCreateInstance(&CLASSE, None, CLSCTX_ALL)?;
    let mut p = std::ptr::null_mut();
    u.query(&POLICY, &mut p).ok()?;
    let dono = IUnknown::from_raw(p); // solta a referência no fim
    let tabela = *(p as *const *const usize);
    let define: Define = std::mem::transmute(*tabela.add(13)); // 3 do IUnknown + 10 métodos antes
    let id = HSTRING::from(id);
    let r = define(p, PCWSTR(id.as_ptr()), papel);
    drop(dono);
    r.ok()
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn le_o_som_deste_pc() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let t = std::time::Instant::now();
            let e = Mesa::nova().unwrap().le(&mut HashMap::new());
            println!("{:?}\n{e:#?}", t.elapsed());
            assert!(e.saida.atual.is_some());
        }
    }

    #[test]
    fn a_ordem_so_e_decidida_ao_abrir() {
        let a = |n: &str, tocando| AppSom { nome: n.into(), vol: Volume::default(), tocando };
        let nomes = |v: &[AppSom]| v.iter().map(|a| a.nome.clone()).collect::<Vec<_>>().join(",");
        let mut o = Vec::new();
        let mut v = vec![a("Sons do sistema", true), a("Zoom", true), a("Claude", false), a("Chrome", true)];
        ordena(&mut v, &mut o);
        assert_eq!(nomes(&v), "Chrome,Zoom,Claude,Sons do sistema");
        let mut v = vec![a("Claude", true), a("Chrome", false), a("Novo", true), a("Zoom", false)];
        ordena(&mut v, &mut o);
        assert_eq!(nomes(&v), "Chrome,Zoom,Claude,Novo");
    }

    /// Muda e devolve o volume de uma saída que não é a padrão. Não roda sozinho.
    #[test]
    #[ignore]
    fn muda_o_volume_de_um_dispositivo_parado() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let m = Mesa::nova().unwrap();
            let padrao = id_de(&m.padrao(eRender).unwrap()).unwrap();
            let d = m.dispositivos(eRender).into_iter().find(|d| id_de(d).unwrap() != padrao).expect("só há uma saída");
            let v: IAudioEndpointVolume = d.Activate(CLSCTX_ALL, None).unwrap();
            let antes = v.GetMasterVolumeLevelScalar().unwrap();
            v.SetMasterVolumeLevelScalar(0.37, std::ptr::null()).unwrap();
            let durante = v.GetMasterVolumeLevelScalar().unwrap();
            v.SetMasterVolumeLevelScalar(antes, std::ptr::null()).unwrap();
            assert!((durante - 0.37).abs() < 0.02 && (v.GetMasterVolumeLevelScalar().unwrap() - antes).abs() < 0.01);
        }
    }

    /// Cala e religa, de verdade, só os microfones que ninguém está usando. Não roda sozinho.
    #[test]
    #[ignore]
    fn cala_e_religa_os_livres() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let mut livres = Mesa::nova().unwrap().mics();
            println!("gravando: {}, livres: {}", livres.iter().filter(|m| m.gravando).count(), livres.iter().filter(|m| !m.gravando).count());
            livres.retain(|m| !m.gravando);
            assert!(livres.len() >= 2, "precisa de dois microfones livres");
            let le = || livres.iter().map(|m| m.vol.GetMute().unwrap().as_bool()).collect::<Vec<_>>();
            let antes = le();
            // Um já estava mudo por outro motivo: tem que continuar assim no fim.
            livres[0].vol.SetMute(true, std::ptr::null()).unwrap();
            // Um fone Bluetooth demora um instante para confirmar.
            let t = std::time::Instant::now();
            while !livres[0].vol.GetMute().unwrap().as_bool() && t.elapsed().as_secs() < 2 { std::thread::sleep(Duration::from_millis(5)) }
            println!("confirmou em {:?}", t.elapsed());
            std::thread::sleep(Duration::from_millis(200));
            let mut calados = Vec::new();
            cala(&livres, &mut calados);
            std::thread::sleep(Duration::from_millis(300));
            let durante = le();
            println!("calou {} microfone(s)", calados.len());
            religa(&livres, &mut calados);
            std::thread::sleep(Duration::from_millis(300));
            let depois = le();
            for (m, a) in livres.iter().zip(&antes) { let _ = m.vol.SetMute(*a, std::ptr::null()); }
            std::thread::sleep(Duration::from_millis(300));
            assert!(durante.iter().all(|m| *m) && depois[0] && depois[1..] == antes[1..] && le() == antes && calados.is_empty(), "{antes:?} {durante:?} {depois:?}");
        }
    }

    /// Troca só o papel de "comunicação" da saída, por um instante, e devolve. Não roda sozinho.
    #[test]
    #[ignore]
    fn troca_o_padrao_e_devolve() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let m = Mesa::nova().unwrap();
            let atual = || id_de(&m.en.GetDefaultAudioEndpoint(eRender, eCommunications).unwrap()).unwrap();
            let antes = atual();
            let outro = m.dispositivos(eRender).iter().map(|d| id_de(d).unwrap()).find(|i| *i != antes).expect("só há uma saída");
            define_padrao(&outro, eCommunications).unwrap();
            let durante = atual();
            define_padrao(&antes, eCommunications).unwrap();
            assert_eq!((durante, atual()), (outro, antes));
        }
    }
}
