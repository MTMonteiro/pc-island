//! Telas ligadas ao PC: quais são, por onde, e o que fazer quando uma não acende. Nada aqui pede administrador.
//!
//! `telas` só lê. `procura` e `reinicia_video` mexem no vídeo de verdade: só rodam a pedido da pessoa, nunca sozinhas.
//! As três podem demorar (a placa de vídeo é quem responde), então rode fora da interface e responda pela `Saida`.
use crate::leitura::nome_curto;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{EnumDisplayDevicesW, DISPLAYCONFIG_PATH_ACTIVE, DISPLAY_DEVICEW};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// Uma tela conectada. Apagada (`ativa` falso), o tamanho e a frequência são zero: o Windows só os sabe das acesas.
#[allow(dead_code)] // até a ilha mostrar todos os campos
#[derive(Clone, PartialEq, Debug)]
pub struct TelaLigada { pub nome: String, pub ligacao: &'static str, pub placa: String, pub ativa: bool, pub largura: u32, pub altura: u32, pub hz: u32 }

const INTERNA: &str = "Interna";

/// A tela e o que a identifica entre uma leitura e outra. O caminho do monitor continua o mesmo se a placa de vídeo
/// sair e voltar (uma placa externa, por exemplo); o número da placa, não.
#[derive(Clone, PartialEq, Debug)]
struct Lida { chave: String, tela: TelaLigada }

type Config = (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>);

/// Num teste, ou na ilha de teste, as telas de quem está usando o PC não são mexidas.
fn finge() -> bool { cfg!(test) || crate::som::SO.is_some() }

// ---------------------------------------------------------------- leitura

/// Todas as telas conectadas, acesas ou não. Vazia se o Windows não respondeu (sessão remota, por exemplo).
#[allow(dead_code)] // até a ilha usar
pub fn telas() -> Vec<TelaLigada> { le().unwrap_or_default().into_iter().map(|l| l.tela).collect() }

fn consulta(quais: QUERY_DISPLAY_CONFIG_FLAGS) -> Result<Config, WIN32_ERROR> {
    let mut r = ERROR_INSUFFICIENT_BUFFER;
    // Uma tela pode entrar ou sair entre perguntar o tamanho e ler: aí o tamanho não serve mais.
    for _ in 0..5 {
        let (mut c, mut m) = (0, 0);
        unsafe {
            r = GetDisplayConfigBufferSizes(quais, &mut c, &mut m);
            if r != ERROR_SUCCESS { return Err(r) }
            let mut caminhos = vec![DISPLAYCONFIG_PATH_INFO::default(); c as usize];
            let mut modos = vec![DISPLAYCONFIG_MODE_INFO::default(); m as usize];
            r = QueryDisplayConfig(quais, &mut c, caminhos.as_mut_ptr(), &mut m, modos.as_mut_ptr(), None);
            if r == ERROR_SUCCESS { caminhos.truncate(c as usize); modos.truncate(m as usize); return Ok((caminhos, modos)) }
        }
        if r != ERROR_INSUFFICIENT_BUFFER { break }
    }
    Err(r)
}

/// `T` precisa ser uma das estruturas `DISPLAYCONFIG_*` que começam pelo cabeçalho.
unsafe fn detalhe<T: Default>(tipo: DISPLAYCONFIG_DEVICE_INFO_TYPE, placa: LUID, id: u32) -> Option<T> {
    let mut t = T::default();
    let p = (&raw mut t).cast::<DISPLAYCONFIG_DEVICE_INFO_HEADER>();
    *p = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: tipo, size: size_of::<T>() as u32, adapterId: placa, id };
    (DisplayConfigGetDeviceInfo(p) == 0).then_some(t)
}

