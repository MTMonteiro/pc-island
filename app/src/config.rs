//! Preferências, em `%APPDATA%\pc-island\config.txt`. Uma linha por campo, fácil de editar à mão.
use crate::atalhos::{Atalho, ABRIR, LIBERA, MIC};
use crate::foco::Lembrete;
use crate::posicao::Pos;
use crate::tema::{DESTAQUES, TEMAS};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const LEMBRETES_MAX: usize = 8;

#[derive(Clone, PartialEq)]
pub struct Config { pub repouso: Vec<String>, pub aberta: Vec<String>, pub tr: u8, pub ta: u8, pub limite: u8, pub pos: Option<Pos>, pub esconde: bool, pub foco: u32, pub pausa: u32, pub som_aviso: bool, pub lembretes: Vec<Lembrete>,
    pub tema: usize, pub destaque: usize, pub tamanho: u32, pub cantos: u32, pub notch: bool, pub agua: bool,
    pub abrir: Option<Atalho>, pub mic: Option<Atalho>, pub libera: Option<Atalho>, pub abas_min: u32, pub abas_auto: bool,
    /// Uma marca de cada conta do Claude, na ordem dos números delas. Nunca o id nem o e-mail.
    pub contas: Vec<String>,
    /// Jogo aberto: libera memória e segura os avisos. `claude` guarda o programa que os ganchos chamam; vazio, desligado.
    pub jogo: bool, pub claude: String, pub versoes: bool, pub servicos: bool, pub limites: bool, pub limite_avisa: bool, pub acordado: bool, pub picos: bool, pub avisada: String,
    /// Placas de vídeo que a ilha já viu neste PC: só uma nova entra sozinha, e a que a pessoa desmarcou não volta.
    pub placas: Vec<String>,
    /// A pílula vira uma linha fina quando cobre uma janela.
    pub encolhe: bool,
    /// O que a pessoa escolheu por cima disso: sempre a linha fina, ou sempre a pílula.
    pub traco: Option<bool>,
    /// O aviso de disco quase cheio já saiu, e o espaço ainda não voltou.
    pub disco_avisado: bool }

/// Quando a ilha fechada é só um traço, a linha fina.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Traco { Nunca, AoCobrir, Sempre }

pub const TAMANHOS: [u32; 5] = [90, 100, 110, 125, 150];

/// Os testes ficam sem ele: não podem mudar as preferências de quem está usando o PC.
fn arquivo() -> Option<PathBuf> { if cfg!(test) { return None } Some(PathBuf::from(std::env::var_os("APPDATA")?).join("pc-island").join("config.txt")) }

/// A ilha nunca abriu para esta pessoa? Um arquivo que existe mas não se deixa ler não conta.
pub fn primeira_vez() -> bool { arquivo().is_some_and(|a| nao_existe(&a)) }
fn nao_existe(a: &Path) -> bool { a.try_exists().is_ok_and(|ha| !ha) }

/// O texto do arquivo, aproveitando o que der: um acento gravado em ANSI ou a marca que alguns editores põem no começo
/// não podem jogar fora as outras opções.
fn le_de(a: &Path) -> Option<String> {
    let b = std::fs::read(a).ok()?;
    Some(String::from_utf8_lossy(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)).into_owned())
}

/// Tem alguma opção da ilha? Um arquivo só com zeros, ou de outra coisa, não tem.
fn tem_opcao(t: &str) -> bool {
    let nossas = Config::padrao(&[]).texto();
    let chave = |l: &str| l.split_once('=').map(|(k, _)| k.trim().to_string());
    let nossas: Vec<String> = nossas.lines().filter_map(chave).collect();
    t.lines().filter_map(chave).any(|k| k == "posicao" || nossas.contains(&k))
}

/// Escreve ao lado e troca. Um arquivo que a ilha não entendeu fica guardado antes, uma vez só: pode ter conserto.
fn grava_em(a: &Path, t: &str) -> std::io::Result<()> {
    let ruim = a.with_extension("txt.ruim");
    if le_de(a).is_some_and(|v| !v.is_empty() && !tem_opcao(&v)) && !ruim.exists() { let _ = std::fs::copy(a, ruim); }
    crate::picos::grava_em(a, t)
}

