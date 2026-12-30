//! Temas e cor de destaque. O desenho usa nomes (fundo, texto, água...), e aqui cada nome vira uma cor.

/// Nomes das cores: valem como cor em qualquer função de desenho e são trocados pela do tema na hora de pintar.
const NOME: u32 = 0xFF00_0000;
pub const FUNDO: u32 = NOME; pub const LINHA: u32 = NOME | 1; pub const AGUA: u32 = NOME | 2; pub const ESPUMA: u32 = NOME | 3; pub const AVISO: u32 = NOME | 4;
pub const ROSA: u32 = NOME | 5; pub const AREIA: u32 = NOME | 6; pub const NEVOA: u32 = NOME | 7; pub const REALCE: u32 = NOME | 8; pub const BORDA: u32 = NOME | 9;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cores(pub [u32; 10]);
impl Cores {
    /// A cor de verdade; um valor que não é nome passa direto.
    pub fn de(&self, c: u32) -> u32 { if c & NOME == NOME { self.0[(c & 15) as usize] } else { c } }
}

pub struct Tema { pub chave: &'static str, pub nome: &'static str, pub cores: Cores }

//                                                      fundo     linha     água      destaque  aviso     mudo      texto     texto 2   realce    borda
pub const TEMAS: [Tema; 8] = [
    Tema { chave: "mare", nome: "Maré", cores: Cores([0x13222d, 0x2a3e4b, 0x1f566b, 0x6cc3da, 0x8c2a60, 0xf283ba, 0xf1e7cf, 0xa3b5bd, 0x1a2d3a, 0x48606e]) },
    Tema { chave: "preto", nome: "Preto", cores: Cores([0x000000, 0x262626, 0x33393f, 0xd6dce1, 0x8f1f3f, 0xff8fa8, 0xf5f5f5, 0xa8a8a8, 0x181818, 0x555555]) },
    Tema { chave: "grafite", nome: "Grafite", cores: Cores([0x1f2226, 0x363b41, 0x454f59, 0xb9c6d2, 0x8c2a45, 0xf58ba6, 0xeceff2, 0xadb5bd, 0x292d32, 0x5c6670]) },
    Tema { chave: "floresta", nome: "Floresta", cores: Cores([0x14231b, 0x2b4035, 0x2a5c45, 0x7fd1a0, 0x8a3a24, 0xf2a07f, 0xeef0dc, 0xa9bcad, 0x1c3026, 0x4a6b58]) },
    Tema { chave: "vinho", nome: "Vinho", cores: Cores([0x26141c, 0x452837, 0x6b2b47, 0xf09ab8, 0x94450f, 0xffb37a, 0xf7e6e4, 0xc9aab4, 0x331c27, 0x74495c]) },
    Tema { chave: "lavanda", nome: "Lavanda", cores: Cores([0x1c1930, 0x332e52, 0x433a7a, 0xb5a6f5, 0x8f2b55, 0xff8fb5, 0xece8fb, 0xb0aad0, 0x26223f, 0x5c5490]) },
    Tema { chave: "claro", nome: "Claro", cores: Cores([0xf4f6f7, 0xd5dde1, 0xb9dce8, 0x1b7f9c, 0xf4b4cb, 0xb3245f, 0x14242e, 0x4f626d, 0xe5ebee, 0xa3b3bb]) },
    Tema { chave: "areia", nome: "Areia", cores: Cores([0xefe4cb, 0xd4c6a5, 0xd2c08e, 0x7a5c1e, 0xf0a98f, 0xa1361a, 0x2f2617, 0x63563d, 0xe5d8b9, 0xb0a07b]) },
];

/// Cores de destaque; a primeira opção é a do próprio tema.
pub const DESTAQUES: [(&str, u32); 7] = [("tema", 0), ("azul", 0x4da3ff), ("verde", 0x4fc38a), ("amarelo", 0xf0b93a), ("laranja", 0xf58a4b), ("rosa", 0xf277a8), ("roxo", 0xa58bf5)];

fn mistura(a: u32, b: u32, t: f32) -> u32 {
    [16, 8, 0].iter().fold(0, |r, s| { let (x, y) = ((a >> s & 255) as f32, (b >> s & 255) as f32); r | (((x + (y - x) * t).round() as u32) << s) })
}
fn luz(c: u32) -> f32 {
    let f = |s: u32| { let v = (c >> s & 255) as f32 / 255.0; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } };
    0.2126 * f(16) + 0.7152 * f(8) + 0.0722 * f(0)
}
/// Contraste entre duas cores, como na norma de acessibilidade da web (de 1 a 21).
pub fn contraste(a: u32, b: u32) -> f32 { let (x, y) = (luz(a), luz(b)); (x.max(y) + 0.05) / (x.min(y) + 0.05) }

/// Junta tema e destaque. A cor escolhida é clareada ou escurecida até ficar legível naquele fundo.
pub fn junta(tema: usize, destaque: usize) -> Cores {
    let mut c = TEMAS.get(tema).unwrap_or(&TEMAS[0]).cores;
    let Some(&(_, cor)) = DESTAQUES.get(destaque).filter(|_| destaque > 0) else { return c };
    let (fundo, texto, texto2) = (c.0[0], c.0[6], c.0[7]);
    c.0[3] = (0..10).map(|i| mistura(cor, texto, i as f32 * 0.1)).find(|e| contraste(*e, fundo) >= 3.5).unwrap_or(texto);
    // Num fundo claro a água precisa de mais cor para aparecer.
    c.0[2] = (1..if luz(fundo) > 0.5 { 14 } else { 10 }).rev().map(|i| mistura(fundo, cor, i as f32 * 0.05)).find(|a| contraste(*a, texto) >= 5.0 && contraste(*a, texto2) >= 3.0).unwrap_or(mistura(fundo, cor, 0.05));
    c
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn tudo_legivel_em_qualquer_combinacao() {
        let mut ruins = Vec::new();
        for (t, tema) in TEMAS.iter().enumerate() { for (d, dest) in DESTAQUES.iter().enumerate() {
            let [fundo, _, agua, espuma, aviso, rosa, areia, nevoa, realce, borda] = junta(t, d).0;
            for (o, a, b, min) in [
                ("texto no fundo", areia, fundo, 7.0), ("texto na água", areia, agua, 4.5), ("texto no aviso", areia, aviso, 4.5), ("texto no realce", areia, realce, 7.0),
                ("texto 2 no fundo", nevoa, fundo, 4.5), ("texto 2 no realce", nevoa, realce, 4.5), ("texto 2 na água", nevoa, agua, 3.0),
                ("destaque no fundo", espuma, fundo, 3.0), ("mudo no fundo", rosa, fundo, 3.0), ("água no fundo", agua, fundo, 1.2), ("borda no fundo", borda, fundo, 1.8),
            ] { let c = contraste(a, b); if c < min { ruins.push(format!("{} + {}: {o} {c:.2} < {min}", tema.nome, dest.0)) } }
        } }
        assert!(ruins.is_empty(), "\n{}", ruins.join("\n"));
    }
    #[test]
    fn nome_vira_cor_e_cor_passa() {
        let c = junta(0, 0);
        assert_eq!((c.de(FUNDO), c.de(BORDA), c.de(0xeef2f4)), (0x13222d, 0x48606e, 0xeef2f4));
        assert!((contraste(0, 0xffffff) - 21.0).abs() < 0.01);
    }
}
