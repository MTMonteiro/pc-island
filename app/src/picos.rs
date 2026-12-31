//! O que travou o PC: lembra os picos de processador e de memória, e quem os causou, para olhar depois. As contas são só
//! tempo e números, sem interface nem arquivo; quem chama informa a hora, o que deixa tudo testável.
use crate::limites::{fuso, hoje, quando};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tipo { Cpu, Memoria }

/// `quem` traz até dois programas: no processador, com a parte média do PC inteiro (%); na memória, com o máximo em GB.
/// Vazio quando nenhum se destacou. `segundos` cresce enquanto o pico continua. `dentro` conta o que pesava no WSL, se ele
/// for um deles: no processador, até dois projetos e a parte de cada um (%); na memória, quanto era cache (GB).
#[derive(Clone, PartialEq, Debug)]
pub struct Pico { pub inicio: i64, pub segundos: u32, pub tipo: Tipo, pub maximo: f32, pub quem: Vec<(String, f32)>, pub dentro: Vec<(String, f32)> }

/// O que fazer depois de um tique: nada, medir os programas, ou esquecer a medida anterior porque não há mais pico.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Passo { Nada, Amostra, Solta }

/// A partir de quantos % é pico. Na mesma ordem de `Picos::vigias`.
const TIPOS: [(Tipo, f32); 2] = [(Tipo::Cpu, 85.0), (Tipo::Memoria, 92.0)];
/// Depois de aberto, o pico só termina tantos pontos abaixo disso.
const FOLGA: f32 = 10.0;
/// Quanto precisa durar para ser lembrado, em segundos.
const MINIMO: i64 = 20;
/// Tempo sem tique que só pode ser o PC suspenso (ou o relógio acertado).
const SALTO: i64 = 30;
/// Um susto de poucos segundos não vale uma olhada nos programas.
const ESPERA: i64 = 4;
const MAX: usize = 40;
/// Um nome maior que isto no arquivo é lixo. Uma pasta do Linux pode ter até 255 letras: ao gravar, corta.
const NOME: usize = 80;
const VALIDADE: i64 = 7 * 86400;
/// Abaixo disto ninguém leva a culpa: 10% do PC, ou 0,3 GB. Vale também para o alerta.
pub const CULPA: [f32; 2] = [10.0, 0.3];

/// De quanto em quanto tempo medir os programas. Num pico longo a resposta já não muda, e medir também custa.
fn ritmo(idade: i64) -> i64 { match idade { ..60 => 10, 60..600 => 30, _ => 120 } }

/// Um episódio em andamento. Só vira pico (`aberto`) depois de `MINIMO`.
struct Vigia { inicio: i64, alto: i64, baixos: u32, altos: u32, total: u32, maximo: f32, aberto: bool, tempo: f32, somas: Vec<(String, f32)>,
    /// Quanto o WSL pesava na última vez em que se perguntou o que há dentro dele, e a resposta.
    pediu: f32, dentro: Vec<(String, f32)>,
    /// A pergunta deste pico ainda não voltou.
    espera: bool }

impl Vigia {
    fn novo(v: f32, agora: i64) -> Self { Vigia { inicio: agora, alto: agora, baixos: 0, altos: 1, total: 1, maximo: v, aberto: false, tempo: 0.0, somas: Vec::new(), pediu: 0.0, dentro: Vec::new(), espera: false } }

    /// O que mais pesou, e o segundo se chegar à metade dele.
    fn quem(&self, i: usize) -> Vec<(String, f32)> {
        let div = if TIPOS[i].0 == Tipo::Cpu { self.tempo.max(1.0) } else { 1.0 };
        let Some(maior) = self.somas.first().map(|s| s.1 / div).filter(|m| *m >= CULPA[i]) else { return Vec::new() };
        self.somas.iter().take(2).map(|(n, s)| (n.clone(), s / div)).filter(|s| s.1 * 2.0 >= maior).collect()
    }

    /// Quanto o WSL pesa, se for quem mais pesa.
    fn wsl(&self, i: usize) -> Option<f32> { self.quem(i).first().filter(|q| q.0 == "WSL").map(|q| q.1) }
}

#[derive(Default)]
pub struct Picos {
    lista: Vec<Pico>,
    vigias: [Option<Vigia>; 2],
    ultimo: i64,
    /// Quando a última amostra foi pedida, e quando a última chegou: o uso de CPU de cada uma é o de desde a anterior.
    pedido: Option<i64>,
    lida: Option<i64>,
    grava: bool,
    /// Os que têm data no futuro: com o relógio atrasado na partida, são os de verdade. Não aparecem, mas continuam no disco.
    futuro: Vec<Pico>,
}

impl Picos {
    /// Do mais novo para o mais velho, já com o que está acontecendo agora.
    pub fn lista(&self) -> &[Pico] { &self.lista }

    /// Uma leitura do PC. O ritmo pode variar: tudo aqui conta tempo, e não chamadas.
    pub fn tique(&mut self, cpu: f32, mem: f32, agora: i64) -> Passo {
        if !(0..=SALTO).contains(&(agora - self.ultimo)) {
            // O pico acaba na última vez em que foi visto, e a medida de antes do salto não serve mais.
            self.encerra();
            self.lida = None;
            if self.pedido.is_some() { self.pedido = Some(0) }
        }
        self.ultimo = agora;
        for (i, v) in [cpu, mem].into_iter().enumerate() { self.olha(i, v, agora) }
        let antes = self.lista.len();
        self.lista.retain(|p| vale(p, agora));
        // O vencido sai do disco também, sem esperar o próximo pico.
        self.grava |= self.lista.len() != antes;
        // Um episódio que acabou de começar pede uma medida nova: a do outro pode ser de minutos atrás. Num respiro, espera
        // para ver se continua.
        let quer = self.vigias.iter().flatten().any(|g| { let idade = agora - g.inicio; g.baixos == 0 && idade >= ESPERA && self.pedido.is_none_or(|p| p < g.inicio || agora - p >= ritmo(idade)) });
        if quer { self.pedido = Some(agora); return Passo::Amostra }
        if self.vigias.iter().all(Option::is_none) && self.pedido.take().is_some() { self.lida = None; return Passo::Solta }
        Passo::Nada
    }