/// O que falta gravar, e quem está gravando. Esperar o disco pode demorar, então é fora da interface; se a pessoa mexer
/// de novo antes disso, só a última versão vai para o disco.
static FALTA: Mutex<Option<String>> = Mutex::new(None);
static DISCO: Mutex<()> = Mutex::new(());

/// Grava o que ainda não foi. Ao fechar a ilha, espera terminar.
pub fn termina() { if let Some(a) = arquivo() { termina_em(&a, &FALTA, &DISCO) } }

fn termina_em(a: &Path, falta: &Mutex<Option<String>>, disco: &Mutex<()>) {
    let _vez = disco.lock();
    let pega = || falta.lock().ok().and_then(|mut f| f.take());
    while let Some(t) = pega() {
        // Um antivírus pode estar com o arquivo por um instante.
        if (0..3).any(|_| grava_em(a, &t).is_ok() || { std::thread::sleep(PAUSA); false }) { continue }
        // Continua preso: fica para a próxima mudança ou para o fim da ilha, se já não houver uma versão mais nova.
        if let Ok(mut f) = falta.lock() { f.get_or_insert(t); }
        break;
    }
}
/// Entre uma tentativa e outra num arquivo preso por outro programa.
const PAUSA: std::time::Duration = std::time::Duration::from_millis(50);

/// O arquivo de preferências. Se existe mas não abre, insiste por até 2 s: abrir a ilha no padrão faria a próxima gravação
/// apagar tudo o que a pessoa escolheu.
fn le_insistindo(a: &Path) -> Option<String> {
    (0..40).find_map(|_| le_de(a).or_else(|| { if a.exists() { std::thread::sleep(PAUSA) } None }))
}

// ---------------------------------------------------------------- o que aparece na ilha

/// Uma placa externa vai e volta: a escolha dela fica guardada mesmo quando ela não está.
fn ausente(c: &str, itens: &[crate::Item]) -> bool { c.starts_with("gpu:") && !itens.iter().any(|i| i.chave == c) }

/// Está sempre lá? Música, microfone em uso e limites só aparecem de vez em quando, e a lista de apps não cabe na pílula.
fn fixo(c: &str, aberta: bool) -> bool { !["midia", "uso", "limites"].contains(&c) && (aberta || c != "apps") }

/// Quantos dos escolhidos estão sempre lá e existem agora.
fn fixos(lista: &[String], itens: &[crate::Item], aberta: bool) -> usize { itens.iter().filter(|i| fixo(&i.chave, aberta) && lista.contains(&i.chave)).count() }

/// Cada estado precisa de pelo menos um item que esteja sempre lá, então o último deles fica travado.
pub fn ultimo(lista: &[String], itens: &[crate::Item], aberta: bool, i: usize) -> bool {
    itens.get(i).is_some_and(|it| fixo(&it.chave, aberta) && lista.contains(&it.chave)) && fixos(lista, itens, aberta) == 1
}

/// O item aparece agora? Sem nada do que foi escolhido, porque a placa saiu, entra a CPU: a pílula não fica vazia.
pub fn a_vista(lista: &[String], itens: &[crate::Item], aberta: bool, i: usize, responde: impl Fn(usize) -> bool) -> bool {
    let ha = |n: usize| itens.get(n).is_some_and(|it| lista.contains(&it.chave)) && responde(n);
    ha(i) || i == 0 && !(0..itens.len()).any(|n| fixo(&itens[n].chave, aberta) && ha(n))
}

/// Marca ou desmarca um item. Refaz na ordem dos itens, para a pílula não depender da ordem dos cliques.
pub fn marca(lista: &[String], itens: &[crate::Item], i: usize, liga: bool) -> Vec<String> {
    let presentes = itens.iter().enumerate().filter(|(n, it)| if *n == i { liga } else { lista.contains(&it.chave) }).map(|(_, it)| &it.chave);
    presentes.chain(lista.iter().filter(|c| ausente(c, itens))).cloned().collect()
}