fn le() -> Result<Vec<Lida>, WIN32_ERROR> {
    // As apagadas só aparecem na lista de todas as combinações de saída e tela. As acesas vêm sempre primeiro nela, então
    // a primeira vez que uma tela aparece é a que vale.
    let (caminhos, modos) = consulta(QDC_ALL_PATHS)?;
    let placas = placas();
    let (mut vistas, mut v) = (Vec::new(), Vec::new());
    for c in &caminhos {
        let (s, t) = (&c.sourceInfo, &c.targetInfo);
        let id = (t.adapterId.HighPart, t.adapterId.LowPart, t.id);
        // Uma tela recém-tirada ainda pode constar como acesa por um instante; "disponível" é o que diz se ela está lá.
        if !t.targetAvailable.as_bool() || vistas.contains(&id) { continue }
        vistas.push(id);
        let ativa = c.flags & DISPLAYCONFIG_PATH_ACTIVE != 0;
        let ligacao = ligacao(t.outputTechnology.0);
        let (nome, caminho) = unsafe { detalhe::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, t.adapterId, t.id) }
            .map_or_else(Default::default, |n| (texto(&n.monitorFriendlyDeviceName), texto(&n.monitorDevicePath)));
        let modo = ativa.then(|| modos.get(unsafe { s.Anonymous.modeInfoIdx } as usize)).flatten()
            .filter(|m| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE).map(|m| unsafe { m.Anonymous.sourceMode });
        v.push(Lida {
            chave: if caminho.is_empty() { format!("{id:?}") } else { caminho },
            tela: TelaLigada {
                nome: nome_da_tela(&nome, ligacao), ligacao, placa: placa(s, &placas), ativa,
                largura: modo.map_or(0, |m| m.width), altura: modo.map_or(0, |m| m.height),
                hz: if ativa { hz(t.refreshRate.Numerator, t.refreshRate.Denominator) } else { 0 },
            },
        });
    }
    Ok(v)
}

/// Saída de vídeo ("\\.\DISPLAY1") e o nome da placa dona dela.
fn placas() -> Vec<(String, String)> {
    let mut v = Vec::new();
    let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    while unsafe { EnumDisplayDevicesW(PCWSTR::null(), v.len() as u32, &mut d, 0) }.as_bool() { v.push((texto(&d.DeviceName), texto(&d.DeviceString))) }
    v
}

fn placa(s: &DISPLAYCONFIG_PATH_SOURCE_INFO, placas: &[(String, String)]) -> String {
    unsafe {
        let saida = detalhe::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, s.adapterId, s.id).map(|n| texto(&n.viewGdiDeviceName));
        if let Some((_, n)) = placas.iter().find(|p| Some(&p.0) == saida.as_ref()) { return nome_curto(n).0 }
        // O nome da placa que esta API dá é um caminho de dispositivo; dele dá para tirar ao menos o fabricante.
        detalhe::<DISPLAYCONFIG_ADAPTER_NAME>(DISPLAYCONFIG_DEVICE_INFO_GET_ADAPTER_NAME, s.adapterId, 0).map_or("GPU", |n| fabricante(&texto(&n.adapterDevicePath))).into()
    }
}

// ---------------------------------------------------------------- contas, sem Windows

fn texto(u: &[u16]) -> String { String::from_utf16_lossy(u.split(|&c| c == 0).next().unwrap_or_default()) }

/// O conector, pelo número de DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY. É o da placa de vídeo: uma tela ligada por uma placa
/// externa USB4 aparece como DisplayPort, porque o cabo dela sai da placa.
fn ligacao(tecnologia: i32) -> &'static str {
    match tecnologia {
        -1 => "Outra",
        0 => "VGA",
        1..=3 => "Vídeo analógico",
        4 => "DVI",
        5 => "HDMI",
        6 | 11 | 13 => INTERNA,
        9 => "SDI",
        10 => "DisplayPort",
        15 => "Sem fio",
        16 => "USB",
        17 => "Virtual",
        18 => "USB-C",
        // O bit mais alto é "ligada por dentro", como a tela do notebook.
        t if t < 0 => INTERNA,
        _ => "Outra",
    }
}

/// A tela do notebook, quando diz um nome, diz o código da peça ("ATNA40HQ04-0").
fn nome_da_tela(nome: &str, ligacao: &str) -> String {
    match nome.trim() { _ if ligacao == INTERNA => "Tela do notebook".into(), "" => "Tela sem nome".into(), n => n.into() }
}

