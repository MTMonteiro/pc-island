//! Versão nova: pergunta ao GitHub, baixa o executável, confere e troca o que está em uso.
use crate::json::le;
use crate::trabalho::{Evento, Saida};
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::*;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::System::Threading::*;

/// A versão desta ilha. Nos testes dá para fingir uma mais velha.
pub const VERSAO: &str = match option_env!("PC_ISLAND_VERSAO_TESTE") { Some(v) => v, None => env!("CARGO_PKG_VERSION") };
const ULTIMA: &str = "https://api.github.com/repos/MTMonteiro/pc-island/releases/latest";
const BAIXAR: &str = "https://github.com/MTMonteiro/pc-island/releases/download/";
const ARQUIVO: &str = "pc-island.exe";
/// O que o executável novo responde a `--confere`, se conseguir fazer tudo que a ilha faz para abrir neste Windows.
const CONFERE: i32 = 77;

#[derive(Clone, Debug, PartialEq)]
pub struct Nova { pub versao: String, url: String, sha: String }

fn numeros(v: &str) -> Option<[u32; 3]> {
    let mut p = v.trim_start_matches('v').split('.').map(|n| n.parse().ok());
    let r = [p.next()??, p.next()??, p.next()??];
    p.next().is_none().then_some(r)
}
pub fn mais_nova(a: &str, b: &str) -> bool { matches!((numeros(a), numeros(b)), (Some(a), Some(b)) if a > b) }

fn interpreta(json: &str) -> Option<Nova> {
    let n = le(json)?;
    let versao = n.diz("tag_name").trim_start_matches('v').to_string();
    numeros(&versao)?;
    let a = n.campo("assets")?.lista().iter().find(|a| a.diz("name") == ARQUIVO)?;
    let (url, sha) = (a.diz("browser_download_url").to_string(), a.diz("digest").strip_prefix("sha256:")?.to_lowercase());
    (url.starts_with(BAIXAR) && sha.len() == 64).then_some(Nova { versao, url, sha })
}

struct H(*mut core::ffi::c_void);
impl Drop for H { fn drop(&mut self) { unsafe { let _ = WinHttpCloseHandle(self.0); } } }
impl H { fn novo(p: *mut core::ffi::c_void) -> Option<H> { (!p.is_null()).then_some(H(p)) } }