    fn olha(&mut self, i: usize, v: f32, agora: i64) {
        let (tipo, limiar) = TIPOS[i];
        let Some(g) = &mut self.vigias[i] else {
            if v >= limiar { self.vigias[i] = Some(Vigia::novo(v, agora)) }
            return;
        };
        g.total += 1;
        if v < limiar - if g.aberto { FOLGA } else { 0.0 } {
            // Uma ou duas leituras baixas no meio são só um respiro.
            g.baixos += 1;
            if g.baixos >= 3 && agora - g.alto >= 5 { self.fecha(i) }
            return;
        }
        (g.baixos, g.alto, g.maximo) = (0, agora, g.maximo.max(v));
        g.altos += 1;
        if !g.aberto {
            if agora - g.inicio < MINIMO { return }
            // Respiros demais: são soluços, e não um pico. Recomeça a contar.
            if g.altos * 3 < g.total * 2 { *g = Vigia::novo(v, agora); return }
            g.aberto = true;
            // Guarda já, e de novo no fim: se o PC travar de vez, é este que a pessoa vai querer ver.
            self.grava = true;
            let p = Pico { inicio: g.inicio, segundos: 0, tipo, maximo: v, quem: g.quem(i), dentro: g.dentro.clone() };
            let onde = self.lista.iter().position(|x| x.inicio <= p.inicio).unwrap_or(self.lista.len());
            self.lista.insert(onde, p);
            // Sai o mais velho, mas nunca um que ainda está acontecendo.
            if self.lista.len() > MAX { if let Some(n) = self.lista.iter().rposition(|p| !self.aberto(p)) { self.lista.remove(n); } }
        }
        let (segundos, maximo) = self.vigias[i].as_ref().map_or((0, v), |g| ((g.alto - g.inicio) as u32, g.maximo));
        if let Some(p) = self.registro(i) { (p.segundos, p.maximo) = (segundos, maximo) }
    }

    fn aberto(&self, p: &Pico) -> bool { self.vigias.iter().zip(TIPOS).any(|(g, t)| t.0 == p.tipo && g.as_ref().is_some_and(|g| g.aberto && g.inicio == p.inicio)) }

    /// A linha da lista do pico que está acontecendo.
    fn registro(&mut self, i: usize) -> Option<&mut Pico> {
        let inicio = self.vigias[i].as_ref().filter(|g| g.aberto)?.inicio;
        self.lista.iter_mut().find(|p| p.tipo == TIPOS[i].0 && p.inicio == inicio)
    }

    /// O registro já está em dia: só falta ir para o arquivo.
    fn fecha(&mut self, i: usize) { if self.vigias[i].take().is_some_and(|g| g.aberto) { self.grava = true } }

    /// Fecha o que estiver aberto. Serve também para quando a ilha é encerrada.
    pub fn encerra(&mut self) { for i in 0..TIPOS.len() { self.fecha(i) } }

    /// Os programas medidos desde a amostra anterior: nome, % do PC inteiro e GB.
    pub fn amostra(&mut self, v: &[(String, f32, f32)], agora: i64) {
        // Chegou depois que o pico acabou.
        if self.vigias.iter().all(Option::is_none) { return }
        let desde = self.lida.replace(agora);
        for i in 0..TIPOS.len() {
            let Some(g) = &mut self.vigias[i] else { continue };
            if TIPOS[i].0 == Tipo::Cpu {
                // A primeira amostra é só o ponto de partida, e uma que começou antes do pico culparia quem estava lá antes.
                let Some(dt) = desde.filter(|d| *d >= g.inicio && *d < agora).map(|d| (agora - d) as f32) else { continue };
                g.tempo += dt;
                for (n, cpu, _) in v.iter().filter(|x| x.1 > 0.0) { *soma(&mut g.somas, n) += cpu * dt }
            } else {
                for (n, _, gb) in v { let s = soma(&mut g.somas, n); *s = s.max(*gb) }
            }
            g.somas.sort_by(|a, b| b.1.total_cmp(&a.1));
            g.somas.truncate(16);
            let quem = g.quem(i);
            if let Some(p) = self.registro(i) { p.quem = quem }
        }
    }

    /// Vale perguntar ao WSL o que pesa dentro dele? Só com o pico confirmado e por culpa dele: uma vez no processador, e na
    /// memória de novo a cada GB a mais.
    pub fn quer_dentro(&mut self) -> Option<Tipo> {
        for (i, g) in self.vigias.iter_mut().enumerate() {
            let Some((g, v)) = g.as_mut().filter(|g| g.aberto && g.baixos == 0).and_then(|g| g.wsl(i).map(|v| (g, v))) else { continue };
            if g.pediu == 0.0 || TIPOS[i].0 == Tipo::Memoria && v >= g.pediu + 1.0 { (g.pediu, g.espera) = (v, true); return Some(TIPOS[i].0) }
        }
        None
    }

    /// A resposta do WSL, pedida por aqui ou por um alerta, que pode chegar antes de o pico se confirmar.
    pub fn chegou_dentro(&mut self, tipo: Tipo, v: Vec<(String, f32)>) {
        let i = TIPOS.iter().position(|t| t.0 == tipo).unwrap_or(0);
        let Some(g) = self.vigias[i].as_mut() else { return };
        // A de um alerta só vale se ainda não há outra: o cache de agora não é o de quando a memória chegou ao máximo.
        if !std::mem::take(&mut g.espera) && !g.dentro.is_empty() || v.is_empty() { return }
        if g.pediu == 0.0 { g.pediu = g.wsl(i).unwrap_or(CULPA[i]) }
        g.dentro = v.clone();
        // Guarda já, como o pico: o PC pode travar antes do fim.
        if let Some(p) = self.registro(i) { p.dentro = v; self.grava = true }
    }