impl Config {
    /// Por padrão tudo aparece aberto, e em repouso só CPU, memória, a GPU mais forte e o que só aparece quando acontece.
    pub fn padrao(itens: &[crate::Item]) -> Self {
        let gpu = itens.iter().rfind(|i| i.chave.starts_with("gpu"));
        let repouso = ["cpu", "mem"].iter().map(|s| s.to_string()).chain(gpu.map(|g| g.chave.clone())).chain(["midia", "uso"].map(String::from)).collect();
        Config { repouso, aberta: itens.iter().map(|i| i.chave.clone()).collect(), tr: 0, ta: 0, limite: 90, pos: None, esconde: true, foco: 25, pausa: 5, som_aviso: false, lembretes: Lembrete::prontos(), tema: 0, destaque: 0, tamanho: 100, cantos: 50, notch: true, agua: true, abrir: Some(Atalho::padrao(ABRIR)), mic: Some(Atalho::padrao(MIC)), libera: Some(Atalho::padrao(LIBERA)), abas_min: 60, abas_auto: false, jogo: false, claude: String::new(), versoes: true, servicos: false, limites: false, limite_avisa: false, acordado: false, picos: true, avisada: String::new(), contas: Vec::new(), placas: itens.iter().filter(|i| i.chave.starts_with("gpu:")).map(|i| i.chave.clone()).collect(), encolhe: false, traco: None, disco_avisado: false }
    }

    pub fn quando_traco(&self) -> Traco { match self.traco { Some(true) => Traco::Sempre, None if self.encolhe => Traco::AoCobrir, _ => Traco::Nunca } }

    pub fn le(itens: &[crate::Item]) -> Self {
        match arquivo().and_then(|a| le_insistindo(&a)) { Some(t) => Self::do_texto(&t, itens), None => Self::padrao(itens) }
    }

    fn do_texto(t: &str, itens: &[crate::Item]) -> Self {
        let mut c = Self::padrao(itens);
        if !tem_opcao(t) { return c }
        let lista = |v: &str| v.split(',').map(|s| s.trim().to_string()).filter(|s| itens.iter().any(|i| i.chave == *s) || ausente(s, itens)).collect::<Vec<_>>();
        let mut placas = None;
        let pct = |v: &str| v.trim().parse::<u8>().unwrap_or(0).min(60) / 5 * 5;
        // Quem já salvou esta parte pode ter apagado os prontos: não ressuscita.
        if t.lines().any(|l| l.starts_with("foco=")) { c.lembretes.clear() }
        for (k, v) in t.lines().filter_map(|l| l.split_once('=')) {
            match k.trim() {
                "repouso" => { let l = lista(v); if l.iter().any(|s| s != "apps") { c.repouso = l } }
                "aberta" => { let l = lista(v); if !l.is_empty() { c.aberta = l } }
                "placas" => placas = Some(v.split(',').map(|s| s.trim().to_string()).filter(|s| s.starts_with("gpu:")).collect()),
                "transparencia_repouso" => c.tr = pct(v),
                "transparencia_aberta" => c.ta = pct(v),
                "posicao" => c.pos = le_pos(v),
                "foco" => if let Some((f, p)) = v.split_once(';') { c.foco = f.trim().parse().unwrap_or(25u32).clamp(5, 120); c.pausa = p.trim().parse().unwrap_or(5u32).clamp(1, 30) },
                "aviso_com_som" => c.som_aviso = v.trim() == "1",
                "lembrete" => if c.lembretes.len() < LEMBRETES_MAX { c.lembretes.extend(Lembrete::da_linha(v)) },
                "esconder_na_captura" => c.esconde = v.trim() != "0",
                "atalho_abrir" => c.abrir = Atalho::do_nome(v),
                "atalho_microfone" => c.mic = Atalho::do_nome(v),
                "atalho_liberar" => c.libera = Atalho::do_nome(v),
                "modo_jogo" => c.jogo = v.trim() == "1",
                "avisos_claude" => c.claude = v.trim().into(),
                "procurar_versoes" => c.versoes = v.trim() != "0",
                "avisa_limite_claude" => c.limite_avisa = v.trim() == "1",
                "lembrar_picos" => c.picos = v.trim() != "0",
                "acordado_com_claude" => c.acordado = v.trim() == "1",
                "limites_claude" => c.limites = v.trim() == "1",
                "contas" => c.contas = crate::limites::le_ordem(v),
                "servicos_abertos" => c.servicos = v.trim() == "1",
                "versao_avisada" => c.avisada = v.trim().into(),
                "encolhe_sobre_janela" => c.encolhe = v.trim() == "1",
                "linha_fina" => c.traco = match v.trim() { "sempre" => Some(true), "nunca" => Some(false), _ => None },
                "disco_avisado" => c.disco_avisado = v.trim() == "1",
                "abas_descansam_sozinhas" => c.abas_auto = v.trim() == "1",
                "abas_paradas_min" => c.abas_min = v.trim().parse::<u32>().unwrap_or(60).clamp(5, 1440),
                "tema" => c.tema = TEMAS.iter().position(|t| t.chave == v.trim()).unwrap_or(0),
                "destaque" => c.destaque = DESTAQUES.iter().position(|d| d.0 == v.trim()).unwrap_or(0),
                "tamanho" => c.tamanho = v.trim().parse().ok().filter(|t| TAMANHOS.contains(t)).unwrap_or(100),
                "cantos" => c.cantos = v.trim().parse::<u32>().unwrap_or(50).min(100),
                "formato" => c.notch = v.trim() != "flutuante",
                "agua_na_pilula" => c.agua = v.trim() != "0",
                "limite_alerta" => c.limite = v.trim().parse::<u8>().unwrap_or(90).clamp(10, 99),
                _ => {}
            }
        }
        // Preferências de antes destes itens existirem: entram ligados onde fazem sentido, uma vez só.
        if !t.lines().any(|l| l.starts_with("versao=")) {
            let falta = |l: &[String], v: &[&str]| v.iter().filter(|k| itens.iter().any(|i| i.chave == **k) && !l.iter().any(|c| c == *k)).map(|k| k.to_string()).collect::<Vec<_>>();
            c.repouso.extend(falta(&c.repouso, &["midia", "uso"]));
            c.aberta.extend(falta(&c.aberta, &["midia", "uso", "rede", "bateria"]));
        }
        // Antes de existir esta lista, só dá para saber das que estavam marcadas em algum lugar.
        c.placas = placas.unwrap_or_else(|| c.repouso.iter().chain(&c.aberta).filter(|k| k.starts_with("gpu:")).cloned().collect());
        c.placas.sort();
        c.placas.dedup();
        c
    }

