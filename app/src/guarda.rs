//! As sessões do Claude e o pomodoro no disco, para a ilha continuar de onde parou e dizer o que uma queda interrompeu.
//! `sessoes.txt` abre com a hora da gravação; depois vêm o pomodoro, só quando a ilha fecha com ele andando, e uma sessão por
//! linha. O que cada linha diz é assunto de `claude.rs` e de `foco.rs`.
use crate::picos::{guarda_em, le_de};
use std::path::PathBuf;
use std::sync::Mutex;
use windows::core::PWSTR;
use windows::Win32::System::RemoteDesktop::*;

/// Fechada há mais que isto, em segundos, a ilha não devolve o pomodoro: a pessoa já está noutra coisa.
const POMODORO: i64 = 300;

/// O que está no arquivo, sem a hora: só se grava de novo o que mudou.
#[derive(Default)]
pub struct Guarda { antes: String }

impl Guarda {
    /// O texto do arquivo, se mudou. Vazio quando não sobrou nada para lembrar.
    pub fn a_gravar(&mut self, sessoes: String, hoje: i64) -> Option<String> {
        if sessoes == self.antes { return None }
        self.antes = sessoes;
        Some(tudo(None, &self.antes, hoje))
    }
}

/// O arquivo inteiro. Ao fechar, vai sempre: a última gravação pode ainda estar na fila, e é a hora desta que diz se uma
/// conversa calada já estava morta.
pub fn tudo(pomodoro: Option<String>, sessoes: &str, hoje: i64) -> String {
    let corpo = pomodoro.map_or(String::new(), |p| format!("pomodoro\t{p}\n")) + sessoes;
    if corpo.is_empty() { corpo } else { format!("gravado\t{hoje}\n{corpo}") }
}

/// O arquivo, já separado. O pomodoro vem com há quantos segundos foi guardado.
pub struct Lido<'a> { pub gravado: i64, pub pomodoro: Option<(&'a str, u64)>, pub sessoes: Vec<&'a str> }

/// Sem a hora no começo, nada do resto faz sentido. Uma linha sem o fim ficou pela metade.
pub fn separa(t: &str, hoje: i64) -> (Guarda, Option<Lido<'_>>) {
    let Some((hora, corpo)) = t.split_once('\n') else { return (Guarda { antes: t.into() }, None) };
    let mut linhas: Vec<&str> = corpo.split_inclusive('\n').filter_map(|l| l.strip_suffix('\n')).collect();
    let pomodoro = linhas.first().and_then(|l| l.strip_prefix("pomodoro\t"));
    if pomodoro.is_some() { linhas.remove(0); }
    let lido = hora.strip_prefix("gravado\t").and_then(|h| h.parse().ok()).filter(|h| *h >= 0).map(|gravado: i64| Lido { gravado, pomodoro: pomodoro.filter(|_| (0..=POMODORO).contains(&(hoje - gravado))).map(|p| (p, (hoje - gravado) as u64)), sessoes: linhas });
    (Guarda { antes: corpo.into() }, lido)
}

/// "O PC reiniciou às 09:31". Se a ilha só abriu em outro dia, diz qual foi.
pub fn titulo(entrou: i64, hoje: i64, fuso: i64) -> String {
    let (e, h) = (entrou + fuso, hoje + fuso);
    let hora = format!("às {:02}:{:02}", e.rem_euclid(86400) / 3600, e.rem_euclid(3600) / 60);
    match h.div_euclid(86400) - e.div_euclid(86400) { ..=0 => format!("O PC reiniciou {hora}"), 1 => format!("O PC reiniciou ontem {hora}"), d => format!("O PC reiniciou há {d} dias") }
}
pub fn texto(n: usize) -> String { if n == 1 { "1 conversa do Claude parou no meio".into() } else { format!("{n} conversas do Claude pararam no meio") } }

/// Quando a pessoa entrou no Windows, em segundos desde 1970. Vale mais que o tempo de PC ligado, que não zera quando ele é
/// desligado com a inicialização rápida: a entrada é nova dos dois jeitos.
pub fn entrou() -> Option<i64> {
    unsafe {
        let (mut p, mut n) = (PWSTR::null(), 0);
        WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfo, &mut p, &mut n).ok()?;
        let t = (n as usize >= size_of::<WTSINFOW>()).then(|| (p.0 as *const WTSINFOW).read_unaligned().LogonTime);
        WTSFreeMemory(p.0.cast());
        t.filter(|t| *t > 0).map(|t| t / 10_000_000 - 11_644_473_600)
    }
}

