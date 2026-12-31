//! Volume por aba. O Windows só enxerga o navegador inteiro, então uma extensão conta quais abas têm som.
//!
//! O navegador abre este mesmo executável como ponte ("native messaging"): ela só repassa mensagens entre
//! a extensão e a ilha, por um canal local que não aceita conexões de fora do PC.
use crate::som::Volume;
use crate::trabalho::{Evento, Saida};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Pipes::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, INFINITE};
use windows::Win32::System::IO::*;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

const ID: &str = "fdihpdmdogjbgmdajkdeioamjbclidbg";
/// A mesma extensão, instalada pela Chrome Web Store. A loja dá outro ID.
const ID_LOJA: &str = "kemdmhobkcdakmpghnkabakbaekdpnnm";
const HOST: &str = "com.pcisland.abas";
const NAVEGADORES: [&str; 4] = ["Google\\Chrome", "Microsoft\\Edge", "BraveSoftware\\Brave-Browser", "Chromium"];
const MAIOR: usize = 512 << 10;
const MANIFESTO: &str = include_str!("../extensao/manifest.json");
const FUNDO: &str = include_str!("../extensao/fundo.js");
const PAGINA: &str = include_str!("../extensao/pagina.js");

/// Compara versões como "1.5" e "1.5.1", número a número.
fn mais_velha(a: &str, b: &str) -> bool {
    let n = |v: &str| { let mut r = [0u32; 4]; for (r, p) in r.iter_mut().zip(v.split('.')) { *r = p.parse().unwrap_or(0) } r };
    n(a) < n(b)
}
fn versao_nova() -> &'static str { MANIFESTO.split("\"version\": \"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("") }

#[derive(Clone, PartialEq, Debug)]
pub struct Aba { pub conexao: u32, pub id: i64, pub titulo: String, pub vol: Volume, pub tocando: bool }

/// Pedido para descansar abas: esperando o navegador ou com a resposta ainda não lida.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Descanso { Esperando, Feito(usize) }

struct Ligacao { n: u32, cano: Arc<Cano>, id: String, navegador: String, versao: String, abas: Vec<Aba>, paradas: Option<usize>, descanso: Option<Descanso>,
    /// A ilha já mandou esta ligação recarregar a extensão.
    renova: bool }
impl Ligacao {
    /// Só desde a 1.6 a extensão descansa abas sem perder um envio no meio ou um trabalho por salvar. Às antigas não se pede.
    fn descansa(&self) -> bool { !mais_velha(&self.versao, "1.6") }
    /// Só desde a 1.7 a extensão mostra uma aba, e a instalada à mão se recarrega quando a ilha manda.
    fn leva(&self) -> bool { !mais_velha(&self.versao, "1.7") }
    fn se_renova(&self, nova: &str) -> bool { self.id == ID && self.leva() && mais_velha(&self.versao, nova) }
}

#[derive(Clone, Default)]
pub struct Abas { l: Arc<Mutex<Vec<Ligacao>>>,
    /// O navegador e a versão das extensões que já foram mandadas recarregar.
    renovadas: Arc<Mutex<Vec<(String, String)>>> }

