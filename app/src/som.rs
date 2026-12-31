//! Som do Windows: dispositivos padrão, volume geral, do microfone e de cada app.
//! Vive numa thread própria, que só trabalha enquanto a tela Som está aberta, a pedido, ou quando o Windows avisa que
//! um aparelho entrou, saiu ou virou o padrão.
use crate::processos::nome_do_app;
use crate::trabalho::{Evento, Saida};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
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
pub struct Estado { pub saida: Ponta, pub entrada: Ponta, pub apps: Vec<AppSom>,
    /// O microfone que está gravando, quando não é o que a tela mostra. Vazio se for o mesmo, ou se ninguém grava.
    pub chamada: String }

#[derive(Clone, PartialEq, Debug)]
pub enum Alvo { Saida, Entrada, App(String), Aba(u32, i64) }
/// `AlternaMic`, `LeMic` e `Aparelho` valem também com a tela Som fechada.
/// `Aparelho` é o Windows avisando que algo mudou; traz o id de quem acabou de ficar ativo.
pub enum Pedido { AlternaMic, LeMic, Abre, Fecha, Pct(Alvo, f32), Mudo(Alvo, bool), Usa(String), Aparelho(Option<String>) }

/// Nos testes o build só enxerga este app e não mexe em nada do usuário: dispositivos de som, navegador,
/// extensão ou área de transferência.
pub const SO: Option<&str> = option_env!("PC_ISLAND_SOM_TESTE");

pub fn inicia(s: Saida) -> Sender<Pedido> {
    let (tx, rx) = channel();
    let avisa = tx.clone();
    let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(move || laco(rx, avisa, s));
    tx
}