    /// Placa que a ilha nunca viu entra em Uso, e na pílula se for mais forte que a de lá. Recebe a chave e a memória
    /// dedicada das que estão no PC; devolve se mudou alguma coisa.
    pub fn placas_novas(&mut self, agora: &[(String, f32)]) -> bool {
        let mut novas: Vec<_> = agora.iter().filter(|p| !self.placas.contains(&p.0)).collect();
        // A mais forte primeiro: assim, de duas novas, só ela vai para a pílula.
        novas.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (chave, dedicada) in &novas {
            let na_pilula: Vec<_> = agora.iter().filter(|p| self.repouso.contains(&p.0)).collect();
            // Sem nenhuma na pílula, a comparação é com as já conhecidas: uma integrada não entra no lugar da que foi tirada.
            let rivais = if na_pilula.is_empty() { agora.iter().filter(|p| self.placas.contains(&p.0)).collect() } else { na_pilula };
            if rivais.iter().all(|p| dedicada > &p.1) && !self.repouso.contains(chave) { self.repouso.push(chave.clone()) }
            if !self.aberta.contains(chave) { self.aberta.push(chave.clone()) }
            self.placas.push(chave.clone());
        }
        !novas.is_empty()
    }

    pub fn salva(&self) {
        if let Ok(mut f) = FALTA.lock() { *f = Some(self.texto()) }
        // Cada mudança chama quem grava: se outro já levou esta, ele não acha nada e sai.
        if std::thread::Builder::new().stack_size(128 << 10).spawn(termina).is_err() { termina() }
    }