    /// Esquece tudo, também o que está acontecendo, e deixa o arquivo para ser apagado.
    pub fn esquece(&mut self) { *self = Picos { grava: true, ..Default::default() } }

    /// O texto do arquivo, quando um pico se confirma, termina ou vence. Vazio quando não sobrou nenhum.
    pub fn a_gravar(&mut self) -> Option<String> { std::mem::take(&mut self.grava).then(|| self.lista.iter().chain(&self.futuro).map(linha).collect()) }

    fn do_texto(t: &str, agora: i64) -> Self {
        // Uma linha sem o fim ficou pela metade.
        let (mut lista, mut futuro): (Vec<Pico>, Vec<Pico>) = t.split_inclusive('\n').filter_map(|l| da_linha(l.strip_suffix('\n')?)).filter(|p| vale(p, agora)).partition(|p| p.inicio <= agora + 86400);
        lista.sort_by_key(|p| std::cmp::Reverse(p.inicio));
        lista.truncate(MAX);
        // O que ficou de fora venceu com o PC desligado, ou é lixo: sai do disco também. O do futuro sozinho não é motivo:
        // pode ser o relógio atrasado na partida, e com a hora certa ele volta a aparecer quando a ilha abrir de novo.
        let grava = lista.len() + futuro.len() != t.split_inclusive('\n').count();
        if grava { futuro.clear() }
        Picos { lista, grava, futuro, ..Default::default() }
    }

    /// O que ficou guardado da última vez. Nos testes, picos de mentira: as capturas podem ser publicadas.
    pub fn le() -> Self {
        if crate::som::SO.is_some() { return Picos { lista: exemplo(hoje()), ..Default::default() } }
        arquivo().map_or_else(Default::default, |a| Self::do_texto(&le_de(&a), hoje()))
    }
}

fn vale(p: &Pico, agora: i64) -> bool { p.inicio + p.segundos as i64 >= agora - VALIDADE }

fn soma<'a>(v: &'a mut Vec<(String, f32)>, nome: &str) -> &'a mut f32 {
    let n = v.iter().position(|x| x.0 == nome).unwrap_or_else(|| { v.push((nome.into(), 0.0)); v.len() - 1 });
    &mut v[n].1
}

/// Início, duração, tipo e máximo; depois, valor e nome de cada programa, e do que há dentro do WSL, com ">" na frente do
/// nome. Separados por tabulação, que nenhum nome tem.
fn linha(p: &Pico) -> String {
    let campo = |d: &str, (n, v): &(String, f32)| format!("\t{v:.1}\t{d}{}", n.replace(|c: char| c.is_control(), " ").chars().take(NOME - 1).collect::<String>());
    let dentro = p.dentro.iter().filter(|_| p.quem.iter().any(|q| q.0 == "WSL"));
    let quem: String = p.quem.iter().map(|q| campo("", q)).chain(dentro.map(|q| campo(">", q))).collect();
    format!("{}\t{}\t{}\t{:.1}{quem}\n", p.inicio, p.segundos, if p.tipo == Tipo::Cpu { "cpu" } else { "memoria" }, p.maximo)
}

fn da_linha(l: &str) -> Option<Pico> {
    let mut c = l.trim_end_matches('\r').split('\t');
    let inicio = c.next()?.parse().ok().filter(|i| (1..1 << 40).contains(i))?;
    let segundos = c.next()?.parse().ok()?;
    let tipo = match c.next()? { "cpu" => Tipo::Cpu, "memoria" => Tipo::Memoria, _ => return None };
    let maximo = c.next()?.parse().ok().filter(|m| (0.0..=100.0).contains(m))?;
    let (mut quem, mut dentro) = (Vec::new(), Vec::new());
    while let Some(v) = c.next() {
        let nome = c.next().filter(|n| !n.trim().is_empty() && n.chars().count() <= NOME)?;
        let v = v.parse().ok().filter(|v| (0.0..1e5).contains(v))?;
        match nome.strip_prefix('>') { Some(n) => dentro.push((n.into(), v)), None => quem.push((nome.into(), v)) }
    }
    quem.truncate(2);
    dentro.truncate(2);
    Some(Pico { inicio, segundos, tipo, maximo, quem, dentro })
}

fn arquivo() -> Option<PathBuf> { Some(crate::abas::pasta()?.join("picos.txt")) }

/// Um arquivo cheio de lixo não passa de alguns KB lidos.
pub(crate) fn le_de(a: &Path) -> String {
    use std::io::Read;
    let mut b = Vec::new();
    if let Ok(f) = std::fs::File::open(a) { let _ = f.take(64 << 10).read_to_end(&mut b); }
    String::from_utf8_lossy(&b).into_owned()
}

/// Escreve ao lado e troca: se o PC cair no meio, fica o arquivo de antes.
pub(crate) fn grava_em(a: &Path, t: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(p) = a.parent() { std::fs::create_dir_all(p)? }
    let novo = a.with_extension("tmp");
    let mut f = std::fs::File::create(&novo)?;
    f.write_all(t.as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&novo, a)
}

/// Sem nada para lembrar, o arquivo some, com o que uma gravação interrompida possa ter deixado ao lado.
pub(crate) fn guarda_em(a: &Path, t: &str) {
    if !t.is_empty() { let _ = grava_em(a, t); return }
    for a in [a.to_path_buf(), a.with_extension("tmp")] { let _ = std::fs::remove_file(a); }
}

/// Espera o disco: chame fora da interface. Um texto vazio apaga o arquivo.
pub fn grava(t: &str) {
    if crate::som::SO.is_some() { return }
    if let Some(a) = arquivo() { guarda_em(&a, t) }
}

/// "40 s", "2 min", "1 h 20 min".
fn duracao(s: u32) -> String {
    let m = (s + 30) / 60;
    match (s, m / 60, m % 60) { (0..=59, ..) => format!("{s} s"), (_, 0, m) => format!("{m} min"), (_, h, 0) => format!("{h} h"), (_, h, m) => format!("{h} h {m} min") }
}