/// Um GET por HTTPS, com limite de tamanho. O Windows confere o certificado e segue os redirecionamentos.
fn pega(url: &str, limite: usize) -> Option<Vec<u8>> {
    let (host, caminho) = url.strip_prefix("https://")?.split_once('/')?;
    unsafe {
        let s = H::novo(WinHttpOpen(w!("pc-island"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        WinHttpSetTimeouts(s.0, 10_000, 10_000, 15_000, 30_000).ok()?;
        let c = H::novo(WinHttpConnect(s.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let r = H::novo(WinHttpOpenRequest(c.0, w!("GET"), &HSTRING::from(format!("/{caminho}")), None, None, std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        WinHttpSendRequest(r.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).ok()?;
        let (mut st, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some((&raw mut st).cast()), &mut n, std::ptr::null_mut()).ok()?;
        if st != 200 { return None }
        let mut v = Vec::new();
        let mut b = vec![0u8; 64 << 10];
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, b.as_mut_ptr().cast(), b.len() as u32, &mut n).ok()?;
            if n == 0 { return Some(v) }
            v.extend_from_slice(&b[..n as usize]);
            if v.len() > limite { return None }
        }
    }
}

fn sha256(b: &[u8]) -> Option<String> {
    let mut h = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, b, &mut h).ok().ok()? };
    Some(h.iter().map(|b| format!("{b:02x}")).collect())
}

/// Pergunta se há versão nova. `pediu` é quando a pessoa clicou: aí responde mesmo se não houver.
pub fn procura(s: &Saida, pediu: bool) {
    let s = s.clone();
    std::thread::spawn(move || {
        let r = pega(ULTIMA, 1 << 20).and_then(|b| interpreta(&String::from_utf8(b).ok()?)).map(|n| Some(n).filter(|n| mais_nova(&n.versao, VERSAO)));
        s.manda(Evento::Versao { achou: r, pediu });
    });
}

fn meu_exe() -> Option<PathBuf> { std::env::current_exe().ok() }
fn vizinho(exe: &Path, fim: &str) -> PathBuf { exe.with_file_name(format!("pc-island.{fim}.exe")) }

/// Baixa, confere e troca. Se der certo, o executável novo já está abrindo e só falta esta ilha fechar.
fn troca(n: &Nova) -> std::result::Result<(), &'static str> {
    let exe = meu_exe().ok_or("Não achei o arquivo da ilha")?;
    let b = pega(&n.url, 64 << 20).ok_or("Não consegui baixar a versão nova")?;
    if sha256(&b).as_deref() != Some(&n.sha) { return Err("O download veio diferente do publicado") }
    let novo = vizinho(&exe, "nova");
    std::fs::write(&novo, &b).map_err(|_| "Sem permissão para gravar na pasta da ilha")?;
    if Command::new(&novo).arg("--confere").status().ok().and_then(|s| s.code()) != Some(CONFERE) { let _ = std::fs::remove_file(&novo); return Err("A versão nova não abriu neste Windows") }
    // O Windows deixa renomear um programa em uso, mas não apagar: o antigo sai na próxima vez que a ilha abrir.
    let velho = (0..50).map(|i| vizinho(&exe, &format!("antigo-{i}"))).find(|p| !p.exists()).ok_or("Há versões antigas demais na pasta da ilha")?;
    std::fs::rename(&exe, &velho).map_err(|_| "Não consegui trocar o arquivo da ilha")?;
    let abre = std::fs::rename(&novo, &exe).is_ok() && Command::new(&exe).args(["--troca", &std::process::id().to_string()]).spawn().is_ok();
    if !abre {
        let _ = std::fs::remove_file(&exe);
        let _ = std::fs::rename(&velho, &exe);
        return Err("Não consegui trocar o arquivo da ilha");
    }
    Ok(())
}

pub fn instala(s: &Saida, n: Nova) {
    let s = s.clone();
    std::thread::spawn(move || s.manda(Evento::Trocou(troca(&n))));
}

/// Argumentos usados durante uma troca. Devolve o código com que sair, se for o caso.
pub fn no_comeco(args: &[String]) -> Option<i32> {
    match args.get(1).map(String::as_str) {
        // Abrir o arquivo não basta: ele também precisa ler as preferências e desenhar neste Windows.
        Some("--confere") => return Some(if crate::confere() { CONFERE } else { 1 }),
        // A ilha antiga ainda está fechando: espera por ela, senão as duas se estranham.
        Some("--troca") => if let Some(pid) = args.get(2).and_then(|p| p.parse().ok()) { unsafe {
            if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid).map(|h| Owned::new(h)) { WaitForSingleObject(*h, 15_000); }
        } },
        _ => {}
    }
    None
}

/// Apaga o que sobrou de trocas anteriores. Só depois de a versão nova provar que funciona: até lá, o executável antigo
/// na mesma pasta é a única saída. O que ainda estiver em uso pelo navegador fica para a próxima.
pub fn limpa() {
    let Some(p) = meu_exe().and_then(|e| Some(e.parent()?.to_path_buf())) else { return };
    for f in std::fs::read_dir(p).into_iter().flatten().flatten() {
        let n = f.file_name().to_string_lossy().to_lowercase();
        if n.starts_with("pc-island.antigo") && n.ends_with(".exe") || n == "pc-island.nova.exe" { let _ = std::fs::remove_file(f.path()); }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn compara_versoes() {
        for (a, b) in [("0.2.0", "0.1.0"), ("v0.10.0", "0.9.9"), ("1.0.0", "0.99.99")] { assert!(mais_nova(a, b) && !mais_nova(b, a)) }
        for (a, b) in [("0.2.0", "0.2.0"), ("0.2", "0.1.0"), ("x", "0.1.0"), ("0.3.0-beta", "0.2.0"), ("1.2.3.4", "0.1.0")] { assert!(!mais_nova(a, b), "{a}") }
        assert!(numeros(VERSAO).is_some());
    }
    #[test]
    fn so_aceita_o_arquivo_do_projeto() {
        let j = |nome: &str, url: &str, d: &str| format!(r#"{{"tag_name":"v0.3.0","assets":[{{"name":"outro"}},{{"name":"{nome}","browser_download_url":"{url}","digest":"{d}"}}]}}"#);
        let (u, d) = (format!("{BAIXAR}v0.3.0/pc-island.exe"), format!("sha256:{}", "A".repeat(64)));
        assert_eq!(interpreta(&j(ARQUIVO, &u, &d)), Some(Nova { versao: "0.3.0".into(), url: u.clone(), sha: "a".repeat(64) }));
        for (n, u, d) in [("x.exe", u.as_str(), d.as_str()), (ARQUIVO, "https://github.com/outro/x.exe", &d), (ARQUIVO, &u, ""), (ARQUIVO, &u, "sha256:12")] { assert_eq!(interpreta(&j(n, u, d)), None) }
        assert_eq!(sha256(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
    /// Pergunta de verdade ao GitHub. Não roda sozinho.
    #[test]
    #[ignore]
    fn acha_a_versao_publicada() {
        let n = interpreta(&String::from_utf8(pega(ULTIMA, 1 << 20).unwrap()).unwrap()).unwrap();
        let b = pega(&n.url, 64 << 20).unwrap();
        println!("VERSAO {} com {} bytes", n.versao, b.len());
        assert_eq!(sha256(&b).unwrap(), n.sha);
    }
}