impl Abas {
    pub fn conectado(&self) -> bool { !self.l.lock().unwrap().is_empty() }
    /// Navegadores de mentira, um para cada versão da extensão.
    #[cfg(test)]
    pub fn com(versoes: &[&str]) -> Self {
        let (abas, c) = (Abas::default(), Arc::new(Cano(INVALID_HANDLE_VALUE)));
        for (i, v) in versoes.iter().enumerate() { abas.recebe(i as u32, &c, &mut ID.to_string(), Msg::Lista("Google Chrome".into(), v.to_string(), vec![])); }
        abas
    }
    /// Um navegador de mentira com estas abas.
    #[cfg(test)]
    pub fn com_abas(versao: &str, ids: &[i64]) -> Self {
        let abas = Self::com(&[versao]);
        abas.l.lock().unwrap()[0].abas = ids.iter().map(|&id| Aba { conexao: 0, id, titulo: format!("Aba {id}"), vol: Volume { pct: 100.0, mudo: false }, tocando: true }).collect();
        abas
    }
    /// Algum navegador sabe descansar abas sem perder nada?
    pub fn pode_descansar(&self) -> bool { self.l.lock().unwrap().iter().any(Ligacao::descansa) }
    /// O navegador ainda usa arquivos antigos da extensão? Quem recarrega é o usuário, para não cair no meio de uma chamada.
    /// A da loja se atualiza sozinha: pode estar à frente da que vem na ilha, e se estiver atrás não há o que a pessoa fazer.
    /// Sem ID (ponte de antes da 0.6.1) quem entrega é o número: só a da loja foi 1.5.1.
    pub fn antiga(&self) -> bool { self.antiga_que(versao_nova()) }
    /// Desde a 1.7 a própria ilha recarrega a extensão. Só pede à pessoa se já tentou e a extensão voltou igual.
    fn antiga_que(&self, nova: &str) -> bool {
        let ja = self.renovadas.lock().unwrap();
        self.l.lock().unwrap().iter().any(|l| l.id != ID_LOJA && !(l.id.is_empty() && l.versao == "1.5.1") && mais_velha(&l.versao, nova)
            && (!l.se_renova(nova) || !l.renova && ja.iter().any(|(n, v)| (n, v) == (&l.navegador, &l.versao))))
    }
    /// Recarrega as extensões instaladas à mão que ficaram para trás da que vem nesta ilha. Uma vez por navegador e versão, para
    /// nunca virar laço.
    pub fn renova(&self) { self.renova_para(versao_nova()) }
    fn renova_para(&self, nova: &str) {
        let (mut ja, mut agora, mut l) = (self.renovadas.lock().unwrap(), vec![], self.l.lock().unwrap());
        let qual = |l: &Ligacao| (l.navegador.clone(), l.versao.clone());
        // Duas ligações iguais são dois perfis: vão juntas, ou esperam juntas. Espera a resposta de um descanso, e ninguém
        // estar mudo: ao sair, a extensão leva junto o mudo das abas, e uma delas tocaria do nada.
        let ocupadas: Vec<_> = l.iter().filter(|l| l.se_renova(nova) && (l.descanso == Some(Descanso::Esperando) || l.abas.iter().any(|a| a.vol.mudo))).map(qual).collect();
        for l in l.iter_mut().filter(|l| l.se_renova(nova)) {
            let q = qual(l);
            if ja.contains(&q) || ocupadas.contains(&q) { continue }
            l.renova = l.cano.quadro("recarrega").is_ok();
            // A que não ouviu ainda tem a vez dela, quando se ligar de novo.
            if l.renova { agora.push(q) }
        }
        ja.append(&mut agora);
    }
    pub fn tem(&self, marca: &str) -> bool { self.l.lock().unwrap().iter().any(|l| l.navegador == marca) }
    /// Abas por navegador, com o nome que a extensão informou. Quem tem a extensão da loja e a instalada à mão ao mesmo
    /// tempo manda cada aba duas vezes: vale a primeira. O número da aba não se repete entre perfis do mesmo navegador.
    pub fn todas(&self) -> Vec<(String, Vec<Aba>)> {
        let mut r: Vec<(String, Vec<Aba>)> = Vec::new();
        for l in self.l.lock().unwrap().iter() {
            let novas = l.abas.iter().filter(|a| !r.iter().any(|(n, v)| *n == l.navegador && v.iter().any(|b| b.id == a.id))).cloned().collect();
            r.push((l.navegador.clone(), novas));
        }
        r
    }

    pub fn pede(&self, conexao: u32, id: i64, vol: Volume, so_mudo: bool) {
        let mut l = self.l.lock().unwrap();
        let Some(l) = l.iter_mut().find(|l| l.n == conexao) else { return };
        if let Some(a) = l.abas.iter_mut().find(|a| a.id == id) { a.vol = vol }
        let _ = l.cano.quadro(&if so_mudo { format!("m {id} {}", vol.mudo as u8) } else { format!("v {id} {:.0}", vol.pct) });
    }

    /// O navegador desta aba sabe mostrá-la?
    pub fn leva(&self, conexao: u32) -> bool { self.l.lock().unwrap().iter().any(|l| l.n == conexao && l.leva()) }
    /// Mostra a aba, com a janela dela na frente.
    pub fn vai(&self, conexao: u32, id: i64) {
        let l = self.l.lock().unwrap();
        let Some(l) = l.iter().find(|l| l.n == conexao && l.leva()) else { return };
        // O clique foi na ilha: sem a licença dela, o Windows só faria o navegador piscar na barra de tarefas.
        if !cfg!(test) && crate::som::SO.is_none() { unsafe { let _ = AllowSetForegroundWindow(ASFW_ANY); } }
        let _ = l.cano.quadro(&format!("a {id}"));
    }

    /// Pergunta a cada navegador quantas abas estão sem uso há mais de `min` minutos. Avisa com `Evento::Abas`.
    pub fn conta_paradas(&self, min: u32) { for l in self.l.lock().unwrap().iter().filter(|l| l.descansa()) { let _ = l.cano.quadro(&format!("conta {min}")); } }
    /// Soma das últimas respostas; `None` se ninguém respondeu. É o máximo: as abas com algo digitado só são descobertas ao descansar.
    pub fn paradas(&self) -> Option<usize> { soma_paradas(self.l.lock().unwrap().iter().filter_map(|l| Some((&*l.navegador, &*l.id, l.paradas?)))) }

    /// Tira da memória as abas sem uso há mais de `min` minutos. Avisa com `Evento::Abas`.
    pub fn descansa(&self, min: u32) {
        for l in self.l.lock().unwrap().iter_mut().filter(|l| l.descansa() && l.descanso != Some(Descanso::Esperando)) {
            l.descanso = l.cano.quadro(&format!("descansa {min}")).ok().map(|_| Descanso::Esperando);
        }
    }
    /// Quantas abas dormiram no último `descansa`, uma vez só e quando todos os navegadores tiverem respondido.
    pub fn descansadas(&self) -> Option<usize> {
        let mut l = self.l.lock().unwrap();
        if l.iter().any(|l| l.descanso == Some(Descanso::Esperando)) { return None }
        l.iter_mut().filter_map(|l| match l.descanso.take()? { Descanso::Feito(n) => Some(n), _ => None }).reduce(|a, b| a + b)
    }