/// "10:12", "ontem 10:12" ou "seg 10:12".
fn hora(t: i64, agora: i64, fuso: i64) -> String {
    let so_hora = |s: String| s.replace("às ", "");
    match (agora + fuso).div_euclid(86400) - (t + fuso).div_euclid(86400) {
        1 => format!("ontem {}", so_hora(quando(t, t, fuso))),
        // O mesmo dia da semana de hoje confundiria.
        d @ 7.. => format!("há {d} dias, {}", so_hora(quando(t, t, fuso))),
        _ => so_hora(quando(t, agora, fuso)),
    }
}

/// Quantos GB inteiros são cache, para dizer ao lado do total. Pouco não vale a pena dizer.
pub fn cache(cache: f32, total: f32) -> Option<u32> { (cache >= 1.0).then(|| cache.round().min(total.floor()) as u32).filter(|n| *n > 0) }

impl Pico {
    /// "Processador em 99% por 2 min".
    pub fn titulo(&self) -> String { format!("{} em {:.0}% por {}", if self.tipo == Tipo::Cpu { "Processador" } else { "Memória" }, self.maximo, duracao(self.segundos)) }

    /// "Antivírus do Windows, 61%", com o segundo depois de um ponto, se houver.
    pub fn detalhe(&self) -> String {
        if self.quem.is_empty() { return "Nenhum programa se destacou".into() }
        self.quem.iter().map(|(n, v)| {
            let (a, b) = if n == "WSL" { self.do_wsl(*v) } else { Default::default() };
            if self.tipo == Tipo::Cpu { format!("{n}{a}, {v:.0}%") } else { format!("{n}, {} GB{b}", crate::num(*v, 1)) }
        }).collect::<Vec<_>>().join("; ")
    }

    /// " (loja e painel)", para depois do nome, e ", 9 de cache", para o fim. Com outro programa na linha só cabe um projeto.
    fn do_wsl(&self, v: f32) -> (String, String) {
        let Some(d) = self.dentro.first() else { return Default::default() };
        if self.tipo == Tipo::Memoria { return (String::new(), cache(d.1, v).map_or(String::new(), |n| format!(", {n} de cache"))) }
        let nomes: Vec<String> = self.dentro.iter().take(3 - self.quem.len().min(2)).map(|d| crate::claude::corta(&d.0, 18)).collect();
        (format!(" ({})", nomes.join(" e ")), String::new())
    }

    /// Quando começou, na hora local.
    pub fn hora(&self) -> String { hora(self.inicio, hoje(), fuso()) }
}

fn exemplo(agora: i64) -> Vec<Pico> {
    let p = |ha: i64, segundos, tipo, maximo, quem: &[(&str, f32)]| Pico { inicio: agora - ha, segundos, tipo, maximo, quem: quem.iter().map(|q| (q.0.into(), q.1)).collect(), dentro: Vec::new() };
    let dentro = |p: Pico, d: &[(&str, f32)]| Pico { dentro: d.iter().map(|q| (q.0.into(), q.1)).collect(), ..p };
    vec![
        p(1500, 130, Tipo::Cpu, 99.0, &[("Antivírus do Windows", 61.0)]),
        dentro(p(9000, 1260, Tipo::Memoria, 95.0, &[("WSL", 11.8), ("Google Chrome", 6.4)]), &[("cache", 8.2)]),
        dentro(p(20_000, 240, Tipo::Cpu, 97.0, &[("WSL", 64.0)]), &[("loja", 61.0), ("painel", 32.0)]),
        p(90_000, 45, Tipo::Cpu, 92.0, &[]),
        p(200_000, 4800, Tipo::Cpu, 100.0, &[("Blender", 88.0)]),
    ]
}

#[cfg(test)]
mod testes {
    use super::*;
    const T: i64 = 1_798_637_400; // quarta, 30/12/2026, 10:30 em Brasília

    fn a(v: &[(&str, f32, f32)]) -> Vec<(String, f32, f32)> { v.iter().map(|x| (x.0.into(), x.1, x.2)).collect() }
    /// Um PC de mentira: tiques de `passo` segundos, e a amostra chega na hora.
    struct Pc { p: Picos, t: i64, passo: i64, amostras: Vec<i64>, soltas: usize }
    impl Pc {
        fn novo() -> Self { Pc { p: Picos::default(), t: T, passo: 2, amostras: vec![], soltas: 0 } }
        fn roda(&mut self, seg: i64, cpu: f32, mem: f32, apps: &[(&str, f32, f32)]) -> &mut Self {
            for _ in 0..seg / self.passo {
                match self.p.tique(cpu, mem, self.t) { Passo::Amostra => { self.amostras.push(self.t - T); self.p.amostra(&a(apps), self.t) } Passo::Solta => self.soltas += 1, Passo::Nada => {} }
                self.t += self.passo;
            }
            self
        }
        fn resumo(&self) -> Vec<(i64, u32, Tipo, f32)> { self.p.lista().iter().map(|p| (p.inicio - T, p.segundos, p.tipo, p.maximo)).collect() }
        fn quem(&self, n: usize) -> Vec<(&str, i32)> { self.p.lista()[n].quem.iter().map(|q| (q.0.as_str(), q.1.round() as i32)).collect() }
    }

    #[test]
    fn so_o_que_dura_vira_pico() {
        let mut c = Pc::novo();
        c.roda(100, 84.9, 91.9, &[]).roda(20, 99.0, 50.0, &[]).roda(30, 10.0, 50.0, &[]);
        assert!(c.p.lista().is_empty() && c.p.a_gravar().is_none(), "18 s entre a primeira e a última leitura alta");
        assert_eq!((c.amostras.len(), c.soltas), (2, 1), "mediu, não deu em nada, e devolveu a memória");
        c.roda(22, 85.0, 50.0, &[]);
        assert_eq!(c.resumo(), [(150, 20, Tipo::Cpu, 85.0)]);
        assert!(c.p.a_gravar().is_some() && c.p.a_gravar().is_none(), "confirmou: guarda antes que o PC trave");
        c.roda(10, 5.0, 50.0, &[]);
        assert!(c.p.a_gravar().is_some() && c.p.a_gravar().is_none(), "e outra vez no fim, com a duração certa");
        assert_eq!(c.resumo(), [(150, 20, Tipo::Cpu, 85.0)], "o fim é a última leitura alta");
    }