    fn texto(&self) -> String {
        // Sem a linha de posição, a ilha fica no lugar original.
        let pos = self.pos.as_ref().map_or(String::new(), |p| format!("posicao={};{:.5};{:.5}\n", p.monitor, p.fx, p.fy));
        let pos = format!("{pos}contas={}\n", self.contas.join(","));
        let foco = format!("foco={};{}\naviso_com_som={}\n{}", self.foco, self.pausa, self.som_aviso as u8, self.lembretes.iter().map(|l| format!("lembrete={}\n", l.linha())).collect::<String>());
        let nome = |a: Option<Atalho>| a.map_or("nenhum".into(), |a| a.nome());
        let atalhos = format!("versao=2\natalho_abrir={}\natalho_microfone={}\natalho_liberar={}\nabas_paradas_min={}\nabas_descansam_sozinhas={}\nmodo_jogo={}\navisos_claude={}\nprocurar_versoes={}\nservicos_abertos={}\nlimites_claude={}\navisa_limite_claude={}\nacordado_com_claude={}\nlembrar_picos={}\nencolhe_sobre_janela={}\nlinha_fina={}\ndisco_avisado={}\nversao_avisada={}\n", nome(self.abrir), nome(self.mic), nome(self.libera), self.abas_min, self.abas_auto as u8, self.jogo as u8, self.claude, self.versoes as u8, self.servicos as u8, self.limites as u8, self.limite_avisa as u8, self.acordado as u8, self.picos as u8, self.encolhe as u8, self.traco.map_or("", |s| if s { "sempre" } else { "nunca" }), self.disco_avisado as u8, self.avisada);
        let visual = format!("tema={}\ndestaque={}\ntamanho={}\ncantos={}\nformato={}\nagua_na_pilula={}\n", TEMAS[self.tema].chave, DESTAQUES[self.destaque].0, self.tamanho, self.cantos, if self.notch { "preso" } else { "flutuante" }, self.agua as u8);
        format!("repouso={}\naberta={}\nplacas={}\ntransparencia_repouso={}\ntransparencia_aberta={}\nlimite_alerta={}\nesconder_na_captura={}\n{atalhos}{visual}{foco}{pos}", self.repouso.join(","), self.aberta.join(","), self.placas.join(","), self.tr, self.ta, self.limite, self.esconde as u8)
    }
}