    /// Guarda o que um navegador disse. `false` se não muda nada para a ilha. O ID da extensão chega antes da primeira
    /// lista, quando a ligação ainda não conta como navegador: até lá fica em `id`, de quem atende.
    fn recebe(&self, n: u32, cano: &Arc<Cano>, id: &mut String, m: Msg) -> bool {
        let mut l = self.l.lock().unwrap();
        match (l.iter_mut().find(|l| l.n == n), m) {
            (Some(l), Msg::Lista(_, versao, abas)) => (l.versao, l.abas) = (versao, abas),
            (None, Msg::Id(i)) => { *id = i; return false }
            (None, Msg::Lista(navegador, versao, abas)) => l.push(Ligacao { n, cano: cano.clone(), id: id.clone(), navegador, versao, abas, paradas: None, descanso: None, renova: false }),
            (Some(l), Msg::Paradas(q)) => l.paradas = Some(q),
            (Some(l), Msg::Descanso(q)) if l.descanso == Some(Descanso::Esperando) => l.descanso = Some(Descanso::Feito(q)),
            _ => return false,
        }
        true
    }
}

/// Soma as abas paradas de (navegador, ID da extensão, quantas). O mesmo ID duas vezes no navegador são dois perfis, com abas
/// diferentes; IDs diferentes são a extensão da loja e a instalada à mão contando as mesmas abas, e vale a maior conta.
/// Sem ID (ponte de antes da 0.6.1) não há como saber: soma, como sempre foi.
fn soma_paradas<'a>(l: impl Iterator<Item = (&'a str, &'a str, usize)>) -> Option<usize> {
    let mut s: Vec<(&str, &str, usize)> = Vec::new();
    for (nav, id, q) in l { match s.iter_mut().find(|s| (s.0, s.1) == (nav, id)) { Some(s) => s.2 += q, None => s.push((nav, id, q)) } }
    s.iter().filter(|a| a.1.is_empty() || !s.iter().any(|b| a.0 == b.0 && !b.1.is_empty() && (b.2, b.1) > (a.2, a.1))).map(|a| a.2).reduce(|a, b| a + b)
}

/// Canal local de mão dupla. Leitura e escrita correm ao mesmo tempo, por isso usam E/S sobreposta.
struct Cano(HANDLE);
unsafe impl Send for Cano {}
unsafe impl Sync for Cano {}
impl Drop for Cano { fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } } }

impl Cano {
    fn faz(&self, f: impl FnOnce(*mut OVERLAPPED) -> Result<()>) -> Result<usize> {
        unsafe {
            let ev = Owned::new(CreateEventW(None, true, false, None)?);
            let mut o = OVERLAPPED { hEvent: *ev, ..Default::default() };
            if let Err(e) = f(&mut o) { if e.code() != ERROR_IO_PENDING.to_hresult() { return Err(e) } }
            let mut n = 0;
            GetOverlappedResultEx(self.0, &o, &mut n, INFINITE, false)?;
            Ok(n as usize)
        }
    }
    fn enche(&self, b: &mut [u8]) -> Result<()> {
        let mut i = 0;
        while i < b.len() {
            let n = self.faz(|o| unsafe { ReadFile(self.0, Some(&mut b[i..]), None, Some(o)) })?;
            if n == 0 { return Err(ERROR_BROKEN_PIPE.into()) }
            i += n;
        }
        Ok(())
    }
    fn le(&self) -> Result<Vec<u8>> {
        let mut t = [0u8; 4];
        self.enche(&mut t)?;
        let n = u32::from_le_bytes(t) as usize;
        if n > MAIOR { return Err(ERROR_INVALID_DATA.into()) }
        let mut b = vec![0; n];
        self.enche(&mut b)?;
        Ok(b)
    }
    fn escreve(&self, dados: &[u8]) -> Result<()> {
        let mut q = (dados.len() as u32).to_le_bytes().to_vec();
        q.extend_from_slice(dados);
        let mut i = 0;
        while i < q.len() { i += self.faz(|o| unsafe { WriteFile(self.0, Some(&q[i..]), None, Some(o)) })?; }
        Ok(())
    }
    /// Manda um texto simples (sem aspas nem barras) como mensagem JSON.
    fn quadro(&self, s: &str) -> Result<()> { self.escreve(format!("\"{s}\"").as_bytes()) }
}

/// Um canal por usuário do Windows. Os testes usam outro, para não falar com o navegador de verdade.
fn canal() -> HSTRING {
    let teste = if crate::som::SO.is_some() { "teste-" } else { "" };
    HSTRING::from(format!("\\\\.\\pipe\\pc-island-{teste}{}", std::env::var("USERNAME").unwrap_or_default()))
}

/// Lado da ilha: atende um navegador por vez e volta a esperar o próximo.
pub fn atende(abas: Abas, s: Saida) {
    let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(move || for n in 1u32.. {
        let h = unsafe { CreateNamedPipeW(&canal(), PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED, PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES, 16384, 16384, 0, None) };
        if h.is_invalid() { std::thread::sleep(Duration::from_secs(5)); continue }
        let cano = Arc::new(Cano(h));
        match cano.faz(|o| unsafe { ConnectNamedPipe(h, Some(o)) }) {
            Ok(_) => {}
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => {}
            Err(_) => continue,
        }
        let (abas, s) = (abas.clone(), s.clone());
        let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(move || {
            let _ = cano.quadro("lista");
            let mut id = String::new();
            while let Ok(b) = cano.le() {
                if texto_json(&b).and_then(|t| separa(&t, n)).is_some_and(|m| abas.recebe(n, &cano, &mut id, m)) { s.manda(Evento::Abas) }
            }
            abas.l.lock().unwrap().retain(|l| l.n != n);
            s.manda(Evento::Abas);
        });
    });
}

