//! Quanto resta no disco, quanto o WSL ocupa nele, e a sobra do Docker que dá para apagar.
use crate::json::{le, No};
use crate::leitura::GB;
use crate::limites::{hoje, instante};
use crate::num;
use crate::trabalho::{agora, do_windows, finge, padrao_ligada, wsl_ate, wsl_com, Evento, Saida, TRAVADO};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Storage::FileSystem::{GetCompressedFileSizeW, GetDiskFreeSpaceExW};
use windows::Win32::System::Registry::*;

/// Sobra que ninguém usa há tantos dias. O comando de apagar diz o mesmo, em horas.
const DIAS: i64 = 7;
const APAGA: &str = "docker builder prune --force --filter until=168h";
/// Com menos que isto, em GB, não vale a pergunta.
const POUCO: f32 = 1.0;

/// Em GB. `wsl`: o que os discos virtuais do WSL ocupam neste disco, se houver algum.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Medida { pub letra: char, pub livre: f32, pub total: f32, pub wsl: Option<f32> }
impl Medida {
    /// Num disco grande a parte sozinha seria espaço de sobra, e num pequeno seria tarde demais.
    fn limite(&self, parte: f32, teto: f32) -> f32 { (self.total * parte).min(teto).max(20.0) }
    pub fn aperta(&self) -> bool { self.livre < self.limite(0.1, 100.0) }
    /// Hora de avisar? `None`: nem acabando, nem com folga para um aviso novo depois.
    pub fn acaba(&self) -> Option<bool> {
        let l = self.limite(0.05, 50.0);
        if self.livre < l { Some(true) } else if self.livre >= l + 5.0 { Some(false) } else { None }
    }
    pub fn resta(&self) -> String { format!("restam {} GB no {}:", gb(self.livre), self.letra) }
    pub fn titulo(&self) -> String { format!("Disco {}: {} GB livres de {}", self.letra, gb(self.livre), gb(self.total)) }
    pub fn aviso(&self) -> String { format!("Restam {} GB no disco {}:", gb(self.livre), self.letra) }
    pub fn ocupa(&self, sem_wsl: &str) -> String { self.wsl.map_or(sem_wsl.into(), |g| format!("O WSL ocupa {} GB", gb(g))) }
}
/// "81", ou "4,2" quando a parte quebrada faz diferença.
pub fn gb(v: f32) -> String { num(v, (v < 9.95) as usize) }

/// Em que pé está a limpeza do Docker.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Etapa { #[default] Nada, Medindo, Pergunta(f32), Limpando }

/// O que a ilha sabe do disco. `docker`: há um no WSL? `None` até ele responder.
#[derive(Default)]
pub struct Disco { pub medida: Option<Medida>, em: Option<Instant>, pub docker: Option<bool>, docker_em: Option<Instant>, pub etapa: Etapa }
impl Disco {
    /// Está na hora de medir de novo? Se estiver, já conta como pedido.
    pub fn vence(&mut self, seg: u64) -> bool { vence(&mut self.em, seg) }
    pub fn vence_docker(&mut self) -> bool { self.etapa == Etapa::Nada && vence(&mut self.docker_em, 600) }
    /// A tela Uso tem uma linha só do disco? Com a limpeza em andamento ela fica até o fim.
    pub fn tem_linha(&self) -> bool { self.medida.is_some_and(|m| m.aperta() || self.etapa != Etapa::Nada) }
    pub fn desiste(&mut self) { if matches!(self.etapa, Etapa::Pergunta(_)) { self.etapa = Etapa::Nada } }
}
fn vence(em: &mut Option<Instant>, seg: u64) -> bool {
    let sim = em.is_none_or(|t| t.elapsed().as_secs() >= seg);
    if sim { *em = Some(Instant::now()) }
    sim
}