fn fabricante(caminho: &str) -> &'static str {
    let c = caminho.to_ascii_uppercase();
    [("VEN_10DE", "NVIDIA"), ("VEN_8086", "Intel"), ("VEN_1002", "AMD"), ("VEN_1414", "Microsoft")].iter().find(|f| c.contains(f.0)).map_or("GPU", |f| f.1)
}

/// 59,94 vira 60.
fn hz(num: u32, den: u32) -> u32 { if den == 0 { 0 } else { ((num as u64 + den as u64 / 2) / den as u64) as u32 } }

/// Há tela de fora conectada e apagada? A do notebook apagada não conta: é o "Somente segunda tela", escolha da pessoa.
fn falta_acender(v: &[Lida]) -> bool { v.len() > 1 && v.iter().any(|l| !l.tela.ativa && l.tela.ligacao != INTERNA) }

fn chegou(antes: &[Lida], depois: &[Lida]) -> bool { depois.iter().any(|d| !antes.iter().any(|a| a.chave == d.chave)) }

/// Ficou tudo apagado, ou apagou uma que estava acesa e continua conectada?
fn piorou(antes: &[Lida], depois: &[Lida]) -> bool {
    !depois.iter().any(|d| d.tela.ativa) || antes.iter().filter(|a| a.tela.ativa).any(|a| depois.iter().any(|d| d.chave == a.chave && !d.tela.ativa))
}

fn mensagem(antes: &[Lida], depois: &[Lida]) -> Result<String, String> {
    let acesas = depois.iter().filter(|d| d.tela.ativa && !antes.iter().any(|a| a.chave == d.chave && a.tela.ativa));
    let nomes: Vec<&str> = acesas.map(|l| l.tela.nome.as_str()).collect();
    if !nomes.is_empty() { return Ok(format!("Encontrei {}", enumera(&nomes))) }
    let apagadas: Vec<&str> = depois.iter().filter(|d| !d.tela.ativa && d.tela.ligacao != INTERNA).map(|l| l.tela.nome.as_str()).collect();
    if apagadas.is_empty() { Ok("Nenhuma tela nova".into()) } else { Err(format!("Achei {}, mas o Windows não conseguiu ligar", enumera(&apagadas))) }
}

fn enumera(n: &[&str]) -> String {
    match n { [] => String::new(), [a] => a.to_string(), [c @ .., u] => format!("{} e {u}", c.join(", ")) }
}

fn recusa(e: WIN32_ERROR) -> String {
    if e == ERROR_ACCESS_DENIED { "O Windows não deixa mexer nas telas agora".into() } else { format!("O Windows não informou as telas (erro {})", e.0) }
}

// ---------------------------------------------------------------- procurar telas

/// Faz o Windows olhar de novo o que está conectado e estende a área de trabalho para o que achar. Leva alguns segundos.
///
/// Só muda a disposição se houver uma tela de fora conectada e apagada; com uma tela só, nunca. Antes de aplicar, pergunta
/// ao Windows se a mudança é possível; depois, confere, e volta ao que era se alguma tela que estava acesa apagou.
/// Não resolve uma placa de vídeo que nem ligou: sem ela, não há a quem perguntar.
///
/// Reenumerar os dispositivos (CM_Reenumerate_DevNode) ficou de fora: exige SeLoadDriverPrivilege, ou seja, administrador.
pub fn procura() -> Result<String, String> {
    static UMA_VEZ: Mutex<()> = Mutex::new(());
    let Ok(_vez) = UMA_VEZ.try_lock() else { return Err("Já estou procurando telas".into()) };
    if finge() { return Ok("Nenhuma tela nova".into()) }
    let antes = le().map_err(recusa)?;
    sonda();
    let mut agora = espera(|v| chegou(&antes, v), Duration::from_secs(3)).map_err(recusa)?;
    // Quando a tela é conhecida, o Windows costuma acendê-la sozinho: dá um tempo antes de fazer por ele.
    if falta_acender(&agora) { agora = espera(|v| !falta_acender(v), Duration::from_secs(2)).map_err(recusa)? }
    if falta_acender(&agora) { agora = estende(agora)? }
    mensagem(&antes, &agora)
}