/// A ilha de teste só usa um arquivo que alguém deixou na pasta de preferências dela: a de verdade nunca tem um ali.
fn arquivo() -> Option<PathBuf> {
    let pasta = crate::abas::pasta()?;
    if crate::som::SO.is_none() { return Some(pasta.join("sessoes.txt")) }
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("pc-island").join("sessoes.txt")).filter(|a| a.is_file())
}
pub fn le() -> String { arquivo().map_or(String::new(), |a| le_de(&a)) }

/// A gravação do fechamento já saiu?
static FECHOU: Mutex<bool> = Mutex::new(false);
/// Espera o disco: fora da interface, menos ao fechar. Um texto vazio apaga o arquivo. Depois da do fechamento, uma mais
/// velha que ainda estivesse na fila a desfaria.
pub fn grava(t: &str, fecha: bool) {
    let Ok(mut fechou) = FECHOU.lock() else { return };
    if *fechou { return }
    *fechou = fecha;
    if let Some(a) = arquivo() { guarda_em(&a, t) }
}

#[cfg(test)]
mod testes {
    use super::*;
    const T: i64 = 1_798_637_400; // quarta, 30/12/2026, 10:30 em Brasília
    const FUSO: i64 = -3 * 3600;

    #[test]
    fn so_grava_o_que_mudou_e_apaga_quando_nao_sobra_nada() {
        let mut g = Guarda::default();
        assert_eq!(g.a_gravar(String::new(), T), None);
        assert_eq!(g.a_gravar("a\n".into(), T).as_deref(), Some("gravado\t1798637400\na\n"));
        assert_eq!(g.a_gravar("a\n".into(), T + 9), None, "só a hora não conta");
        let t = tudo(Some("p".into()), "a\n", T);
        // Quem abre depois começa sabendo o que há no disco.
        let (mut g, lido) = separa(&t, T + 60);
        let l = lido.unwrap();
        assert_eq!((l.gravado, l.pomodoro, l.sessoes), (T, Some(("p", 60)), vec!["a"]));
        assert_eq!(g.a_gravar("a\n".into(), T).as_deref(), Some("gravado\t1798637400\na\n"), "o pomodoro devolvido sai");
        assert_eq!(g.a_gravar(String::new(), T).as_deref(), Some(""));
        assert_eq!(tudo(None, "", T), "");
    }

    #[test]
    fn pomodoro_velho_e_arquivo_estragado() {
        for (ha, volta) in [(0, true), (300, true), (301, false), (-60, false), (86400, false)] { assert_eq!(separa("gravado\t1798637400\npomodoro\tp\na\n", T + ha).1.unwrap().pomodoro.is_some(), volta, "{ha}") }
        for t in ["", "lixo", "lixo\na\n", "gravado\tx\na\n", "gravado\t-9223372036854775808\na\n", "\0\0\0\0"] {
            let (mut g, l) = separa(t, T);
            assert!(l.is_none(), "{t:?}");
            assert_eq!(g.a_gravar(String::new(), T).is_some(), !t.is_empty(), "{t:?}: o lixo sai do disco");
        }
        assert_eq!(separa("gravado\t5\na\nb pela met", T).1.unwrap().sessoes, ["a"]);
    }

    #[test]
    fn a_frase_do_aviso() {
        let t = |ha| titulo(T - 3540, T - 3540 + ha, FUSO);
        assert_eq!([t(60), t(86400), t(2 * 86400)], ["O PC reiniciou às 09:31", "O PC reiniciou ontem às 09:31", "O PC reiniciou há 2 dias"]);
        assert_eq!([texto(1), texto(3)], ["1 conversa do Claude parou no meio", "3 conversas do Claude pararam no meio"]);
    }

    #[test]
    fn os_testes_nao_tem_arquivo() { assert!(arquivo().is_none() && le().is_empty()) }

    /// Pergunta ao Windows de verdade, sem mexer em nada. Não roda sozinho.
    #[test]
    #[ignore]
    fn entrou_agora() {
        let (h, t) = (crate::limites::hoje(), std::time::Instant::now());
        let e = entrou().unwrap();
        println!("ENTROU {} (há {:.1} h), em {:?}", titulo(e, h, crate::limites::fuso()), (h - e) as f32 / 3600.0, t.elapsed());
        assert!((1_700_000_000..=h).contains(&e));
    }
}