    #[test]
    fn susto_nao_mede_nada() {
        let mut c = Pc::novo();
        for _ in 0..10 { c.roda(4, 100.0, 50.0, &[]).roda(10, 5.0, 50.0, &[]); }
        assert_eq!((c.amostras.len(), c.soltas, c.p.lista().len()), (0, 0, 0));
    }

    #[test]
    fn respiro_nao_divide_o_pico() {
        let mut c = Pc::novo();
        c.roda(10, 95.0, 0.0, &[]).roda(4, 20.0, 0.0, &[]).roda(20, 97.0, 0.0, &[]).roda(4, 20.0, 0.0, &[]).roda(10, 90.0, 0.0, &[]).roda(20, 5.0, 0.0, &[]);
        assert_eq!(c.resumo(), [(0, 46, Tipo::Cpu, 97.0)]);
        c.roda(30, 95.0, 0.0, &[]).roda(6, 20.0, 0.0, &[]).roda(30, 95.0, 0.0, &[]);
        assert_eq!(c.resumo(), [(104, 28, Tipo::Cpu, 95.0), (68, 28, Tipo::Cpu, 95.0), (0, 46, Tipo::Cpu, 97.0)], "três leituras baixas já são o fim");
    }

    #[test]
    fn com_a_ilha_aberta_o_respiro_tambem_conta_tempo() {
        let mut c = Pc { passo: 1, ..Pc::novo() };
        c.roda(25, 95.0, 0.0, &[]).roda(4, 20.0, 0.0, &[]).roda(10, 95.0, 0.0, &[]);
        assert_eq!(c.resumo(), [(0, 38, Tipo::Cpu, 95.0)], "quatro leituras de um segundo não são três de dois");
        // E num jogo em tela cheia, em que a leitura é a cada 10 s.
        let mut c = Pc { passo: 10, ..Pc::novo() };
        c.roda(60, 95.0, 0.0, &[("Jogo", 70.0, 5.0)]);
        assert_eq!((c.resumo(), c.quem(0)), (vec![(0, 50, Tipo::Cpu, 95.0)], vec![("Jogo", 70)]));
    }

    #[test]
    fn solucos_nao_sao_pico() {
        let mut c = Pc::novo();
        for _ in 0..60 { c.roda(2, 99.0, 0.0, &[]).roda(4, 10.0, 0.0, &[]); }
        assert!(c.p.lista().is_empty(), "um terço do tempo no alto");
        let t = c.t - T;
        c.roda(60, 99.0, 0.0, &[]);
        assert!(c.resumo().len() == 1 && c.resumo()[0].0 >= t - 24, "o pico de verdade não herda os soluços: {:?}", c.resumo());
    }

    #[test]
    fn so_termina_bem_abaixo() {
        let mut c = Pc::novo();
        c.roda(22, 90.0, 0.0, &[]).roda(60, 75.0, 0.0, &[]);
        assert_eq!(c.resumo(), [(0, 80, Tipo::Cpu, 90.0)]);
        c.p.a_gravar();
        c.roda(4, 74.9, 0.0, &[]);
        assert!(c.p.a_gravar().is_none(), "falta uma leitura");
        c.roda(2, 74.9, 0.0, &[]).roda(60, 80.0, 0.0, &[]);
        assert!(c.p.a_gravar().is_some());
        assert_eq!(c.resumo(), [(0, 80, Tipo::Cpu, 90.0)], "80% não abre outro");
    }

    #[test]
    fn sono_nao_e_pico() {
        let mut c = Pc::novo();
        c.roda(40, 95.0, 0.0, &[("X", 90.0, 1.0)]);
        c.t += 3600 * 8;
        assert_eq!(c.p.tique(95.0, 0.0, c.t), Passo::Nada);
        assert!(c.p.a_gravar().is_some());
        assert_eq!(c.resumo(), [(0, 38, Tipo::Cpu, 95.0)]);
        c.t += 2;
        let volta = c.t - T - 2;
        c.roda(26, 95.0, 0.0, &[("Y", 90.0, 1.0)]);
        assert_eq!((c.resumo()[0], c.quem(0), c.quem(1)), ((volta, 26, Tipo::Cpu, 95.0), vec![("Y", 90)], vec![("X", 90)]));
        // Acordou calmo: a medida de antes é devolvida. E o relógio atrasado também é um salto.
        c.t += 600;
        c.roda(2, 5.0, 0.0, &[]);
        assert_eq!(c.soltas, 1);
        c.roda(30, 95.0, 0.0, &[]);
        c.t -= 7200;
        let n = c.amostras.len();
        c.roda(30, 95.0, 0.0, &[("Z", 50.0, 1.0)]);
        assert_eq!((c.p.lista().len(), c.amostras.len() - n), (4, 3), "continua medindo com a hora nova");
    }

    #[test]
    fn um_pico_curto_ja_tem_culpado() {
        let mut c = Pc::novo();
        c.roda(22, 99.0, 50.0, &[("Antivírus", 61.0, 0.4), ("Chrome", 30.4, 3.0), ("Pouco", 5.0, 9.0)]);
        assert_eq!(c.amostras, [4, 14]);
        assert_eq!(c.quem(0), [("Antivírus", 61)], "o segundo não chega à metade");
    }