#[derive(PartialEq, Debug)]
enum Msg { Id(String), Paradas(usize), Descanso(usize), Lista(String, String, Vec<Aba>) }

/// O tipo da mensagem vem na primeira linha; a lista de abas começa pelo nome do navegador.
fn separa(t: &str, conexao: u32) -> Option<Msg> {
    let mut l = t.split('\n');
    let tipo = l.next()?;
    let mut num = || l.next()?.parse::<usize>().ok().filter(|n| *n < 100_000);
    match tipo {
        // Veja `apresenta`.
        "paradas" if t.starts_with("paradas\nid\n") => t.split('\n').nth(2).filter(|i| eh_id(i)).map(|i| Msg::Id(i.into())),
        "diag" => None, // resumo que as extensões até a 1.5 mandavam
        "paradas" => { let n = num()?; num()?; Some(Msg::Paradas(n)) }
        "descanso" => num().map(Msg::Descanso),
        _ => interpreta(t, conexao).map(|(nav, versao, abas)| Msg::Lista(nav, versao, abas)),
    }
}

/// Primeira linha, o navegador e a versão da extensão; as outras, "id, volume, mudo, tocando, título" separados por tab.
fn interpreta(t: &str, conexao: u32) -> Option<(String, String, Vec<Aba>)> {
    let mut l = t.split('\n');
    let (nav, versao) = { let p = l.next()?; p.split_once('\t').unwrap_or((p, "")) };
    let abas = l.take(50).filter_map(|x| {
        let mut c = x.splitn(5, '\t');
        let id = c.next()?.parse().ok()?;
        let pct = c.next()?.parse::<f32>().ok()?.clamp(0.0, 100.0);
        let (mudo, tocando) = (c.next()? == "1", c.next()? == "1");
        Some(Aba { conexao, id, titulo: c.next()?.chars().filter(|c| !c.is_control()).take(120).collect(), vol: Volume { pct, mudo }, tocando })
    }).collect();
    Some((nav.chars().take(40).collect(), versao.into(), abas))
}

/// Conteúdo de uma mensagem que é só um texto JSON: `"..."`.
fn texto_json(b: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(b).ok()?.trim().strip_prefix('"')?.strip_suffix('"')?;
    let mut u: Vec<u16> = Vec::with_capacity(s.len());
    let mut c = s.chars();
    while let Some(x) = c.next() {
        if x != '\\' { u.extend_from_slice(x.encode_utf16(&mut [0; 2])); continue }
        u.push(match c.next()? {
            'n' => 10, 't' => 9, 'r' => 13, 'b' => 8, 'f' => 12,
            'u' => { let h: String = c.by_ref().take(4).collect(); u16::from_str_radix(&h, 16).ok()? }
            o => o as u16,
        });
    }
    Some(String::from_utf16_lossy(&u))
}

/// O ID de uma extensão são 32 letras de "a" a "p".
fn eh_id(i: &str) -> bool { i.len() == 32 && i.bytes().all(|c| (b'a'..=b'p').contains(&c)) }
/// O navegador diz qual extensão abriu a ponte: "chrome-extension://<id>/".
fn id_dos_args(args: impl Iterator<Item = String>) -> Option<String> {
    args.filter_map(|a| Some(a.strip_prefix("chrome-extension://")?.trim_end_matches('/').to_string())).find(|i| eh_id(i))
}

/// A primeira mensagem da ponte, que não vem da extensão: de quem é esta ligação. Tem cara de contagem estragada para a ilha
/// de antes da 0.6.1 descartar, em vez de achar que "id" é o nome do navegador.
fn apresenta(id: &str) -> String { format!("paradas\\nid\\n{id}") }

/// O navegador abriu este executável como ponte?
pub fn eh_ponte(args: &[String]) -> bool { args.iter().any(|a| a.starts_with("chrome-extension://")) }