fn laco(rx: Receiver<Pedido>, tx: Sender<Pedido>, s: Saida) {
    unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
    let (mut nomes, mut mem, mut mesa) = (HashMap::new(), Memoria::nova(), None);
    loop {
        let p = match mem.falta() {
            None => match rx.recv() { Ok(p) => p, Err(_) => return },
            Some(d) => match rx.recv_timeout(d) { Ok(p) => p, Err(RecvTimeoutError::Timeout) => { mem.prazo = None; Pedido::LeMic } Err(_) => return },
        };
        if let Pedido::Aparelho(id) = p { mem.mudou(id); continue }
        if !matches!(p, Pedido::Abre | Pedido::AlternaMic | Pedido::LeMic) { continue }
        unsafe { Mesa::renova(&mut mesa, &tx) }
        let Some(m) = &mesa else { mem.insiste(true); continue };
        if !matches!(p, Pedido::Abre) { unsafe { m.mic(&s, matches!(p, Pedido::AlternaMic), &mut mem) } continue }
        let (mut ultimo, mut ordem) = (None, Vec::new());
        let mut gravando: Option<(Instant, Vec<Dispositivo>)> = None;
        loop {
            unsafe { Mesa::renova(&mut mesa, &tx) }
            let Some(m) = &mesa else { break };
            if mem.falta().is_some_and(|d| d.is_zero()) { mem.prazo = None; unsafe { m.mic(&s, false, &mut mem) } }
            // Relê duas vezes por segundo: apps começam e param de tocar, e o volume muda por fora.
            let mut e = unsafe { m.le(&mut nomes) };
            ordena(&mut e.apps, &mut ordem);
            if gravando.as_ref().is_none_or(|g| g.0.elapsed() >= QUEM_GRAVA) { gravando = Some((Instant::now(), unsafe { m.gravando(&e.entrada) })) }
            e.chamada = outro_mic(gravando.as_ref().map_or(&[], |g| &g.1), &e.entrada);
            if ultimo.as_ref() != Some(&e) { s.manda(Evento::Som(e.clone())); ultimo = Some(e) }
            let meio = Duration::from_millis(500);
            let mut p = match rx.recv_timeout(mem.falta().map_or(meio, |d| d.min(meio))) { Ok(p) => p, Err(RecvTimeoutError::Timeout) => continue, Err(_) => return };
            let mut fim = false;
            loop {
                match p {
                    Pedido::Fecha => { fim = true; break }
                    Pedido::Abre => ultimo = None,
                    Pedido::AlternaMic | Pedido::LeMic => unsafe { m.mic(&s, matches!(p, Pedido::AlternaMic), &mut mem) },
                    Pedido::Aparelho(id) => mem.mudou(id),
                    p => {
                        // Mexeu neste microfone à mão: daqui em diante ele é da pessoa, e a ilha não o religa mais.
                        let mao = if let Pedido::Mudo(Alvo::Entrada, m) = &p { Some(*m) } else { None };
                        unsafe { m.aplica(p, &mut nomes) }
                        if let (Some(mudo), Ok(id)) = (mao, unsafe { m.padrao(eCapture).and_then(|d| id_de(&d)) }) { mem.calados.mexeu(&id, mudo); mem.grava() }
                        // O Windows não avisa de mudo: sem uma leitura, a pílula e o alto da tela continuariam como antes.
                        if mao.is_some() { mem.mudou(None) }
                    }
                }
                // Um fone que entrou no meio de um arrasto não espera o arrasto acabar.
                if mem.falta().is_some_and(|d| d.is_zero()) { break }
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

/// Olhar quem está gravando abre cada microfone: com a tela Som aberta, basta de vez em quando.
const QUEM_GRAVA: Duration = Duration::from_secs(2);

/// Se o microfone mostrado também está gravando, não dá para saber qual deles é o da chamada: melhor não dizer nada.
fn outro_mic(gravando: &[Dispositivo], mostrado: &Ponta) -> String {
    let id = mostrado.atual.and_then(|n| mostrado.lista.get(n)).map(|d| d.id.as_str());
    if gravando.iter().any(|d| Some(d.id.as_str()) == id) { return String::new() }
    gravando.iter().map(|d| d.nome.as_str()).filter(|n| !n.is_empty()).collect::<Vec<_>>().join(" e ")
}

struct Mic { id: String, padrao: bool, gravando: bool, vol: IAudioEndpointVolume, ap: IMMDevice }

/// Um microfone ligado ao PC, e se ele está mudo.
#[derive(Clone, PartialEq, Debug)]
struct Visto { id: String, mudo: bool }

/// Os microfones que a ilha calou. Só decide: quem mexe no aparelho é `muda`, que diz se deu certo.
#[derive(Default)]
struct Calados {
    /// A ilha está segurando o mudo? Sem isso, os que sobraram em `ids` só esperam voltar para serem religados.
    cala: bool,
    ids: Vec<String>,
    /// Quem estava ligado na última leitura; `None` antes da primeira, quando ninguém conta como recém-chegado.
    conhecidos: Option<Vec<String>>,
    /// Quem o Windows disse que acabou de entrar. Um fone que sai e volta depressa não some entre duas leituras.
    chegaram: Vec<String>,
    /// Os que estavam em uso na última leitura: quando o navegador já pulou para o fone, dizem se a pessoa estava muda.
    usados: Vec<String>,
    /// Os que ela deixou abertos com a ilha muda. Se caírem e voltarem, continuam abertos.
    da_pessoa: Vec<String>,
}

impl Calados {
    fn chegou(&self, id: &String) -> bool { self.chegaram.contains(id) || self.conhecidos.as_ref().is_some_and(|c| !c.contains(id)) }

    fn esquece(&mut self, id: &str) { self.ids.retain(|i| i != id); self.cala &= !self.ids.is_empty(); }

    /// A pessoa mexeu neste à mão, pela tela Som.
    fn mexeu(&mut self, id: &str, mudo: bool) {
        self.esquece(id);
        self.da_pessoa.retain(|i| i != id);
        if !mudo { self.da_pessoa.push(id.into()) }
    }

    /// Ficou algo que o Windows não vai avisar de novo? Um recém-chegado que não deu para ler ou calar, um que voltou e
    /// não religou, ou um calado que ainda não confirmou. `vistos` é como eles estão depois de mexer.
    fn falta(&self, ativos: &[String], vistos: &[Visto], recente: bool) -> bool {
        if !self.cala { return ativos.iter().any(|i| self.ids.contains(i)) }
        ativos.iter().any(|i| self.chegou(i)) || recente && vistos.iter().any(|v| !v.mudo && self.ids.contains(&v.id))
    }

    /// Guarda quem está ligado e quem está em uso. Um recém-chegado que não deu para ler ou calar continua contando como recém-chegado.
    fn conhece(&mut self, ativos: &[String], vistos: &[Visto], ouvidos: &[String], falhou: &[String]) {
        let v: Vec<String> = ativos.iter().filter(|i| !self.chegou(i) || vistos.iter().any(|v| v.id == **i) && !falhou.contains(i)).cloned().collect();
        // O recém-chegado que falhou fica de fora também aqui: quem vale para a próxima tentativa é o microfone de antes.
        let u: Vec<String> = ouvidos.iter().filter(|i| v.contains(i)).cloned().collect();
        if !u.is_empty() { self.usados = u }
        self.conhecidos = Some(v);
        self.chegaram.clear();
    }

    /// A pessoa pediu mudo: cala todos os que estão abertos.
    fn silencia(&mut self, ativos: &[String], vistos: &[Visto], ouvidos: &[String], muda: &mut dyn FnMut(&str, bool) -> bool) {
        self.da_pessoa.clear();
        let mut falhou = Vec::new();
        for v in vistos.iter().filter(|v| !v.mudo) {
            if !muda(&v.id, true) { falhou.push(v.id.clone()); continue }
            self.cala = true;
            if !self.ids.contains(&v.id) { self.ids.push(v.id.clone()) }
        }
        self.conhece(ativos, vistos, ouvidos, &falhou);
    }

    /// A pessoa pediu para voltar: religa os que a ilha calou e os que estão em uso. Quem está desconectado fica
    /// na lista para quando voltar; os que já estavam mudos por outro motivo continuam assim.
    fn religa(&mut self, ativos: &[String], vistos: &[Visto], ouvidos: &[String], muda: &mut dyn FnMut(&str, bool) -> bool) {
        self.cala = false;
        self.da_pessoa.clear();
        for v in vistos.iter().filter(|v| self.ids.contains(&v.id) || ouvidos.contains(&v.id)).collect::<Vec<_>>() {
            if muda(&v.id, false) { self.ids.retain(|i| *i != v.id) }
        }
        self.conhece(ativos, vistos, ouvidos, &[]);
    }

    /// Algo mudou nos aparelhos: cala quem chegou, se a ilha segura o mudo, ou religa quem voltou, se não segura mais.
    /// Devolve quem foi calado agora. `recente`: a ilha acabou de calar, e um fone Bluetooth pode ainda não ter confirmado.
    fn revisa(&mut self, ativos: &[String], vistos: &[Visto], ouvidos: &[String], recente: bool, muda: &mut dyn FnMut(&str, bool) -> bool) -> Vec<String> {
        let novos: Vec<&Visto> = vistos.iter().filter(|v| self.chegou(&v.id)).collect();
        // Visto ligado, sem ter acabado de chegar: foi a pessoa que religou. Sai da lista, para a ilha não mexer mais nele.
        if !(self.cala && recente) {
            for v in vistos.iter().filter(|v| self.cala && !self.chegou(&v.id)).collect::<Vec<_>>() {
                self.da_pessoa.retain(|i| *i != v.id);
                if !v.mudo { self.da_pessoa.push(v.id.clone()) }
            }
            for v in vistos.iter().filter(|v| !v.mudo && !(self.cala && self.chegou(&v.id))).collect::<Vec<_>>() { self.esquece(&v.id) }
        }
        let (mut calou, mut falhou) = (Vec::new(), Vec::new());
        if self.cala {
            // O fone segue o microfone que estava em uso: se a pessoa já tinha voltado a falar nele, calar o fone a cortaria
            // no meio da conversa. Sem saber qual era, basta um dos antigos ainda estar calado pela ilha, ou todos mudos.
            let nosso = |v: &Visto| self.ids.contains(&v.id) && (v.mudo || recente);
            let velhos: Vec<&Visto> = vistos.iter().filter(|v| !self.chegou(&v.id)).collect();
            let em_uso = [ouvidos, &self.usados[..]].into_iter().map(|u| velhos.iter().filter(|v| u.contains(&v.id)).collect::<Vec<_>>()).find(|v| !v.is_empty());
            let segura = match em_uso { Some(u) => u.iter().all(|v| v.mudo || nosso(v)), None => velhos.iter().any(|v| nosso(v)) || velhos.iter().all(|v| v.mudo) };
            for v in novos.iter().filter(|v| !v.mudo) {
                if !segura || self.da_pessoa.contains(&v.id) { self.esquece(&v.id); continue }
                if !muda(&v.id, true) { falhou.push(v.id.clone()); continue }
                if !self.ids.contains(&v.id) { self.ids.push(v.id.clone()) }
                calou.push(v.id.clone());
            }
        } else {
            for v in vistos.iter().filter(|v| v.mudo && self.ids.contains(&v.id)).collect::<Vec<_>>() { if muda(&v.id, false) { self.esquece(&v.id) } }
        }
        self.conhece(ativos, vistos, ouvidos, &falhou);
        calou
    }

    /// Na primeira linha, se a ilha ainda segura o mudo; depois um id por linha, com "+" na frente dos que a pessoa deixou
    /// abertos. Os ids do Windows começam com "{".
    fn texto(&self) -> String {
        if self.ids.is_empty() { return String::new() }
        let abertos: String = self.da_pessoa.iter().filter(|_| self.cala).map(|i| format!("+{i}\n")).collect();
        format!("{}\n{}\n{abertos}", if self.cala { "mudo" } else { "ligado" }, self.ids.join("\n"))
    }
    fn do_texto(t: &str) -> Self {
        let mut l = t.lines().map(str::trim).filter(|l| !l.is_empty());
        let cala = l.next() == Some("mudo");
        let (abertos, ids): (Vec<&str>, Vec<&str>) = l.partition(|i| i.starts_with('+'));
        Calados { cala: cala && !ids.is_empty(), ids: ids.into_iter().map(Into::into).collect(), da_pessoa: abertos.into_iter().map(|i| i[1..].into()).collect(), ..Default::default() }
    }
}

/// Um aparelho entra em etapas, com vários avisos seguidos: espera esta calma antes de olhar, mas nunca mais que `NO_MAXIMO`.
const CALMA: Duration = Duration::from_millis(800);
const NO_MAXIMO: Duration = Duration::from_secs(2);
/// Quanto um fone Bluetooth pode levar para confirmar o mudo.
const CONFIRMA: Duration = Duration::from_secs(3);
/// Se ficou algo por resolver, olha de novo depois disto, e só estas vezes: não pode virar uma ronda.
const DE_NOVO: Duration = Duration::from_secs(1);
const TENTATIVAS: u32 = 5;

/// Junta os avisos seguidos numa espera só: quando chegou o primeiro, e quando olhar.
fn adia(antes: Option<(Instant, Instant)>, agora: Instant) -> (Instant, Instant) {
    let ini = antes.map_or(agora, |a| a.0);
    (ini, (agora + CALMA).min(ini + NO_MAXIMO))
}

/// O que a thread lembra entre um pedido e outro.
struct Memoria { calados: Calados, gravado: String, calou_em: Option<Instant>, prazo: Option<(Instant, Instant)>, tentou: u32 }

impl Memoria {
    /// Já nasce com uma leitura marcada: ela aprende quais microfones existem, para reconhecer os que chegarem.
    fn nova() -> Self {
        let gravado = arquivo().map(|a| crate::picos::le_de(&a)).unwrap_or_default();
        Memoria { calados: Calados::do_texto(&gravado), gravado, calou_em: None, prazo: Some((Instant::now(), Instant::now())), tentou: 0 }
    }
    fn falta(&self) -> Option<Duration> { self.prazo.map(|p| p.1.saturating_duration_since(Instant::now())) }
    fn mudou(&mut self, id: Option<String>) {
        self.calados.chegaram.extend(id);
        self.prazo = Some(adia(self.prazo, Instant::now()));
        self.tentou = 0;
    }
    /// Marca outra olhada se ficou algo por resolver e nenhuma está marcada.
    fn insiste(&mut self, falta: bool) {
        if !falta { self.tentou = 0 }
        else if self.prazo.is_none() && self.tentou < TENTATIVAS { let t = Instant::now(); self.tentou += 1; self.prazo = Some((t, t + DE_NOVO)) }
    }
    /// A ilha calou há pouco, e o aparelho pode ainda não ter confirmado?
    fn recente(&self) -> bool { self.calou_em.is_some_and(|c| c.elapsed() < CONFIRMA) }
    fn grava(&mut self) {
        let t = self.calados.texto();
        if t == self.gravado { return }
        if let Some(a) = arquivo() { if crate::picos::grava_em(&a, &t).is_err() { return } } // tenta de novo na próxima
        self.gravado = t;
    }
}

/// Os microfones calados sobrevivem ao fim da ilha: sem isso, os que não estão em uso ficariam mudos para sempre.
fn arquivo() -> Option<std::path::PathBuf> { if SO.is_some() { None } else { Some(crate::abas::pasta()?.join("calados.txt")) } }

/// O nome no aviso, do tamanho que cabe nele.
fn quem_calou(nomes: &[String]) -> String {
    match nomes {
        [n] if n.is_empty() => "O novo".into(),
        [n] if n.chars().count() > 36 => format!("{}…", n.chars().take(35).collect::<String>().trim_end()),
        [n] => n.clone(),
        v => format!("{} aparelhos", v.len()),
    }
}

/// O Windows chama isto numa thread dele: só repassa e volta. Quem olha os aparelhos é a thread do som.
#[implement(IMMNotificationClient)]
struct Porteiro(Sender<Pedido>);
impl IMMNotificationClient_Impl for Porteiro_Impl {
    fn OnDeviceStateChanged(&self, id: &PCWSTR, st: DEVICE_STATE) -> Result<()> {
        let _ = self.0.send(Pedido::Aparelho(if st == DEVICE_STATE_ACTIVE { unsafe { id.to_string() }.ok() } else { None }));
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> { let _ = self.0.send(Pedido::Aparelho(None)); Ok(()) }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> { let _ = self.0.send(Pedido::Aparelho(None)); Ok(()) }
    fn OnDefaultDeviceChanged(&self, f: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        if f == eCapture { let _ = self.0.send(Pedido::Aparelho(None)); }
        Ok(())
    }
    // Volume e mudo não passam por aqui, e o resto não interessa.
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &windows::Win32::Foundation::PROPERTYKEY) -> Result<()> { Ok(()) }
}

struct Mesa { en: IMMDeviceEnumerator, aviso: Option<IMMNotificationClient> }
impl Drop for Mesa {
    fn drop(&mut self) { if let Some(a) = &self.aviso { unsafe { let _ = self.en.UnregisterEndpointNotificationCallback(a); } } }
}

unsafe fn nome_de(d: &IMMDevice) -> String { d.OpenPropertyStore(STGM_READ).and_then(|p| p.GetValue(&PKEY_Device_FriendlyName)).map(|v| v.to_string()).unwrap_or_default() }

unsafe fn id_de(d: &IMMDevice) -> Result<String> {
    let p = d.GetId()?;
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0.cast()));
    Ok(s)
}

/// Algum programa está com este aparelho em uso?
unsafe fn grava(d: &IMMDevice) -> bool {
    d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None).and_then(|g| g.GetSessionEnumerator()).is_ok_and(|e| {
        (0..e.GetCount().unwrap_or(0)).any(|i| e.GetSession(i).and_then(|c| c.GetState()).is_ok_and(|s| s == AudioSessionStateActive))
    })
}

impl Mesa {
    unsafe fn nova() -> Result<Self> { Ok(Mesa { en: CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?, aviso: None }) }

    /// Pede ao Windows para avisar quando um aparelho entra, sai ou vira o padrão.
    unsafe fn ouve(&mut self, tx: &Sender<Pedido>) -> Result<()> {
        let a: IMMNotificationClient = Porteiro(tx.clone()).into();
        self.en.RegisterEndpointNotificationCallback(&a)?;
        self.aviso = Some(a);
        Ok(())
    }

    /// A mesma mesa vale enquanto a thread viver, porque os avisos do Windows morrem com ela. Se o serviço de som
    /// reiniciou e ela parou de responder, faz outra; se não der, fica com a que tem e tenta no próximo pedido.
    unsafe fn renova(mesa: &mut Option<Mesa>, tx: &Sender<Pedido>) {
        if mesa.as_ref().is_some_and(|m| m.aviso.is_some() && m.en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE).is_ok()) { return }
        let Ok(mut m) = Mesa::nova() else { return };
        let _ = m.ouve(tx);
        *mesa = Some(m);
    }

    unsafe fn padrao(&self, f: EDataFlow) -> Result<IMMDevice> { self.en.GetDefaultAudioEndpoint(f, eMultimedia) }

    unsafe fn dispositivos(&self, f: EDataFlow) -> Vec<IMMDevice> {
        let Ok(c) = self.en.EnumAudioEndpoints(f, DEVICE_STATE_ACTIVE) else { return Vec::new() };
        (0..c.GetCount().unwrap_or(0)).filter_map(|i| c.Item(i).ok()).collect()
    }

    unsafe fn ponta(&self, f: EDataFlow) -> Ponta {
        let lista: Vec<_> = self.dispositivos(f).iter().enumerate().filter_map(|(i, d)| Some(Dispositivo { id: id_de(d).ok()?, nome: if SO.is_some() { format!("Aparelho {}", i + 1) } else { nome_de(d) } })).collect(); // sem os nomes reais, as capturas dos testes podem ser publicadas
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
        Estado { saida: self.ponta(eRender), entrada: self.ponta(eCapture), apps, chamada: String::new() }
    }

    /// Lê ou inverte o mudo do microfone, e conta como ficou. Nas leituras, cuida também de quem chegou desde a última.
    ///
    /// Cada programa escolhe o próprio microfone, e muitas vezes não é o padrão do Windows. Então silenciar vale para
    /// todos os que estiverem ligados. `Calados` guarda os que a ilha calou: religar não mexe nos que já estavam mudos.
    unsafe fn mic(&self, s: &Saida, alterna: bool, mem: &mut Memoria) {
        // Sem resposta do Windows não dá para saber quem saiu: melhor não concluir nada.
        let Ok((ativos, mics)) = self.mics() else { return mem.insiste(true) };
        // O que importa é o microfone que alguém está ouvindo; sem ninguém gravando, o padrão.
        let ouvidos: Vec<&Mic> = if mics.iter().any(|m| m.gravando) { mics.iter().filter(|m| m.gravando).collect() } else { mics.iter().filter(|m| m.padrao).collect() };
        let mudo = |v: &[&Mic]| v.iter().all(|m| m.vol.GetMute().is_ok_and(|b| b.as_bool()));
        // Um fone Bluetooth leva um instante para confirmar o mudo novo.
        let espera = |v: &[&Mic], quer: bool| for _ in 0..20 { if mudo(v) == quer { break } std::thread::sleep(Duration::from_millis(15)) };
        let mut novos: Vec<&Mic> = Vec::new();
        if SO.is_none() {
            let ve = || mics.iter().filter_map(|m| Some(Visto { id: m.id.clone(), mudo: m.vol.GetMute().ok()?.as_bool() })).collect::<Vec<_>>();
            let (vistos, em_uso, mut lento) = (ve(), ouvidos.iter().map(|m| m.id.clone()).collect::<Vec<_>>(), false);
            let mut muda = |id: &str, quer: bool| mics.iter().find(|m| m.id == id).is_some_and(|m| m.vol.SetMute(quer, std::ptr::null()).is_ok());
            if alterna && !ouvidos.is_empty() {
                let quer = !mudo(&ouvidos);
                if quer { mem.calados.silencia(&ativos, &vistos, &em_uso, &mut muda); mem.calou_em = Some(Instant::now()) }
                else { mem.calados.religa(&ativos, &vistos, &em_uso, &mut muda) }
                espera(&ouvidos, quer);
                lento = mudo(&ouvidos) != quer;
            } else {
                let calou = mem.calados.revisa(&ativos, &vistos, &em_uso, mem.recente(), &mut muda);
                novos = mics.iter().filter(|m| calou.contains(&m.id)).collect();
                if !novos.is_empty() { mem.calou_em = Some(Instant::now()); espera(&novos, true) }
            }
            mem.insiste(lento || mem.calados.falta(&ativos, &ve(), mem.recente()));
        }
        if !ouvidos.is_empty() { s.manda(Evento::Mic(mudo(&ouvidos), alterna)) }
        if !novos.is_empty() { s.manda(Evento::MicNovo(quem_calou(&novos.iter().map(|m| nome_de(&m.ap)).collect::<Vec<_>>()))) }
        mem.grava();
    }

    /// Os microfones que algum programa está gravando agora. Nos testes, um que não é o mostrado.
    unsafe fn gravando(&self, mostrado: &Ponta) -> Vec<Dispositivo> {
        if SO.is_some() { return mostrado.lista.iter().enumerate().filter(|(i, _)| Some(*i) != mostrado.atual).take(1).map(|(_, d)| d.clone()).collect() }
        self.dispositivos(eCapture).iter().filter(|d| grava(d)).filter_map(|d| Some(Dispositivo { id: id_de(d).ok()?, nome: nome_de(d) })).collect()
    }

    /// Os ids de todos os microfones ligados, e os que deu para abrir.
    unsafe fn mics(&self) -> Result<(Vec<String>, Vec<Mic>)> {
        let padroes: Vec<String> = [eCommunications, eMultimedia].into_iter().filter_map(|r| self.en.GetDefaultAudioEndpoint(eCapture, r).and_then(|d| id_de(&d)).ok()).collect();
        let c = self.en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        let todos: Vec<(String, IMMDevice)> = (0..c.GetCount()?).filter_map(|i| { let d = c.Item(i).ok()?; Some((id_de(&d).ok()?, d)) }).collect();
        let ativos = todos.iter().map(|t| t.0.clone()).collect();
        Ok((ativos, todos.into_iter().filter_map(|(id, d)| {
            Some(Mic { padrao: padroes.contains(&id), id, gravando: grava(&d), vol: d.Activate(CLSCTX_ALL, None).ok()?, ap: d })
        }).collect()))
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

    /// Um PC de mentira: os microfones ligados (mudo ou não) e os guardados na gaveta. Nada aqui toca num aparelho.
    #[derive(Default)]
    struct Pc { ligados: Vec<Visto>, fora: Vec<Visto>, c: Calados, mexeu: Vec<(String, bool)>, usa: Vec<String> }
    impl Pc {
        fn com(ids: &[&str]) -> Self {
            let mut p = Pc { ligados: ids.iter().map(|i| Visto { id: i.to_string(), mudo: false }).collect(), ..Default::default() };
            assert!(p.le().is_empty());
            p
        }
        fn poe(&mut self, id: &str, mudo: bool) { self.ligados.push(Visto { id: id.into(), mudo }) }
        /// Tira da tomada; o Windows lembra o mudo de cada um.
        fn tira(&mut self, id: &str) { let i = self.ligados.iter().position(|v| v.id == id).unwrap(); let v = self.ligados.remove(i); self.fora.push(v) }
        fn volta(&mut self, id: &str) { let i = self.fora.iter().position(|v| v.id == id).unwrap(); let v = self.fora.remove(i); self.ligados.push(v) }
        fn mao(&mut self, id: &str, mudo: bool) { self.ligados.iter_mut().find(|v| v.id == id).unwrap().mudo = mudo }
        fn faz<R>(&mut self, f: impl FnOnce(&mut Calados, &[String], &[Visto], &mut dyn FnMut(&str, bool) -> bool) -> R) -> R {
            let (vistos, ligados, mexeu) = (self.ligados.clone(), &mut self.ligados, &mut self.mexeu);
            mexeu.clear();
            let ids: Vec<String> = vistos.iter().map(|v| v.id.clone()).collect();
            f(&mut self.c, &ids, &vistos, &mut |id, m| { mexeu.push((id.into(), m)); ligados.iter_mut().find(|v| v.id == id).unwrap().mudo = m; true })
        }
        fn le(&mut self) -> Vec<String> { let u = self.usa.clone(); self.faz(|c, a, v, m| c.revisa(a, v, &u, false, m)) }
        /// Um programa está gravando deste.
        fn usa(&mut self, id: &str) { self.usa = vec![id.into()] }
        fn cala(&mut self) { let u = self.usa.clone(); self.faz(|c, a, v, m| c.silencia(a, v, &u, m)) }
        fn religa(&mut self, em_uso: &str) { self.faz(|c, a, v, m| c.religa(a, v, &[em_uso.to_string()], m)) }
        fn falta(&self, recente: bool) -> bool { self.c.falta(&self.ligados.iter().map(|v| v.id.clone()).collect::<Vec<_>>(), &self.ligados, recente) }
        /// A ilha fecha e abre: só sobra o que foi para o arquivo.
        fn reabre(&mut self) { self.c = Calados::do_texto(&self.c.texto()) }
        fn mudos(&self) -> String { self.ligados.iter().filter(|v| v.mudo).map(|v| v.id.as_str()).collect::<Vec<_>>().join(",") }
    }

    #[test]
    fn fone_que_chega_com_a_ilha_muda_tambem_cala() {
        let mut p = Pc::com(&["mesa", "camera"]);
        p.cala();
        p.poe("fone", false);
        assert_eq!(p.le(), ["fone"]);
        assert_eq!(p.mudos(), "mesa,camera,fone");
        assert!(p.le().is_empty() && p.mexeu.is_empty(), "avisa e mexe uma vez só");
        p.religa("fone");
        assert_eq!((p.mudos().as_str(), p.c.texto().as_str()), ("", ""));
    }

    #[test]
    fn fone_que_chega_sem_mudo_fica_como_veio() {
        let mut p = Pc::com(&["mesa"]);
        p.poe("fone", false);
        assert!(p.le().is_empty() && p.mexeu.is_empty());
        // Mudo, mas não pela ilha: ela não segura nada.
        p.mao("mesa", true);
        p.poe("outro", false);
        assert!(p.le().is_empty() && p.mexeu.is_empty());
        p.cala();
        p.religa("fone");
        p.poe("mais um", false);
        assert!(p.le().is_empty() && p.mexeu.is_empty());
    }

    #[test]
    fn quem_a_pessoa_religou_a_mao_nao_e_mais_calado() {
        let mut p = Pc::com(&["mesa", "camera"]);
        p.cala();
        p.mao("mesa", false);
        p.poe("fone", false);
        assert_eq!(p.le(), ["fone"]);
        assert_eq!((p.mudos().as_str(), p.mexeu.len()), ("camera,fone", 1));
        // E se ela o calar de propósito depois, religar não mexe nele.
        p.mao("mesa", true);
        p.religa("fone");
        assert_eq!(p.mudos(), "mesa");
    }

    #[test]
    fn o_fone_segue_o_microfone_que_estava_em_uso() {
        for (religa, calou) in [("mesa", false), ("camera", true)] {
            let mut p = Pc::com(&["mesa", "camera", "linha"]);
            p.usa("mesa");
            p.cala();
            p.mao(religa, false);
            // O navegador pula para o fone antes de a ilha olhar: quem conta é o de antes.
            p.poe("fone", false);
            p.usa("fone");
            assert_eq!(p.le(), if calou { vec!["fone"] } else { vec![] }, "religou {religa}");
            assert_eq!(p.mexeu.len(), calou as usize);
            // E um segundo fone segue o primeiro.
            p.poe("outro", false);
            assert_eq!(p.le().len(), calou as usize);
        }
        // Um que a ilha calou e volta aberto também não corta quem já voltou a falar.
        let mut p = Pc::com(&["mesa", "camera", "fone"]);
        p.usa("mesa"); p.cala(); p.tira("fone"); p.le();
        p.mao("mesa", false); p.volta("fone"); p.mao("fone", false);
        assert!(p.le().is_empty() && p.mexeu.is_empty() && !p.c.ids.contains(&"fone".to_string()));
    }

    #[test]
    fn quem_a_pessoa_deixou_aberto_cai_e_volta_aberto() {
        // Visto aberto numa leitura, ou religado pela tela Som sem leitura nenhuma no meio.
        for pela_tela in [false, true] {
            let mut p = Pc::com(&["mesa", "camera"]);
            p.usa("camera");
            p.cala();
            p.mao("mesa", false);
            if pela_tela { p.c.mexeu("mesa", false) } else { p.le(); }
            p.tira("mesa"); p.tira("camera"); p.le(); p.volta("mesa"); p.volta("camera");
            assert!(p.le().is_empty() && p.mexeu.is_empty() && p.mudos() == "camera");
            // O próximo mudo vale para todos outra vez.
            p.cala();
            p.tira("mesa"); p.le(); p.volta("mesa"); p.mao("mesa", false);
            assert_eq!(p.le(), ["mesa"]);
        }
        // Calou de novo à mão: deixa de ser um dos abertos.
        let mut p = Pc::com(&["mesa", "camera"]);
        p.cala();
        p.c.mexeu("mesa", false);
        p.c.mexeu("mesa", true);
        assert!(p.c.da_pessoa.is_empty() && p.c.ids == ["camera"]);
    }

    #[test]
    fn religado_a_mao_o_unico_acaba_o_mudo_da_ilha() {
        let mut p = Pc::com(&["mesa"]);
        p.cala();
        p.mao("mesa", false);
        p.poe("fone", false);
        assert!(p.le().is_empty() && p.mexeu.is_empty() && !p.c.cala);
        // O mesmo com um calado que está desconectado: ele não prende os que chegam.
        let mut p = Pc::com(&["mesa", "fone"]);
        p.cala();
        p.tira("fone");
        p.le();
        p.mao("mesa", false);
        p.poe("outro", false);
        assert!(p.le().is_empty() && p.mexeu.is_empty());
    }

    #[test]
    fn aparelho_que_sai_e_volta() {
        let mut p = Pc::com(&["mesa", "fone"]);
        p.cala();
        // Voltou ainda no mudo: continua mudo, sem aviso.
        p.tira("fone"); p.le(); p.volta("fone");
        assert!(p.le().is_empty() && p.mudos() == "mesa,fone");
        // Voltou aberto: cala de novo.
        p.tira("fone"); p.le(); p.volta("fone"); p.mao("fone", false);
        assert_eq!(p.le(), ["fone"]);
        // Saiu e voltou aberto entre duas leituras: só o aviso do Windows conta.
        p.mao("fone", false);
        p.c.chegaram.push("fone".into());
        assert_eq!(p.le(), ["fone"]);
        // Religou com ele fora: a ilha lembra, e religa quando ele volta.
        p.tira("fone"); p.le(); p.religa("mesa");
        assert_eq!((p.mudos().as_str(), p.c.ids.join(",").as_str()), ("", "fone"));
        p.volta("fone");
        assert!(p.le().is_empty());
        assert_eq!((p.mudos().as_str(), p.c.texto().as_str()), ("", ""));
    }

    #[test]
    fn a_ilha_reaberta_lembra_quem_calou() {
        let mut p = Pc::com(&["mesa", "camera", "de proposito"]);
        p.mao("de proposito", true);
        p.cala();
        p.reabre();
        // O que apareceu com a ilha fechada não é recém-chegado: pode ter sido aberto de propósito.
        p.poe("velho", false);
        assert!(p.le().is_empty() && p.mexeu.is_empty() && p.c.cala);
        p.poe("fone", false);
        assert_eq!(p.le(), ["fone"]);
        p.religa("mesa");
        assert_eq!(p.mudos(), "de proposito");
        // Fechada enquanto esperava um aparelho voltar: religa ao abrir, sem segurar o mudo.
        p.cala(); p.tira("camera"); p.le(); p.religa("mesa"); p.reabre(); p.volta("camera");
        assert!(p.le().is_empty() && p.mudos() == "de proposito" && p.c.ids.is_empty());
    }

    /// A pessoa religou só o fone, e ele conecta depois de a ilha abrir de novo: continua aberto.
    #[test]
    fn a_ilha_reaberta_lembra_quem_a_pessoa_deixou_aberto() {
        for pela_tela in [false, true] {
            let mut p = Pc::com(&["mesa", "fone"]);
            p.cala();
            p.mao("fone", false);
            if pela_tela { p.c.mexeu("fone", false) } else { p.le(); }
            assert_eq!(p.c.texto(), "mudo\nmesa\n+fone\n");
            p.tira("fone");
            p.reabre();
            p.le();
            p.volta("fone");
            assert!(p.le().is_empty() && p.mexeu.is_empty() && p.mudos() == "mesa");
            // O próximo mudo vale para todos, e esquece isso.
            p.cala();
            assert_eq!((p.mudos().as_str(), p.c.texto().as_str()), ("mesa,fone", "mudo\nmesa\nfone\n"));
        }
    }

    /// O fone acaba de entrar e ainda não aceita comandos quando a pessoa aperta o atalho.
    #[test]
    fn recem_chegado_que_recusa_o_atalho_e_tentado_de_novo() {
        let mut p = Pc::com(&["mesa"]);
        p.usa("mesa");
        p.poe("fone", false);
        let (ids, vistos) = (vec!["mesa".to_string(), "fone".into()], p.ligados.clone());
        p.c.silencia(&ids, &vistos, &["mesa".into()], &mut |id, _| id == "mesa");
        p.mao("mesa", true);
        assert!(p.falta(false) && p.c.ids == ["mesa"]);
        assert_eq!(p.le(), ["fone"]);
        assert!(!p.falta(false) && p.mudos() == "mesa,fone");
    }

    #[test]
    fn duas_trocas_de_padrao_seguidas() {
        let mut p = Pc::com(&["mesa", "camera"]);
        p.cala();
        for _ in 0..2 { assert!(p.le().is_empty() && p.mexeu.is_empty()) }
        assert_eq!(p.mudos(), "mesa,camera");
        // Avisos seguidos viram uma espera só, que não passa do limite.
        let t = Instant::now();
        let ms = Duration::from_millis;
        let a = adia(None, t);
        assert_eq!(a, (t, t + CALMA));
        let b = adia(Some(a), t + ms(300));
        assert_eq!(b, (t, t + ms(300) + CALMA));
        assert_eq!(adia(Some(b), t + ms(1900)), (t, t + NO_MAXIMO));
    }

    #[test]
    fn fone_lento_para_confirmar_nao_sai_da_lista() {
        let mut p = Pc::com(&["mesa", "fone"]);
        p.cala();
        p.mao("fone", false); // o SetMute foi aceito, mas a leitura ainda diz aberto
        p.faz(|c, a, v, m| c.revisa(a, v, &[], true, m));
        assert!(p.c.ids.contains(&"fone".to_string()) && p.mexeu.is_empty());
        // Olha de novo até ele confirmar, para o ícone não ficar errado; passado o tempo, não insiste.
        assert!(p.falta(true) && !p.falta(false));
        p.mao("fone", true);
        assert!(!p.falta(true));
    }

    #[test]
    fn quem_falhou_ao_calar_e_tentado_de_novo() {
        let mut p = Pc::com(&["mesa"]);
        p.cala();
        p.poe("fone", false);
        assert!(p.faz(|c, a, v, _| c.revisa(a, v, &[], false, &mut |_, _| false)).is_empty());
        assert!(!p.c.ids.contains(&"fone".to_string()) && p.falta(false));
        // Ligado, mas nem deu para ler.
        let (mut ids, so_mesa) = (vec!["mesa".to_string()], p.ligados[..1].to_vec());
        ids.push("fone".into());
        p.c.revisa(&ids, &so_mesa, &[], false, &mut |_, _| true);
        assert!(p.falta(false));
        assert_eq!(p.le(), ["fone"]);
        assert!(!p.falta(false));
        // O que voltou e não religou também; e sem mudo da ilha, um fone que não abre não importa.
        p.tira("fone"); p.le(); p.religa("mesa"); p.volta("fone");
        p.faz(|c, a, v, _| c.revisa(a, v, &[], false, &mut |_, _| false));
        assert!(p.falta(false));
        p.le();
        assert!(!p.falta(false) && p.mudos().is_empty());
        ids.push("quebrado".into());
        let v = p.ligados.clone();
        p.c.revisa(&ids, &v, &[], false, &mut |_, _| true);
        assert!(!p.c.falta(&ids, &v, false));
    }

    #[test]
    fn olha_de_novo_mas_nao_para_sempre() {
        let mut m = Memoria { calados: Calados::default(), gravado: String::new(), calou_em: None, prazo: None, tentou: 0 };
        m.insiste(false);
        assert!(m.falta().is_none(), "parada, não marca nada");
        for _ in 0..TENTATIVAS {
            m.insiste(true);
            assert!(m.falta().is_some_and(|d| d <= DE_NOVO));
            m.prazo = None; // a thread olhou
        }
        m.insiste(true);
        assert!(m.falta().is_none());
        // Outro aviso do Windows recomeça a conta, e a olhada que ele marcou não é trocada.
        m.mudou(None);
        let p = m.prazo;
        m.insiste(true);
        assert!(m.prazo == p && m.tentou == 0);
    }

    #[test]
    fn arquivo_dos_calados() {
        for (cala, ids) in [(true, vec!["a", "b"]), (false, vec!["a"])] {
            let c = Calados { cala, ids: ids.iter().map(|i| i.to_string()).collect(), ..Default::default() };
            let v = Calados::do_texto(&c.texto());
            assert_eq!((v.cala, &v.ids), (c.cala, &c.ids));
        }
        for t in ["", "mudo\n", "\n\n"] { let c = Calados::do_texto(t); assert!(!c.cala && c.ids.is_empty()) }
    }

    #[test]
    fn o_nome_cabe_no_aviso() {
        let n = |v: &[&str]| quem_calou(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(n(&["Microfone (Fone)"]), "Microfone (Fone)");
        assert_eq!(n(&["Microfone (WH-1000XM4 Hands-Free AG Audio)"]).chars().count(), 36);
        assert_eq!(n(&["a", "b"]), "2 aparelhos");
    }

    #[test]
    fn a_chamada_por_outro_microfone() {
        let d = |n: &str| Dispositivo { id: n.to_lowercase(), nome: n.into() };
        let p = |atual| Ponta { lista: vec![d("Mesa"), d("Fone")], atual, vol: Volume::default() };
        assert_eq!(outro_mic(&[], &p(Some(0))), "");
        assert_eq!(outro_mic(&[d("Mesa")], &p(Some(0))), "", "é o mostrado");
        assert_eq!(outro_mic(&[d("Fone")], &p(Some(0))), "Fone");
        assert_eq!(outro_mic(&[d("Fone"), d("Linha")], &p(Some(0))), "Fone e Linha");
        assert_eq!(outro_mic(&[d("Fone"), d("Mesa")], &p(Some(0))), "", "não dá para saber qual é o da chamada");
        assert_eq!(outro_mic(&[d("Fone")], &p(None)), "Fone");
    }

    /// Quanto custa olhar quem está gravando. Só lê. Não roda sozinho.
    #[test]
    #[ignore]
    fn quanto_custa_ver_quem_grava() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let m = Mesa::nova().unwrap();
            for _ in 0..5 {
                let t = Instant::now();
                let e = m.le(&mut HashMap::new());
                let (le, t) = (t.elapsed(), Instant::now());
                let n = m.gravando(&e.entrada).len();
                println!("ler a tela Som {le:?}, ver quem grava {:?}: {n} de {}", t.elapsed(), e.entrada.lista.len());
            }
        }
    }

    /// Só confere que o Windows aceita o pedido de avisos e o solta no fim. Não muda nada. Não roda sozinho.
    #[test]
    #[ignore]
    fn o_windows_aceita_avisar_e_solta() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let (tx, rx) = channel();
            let mut mesa = None;
            Mesa::renova(&mut mesa, &tx);
            drop(tx);
            assert!(mesa.as_ref().unwrap().aviso.is_some());
            let en = mesa.as_ref().unwrap().en.clone();
            let aviso = mesa.as_ref().unwrap().aviso.clone().unwrap();
            drop(mesa);
            assert!(en.UnregisterEndpointNotificationCallback(&aviso).is_err(), "já devia estar solto");
            drop(aviso);
            assert!(matches!(rx.recv_timeout(Duration::from_secs(1)), Err(RecvTimeoutError::Disconnected)), "o Windows ainda segura o aviso");
        }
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
            let mut livres = Mesa::nova().unwrap().mics().unwrap().1;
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
            let mut calados = Calados::default();
            let ids: Vec<String> = livres.iter().map(|m| m.id.clone()).collect();
            let vistos = || livres.iter().map(|m| Visto { id: m.id.clone(), mudo: m.vol.GetMute().unwrap().as_bool() }).collect::<Vec<_>>();
            let mut muda = |id: &str, quer: bool| livres.iter().find(|m| m.id == id).unwrap().vol.SetMute(quer, std::ptr::null()).is_ok();
            calados.silencia(&ids, &vistos(), &[], &mut muda);
            std::thread::sleep(Duration::from_millis(300));
            let durante = le();
            println!("calou {} microfone(s)", calados.ids.len());
            calados.religa(&ids, &vistos(), &[], &mut muda);
            std::thread::sleep(Duration::from_millis(300));
            let depois = le();
            for (m, a) in livres.iter().zip(&antes) { let _ = m.vol.SetMute(*a, std::ptr::null()); }
            std::thread::sleep(Duration::from_millis(300));
            assert!(durante.iter().all(|m| *m) && depois[0] && depois[1..] == antes[1..] && le() == antes && calados.ids.is_empty(), "{antes:?} {durante:?} {depois:?}");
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