    #[test]
    fn culpa_e_de_quem_gastou_mais_no_total() {
        let mut c = Pc::novo();
        // 4..14 é da primeira medida que vale; quem pesa por mais tempo passa quem só apareceu forte.
        c.roda(16, 99.0, 0.0, &[("A", 80.0, 0.0), ("B", 15.0, 0.0)]).roda(30, 99.0, 0.0, &[("B", 70.0, 0.0), ("A", 12.0, 0.0)]);
        assert_eq!(c.amostras, [4, 14, 24, 34, 44]);
        assert_eq!(c.quem(0), [("B", 56), ("A", 29)], "(15+70*3)/4 e (80+12*3)/4");
        c.roda(20, 5.0, 0.0, &[]);
        c.p.amostra(&a(&[("Tarde", 99.0, 0.0)]), c.t);
        assert_eq!(c.quem(0)[0].0, "B", "a amostra que chega depois do fim não conta");
    }

    #[test]
    fn sem_culpado_o_pico_fica() {
        let mut c = Pc::novo();
        c.roda(40, 99.0, 0.0, &[("a", 6.0, 0.1), ("b", 5.0, 0.1)]);
        assert!(c.quem(0).is_empty());
        assert_eq!(c.p.lista()[0].detalhe(), "Nenhum programa se destacou");
        let mut p = Picos::default(); // nenhuma amostra respondida
        for i in 0..20 { p.tique(99.0, 0.0, T + i * 2); }
        assert!(p.lista().len() == 1 && p.lista()[0].quem.is_empty());
    }

    #[test]
    fn memoria_culpa_o_maior() {
        let mut c = Pc::novo();
        c.roda(30, 10.0, 93.0, &[("WSL", 1.0, 9.0), ("Chrome", 9.0, 4.4)]).roda(30, 10.0, 96.0, &[("WSL", 1.0, 12.0), ("Chrome", 9.0, 6.1)]).roda(10, 10.0, 81.0, &[]);
        assert_eq!((c.resumo(), c.quem(0)), (vec![(0, 58, Tipo::Memoria, 96.0)], vec![("WSL", 12), ("Chrome", 6)]));
        assert!(c.p.a_gravar().is_some());
    }

    #[test]
    fn pergunta_ao_wsl_uma_vez_por_pico() {
        let v = |n: &str| vec![(n.to_string(), 60.0)];
        let mut c = Pc::novo();
        c.roda(20, 99.0, 50.0, &[("WSL", 64.0, 9.0)]);
        assert_eq!(c.p.quer_dentro(), None, "ainda não se confirmou");
        c.roda(2, 99.0, 50.0, &[("WSL", 64.0, 9.0)]);
        assert_eq!([c.p.quer_dentro(), c.p.quer_dentro()], [Some(Tipo::Cpu), None]);
        c.p.a_gravar();
        c.p.chegou_dentro(Tipo::Cpu, vec![]);
        assert!(c.p.a_gravar().is_none(), "sem resposta nada muda");
        c.p.chegou_dentro(Tipo::Cpu, v("loja"));
        assert_eq!(c.p.lista()[0].detalhe(), "WSL (loja), 64%");
        assert!(c.p.a_gravar().is_some_and(|t| t.contains("\t60.0\t>loja")), "guarda antes que o PC trave");
        c.roda(600, 99.0, 50.0, &[("WSL", 64.0, 9.0)]);
        assert_eq!(c.p.quer_dentro(), None);
        // Outro pico, outra pergunta; a resposta de um alerta, antes de ele se confirmar, já serve.
        c.roda(20, 5.0, 50.0, &[]).roda(16, 99.0, 50.0, &[("WSL", 64.0, 9.0)]);
        c.p.chegou_dentro(Tipo::Cpu, v("painel"));
        c.roda(10, 99.0, 50.0, &[("WSL", 64.0, 9.0)]);
        assert_eq!((c.p.quer_dentro(), c.p.lista()[0].dentro.clone(), c.p.lista()[1].dentro.clone()), (None, v("painel"), v("loja")));
        // Sem ser culpa do WSL, não pergunta.
        c.roda(20, 5.0, 50.0, &[]).roda(60, 99.0, 50.0, &[("Blender", 80.0, 1.0), ("WSL", 15.0, 9.0)]);
        assert_eq!(c.p.quer_dentro(), None);
        c.roda(20, 5.0, 50.0, &[]);
        c.p.chegou_dentro(Tipo::Cpu, v("tarde"));
        assert!(c.p.lista()[0].dentro.is_empty(), "o pico já acabou");
    }

    #[test]
    fn o_cache_acompanha_a_memoria_que_cresce() {
        let mut c = Pc::novo();
        let cache = |c: &mut Pc, gb| c.p.chegou_dentro(Tipo::Memoria, vec![("cache".into(), gb)]);
        c.roda(30, 10.0, 93.0, &[("WSL", 1.0, 9.0)]);
        assert_eq!([c.p.quer_dentro(), c.p.quer_dentro()], [Some(Tipo::Memoria), None]);
        cache(&mut c, 5.0);
        c.roda(30, 10.0, 93.0, &[("WSL", 1.0, 9.9)]);
        assert_eq!(c.p.quer_dentro(), None);
        c.roda(30, 10.0, 93.0, &[("WSL", 1.0, 12.7)]);
        assert_eq!(c.p.quer_dentro(), Some(Tipo::Memoria));
        cache(&mut c, 9.2);
        assert_eq!(c.p.lista()[0].detalhe(), "WSL, 12,7 GB, 9 de cache");
    }

    #[test]
    fn o_cache_e_o_da_hora_do_maximo() {
        let mut c = Pc::novo();
        let cache = |c: &mut Pc, gb| c.p.chegou_dentro(Tipo::Memoria, vec![("cache".into(), gb)]);
        c.roda(30, 10.0, 93.0, &[("WSL", 1.0, 12.7)]);
        assert_eq!(c.p.quer_dentro(), Some(Tipo::Memoria));
        cache(&mut c, 9.2);
        // Liberou o cache, a memória baixou sem o pico acabar, e subiu de novo: o aviso traz o cache de agora.
        c.roda(30, 10.0, 83.0, &[("WSL", 1.0, 5.0)]).roda(20, 10.0, 93.0, &[("WSL", 1.0, 6.0)]);
        cache(&mut c, 1.2);
        assert_eq!(c.p.lista()[0].detalhe(), "WSL, 12,7 GB, 9 de cache");
    }