/// Lado do navegador: repassa mensagens e reconecta se a ilha fechar e abrir. Acaba quando o navegador fecha.
pub fn ponte() {
    let id = id_dos_args(std::env::args());
    let atual: Arc<Mutex<Option<Arc<Cano>>>> = Default::default();
    let a = atual.clone();
    std::thread::spawn(move || {
        let mut e = std::io::stdin().lock();
        loop {
            let mut t = [0u8; 4];
            if e.read_exact(&mut t).is_err() { std::process::exit(0) }
            let n = u32::from_le_bytes(t) as usize;
            if n > MAIOR { std::process::exit(1) }
            let mut b = vec![0; n];
            if e.read_exact(&mut b).is_err() { std::process::exit(0) }
            let c = a.lock().unwrap().clone();
            if let Some(c) = c { let _ = c.escreve(&b); }
        }
    });
    loop {
        // SECURITY_IDENTIFICATION: quem estiver do outro lado não pode agir em nome do usuário.
        let h = unsafe { CreateFileW(&canal(), GENERIC_READ.0 | GENERIC_WRITE.0, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, None) };
        if let Ok(h) = h {
            let c = Arc::new(Cano(h));
            // Antes de liberar o canal para a extensão: a ilha precisa saber de quem é a primeira lista.
            if let Some(id) = &id { let _ = c.quadro(&apresenta(id)); }
            *atual.lock().unwrap() = Some(c.clone());
            while let Ok(b) = c.le() {
                let mut s = std::io::stdout().lock();
                if s.write_all(&(b.len() as u32).to_le_bytes()).and_then(|_| s.write_all(&b)).and_then(|_| s.flush()).is_err() { return }
            }
            *atual.lock().unwrap() = None;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// A pasta de dados da ilha. Os testes ficam sem ela, para não ler nem mudar o que é de quem está usando o PC.
pub(crate) fn pasta() -> Option<std::path::PathBuf> { if cfg!(test) { return None } Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("PC Island")) }

fn grava(ext: &std::path::Path) -> Option<()> {
    std::fs::write(ext.join("fundo.js"), FUNDO).ok()?;
    std::fs::write(ext.join("pagina.js"), PAGINA).ok()?;
    std::fs::write(ext.join("manifest.json"), MANIFESTO).ok()
}

pub fn pasta_da_extensao() -> Option<std::path::PathBuf> { pasta().map(|p| p.join("extensao")).filter(|e| e.is_dir()) }

/// Ao iniciar, deixa a extensão e a ponte iguais às deste executável. Assim tudo continua funcionando quando o app é
/// atualizado ou muda de pasta, e a extensão da loja se conecta sem nenhum passo na ilha.
pub fn atualiza() { prepara(); }

/// Um navegador instalado neste PC que aceita a extensão.
pub struct Navegador { pub nome: &'static str, pub marca: &'static str, pub endereco: &'static str, pub exe: String }

pub fn navegadores() -> Vec<Navegador> {
    let exe = |arq: &str| [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|raiz| unsafe {
        let mut b = [0u16; 600];
        let mut n = size_of_val(&b) as u32;
        let k = HSTRING::from(format!("Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{arq}"));
        RegGetValueW(raiz, &k, None, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)).ok().ok()?;
        Some(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]).trim_matches('"').to_string())
    });
    [("Chrome", "Google Chrome", "chrome://extensions", "chrome.exe"), ("Edge", "Microsoft Edge", "edge://extensions", "msedge.exe"), ("Brave", "Brave", "brave://extensions", "brave.exe")]
        .into_iter().filter_map(|(nome, marca, endereco, arq)| Some(Navegador { nome, marca, endereco, exe: exe(arq)? })).collect()
}