/// O que uma leitura, ou uma ação no disco, respondeu.
pub enum Noticia { Medida(Medida), Docker(bool), Sobra(std::result::Result<f32, &'static str>), Limpou(String) }

/// Mede fora da interface. Só o registro e o tamanho de arquivos: não liga nem acorda o WSL.
pub fn mede(s: &Saida) {
    if cfg!(test) { return }
    // As capturas da ilha de teste podem ser publicadas: nelas, um disco de mentira.
    if crate::som::SO.is_some() { return s.manda(Evento::Disco(Noticia::Medida(Medida { letra: 'C', livre: 38.0, total: 476.0, wsl: Some(124.0) }))) }
    let s = s.clone();
    std::thread::spawn(move || if let Some(m) = le_medida() { s.manda(Evento::Disco(Noticia::Medida(m))) });
}

/// Há um Docker no WSL? Só pergunte com o WSL já ligado.
pub fn tem_docker(s: &Saida) {
    if cfg!(test) { return }
    let s = s.clone();
    std::thread::spawn(move || {
        let tem = agora().is_some() && padrao_ligada(PRAZO).is_some() && wsl_com(&["--exec", "sh", "-c", "[ -S /var/run/docker.sock ]"], b"").is_some_and(|r| r.0 == 0);
        s.manda(Evento::Disco(Noticia::Docker(tem)));
    });
}

/// Quanto dá para apagar. Só lê.
pub fn mede_sobra(s: &Saida) {
    let s = s.clone();
    std::thread::spawn(move || s.manda(Evento::Disco(Noticia::Sobra(if finge() { Ok(77.0) } else { le_sobra().and_then(vale_a_pena) }))));
}
fn vale_a_pena(g: f32) -> std::result::Result<f32, &'static str> { if g < POUCO { Err("O Docker não tem sobra para apagar") } else { Ok(g) } }

pub fn limpa(s: &Saida) {
    let s = s.clone();
    std::thread::spawn(move || {
        if finge() { return s.manda(Evento::Disco(Noticia::Limpou(fim_da_limpeza(Some((0, b"Total:\t82.7GB\n".to_vec())))))) }
        let r = if agora().is_none() { PARADO.into() } else if padrao_ligada(PRAZO).is_none() { MUDO.into() } else { fim_da_limpeza(wsl_ate(&["-u", "root", "--exec", "sh", "-c", APAGA], b"", Duration::from_secs(20 * 60))) };
        s.manda(Evento::Disco(Noticia::Limpou(r)));
    });
}
const PARADO: &str = "O WSL está parado, e o Docker também";
const MUDO: &str = "O Docker não respondeu";
/// Para saber se a distribuição do Docker está ligada.
const PRAZO: Duration = Duration::from_secs(5);

fn fim_da_limpeza(r: Option<(i32, Vec<u8>)>) -> String {
    let Some((cod, saida)) = r else { return "O Docker não terminou em 20 minutos".into() };
    if cod != 0 { return "O Docker não conseguiu apagar a sobra".into() }
    match total(&String::from_utf8_lossy(&saida)) {
        Some(g) if g < 0.05 => "O Docker não tinha sobra para apagar".into(),
        Some(g) => format!("{} GB de sobra apagados. O WSL reusa antes de crescer", gb(g)),
        None => "Sobra do Docker apagada. O WSL reusa antes de crescer".into(),
    }
}

/// Os GB da linha "Total:", que o Docker escreve em unidades de mil.
fn total(saida: &str) -> Option<f32> {
    let v = saida.lines().rev().find(|l| l.starts_with("Total"))?.rsplit(':').next()?.trim();
    let (n, u) = v.split_at(v.find(|c: char| c.is_ascii_alphabetic())?);
    let vezes = match u.trim().to_ascii_uppercase().as_str() { "B" => 1.0, "KB" => 1e3, "MB" => 1e6, "GB" => 1e9, "TB" => 1e12, _ => return None };
    Some((n.trim().parse::<f64>().ok()? * vezes) as f32 / GB)
}

fn le_sobra() -> std::result::Result<f32, &'static str> {
    if agora().is_none() { return Err(PARADO) }
    if padrao_ligada(PRAZO).is_none() { return Err(MUDO) }
    match wsl_com(&["-u", "root", "--exec", "curl", "-sf", "--max-time", "15", "--unix-socket", "/var/run/docker.sock", "http://localhost/system/df?type=build-cache&verbose=1"], b"") {
        None => Err(TRAVADO),
        // O curl não conectou, ou cansou de esperar.
        Some((7 | 28, _)) => Err(MUDO),
        r => r.filter(|r| r.0 == 0).and_then(|r| sobra(&String::from_utf8_lossy(&r.1), hoje())).ok_or("Não deu para medir a sobra do Docker"),
    }
}

/// Soma, em GB, o que o comando de apagar levaria: sem uso há dias, sem ninguém usando e sem ser parte de uma imagem.
fn sobra(json: &str, agora: i64) -> Option<f32> {
    let raiz = le(json)?;
    let campo = |n: &No, k: &str| n.campo(k).map_or("", |c| &json[c.ini..c.fim]).to_string();
    let vai = |n: &&No| campo(n, "Shared") == "false" && campo(n, "InUse") == "false" && !matches!(n.diz("Type"), "internal" | "frontend") && instante(n.diz("LastUsedAt")).is_some_and(|t| agora - t >= DIAS * 86400);
    // O Docker de agora diz isto em "BuildCacheUsage" se pedirem tudo; os antigos, só em "BuildCache".
    let itens = raiz.campo("BuildCache").or_else(|| raiz.campo("BuildCacheUsage")?.campo("Items"))?;
    Some((itens.lista().iter().filter(vai).filter_map(|n| campo(n, "Size").parse::<f64>().ok()).sum::<f64>()) as f32 / GB)
}

fn texto(chave: &str, valor: &str) -> Option<String> {
    let (mut b, chave) = ([0u16; 600], HSTRING::from(chave));
    let mut n = size_of_val(&b) as u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, &chave, &HSTRING::from(valor), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)).ok().ok()? }
    Some(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
}