/// Pede a cada placa de vídeo que confira as próprias saídas. "NonDestructiveOnly" é o que evita a tela piscar.
fn sonda() {
    const SEM_PISCAR: u32 = 1; // NonDestructiveOnly
    const EM_UM_SEGUNDO: u32 = 2; // SynchronousPolling
    const COM_AVISO_PROPRIO: u32 = 16; // PollInterruptible: sem ele, DisplayPort e HDMI podem ficar de fora
    let mut luids: Vec<LUID> = Vec::new();
    for c in consulta(QDC_ALL_PATHS).map(|c| c.0).unwrap_or_default() { if !luids.contains(&c.targetInfo.adapterId) { luids.push(c.targetInfo.adapterId) } }
    for luid in luids {
        let mut a = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, ..Default::default() };
        unsafe {
            if D3DKMTOpenAdapterFromLuid(&mut a).0 < 0 { continue }
            let _ = D3DKMTPollDisplayChildren(&D3DKMT_POLLDISPLAYCHILDREN { hAdapter: a.hAdapter, _bitfield: SEM_PISCAR | EM_UM_SEGUNDO | COM_AVISO_PROPRIO });
            let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: a.hAdapter });
        }
    }
}

/// Lê até dar certo ou o tempo acabar, e devolve a última leitura.
fn espera(pronto: impl Fn(&[Lida]) -> bool, ate: Duration) -> Result<Vec<Lida>, WIN32_ERROR> {
    let fim = Instant::now() + ate;
    loop {
        let v = le();
        if v.as_ref().is_ok_and(|v| pronto(v)) || Instant::now() > fim { return v }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// Pergunta se daria para usar uma disposição, sem mudar nada.
fn valida(qual: SET_DISPLAY_CONFIG_FLAGS) -> bool { unsafe { SetDisplayConfig(None, None, SDC_VALIDATE | qual) == 0 } }

fn aplica(qual: SET_DISPLAY_CONFIG_FLAGS) -> bool { unsafe { SetDisplayConfig(None, None, SDC_APPLY | qual) == 0 } }

/// Sem SDC_PATH_PERSIST_IF_REQUIRED de propósito: ele acende saídas sem tela, e janelas iriam parar onde ninguém vê.
fn estende(antes: Vec<Lida>) -> Result<Vec<Lida>, String> {
    // Sem saber voltar, não mexe.
    let volta = consulta(QDC_ONLY_ACTIVE_PATHS).map_err(recusa)?;
    if volta.0.is_empty() { return Err("O Windows não informou as telas acesas".into()) }
    // A segunda é a última disposição usada com estas mesmas telas, caso a estendida não seja possível.
    let Some(qual) = [SDC_TOPOLOGY_EXTEND, SDC_USE_DATABASE_CURRENT].into_iter().find(|&q| valida(q)) else { return Ok(antes) };
    if !aplica(qual) { return Ok(espera(|v| !piorou(&antes, v), Duration::from_secs(1)).unwrap_or(antes)) }
    // As telas levam um instante para trocar de modo; só depois disso a leitura vale.
    std::thread::sleep(Duration::from_millis(1500));
    match espera(|v| !piorou(&antes, v), Duration::from_secs(3)) {
        Ok(v) if !piorou(&antes, &v) => Ok(v),
        _ => { restaura(&volta); Err("Não deu certo, e voltei as telas como estavam".into()) }
    }
}

/// Volta à disposição guardada e, se nem assim alguma acender, tenta a do notebook e a última que funcionou.
fn restaura(volta: &Config) {
    let acesa = || espera(|v| v.iter().any(|l| l.tela.ativa), Duration::from_secs(2)).is_ok_and(|v| v.iter().any(|l| l.tela.ativa));
    let r = unsafe { SetDisplayConfig(Some(&volta.0), Some(&volta.1), SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES) };
    if r == 0 && acesa() { return }
    for q in [SDC_TOPOLOGY_INTERNAL, SDC_USE_DATABASE_CURRENT] { if aplica(q) && acesa() { return } }
}

// ---------------------------------------------------------------- placa que não iniciou

/// O que o Windows diz de uma placa de vídeo que está ali mas não funciona. Uma externa, por USB4, às vezes trava ao ser
/// ligada com o PC em uso: a tela dela fica sem imagem, e o defeito não é do monitor nem do cabo dele.
fn placas_paradas() -> Vec<String> {
    use windows::core::w;
    use windows::Win32::Devices::DeviceAndDriverInstallation::*;
    let classe = w!("{4d36e968-e325-11ce-bfc1-08002be10318}"); // adaptadores de vídeo
    let mut v = Vec::new();
    unsafe {
        let mut n = 0;
        let quais = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
        if CM_Get_Device_ID_List_SizeW(&mut n, classe, quais) != CR_SUCCESS || n == 0 { return v }
        let mut b = vec![0u16; n as usize];
        if CM_Get_Device_ID_ListW(classe, &mut b, quais) != CR_SUCCESS { return v }
        for id in b.split(|&c| c == 0).filter(|s| !s.is_empty()) {
            let id: Vec<u16> = id.iter().copied().chain([0]).collect();
            let (mut no, mut st, mut prob) = (0, CM_DEVNODE_STATUS_FLAGS(0), CM_PROB(0));
            if CM_Locate_DevNodeW(&mut no, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS || CM_Get_DevNode_Status(&mut st, &mut prob, no, 0) != CR_SUCCESS { continue }
            if st & DN_HAS_PROBLEM == CM_DEVNODE_STATUS_FLAGS(0) || !conta(prob.0) { continue }
            let mut nome = [0u16; 256];
            let mut n = size_of_val(&nome) as u32;
            let ok = CM_Get_DevNode_Registry_PropertyW(no, CM_DRP_DEVICEDESC, None, Some(nome.as_mut_ptr().cast()), &mut n, 0) == CR_SUCCESS;
            v.push(if ok { nome_curto(&texto(&nome)).0 } else { "A placa de vídeo".into() });
        }
    }
    v
}
/// Desativada pela pessoa (22) ou esperando um reinício já pedido (14) não é defeito.
fn conta(problema: u32) -> bool { problema != 0 && ![14, 22].contains(&problema) }

/// Confere de vez em quando, e avisa uma vez de cada placa que parou. Duas leituras seguidas: ao ligar o cabo, ela passa
/// uns segundos com problema antes de iniciar.
pub fn vigia(avisa: impl Fn(String) + Send + 'static) {
    if finge() { return }
    let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(move || {
        let (mut antes, mut ditas): (Vec<String>, Vec<String>) = Default::default();
        loop {
            std::thread::sleep(Duration::from_secs(20));
            let v = placas_paradas();
            ditas.retain(|d| v.contains(d));
            for p in v.iter().filter(|p| antes.contains(p)) { if !ditas.contains(p) { ditas.push(p.clone()); avisa(p.clone()) } }
            antes = v;
        }
    });
}

/// `procura`, já em texto para a ilha.
pub fn procura_e_conta() -> String {
    let r = procura();
    match placas_paradas().first() { Some(p) => format!("{p} não iniciou: reinicie o PC com ela ligada"), None => r.unwrap_or_else(|e| e) }
}

// ---------------------------------------------------------------- reiniciar o vídeo

/// O atalho Win+Ctrl+Shift+B, em que o Windows reinicia o vídeo. As telas podem ficar pretas por alguns segundos.
///
/// Não existe API documentada para isso: a Microsoft só documenta o atalho, para a pessoa usar. Por isso ele é digitado
/// daqui, e `true` quer dizer apenas que as teclas foram entregues, não que o vídeo reiniciou. Não faz nada, e devolve
/// `false`, se houver tecla apertada: ela se misturaria ao atalho. Num atalho de teclado da ilha, espere soltarem.
pub fn reinicia_video() -> bool {
    if finge() || tecla_apertada() { return false }
    // Tudo num envio só: o Windows não deixa a digitação da pessoa cair no meio.
    let e: Vec<INPUT> = ATALHO.iter().map(|&(t, desce)| tecla(t, desce)).collect();
    let n = unsafe { SendInput(&e, size_of::<INPUT>() as i32) } as usize;
    if n == e.len() { return true }
    // Entrou pela metade: sem isto, o Windows ficaria com Ctrl ou Win apertados.
    for t in presas(n) {
        for _ in 0..5 {
            if unsafe { SendInput(&[tecla(t, false)], size_of::<INPUT>() as i32) } == 1 { break }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    false
}

/// Tecla e se ela desce. Win não é a primeira para que, sozinha, não abra o menu Iniciar.
const ATALHO: [(VIRTUAL_KEY, bool); 8] = [(VK_LCONTROL, true), (VK_LSHIFT, true), (VK_LWIN, true), (VK_B, true), (VK_B, false), (VK_LWIN, false), (VK_LSHIFT, false), (VK_LCONTROL, false)];

/// Teclas que ficaram apertadas se só os `n` primeiros eventos do atalho entraram, na ordem de soltar.
fn presas(n: usize) -> Vec<VIRTUAL_KEY> {
    let e = &ATALHO[..n.min(ATALHO.len())];
    e.iter().filter(|&&(t, desce)| desce && !e.contains(&(t, false))).map(|x| x.0).rev().collect()
}

fn tecla(t: VIRTUAL_KEY, desce: bool) -> INPUT {
    let mut como = if desce { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
    if t == VK_LWIN { como |= KEYEVENTF_EXTENDEDKEY }
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: t, dwFlags: como, ..Default::default() } } }
}

/// Os códigos abaixo de 8 são os botões do mouse: o clique que pediu isto não conta.
fn tecla_apertada() -> bool { (8..255).any(|t| unsafe { GetAsyncKeyState(t) } < 0) }

#[cfg(test)]
mod testes {
    use super::*;
    fn l(chave: &str, nome: &str, ligacao: &'static str, ativa: bool) -> Lida {
        Lida { chave: chave.into(), tela: TelaLigada { nome: nome.into(), ligacao, placa: String::new(), ativa, largura: 0, altura: 0, hz: 0 } }
    }
    fn note(ativa: bool) -> Lida { l("n", "Tela do notebook", INTERNA, ativa) }
    fn lg(ativa: bool) -> Lida { l("lg", "LG ULTRAWIDE", "DisplayPort", ativa) }

    #[test]
    fn so_defeito_de_verdade_conta() { for (p, c) in [(0, false), (22, false), (14, false), (43, true), (10, true), (31, true)] { assert_eq!(conta(p), c, "{p}") } }
    /// Só lê: diz quais placas de vídeo o Windows dá como paradas agora.
    #[test]
    #[ignore]
    fn placas_agora() { println!("PARADAS {:?}", placas_paradas()) }

    #[test]
    fn conector_pelo_numero() {
        for (n, s) in [(0, "VGA"), (4, "DVI"), (5, "HDMI"), (10, "DisplayPort"), (18, "USB-C"), (15, "Sem fio"), (16, "USB"), (17, "Virtual"), (-1, "Outra"), (7, "Outra"), (99, "Outra")] { assert_eq!(ligacao(n), s, "{n}") }
        for n in [6, 11, 13, i32::MIN, i32::MIN | 11] { assert_eq!(ligacao(n), INTERNA, "{n}") }
        // Os números são do Windows; se a biblioteca discordar, o teste avisa.
        assert_eq!(ligacao(DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL.0), "USB-C");
        assert_eq!(ligacao(DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL.0), INTERNA);
    }

    #[test]
    fn nomes_e_numeros() {
        assert_eq!(texto(&[76, 71, 0, 65]), "LG");
        assert_eq!((nome_da_tela("ATNA40HQ04-0", INTERNA), nome_da_tela(" ", "HDMI"), nome_da_tela("LG ", "HDMI")), ("Tela do notebook".into(), "Tela sem nome".into(), "LG".into()));
        assert_eq!((hz(60000, 1001), hz(120, 1), hz(0, 0), hz(u32::MAX, 1)), (60, 120, 0, u32::MAX));
        assert_eq!((fabricante(r"\\?\PCI#ven_10de&DEV_2C05"), fabricante("ROOT")), ("NVIDIA", "GPU"));
        assert_eq!((enumera(&["A"]), enumera(&["A", "B"]), enumera(&["A", "B", "C"])), ("A".into(), "A e B".into(), "A, B e C".into()));
    }

    #[test]
    fn so_estende_se_faltar_acender_uma_de_fora() {
        assert!(falta_acender(&[note(true), lg(false)]));
        assert!(!falta_acender(&[note(true), lg(true)]));
        assert!(!falta_acender(&[note(false), lg(true)]), "somente segunda tela");
        assert!(!falta_acender(&[lg(false)]) && !falta_acender(&[note(true)]) && !falta_acender(&[]), "uma tela só");
    }

    #[test]
    fn percebe_que_piorou() {
        let antes = [note(true), lg(false)];
        assert!(!piorou(&antes, &[note(true), lg(true)]) && !piorou(&antes, &antes));
        assert!(piorou(&antes, &[note(false), lg(true)]), "apagou a que estava acesa");
        assert!(piorou(&antes, &[note(false), lg(false)]) && piorou(&antes, &[]), "tudo apagado");
        assert!(!piorou(&[note(true), lg(true)], &[note(true)]), "tiraram o cabo");
    }

    #[test]
    fn o_que_dizer() {
        let ok = |a: &[Lida], d: &[Lida]| mensagem(a, d).unwrap();
        assert_eq!(ok(&[note(true)], &[note(true), lg(true)]), "Encontrei LG ULTRAWIDE");
        assert_eq!(ok(&[note(true), lg(false)], &[note(true), lg(true)]), "Encontrei LG ULTRAWIDE", "estava apagada");
        assert_eq!(ok(&[note(true)], &[note(true), lg(true), l("d", "DELL", "HDMI", true)]), "Encontrei LG ULTRAWIDE e DELL");
        for v in [&[note(true)][..], &[note(true), lg(true)], &[note(false), lg(true)]] { assert_eq!(ok(v, v), "Nenhuma tela nova") }
        assert_eq!(ok(&[note(true), lg(true)], &[note(true)]), "Nenhuma tela nova", "saiu uma");
        assert_eq!(mensagem(&[note(true)], &[note(true), lg(false)]).unwrap_err(), "Achei LG ULTRAWIDE, mas o Windows não conseguiu ligar");
        assert!(chegou(&[note(true)], &[note(true), lg(false)]) && !chegou(&[note(true), lg(false)], &[lg(true)]));
    }

    #[test]
    fn nenhuma_tecla_fica_presa() {
        assert!(presas(0).is_empty() && presas(ATALHO.len()).is_empty() && presas(99).is_empty());
        assert_eq!(presas(1), [VK_LCONTROL]);
        assert_eq!(presas(4), [VK_B, VK_LWIN, VK_LSHIFT, VK_LCONTROL]);
        assert_eq!(presas(6), [VK_LSHIFT, VK_LCONTROL]);
    }

    /// Só lê: as telas de agora, quanto custa olhar, e se daria para estender (pergunta, não aplica). Não roda sozinho.
    #[test]
    #[ignore]
    fn telas_de_agora() {
        let t = Instant::now();
        let v = telas();
        println!("{} telas em {:?}", v.len(), t.elapsed());
        for t in &v { println!("{t:?}") }
        println!("daria para estender: {}; para a última disposição: {}", valida(SDC_TOPOLOGY_EXTEND), valida(SDC_USE_DATABASE_CURRENT));
        assert!(v.iter().any(|t| t.ativa && t.largura > 0 && t.hz > 0));
    }
}