fn le_pos(v: &str) -> Option<Pos> {
    let mut p = v.trim().split(';');
    let monitor = p.next()?.to_string();
    let mut n = || p.next()?.parse::<f32>().ok().filter(|f| (0.0..=1.0).contains(f));
    Some(Pos { monitor, fx: n()?, fy: n()? })
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::Item;

    fn itens(placas: &[&str]) -> Vec<Item> {
        ["cpu", "mem"].iter().chain(placas).chain(&["apps", "midia", "uso", "rede", "limites"]).map(|c| Item { chave: c.to_string(), nome: String::new(), curto: String::new() }).collect()
    }
    fn v(s: &str) -> Vec<String> { s.split(',').filter(|s| !s.is_empty()).map(String::from).collect() }
    const AS_DUAS: [&str; 2] = ["gpu:Arc", "gpu:RTX"];

    #[test]
    fn a_placa_ausente_continua_escolhida() {
        let c = Config::do_texto("versao=2\nrepouso=cpu,gpu:RTX,xyz\naberta=cpu,gpu:Arc,gpu:RTX,bateria\nplacas=gpu:Arc,gpu:RTX\n", &itens(&["gpu:Arc"]));
        assert_eq!((&c.repouso, &c.aberta), (&v("cpu,gpu:RTX"), &v("cpu,gpu:Arc,gpu:RTX")), "o que não é placa e não existe sai");
        // Gravar com ela fora e ler com ela de volta dá no mesmo.
        let d = Config::do_texto(&c.texto(), &itens(&AS_DUAS));
        assert!(d == c);
        // Mexer em outra opção também não a apaga.
        assert_eq!(marca(&c.repouso, &itens(&["gpu:Arc"]), 1, true), v("cpu,mem,gpu:RTX"));
        assert_eq!(marca(&c.repouso, &itens(&AS_DUAS), 3, false), v("cpu"), "presente, desmarca");
    }

    #[test]
    fn tudo_que_grava_volta_igual() {
        let mut c = Config::padrao(&itens(&AS_DUAS));
        (c.tr, c.limite, c.foco, c.jogo, c.tamanho, c.encolhe, c.disco_avisado) = (15, 80, 50, true, 125, true, true);
        c.pos = Some(Pos { monitor: "M".into(), fx: 0.25, fy: 1.0 });
        for (traco, quando) in [(None, Traco::AoCobrir), (Some(true), Traco::Sempre), (Some(false), Traco::Nunca)] {
            c.traco = traco;
            assert!(Config::do_texto(&c.texto(), &itens(&AS_DUAS)) == c && c.quando_traco() == quando);
        }
        assert_eq!(Config::do_texto("versao=2\nencolhe_sobre_janela=1\n", &itens(&AS_DUAS)).quando_traco(), Traco::AoCobrir, "como a 0.7.0 gravava");
    }

    #[test]
    fn a_pilula_nunca_fica_vazia() {
        let (so_arc, duas) = (itens(&["gpu:Arc"]), itens(&AS_DUAS));
        let ve = |l: &str, it: &[Item], fora: usize| (0..it.len()).filter(|&i| a_vista(&v(l), it, false, i, |n| n != fora)).map(|i| it[i].chave.clone()).collect::<Vec<_>>();
        assert_eq!(ve("gpu:RTX", &so_arc, 99), v("cpu"));
        assert_eq!(ve("gpu:RTX,midia,uso", &so_arc, 99), v("cpu,midia,uso"), "a música nem sempre está lá");
        assert_eq!(ve("gpu:RTX", &duas, 99), v("gpu:RTX"));
        assert_eq!(ve("gpu:RTX", &duas, 3), v("cpu"), "está no PC, mas não responde");
        assert_eq!(ve("mem,gpu:RTX", &duas, 3), v("mem"));
        assert_eq!(ve("", &[], 99), v(""));
    }

    #[test]
    fn o_ultimo_que_existe_fica_travado() {
        let so_arc = itens(&["gpu:Arc"]);
        let l = v("cpu,gpu:RTX,midia");
        assert!(ultimo(&l, &so_arc, false, 0), "a RTX não está aqui para segurar a pílula");
        assert!(!ultimo(&l, &itens(&AS_DUAS), false, 0));
        assert!(!ultimo(&l, &so_arc, false, 1) && !ultimo(&l, &so_arc, false, 99));
        assert!(ultimo(&v("apps"), &so_arc, true, 3) && !ultimo(&v("apps"), &so_arc, false, 3));
    }

    #[test]
    fn placa_nova_entra_sozinha_uma_vez() {
        let (arc, rtx) = (("gpu:Arc".to_string(), 0.1), ("gpu:RTX".to_string(), 16.0));
        let mut c = Config::padrao(&itens(&["gpu:Arc"]));
        assert!(!c.placas_novas(&[arc.clone()]), "já conhecida");
        assert!(c.placas_novas(&[arc.clone(), rtx.clone()]));
        assert!(c.repouso.contains(&rtx.0) && c.aberta.contains(&rtx.0));
        // Desmarcada, não volta, nem depois de gravar e abrir de novo.
        c.repouso.retain(|k| *k != rtx.0);
        c.aberta.retain(|k| *k != rtx.0);
        let mut c = Config::do_texto(&c.texto(), &itens(&AS_DUAS));
        assert!(!c.placas_novas(&[arc.clone(), rtx.clone()]) && !c.aberta.contains(&rtx.0));

        // A mais fraca entra só em Uso, também quando a pessoa tirou as placas da pílula.
        for pilula in ["cpu,gpu:RTX", "cpu"] {
            let mut c = Config::do_texto(&format!("versao=2\nrepouso={pilula}\naberta=cpu,gpu:RTX\nplacas=gpu:RTX\n"), &itens(&AS_DUAS));
            assert!(c.placas_novas(&[arc.clone(), rtx.clone()]));
            assert_eq!((c.repouso, c.aberta), (v(pilula), v("cpu,gpu:RTX,gpu:Arc")));
        }
        // Duas novas de uma vez: a pílula fica com a mais forte.
        let mut c = Config::do_texto("versao=2\nrepouso=cpu\naberta=cpu\n", &itens(&AS_DUAS));
        assert!(c.placas_novas(&[arc, rtx]));
        assert_eq!((c.repouso, c.aberta), (v("cpu,gpu:RTX"), v("cpu,gpu:RTX,gpu:Arc")));
    }

    #[test]
    fn restaurar_o_padrao_esquece_a_ausente_e_ela_volta_como_nova() {
        let mut p = Config::padrao(&itens(&["gpu:Arc"]));
        assert_eq!(p.placas, v("gpu:Arc"));
        assert!(p.placas_novas(&[("gpu:Arc".into(), 0.1), ("gpu:RTX".into(), 16.0)]) && p.repouso.contains(&"gpu:RTX".to_string()));
    }

    /// Outro programa segura o arquivo, sem deixar ler nem trocar.
    fn prende(a: &Path) -> std::fs::File { use std::os::windows::fs::OpenOptionsExt; std::fs::OpenOptions::new().read(true).share_mode(0).open(a).unwrap() }

    #[test]
    fn arquivo_preso_por_outro_programa() {
        let d = std::env::temp_dir().join(format!("pc-island-preso-{}", std::process::id()));
        let a = d.join("config.txt");
        grava_em(&a, "tema=mar\n").unwrap();
        // Na leitura: espera ele soltar, em vez de abrir no padrão.
        let preso = prende(&a);
        let solta = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(200)); drop(preso) });
        assert!(le_de(&a).is_none());
        assert_eq!(le_insistindo(&a).as_deref(), Some("tema=mar\n"));
        solta.join().unwrap();
        // Um arquivo que não existe não faz esperar.
        let t = std::time::Instant::now();
        assert!(le_insistindo(&d.join("outro.txt")).is_none() && t.elapsed().as_millis() < 500);

        // Na gravação: o que não coube fica guardado para a próxima vez, e uma mudança mais nova vale mais.
        let (falta, disco) = (Mutex::new(Some("tema=um\n".to_string())), Mutex::new(()));
        let preso = prende(&a);
        termina_em(&a, &falta, &disco);
        assert_eq!(falta.lock().unwrap().as_deref(), Some("tema=um\n"));
        *falta.lock().unwrap() = Some("tema=dois\n".into());
        termina_em(&a, &falta, &disco);
        drop(preso);
        termina_em(&a, &falta, &disco);
        assert_eq!((le_de(&a).as_deref(), falta.lock().unwrap().is_none()), (Some("tema=dois\n"), true));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn arquivo_estragado() {
        let it = itens(&AS_DUAS);
        let d = std::env::temp_dir().join(format!("pc-island-config-{}", std::process::id()));
        let a = d.join("config.txt");
        let ruim = d.join("config.txt.ruim");
        let mut c = Config::padrao(&it);
        (c.tr, c.limite, c.jogo) = (15, 80, true);
        let t = c.texto();
        let abre = |b: &[u8]| { let _ = std::fs::remove_file(&ruim); std::fs::write(&a, b).unwrap(); Config::do_texto(&le_de(&a).unwrap(), &it) };
        assert!(le_de(&a).is_none() && nao_existe(&a), "primeira abertura");
        grava_em(&a, &t).unwrap();
        assert!(!nao_existe(&a));
        assert!(Config::do_texto(&le_de(&a).unwrap(), &it) == c && !ruim.exists() && !d.join("config.tmp").exists());

        // Um acento em ANSI estraga só a letra dele.
        let l = abre(&[t.as_bytes(), b"lembrete=1;cada;60;\xc1gua\n"].concat());
        assert_eq!((l.tr, l.limite, l.jogo), (15, 80, true));
        assert!(abre(&[b"\xef\xbb\xbf", t.as_bytes()].concat()) == c, "marca no começo");

        // Vazio ou só com zeros: padrão. O de zeros fica guardado antes de ser trocado; o vazio não tem o que guardar.
        assert!(abre(b"") == Config::padrao(&it));
        grava_em(&a, &t).unwrap();
        assert!(!ruim.exists());
        assert!(abre(&[0; 900]) == Config::padrao(&it));
        grava_em(&a, &t).unwrap();
        assert_eq!(std::fs::read(&ruim).unwrap(), [0; 900]);
        std::fs::write(&a, "outra coisa").unwrap();
        grava_em(&a, &t).unwrap();
        assert_eq!((std::fs::read(&ruim).unwrap(), le_de(&a).unwrap()), (vec![0; 900], t.clone()), "guarda uma vez só");

        // Cortado no meio: vale o que sobrou, sem item repetido, e não é caso de guardar.
        let l = abre(&t.as_bytes()[..t.find("esconder").unwrap()]);
        assert_eq!((l.tr, l.limite, l.jogo, &l.repouso, &l.aberta), (15, 80, false, &c.repouso, &c.aberta));
        grava_em(&a, &t).unwrap();
        assert!(!ruim.exists());
        let _ = std::fs::remove_dir_all(d);
    }
}
