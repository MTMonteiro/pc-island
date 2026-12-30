//! Preferências, em `%APPDATA%\pc-island\config.txt`. Uma linha por campo, fácil de editar à mão.
use crate::atalhos::{Atalho, ABRIR, LIBERA, MIC};
use crate::foco::Lembrete;
use crate::posicao::Pos;
use crate::tema::{DESTAQUES, TEMAS};
use std::path::PathBuf;

pub const LEMBRETES_MAX: usize = 8;

#[derive(Clone, PartialEq)]
pub struct Config { pub repouso: Vec<String>, pub aberta: Vec<String>, pub tr: u8, pub ta: u8, pub limite: u8, pub pos: Option<Pos>, pub esconde: bool, pub foco: u32, pub pausa: u32, pub som_aviso: bool, pub lembretes: Vec<Lembrete>,
    pub tema: usize, pub destaque: usize, pub tamanho: u32, pub cantos: u32, pub notch: bool, pub agua: bool,
    pub abrir: Option<Atalho>, pub mic: Option<Atalho>, pub libera: Option<Atalho>, pub abas_min: u32, pub abas_auto: bool,
    /// Jogo aberto: libera memória e segura os avisos. `claude` guarda o programa que os ganchos chamam; vazio, desligado.
    pub jogo: bool, pub claude: String, pub versoes: bool, pub servicos: bool, pub limites: bool, pub limite_avisa: bool, pub acordado: bool, pub picos: bool, pub avisada: String }

pub const TAMANHOS: [u32; 5] = [90, 100, 110, 125, 150];

fn arquivo() -> Option<PathBuf> { Some(PathBuf::from(std::env::var_os("APPDATA")?).join("pc-island").join("config.txt")) }

impl Config {
    /// Por padrão tudo aparece aberto, e em repouso só CPU, memória, a GPU mais forte e o que só aparece quando acontece.
    pub fn padrao(itens: &[crate::Item]) -> Self {
        let gpu = itens.iter().rfind(|i| i.chave.starts_with("gpu"));
        let repouso = ["cpu", "mem"].iter().map(|s| s.to_string()).chain(gpu.map(|g| g.chave.clone())).chain(["midia", "uso"].map(String::from)).collect();
        Config { repouso, aberta: itens.iter().map(|i| i.chave.clone()).collect(), tr: 0, ta: 0, limite: 90, pos: None, esconde: true, foco: 25, pausa: 5, som_aviso: false, lembretes: Lembrete::prontos(), tema: 0, destaque: 0, tamanho: 100, cantos: 50, notch: true, agua: true, abrir: Some(Atalho::padrao(ABRIR)), mic: Some(Atalho::padrao(MIC)), libera: Some(Atalho::padrao(LIBERA)), abas_min: 60, abas_auto: false, jogo: false, claude: String::new(), versoes: true, servicos: false, limites: false, limite_avisa: false, acordado: false, picos: true, avisada: String::new() }
    }

    pub fn le(itens: &[crate::Item]) -> Self {
        let mut c = Self::padrao(itens);
        let Some(t) = arquivo().and_then(|a| std::fs::read_to_string(a).ok()) else { return c };
        let lista = |v: &str| v.split(',').map(|s| s.trim().to_string()).filter(|s| itens.iter().any(|i| i.chave == *s)).collect::<Vec<_>>();
        let pct = |v: &str| v.trim().parse::<u8>().unwrap_or(0).min(60) / 5 * 5;
        // Quem já salvou esta parte pode ter apagado os prontos: não ressuscita.
        if t.lines().any(|l| l.starts_with("foco=")) { c.lembretes.clear() }
        for (k, v) in t.lines().filter_map(|l| l.split_once('=')) {
            match k.trim() {
                "repouso" => { let l = lista(v); if l.iter().any(|s| s != "apps") { c.repouso = l } }
                "aberta" => { let l = lista(v); if !l.is_empty() { c.aberta = l } }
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
                "servicos_abertos" => c.servicos = v.trim() == "1",
                "versao_avisada" => c.avisada = v.trim().into(),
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
            c.repouso.extend(["midia", "uso"].map(String::from));
            c.aberta.extend(["midia", "uso", "rede", "bateria"].iter().filter(|k| itens.iter().any(|i| i.chave == **k)).map(|k| k.to_string()));
        }
        c
    }

    pub fn salva(&self) {
        let Some(a) = arquivo() else { return };
        if let Some(p) = a.parent() { let _ = std::fs::create_dir_all(p); }
        // Sem a linha de posição, a ilha fica no lugar original.
        let pos = self.pos.as_ref().map_or(String::new(), |p| format!("posicao={};{:.5};{:.5}\n", p.monitor, p.fx, p.fy));
        let foco = format!("foco={};{}\naviso_com_som={}\n{}", self.foco, self.pausa, self.som_aviso as u8, self.lembretes.iter().map(|l| format!("lembrete={}\n", l.linha())).collect::<String>());
        let nome = |a: Option<Atalho>| a.map_or("nenhum".into(), |a| a.nome());
        let atalhos = format!("versao=2\natalho_abrir={}\natalho_microfone={}\natalho_liberar={}\nabas_paradas_min={}\nabas_descansam_sozinhas={}\nmodo_jogo={}\navisos_claude={}\nprocurar_versoes={}\nservicos_abertos={}\nlimites_claude={}\navisa_limite_claude={}\nacordado_com_claude={}\nlembrar_picos={}\nversao_avisada={}\n", nome(self.abrir), nome(self.mic), nome(self.libera), self.abas_min, self.abas_auto as u8, self.jogo as u8, self.claude, self.versoes as u8, self.servicos as u8, self.limites as u8, self.limite_avisa as u8, self.acordado as u8, self.picos as u8, self.avisada);
        let visual = format!("tema={}\ndestaque={}\ntamanho={}\ncantos={}\nformato={}\nagua_na_pilula={}\n", TEMAS[self.tema].chave, DESTAQUES[self.destaque].0, self.tamanho, self.cantos, if self.notch { "preso" } else { "flutuante" }, self.agua as u8);
        let _ = std::fs::write(a, format!("repouso={}\naberta={}\ntransparencia_repouso={}\ntransparencia_aberta={}\nlimite_alerta={}\nesconder_na_captura={}\n{atalhos}{visual}{foco}{pos}", self.repouso.join(","), self.aberta.join(","), self.tr, self.ta, self.limite, self.esconde as u8));
    }
}

fn le_pos(v: &str) -> Option<Pos> {
    let mut p = v.trim().split(';');
    let monitor = p.next()?.to_string();
    let mut n = || p.next()?.parse::<f32>().ok().filter(|f| (0.0..=1.0).contains(f));
    Some(Pos { monitor, fx: n()?, fy: n()? })
}