    #[test]
    fn um_nome_comprido_nao_perde_o_pico() {
        let p = Pico { inicio: T, segundos: 60, tipo: Tipo::Cpu, maximo: 99.0, quem: vec![("WSL".into(), 64.0)], dentro: vec![("ã".repeat(200), 60.0)] };
        let v = Picos::do_texto(&linha(&p), T);
        assert_eq!(v.lista().iter().map(Pico::detalhe).collect::<Vec<_>>(), [p.detalhe()]);
    }

    #[test]
    fn os_dois_ao_mesmo_tempo() {
        let mut c = Pc::novo();
        let (calmo, forte) = ([("Velho", 50.0, 9.0)], [("Novo", 90.0, 1.0)]);
        c.roda(1000, 60.0, 95.0, &calmo);
        let n = c.amostras.len();
        c.roda(40, 99.0, 95.0, &forte);
        assert_eq!(c.amostras[n], 1004, "o processador pede a própria medida, sem esperar a da memória");
        assert_eq!((c.quem(0), c.quem(1)), (vec![("Novo", 90)], vec![("Velho", 9)]), "quem estava antes não leva a culpa");
        c.roda(20, 10.0, 95.0, &calmo);
        assert!(c.p.a_gravar().is_some_and(|t| t.lines().count() == 2) && c.soltas == 0, "a memória continua");
        c.roda(20, 10.0, 50.0, &calmo);
        assert!(c.p.a_gravar().is_some() && c.soltas == 1);
    }

    #[test]
    fn episodio_de_horas_e_um_so_e_mede_pouco() {
        let mut c = Pc::novo();
        c.roda(6 * 3600, 99.0, 0.0, &[("Render", 95.0, 1.0)]);
        assert_eq!((c.resumo(), c.quem(0)), (vec![(0, 21598, Tipo::Cpu, 99.0)], vec![("Render", 95)]));
        assert!(c.amostras.len() < 210, "{}", c.amostras.len());
        c.p.encerra();
        assert_eq!(c.p.a_gravar().map(|t| t.lines().count()), Some(1), "fechar a ilha guarda o que estava aberto");
    }

    #[test]
    fn quarenta_e_sete_dias() {
        let mut c = Pc::novo();
        for _ in 0..50 { c.roda(30, 99.0, 95.0, &[]).roda(30, 5.0, 95.0, &[]); }
        let r = c.resumo();
        assert_eq!((r.len(), r[0], r[39]), (40, (2940, 28, Tipo::Cpu, 99.0), (0, 2998, Tipo::Memoria, 95.0)), "o que ainda acontece não sai");
        assert_eq!(r[38].0, 660);
        c.roda(20, 5.0, 5.0, &[]);
        c.t = T + 2998 + VALIDADE;
        c.p.tique(5.0, 5.0, c.t);
        assert_eq!(c.resumo(), [(0, 2998, Tipo::Memoria, 95.0)]);
        c.p.tique(5.0, 5.0, c.t + 1);
        assert!(c.p.lista().is_empty());
    }