/// O disco virtual de cada distribuição do WSL, e se é a da padrão.
fn discos_do_wsl() -> Vec<(String, bool)> {
    let raiz = "Software\\Microsoft\\Windows\\CurrentVersion\\Lxss";
    let (mut v, padrao) = (Vec::new(), texto(raiz, "DefaultDistribution"));
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(raiz), None, KEY_READ, &mut k).is_err() { return v }
        for i in 0.. {
            let mut n = [0u16; 80];
            let mut l = n.len() as u32;
            if RegEnumKeyExW(k, i, Some(PWSTR(n.as_mut_ptr())), &mut l, None, None, None, None).is_err() { break }
            let id = String::from_utf16_lossy(&n[..l as usize]);
            let chave = format!("{raiz}\\{id}");
            if let Some(p) = texto(&chave, "BasePath") { v.push((format!("{}\\{}", p.trim_start_matches("\\\\?\\"), texto(&chave, "VhdFileName").as_deref().unwrap_or("ext4.vhdx")), padrao.as_ref() == Some(&id))) }
        }
        let _ = RegCloseKey(k);
    }
    v
}

fn letra(p: &str) -> Option<char> { let mut c = p.chars(); c.next().filter(|l| l.is_ascii_alphabetic() && c.next() == Some(':')).map(|l| l.to_ascii_uppercase()) }

/// O que um arquivo ocupa de verdade: o disco virtual do WSL pode ter buracos.
fn ocupado(p: &str) -> u64 {
    let mut alto = 0;
    let baixo = unsafe { GetCompressedFileSizeW(&HSTRING::from(p), Some(&mut alto)) };
    if baixo == u32::MAX { std::fs::metadata(p).map_or(0, |m| m.len()) } else { (alto as u64) << 32 | baixo as u64 }
}

fn le_medida() -> Option<Medida> {
    let discos = discos_do_wsl();
    let letra_de = |p: Option<&str>| p.and_then(letra);
    let l = letra_de(discos.iter().find(|d| d.1).map(|d| d.0.as_str())).or_else(|| letra_de(do_windows("").to_str()))?;
    let (mut livre, mut total) = (0u64, 0u64);
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(format!("{l}:\\")), Some(&mut livre), Some(&mut total), None).ok()? }
    let wsl: u64 = discos.iter().filter(|d| letra(&d.0) == Some(l)).map(|d| ocupado(&d.0)).sum();
    Some(Medida { letra: l, livre: livre as f32 / GB, total: total as f32 / GB, wsl: (wsl > 0).then_some(wsl as f32 / GB) })
}

#[cfg(test)]
mod testes {
    use super::*;
    fn m(livre: f32, total: f32) -> Medida { Medida { letra: 'C', livre, total, wsl: Some(271.2) } }

    #[test]
    fn quando_aperta_e_quando_avisa() {
        let ve = |l, t| (m(l, t).aperta(), m(l, t).acaba());
        assert_eq!([ve(120.0, 920.0), ve(91.0, 920.0), ve(52.0, 920.0), ve(50.0, 920.0), ve(45.0, 920.0)], [(false, Some(false)), (true, Some(false)), (true, Some(false)), (true, None), (true, Some(true))]);
        // Num disco enorme, 100 e 50 GB; num pequeno, 20 GB.
        assert_eq!([ve(101.0, 4000.0), ve(99.0, 4000.0), ve(49.0, 4000.0)], [(false, Some(false)), (true, Some(false)), (true, Some(true))]);
        assert_eq!([ve(26.0, 120.0), ve(21.0, 120.0), ve(19.0, 120.0)], [(false, Some(false)), (false, None), (true, Some(true))]);
    }