/// Grava a extensão e avisa os navegadores onde está a ponte. Devolve a pasta que o usuário vai carregar.
pub fn prepara() -> Option<std::path::PathBuf> {
    if crate::som::SO.is_some() { return pasta_da_extensao() }
    let p = pasta()?;
    // Sobra das versões até a 0.6.0, com o site de uma aba dentro.
    let _ = std::fs::remove_file(p.join("diagnostico.txt"));
    let ext = p.join("extensao");
    std::fs::create_dir_all(&ext).ok()?;
    grava(&ext)?;
    let exe = std::env::current_exe().ok()?.display().to_string().replace('\\', "\\\\");
    let man = p.join("ponte.json");
    std::fs::write(&man, format!("{{\n  \"name\": \"{HOST}\",\n  \"description\": \"PC Island\",\n  \"path\": \"{exe}\",\n  \"type\": \"stdio\",\n  \"allowed_origins\": [\"chrome-extension://{ID}/\", \"chrome-extension://{ID_LOJA}/\"]\n}}\n")).ok()?;
    let u: Vec<u16> = man.display().to_string().encode_utf16().chain([0]).collect();
    for n in NAVEGADORES {
        // Só onde o navegador existe para este usuário.
        let raiz = HSTRING::from(format!("Software\\{n}"));
        let mut k = HKEY::default();
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, &raiz, None, KEY_READ, &mut k).is_err() { continue }
            let _ = RegCloseKey(k);
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(format!("Software\\{n}\\NativeMessagingHosts\\{HOST}")), None, REG_SZ.0, Some(u.as_ptr().cast()), (u.len() * 2) as u32);
        }
    }
    Some(ext)
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn le_a_mensagem_da_extensao() {
        let m = r#""Google Chrome\t1.1\n12\t40\t0\t1\tVídeo \"legal\" \u00e9 \ud83c\udfb5\n7\t999\t1\t0\tOutra\nlixo\n8\tx\t0\t0\tz""#;
        let (n, v, a) = interpreta(&texto_json(m.as_bytes()).unwrap(), 3).unwrap();
        assert_eq!((n.as_str(), v.as_str()), ("Google Chrome", "1.1"));
        assert_eq!(interpreta("Brave", 1).unwrap().1, "");
        assert!(versao_nova().starts_with(|c: char| c.is_ascii_digit()));
        assert_eq!(a.len(), 2);
        assert_eq!((a[0].id, a[0].vol.pct, a[0].vol.mudo, a[0].tocando, a[0].titulo.as_str()), (12, 40.0, false, true, "Vídeo \"legal\" é 🎵"));
        assert_eq!((a[1].vol.pct, a[1].vol.mudo), (100.0, true));
        for ruim in ["", "\"", "{}", "\"\\", "\"\\u12\"", "null"] { let _ = texto_json(ruim.as_bytes()); }
    }
    #[test]
    fn separa_os_tipos_de_mensagem() {
        let le = |m: &str| separa(&texto_json(m.as_bytes()).unwrap(), 3);
        assert_eq!(le(r#""paradas\n12\n40""#), Some(Msg::Paradas(12)));
        assert_eq!(le(r#""descanso\n0""#), Some(Msg::Descanso(0)));
        assert_eq!(le(r#""diag\n[{\"a\": 1}]""#), None, "extensão antiga");
        assert_eq!(le(&format!(r#""paradas\nid\n{ID_LOJA}""#)), Some(Msg::Id(ID_LOJA.into())));
        for ruim in ["paradas\\nid", "paradas\\nid\\n", "paradas\\nid\\nabc", "paradas\\nid\\nKEMDMHOBKCDAKMPGHNKABAKBAEKDPNNM"] { assert_eq!(le(&format!("\"{ruim}\"")), None, "{ruim}"); }
        for ruim in ["paradas", "paradas\\n3", "paradas\\nx\\n4", "paradas\\n-1\\n4", "paradas\\n99999999999999999999\\n4", "descanso", "descanso\\n", "descanso\\n1.5"] {
            assert_eq!(le(&format!("\"{ruim}\"")), None, "{ruim}");
        }
        assert!(matches!(le(r#""Brave\t1.5\n7\t100\t0\t1\tparadas""#), Some(Msg::Lista(n, v, a)) if n == "Brave" && v == "1.5" && a.len() == 1));
    }

    /// Um canal só deste teste, com as duas pontas: a da ilha e a do navegador.
    fn par(nome: &str) -> (Arc<Cano>, Cano) {
        let nome = HSTRING::from(format!("\\\\.\\pipe\\pc-island-unidade-{nome}-{}", std::process::id()));
        unsafe {
            let a = CreateNamedPipeW(&nome, PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED, PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS, 1, 4096, 4096, 0, None);
            assert!(!a.is_invalid());
            (Arc::new(Cano(a)), Cano(CreateFileW(&nome, GENERIC_READ.0 | GENERIC_WRITE.0, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None).unwrap()))
        }
    }
    #[test]
    fn soma_os_navegadores_ao_descansar_abas() {
        let abas = Abas::default();
        let (novo, antigo) = (["n1", "n2"].map(par), par("velho"));
        let ouve = |c: &Cano| String::from_utf8(c.le().unwrap()).unwrap();
        let diz = |n: u32, c: &Arc<Cano>, t: &str| abas.recebe(n, c, &mut String::new(), separa(t, n).unwrap());
        assert!(!diz(1, &novo[0].0, "paradas\n3\n9"), "ainda não se apresentou");
        abas.descansa(30);
        assert_eq!((abas.paradas(), abas.descansadas()), (None, None));
        diz(9, &antigo.0, "Brave\t1.5.1");
        abas.conta_paradas(30);
        abas.descansa(30);
        assert_eq!((abas.paradas(), abas.descansadas(), abas.conectado(), abas.pode_descansar()), (None, None, true, false));
        for (i, c) in novo.iter().enumerate() { diz(i as u32 + 1, &c.0, "Google Chrome\t1.6"); }
        assert!(abas.pode_descansar());

        abas.conta_paradas(30);
        for c in &novo { assert_eq!(ouve(&c.1), "\"conta 30\""); }
        assert_eq!(abas.paradas(), None);
        assert!(diz(1, &novo[0].0, "paradas\n3\n9"));
        assert_eq!(abas.paradas(), Some(3));
        diz(2, &novo[1].0, "paradas\n4\n9");
        assert_eq!(abas.paradas(), Some(7));

        assert!(!diz(1, &novo[0].0, "descanso\n8"), "ninguém pediu");
        abas.descansa(45);
        abas.descansa(45); // clique repetido: não pede de novo
        for c in &novo { assert_eq!(ouve(&c.1), "\"descansa 45\""); }
        diz(1, &novo[0].0, "descanso\n2");
        assert_eq!(abas.descansadas(), None, "falta o outro navegador");
        diz(2, &novo[1].0, "Google Chrome\t1.6"); // uma lista no meio não apaga a espera nem a conta
        assert_eq!((abas.descansadas(), abas.paradas()), (None, Some(7)));
        diz(2, &novo[1].0, "descanso\n0");
        assert_eq!((abas.descansadas(), abas.descansadas()), (Some(2), None));

        // Um navegador que fecha no meio não prende a resposta do outro.
        abas.descansa(45);
        diz(1, &novo[0].0, "descanso\n1");
        abas.l.lock().unwrap().retain(|l| l.n != 2);
        assert_eq!((abas.descansadas(), abas.paradas()), (Some(1), Some(3)));
        assert_eq!(ouve(&novo[0].1), "\"descansa 45\"");
    }
    #[test]
    fn extensao_instalada_duas_vezes_nao_repete_abas() {
        let abas = Abas::default();
        let c = ["d1", "d2", "d3"].map(par);
        for (i, t) in ["Google Chrome\t1.5\n7\t100\t0\t1\tA\n8\t100\t0\t1\tB", "Google Chrome\t1.5\n7\t100\t0\t1\tA\n9\t100\t0\t1\tC", "Brave\t1.5\n7\t100\t0\t1\tD"].iter().enumerate() { abas.recebe(i as u32 + 1, &c[i].0, &mut String::new(), separa(t, i as u32 + 1).unwrap()); }
        assert_eq!(abas.todas().iter().map(|(_, v)| v.iter().map(|a| a.id).collect::<Vec<_>>()).collect::<Vec<_>>(), [vec![7, 8], vec![9], vec![7]]);
    }
    #[test]
    fn a_ponte_diz_de_quem_e_a_ligacao() {
        let args = |v: &[&str]| id_dos_args(v.iter().map(|s| s.to_string()).collect::<Vec<_>>().into_iter());
        assert_eq!(args(&["pc-island.exe", &format!("chrome-extension://{ID}/"), "--parent-window=0"]).as_deref(), Some(ID));
        for ruim in [&["pc-island.exe"][..], &["x", "chrome-extension://"], &["x", "chrome-extension://a\"b/"]] { assert_eq!(args(ruim), None) }

        let abas = Abas::default();
        let (ilha, ponte) = par("id");
        ponte.quadro(&apresenta(ID_LOJA)).unwrap();
        ponte.quadro("Google Chrome\\t1.5.1").unwrap();
        let mut id = String::new();
        let mut le = || abas.recebe(1, &ilha, &mut id, separa(&texto_json(&ilha.le().unwrap()).unwrap(), 1).unwrap());
        assert!(!le() && !abas.conectado(), "só o ID ainda não é um navegador");
        assert!(le() && abas.tem("Google Chrome"));
        assert_eq!(abas.l.lock().unwrap()[0].id, ID_LOJA);
    }
    #[test]
    fn so_a_instalada_a_mao_pede_para_recarregar() {
        let antiga = |l: &[(&str, &str)]| {
            let (abas, c) = (Abas::default(), Arc::new(Cano(INVALID_HANDLE_VALUE)));
            for (i, (id, v)) in l.iter().enumerate() { abas.recebe(i as u32, &c, &mut id.to_string(), Msg::Lista("Google Chrome".into(), v.to_string(), vec![])); }
            abas.antiga()
        };
        assert!(antiga(&[(ID, "1.5")]) && antiga(&[("", "1.5")]) && antiga(&[(ID_LOJA, "1.5.1"), (ID, "1.5")]));
        assert!(!antiga(&[(ID_LOJA, "1.5.1")]) && !antiga(&[("", "1.5.1")]) && !antiga(&[(ID_LOJA, "1.5.1"), (ID, versao_nova())]) && !antiga(&[]));
    }
    #[test]
    fn so_leva_ate_a_aba_quem_sabe() {
        let abas = Abas::default();
        let c = ["l1", "l2"].map(par);
        for (i, v) in ["1.6", "1.7"].iter().enumerate() { abas.recebe(i as u32, &c[i].0, &mut String::new(), Msg::Lista("Google Chrome".into(), v.to_string(), vec![])); }
        assert_eq!([0, 1, 9].map(|n| abas.leva(n)), [false, true, false]);
        for n in [0, 1, 9] { abas.vai(n, 12) }
        c[0].0.quadro("nada antes").unwrap();
        assert_eq!([&c[0].1, &c[1].1].map(|c| String::from_utf8(c.le().unwrap()).unwrap()), ["\"nada antes\"", "\"a 12\""]);
    }
    #[test]
    fn a_ilha_recarrega_a_extensao_uma_vez() {
        let abas = Abas::default();
        let c = ["r0", "r1", "r2", "r3", "r4"].map(par);
        let entra = |n: usize, id: &str, nav: &str, v: &str| { abas.recebe(n as u32, &c[n].0, &mut id.to_string(), Msg::Lista(nav.into(), v.into(), vec![])); };
        // O que cada navegador ouviu desde a última vez.
        let ouviu = || c.each_ref().map(|(ilha, nav)| { ilha.quadro("fim").unwrap(); std::iter::from_fn(|| Some(String::from_utf8(nav.le().unwrap()).unwrap()).filter(|t| t != "\"fim\"")).collect::<Vec<_>>().join(" ") });
        let r = "\"recarrega\"";
        for (n, (id, v)) in [(ID, "1.7"), (ID, "1.7"), (ID_LOJA, "1.7"), (ID, "1.6"), (ID, "1.8")].into_iter().enumerate() { entra(n, id, "Google Chrome", v); }
        abas.renova_para("1.7");
        assert_eq!(ouviu(), [""; 5], "nenhuma ficou para trás e sabe se recarregar");
        abas.renova_para("1.8");
        abas.renova_para("1.8");
        assert_eq!(ouviu(), [r, r, "", "", ""], "os dois perfis, uma vez cada");
        // A que voltou igual não é mandada de novo: aí a tela Som pede à pessoa.
        abas.l.lock().unwrap().clear();
        assert!(!abas.antiga_que("1.8"));
        entra(0, ID, "Google Chrome", "1.7");
        abas.renova_para("1.8");
        assert_eq!((ouviu(), abas.antiga_que("1.8")), ([""; 5].map(String::from), true));
        // Outro navegador e outra versão são outra história, e um descanso no meio espera a resposta.
        abas.l.lock().unwrap().clear();
        entra(1, ID, "Brave", "1.7");
        assert!(!abas.antiga_que("1.8"), "a ilha ainda vai recarregar");
        abas.descansa(30);
        abas.renova_para("1.8");
        assert_eq!(ouviu()[1], "\"descansa 30\"");
        abas.recebe(1, &c[1].0, &mut String::new(), Msg::Descanso(0));
        let muda = |mudo| abas.l.lock().unwrap()[0].abas = vec![Aba { conexao: 1, id: 7, titulo: String::new(), vol: Volume { pct: 100.0, mudo }, tocando: true }];
        muda(true);
        abas.renova_para("1.8");
        assert_eq!(ouviu()[1], "", "uma aba muda voltaria a tocar");
        muda(false);
        abas.renova_para("1.8");
        assert_eq!((ouviu()[1].as_str(), abas.antiga_que("1.8")), (r, false));
    }
    #[test]
    fn os_perfis_do_navegador_recarregam_juntos() {
        let abas = Abas::default();
        let c = ["p0", "p1"].map(par);
        let entra = |n: usize, mudo: u8| { abas.recebe(n as u32, &c[n].0, &mut ID.to_string(), separa(&format!("Google Chrome\t1.7\n{n}\t100\t{mudo}\t1\tA"), n as u32).unwrap()); };
        let ouviu = || c.each_ref().map(|(ilha, nav)| { ilha.quadro("fim").unwrap(); nav.le().unwrap() == b"\"recarrega\"" && nav.le().is_ok() });
        entra(0, 0);
        entra(1, 1);
        abas.renova_para("1.8");
        assert_eq!((ouviu(), abas.antiga_que("1.8")), ([false; 2], false), "um perfil com uma aba muda segura os dois, sem pedir nada à pessoa");
        entra(1, 0);
        abas.renova_para("1.8");
        assert_eq!((ouviu(), abas.antiga_que("1.8")), ([true; 2], false));
    }
    #[test]
    fn a_ordem_que_nao_chegou_nao_conta() {
        let abas = Abas::default();
        let (a, b) = (par("q0"), par("q1"));
        let entra = |n: u32, c: &Arc<Cano>| { abas.l.lock().unwrap().clear(); abas.recebe(n, c, &mut ID.to_string(), Msg::Lista("Google Chrome".into(), "1.7".into(), vec![])); };
        drop(a.1);
        entra(0, &a.0);
        abas.renova_para("1.8");
        entra(1, &b.0);
        assert!(!abas.antiga_que("1.8"), "ninguém foi mandado recarregar ainda");
        abas.renova_para("1.8");
        b.0.quadro("fim").unwrap();
        assert_eq!(b.1.le().unwrap(), b"\"recarrega\"");
    }
    #[test]
    fn a_mesma_aba_parada_conta_uma_vez() {
        let s = |l: &[(&str, &str, usize)]| soma_paradas(l.iter().copied());
        assert_eq!(s(&[]), None);
        assert_eq!(s(&[("Chrome", ID, 3), ("Chrome", ID_LOJA, 3)]), Some(3), "as duas cópias no mesmo navegador");
        assert_eq!(s(&[("Chrome", ID, 3), ("Chrome", ID, 4)]), Some(7), "dois perfis");
        assert_eq!(s(&[("Chrome", ID, 3), ("Chrome", ID_LOJA, 6), ("Chrome", ID, 4)]), Some(7));
        assert_eq!(s(&[("Chrome", ID, 3), ("Brave", ID_LOJA, 2)]), Some(5), "navegadores diferentes");
        assert_eq!(s(&[("Chrome", "", 3), ("Chrome", "", 4)]), Some(7), "ponte antiga");
        assert_eq!(s(&[("Chrome", "", 3), ("Chrome", ID, 4), ("Chrome", ID_LOJA, 4)]), Some(7));
        assert_eq!(s(&[("Chrome", ID, 0), ("Chrome", ID_LOJA, 0)]), Some(0));
    }
    #[test]
    fn so_versao_menor_e_antiga() {
        for (a, b) in [("1.4", "1.5"), ("1.5", "1.5.1"), ("1.9", "1.10"), ("", "1.5"), ("lixo", "1.5")] { assert!(mais_velha(a, b) && !mais_velha(b, a), "{a} {b}") }
        assert!(!mais_velha("1.5", "1.5") && !mais_velha("1.5.0", "1.5"));
    }
    #[test]
    fn so_a_extensao_que_nao_perde_nada_descansa_abas() {
        let l = |v: &str| Ligacao { n: 1, cano: Arc::new(Cano(INVALID_HANDLE_VALUE)), id: String::new(), navegador: String::new(), versao: v.into(), abas: vec![], paradas: None, descanso: None, renova: false }.descansa();
        for v in ["1.6", "1.6.1", "1.10", "2", "2.0", versao_nova()] { assert!(l(v), "{v}") }
        for v in ["", "1", "1.4", "1.5", "1.5.1", "0.9", "lixo"] { assert!(!l(v), "{v}") }
    }
}