    #[test]
    fn arquivo_vai_e_volta() {
        let mut v = exemplo(T);
        v[0].quem[0].0 = "Nome; com = de\ttudo\n".into();
        let t: String = v.iter().map(linha).collect();
        v[0].quem[0].0 = "Nome; com = de tudo ".into();
        assert_eq!(Picos::do_texto(&t, T).lista(), v);
        assert_eq!(Picos::do_texto(&t.replace('\n', "\r\n"), T).lista(), v);
        assert_eq!(Picos::do_texto(&t.lines().rev().map(|l| format!("{l}\n")).collect::<String>(), T).lista(), v, "fora de ordem");
        assert_eq!(Picos::do_texto(&t, T + VALIDADE - 5000).lista(), &v[..1], "os velhos ficam para trás");
        v[2].quem[0].0 = "Blender".into();
        assert!(!linha(&v[2]).contains("loja"), "sem o WSL na linha, os projetos dele não ficam no disco");
        v[2].quem[0].0 = "WSL".into();

        let d = std::env::temp_dir().join(format!("pc-island-picos-{}", std::process::id()));
        let arq = d.join("sub").join("picos.txt");
        assert_eq!(le_de(&arq), "");
        for _ in 0..2 { grava_em(&arq, &t).unwrap(); }
        assert_eq!((Picos::do_texto(&le_de(&arq), T).lista(), arq.with_extension("tmp").exists()), (&v[..], false));
        std::fs::write(&arq, [b"\xff\xfe\0\0lixo\n".as_slice(), &t.as_bytes()[..t.len() - 9]].concat()).unwrap();
        assert_eq!(Picos::do_texto(&le_de(&arq), T).lista(), &v[..4], "o lixo e a linha cortada ficam de fora");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn o_vencido_sai_do_disco() {
        let mut c = Pc::novo();
        c.roda(30, 99.0, 0.0, &[]).roda(3600, 5.0, 0.0, &[]).roda(30, 99.0, 0.0, &[]).roda(20, 5.0, 0.0, &[]);
        let t = c.p.a_gravar().unwrap();
        assert_eq!(t.lines().count(), 2);
        // Com a ilha ligada: o primeiro vence, e depois o outro.
        c.p.tique(5.0, 5.0, T + 28 + VALIDADE);
        assert!(c.p.a_gravar().is_none(), "ainda vale");
        c.p.tique(5.0, 5.0, T + 29 + VALIDADE);
        assert_eq!(c.p.a_gravar().map(|t| t.lines().count()), Some(1));
        c.p.tique(5.0, 5.0, T + 31 + VALIDADE);
        assert!(c.p.a_gravar().is_none(), "uma gravação só");
        c.p.tique(5.0, 5.0, T + 8000 + VALIDADE);
        assert_eq!(c.p.a_gravar().as_deref(), Some(""));
        // Com o PC desligado.
        assert!(Picos::do_texto(&t, T + 4000).a_gravar().is_none() && Picos::do_texto("", T).a_gravar().is_none(), "nada mudou");
        assert_eq!(Picos::do_texto(&t, T + 1000 + VALIDADE).a_gravar().map(|t| t.lines().count()), Some(1));
        assert_eq!(Picos::do_texto(&t, T + 8000 + VALIDADE).a_gravar().as_deref(), Some(""));
        // Com o relógio atrasado na partida somem só da tela.
        let mut p = Picos::do_texto(&t, T - 2 * 86400);
        assert!(p.lista().is_empty() && p.a_gravar().is_none());
        p.tique(5.0, 5.0, T - 2 * 86400);
        p.tique(5.0, 5.0, T + 4000);
        assert!(p.a_gravar().is_none(), "nem quando a hora é acertada com a ilha aberta");
        // Nem se houver um pico antes de a hora ser acertada.
        let mut p = Picos::do_texto(&t, T - 2 * 86400);
        for i in 0..20 { p.tique(99.0, 5.0, T - 2 * 86400 + i * 2); }
        let com_o_novo = p.a_gravar().unwrap();
        assert_eq!((p.lista().len(), com_o_novo.lines().count()), (1, 3));
        assert_eq!(Picos::do_texto(&com_o_novo, T + 4000).lista().len(), 3);
        p.esquece();
        assert_eq!(p.a_gravar().as_deref(), Some(""), "desligar a lista apaga todos");
        // Um do futuro não segura no disco o que venceu.
        assert_eq!(Picos::do_texto(&format!("{t}{}\t20\tcpu\t99\n", T + 30 * 86400), T + 8000 + VALIDADE).a_gravar().as_deref(), Some(""));
    }

    #[test]
    fn desligar_apaga() {
        let mut c = Pc::novo();
        c.roda(30, 99.0, 0.0, &[("X", 90.0, 1.0)]);
        let d = std::env::temp_dir().join(format!("pc-island-apaga-{}", std::process::id()));
        let arq = d.join("picos.txt");
        guarda_em(&arq, &c.p.a_gravar().unwrap());
        std::fs::write(arq.with_extension("tmp"), "resto").unwrap();
        assert!(arq.exists());
        c.p.esquece();
        let t = c.p.a_gravar().unwrap();
        assert!(c.p.lista().is_empty() && t.is_empty());
        for _ in 0..2 { guarda_em(&arq, &t); }
        assert!(!arq.exists() && !arq.with_extension("tmp").exists());
        c.p.amostra(&a(&[("X", 90.0, 1.0)]), c.t);
        c.p.encerra();
        assert!(c.p.a_gravar().is_none(), "o pico que estava acontecendo não volta");
        c.roda(30, 99.0, 0.0, &[]);
        assert_eq!(c.p.lista().len(), 1, "ligando de novo, começa do zero");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn linha_estragada_e_ignorada() {
        assert!(da_linha("5\t20\tcpu\t99").is_some());
        for r in ["", "x", "5", "5\t20\tcpu", "5\t20\tgpu\t99", "-5\t20\tcpu\t99", "5\t-1\tcpu\t99", "5\t20\tcpu\tNaN", "5\t20\tcpu\t101", "9223372036854775807\t20\tcpu\t99", "5\t20\tcpu\t99\t61", "5\t20\tcpu\t99\t61\t", "5\t20\tcpu\t99\tinf\tX", "5\t20\tcpu\t99\tX\t61"] { assert_eq!(da_linha(r), None, "{r:?}") }
        let muitas: String = (0..100).map(|i| format!("{}\t20\tcpu\t99\n", T - i * 60)).collect();
        assert_eq!(Picos::do_texto(&muitas, T).lista().len(), MAX);
        assert!(Picos::do_texto(&format!("{}\t20\tcpu\t99\n", T + 90_000), T).lista().is_empty(), "do futuro");
    }

    #[test]
    fn frases() {
        let v = exemplo(T);
        assert_eq!(v.iter().map(Pico::titulo).collect::<Vec<_>>(), ["Processador em 99% por 2 min", "Memória em 95% por 21 min", "Processador em 97% por 4 min", "Processador em 92% por 45 s", "Processador em 100% por 1 h 20 min"]);
        assert_eq!([v[0].detalhe(), v[1].detalhe(), v[2].detalhe()], ["Antivírus do Windows, 61%", "WSL, 11,8 GB, 8 de cache; Google Chrome, 6,4 GB", "WSL (loja e painel), 64%"]);
        let mut p = v[2].clone();
        p.quem.push(("Blender".into(), 40.0));
        assert_eq!(p.detalhe(), "WSL (loja), 64%; Blender, 40%", "com outro programa, só o maior projeto");
        (p.dentro, p.quem) = (vec![], vec![("WSL".into(), 64.0)]);
        assert_eq!(p.detalhe(), "WSL, 64%", "sem resposta");
        assert_eq!([(9.1, 12.7), (12.6, 12.7), (0.99, 9.0), (1.4, 1.5), (3.0, 0.5)].map(|(c, t)| cache(c, t)), [Some(9), Some(12), None, Some(1), None], "nunca mais que o total");
        assert_eq!([59, 60, 89, 90, 3599, 7200].map(duracao), ["59 s", "1 min", "1 min", "2 min", "1 h", "2 h"]);
        let h = |ha: i64| hora(T - ha, T, -10800);
        assert_eq!([h(1080), h(37800), h(37801), h(86400), h(2 * 86400), h(6 * 86400), h(7 * 86400)], ["10:12", "0:00", "ontem 23:59", "ontem 10:30", "seg 10:30", "qui 10:30", "há 7 dias, 10:30"]);
    }
}