    #[test]
    fn frases_do_disco() {
        let c = m(81.3, 919.6);
        assert_eq!([c.titulo(), c.ocupa("Quase cheio"), c.resta(), c.aviso()], ["Disco C: 81 GB livres de 920", "O WSL ocupa 271 GB", "restam 81 GB no C:", "Restam 81 GB no disco C:"]);
        assert_eq!((Medida { wsl: None, ..c }.ocupa("Quase cheio"), gb(4.23), gb(9.97), gb(0.0)), ("Quase cheio".into(), "4,2".into(), "10".into(), "0,0".into()));
        assert_eq!([letra("D:\\wsl"), letra("c:\\x"), letra("\\\\servidor\\x"), letra("")], [Some('D'), Some('C'), None, None]);
    }

    #[test]
    fn so_conta_a_sobra_que_sairia() {
        let agora = instante("2026-12-31T12:00:00Z").unwrap();
        let i = |tipo: &str, usa: bool, parte: bool, em: &str| format!(r#"{{"Type":"{tipo}","InUse":{usa},"Shared":{parte},"Size":1073741824,"LastUsedAt":{em}}}"#);
        let velha = r#""2026-12-24T12:00:00.5Z""#;
        let soma = |v: &[String]| sobra(&format!(r#"{{"BuildCache":[{}],"BuildCacheUsage":{{}}}}"#, v.join(",")), agora);
        assert_eq!(soma(&[i("regular", false, false, velha), i("source.local", false, false, r#""2026-12-01T09:00:00-03:00""#)]), Some(2.0));
        for x in [i("regular", true, false, velha), i("regular", false, true, velha), i("frontend", false, false, velha), i("regular", false, false, r#""2026-12-24T12:00:01Z""#), i("regular", false, false, "null")] { assert_eq!(soma(&[x.clone()]), Some(0.0), "{x}") }
        assert_eq!(sobra(&format!(r#"{{"BuildCacheUsage":{{"Items":[{}],"TotalCount":1}}}}"#, i("regular", false, false, velha)), agora), Some(1.0), "o Docker novo");
        assert_eq!([sobra(r#"{"BuildCache":null}"#, agora), sobra("{}", agora), sobra("erro", agora)], [Some(0.0), None, None]);
        assert_eq!((vale_a_pena(0.99), vale_a_pena(1.0)), (Err("O Docker não tem sobra para apagar"), Ok(1.0)));
        assert!(APAGA.ends_with(&format!("until={}h", DIAS * 24)), "mede e apaga a mesma sobra");
    }

    #[test]
    fn o_fim_da_limpeza_em_palavras() {
        let f = |t: &str| fim_da_limpeza(Some((0, t.as_bytes().to_vec())));
        assert_eq!(f("ID\tRECLAIMABLE\tSIZE\nabc\ttrue\t1.2GB\nTotal:\t82.7GB\n"), "77 GB de sobra apagados. O WSL reusa antes de crescer");
        assert_eq!([f("Total reclaimed space: 512.3MB\n"), f("Total:\t0B\n"), f("")], ["0,5 GB de sobra apagados. O WSL reusa antes de crescer", "O Docker não tinha sobra para apagar", "Sobra do Docker apagada. O WSL reusa antes de crescer"]);
        assert_eq!([fim_da_limpeza(Some((1, vec![]))), fim_da_limpeza(None)], ["O Docker não conseguiu apagar a sobra", "O Docker não terminou em 20 minutos"]);
    }

    /// Lê os números deste PC, sem mudar nada, e mostra só os totais. Não roda sozinho.
    #[test]
    #[ignore]
    fn disco_agora() {
        let t = Instant::now();
        let m = le_medida().unwrap();
        println!("DISCO em {:?}: {} / {} / aperta {} acaba {:?}", t.elapsed(), m.titulo(), m.ocupa("sem WSL"), m.aperta(), m.acaba());
        assert!(m.livre > 0.0 && m.livre < m.total);
        let t = Instant::now();
        println!("SOBRA {:?} em {:?}", le_sobra(), t.elapsed());
    }
}
