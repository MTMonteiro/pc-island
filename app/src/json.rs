//! JSON só para ler, guardando onde cada valor está no texto: assim dá para mexer num arquivo da pessoa sem reescrever o resto.

#[derive(Debug, PartialEq)]
pub enum Valor { Outro, Texto(String), Lista(Vec<No>), Objeto(Vec<(String, No)>) }
/// Um valor e o trecho do texto que ele ocupa. Num objeto, `chave` é onde começa o nome do campo.
#[derive(Debug, PartialEq)]
pub struct No { pub chave: usize, pub ini: usize, pub fim: usize, pub v: Valor }

impl No {
    pub fn campo(&self, k: &str) -> Option<&No> { if let Valor::Objeto(v) = &self.v { v.iter().find(|c| c.0 == k).map(|c| &c.1) } else { None } }
    pub fn texto(&self) -> Option<&str> { if let Valor::Texto(s) = &self.v { Some(s) } else { None } }
    pub fn lista(&self) -> &[No] { if let Valor::Lista(v) = &self.v { v } else { &[] } }
    /// O texto de um campo, ou vazio.
    pub fn diz(&self, k: &str) -> &str { self.campo(k).and_then(No::texto).unwrap_or("") }
}

/// Lê o texto inteiro. `None` se houver qualquer coisa fora do padrão, até comentários ou vírgulas sobrando.
pub fn le(s: &str) -> Option<No> {
    let mut l = Leitor { b: s.as_bytes(), s, i: if s.starts_with('\u{FEFF}') { 3 } else { 0 } };
    let n = l.valor(0)?;
    l.pula();
    (l.i == s.len()).then_some(n)
}

struct Leitor<'a> { b: &'a [u8], s: &'a str, i: usize }
impl Leitor<'_> {
    fn pula(&mut self) { while self.b.get(self.i).is_some_and(|c| b" \t\r\n".contains(c)) { self.i += 1 } }
    fn come(&mut self, c: u8) -> bool { let e = self.b.get(self.i) == Some(&c); self.i += e as usize; e }

    fn valor(&mut self, fundo: usize) -> Option<No> {
        if fundo > 100 { return None }
        self.pula();
        let ini = self.i;
        let v = match *self.b.get(ini)? {
            b'{' => {
                self.i += 1;
                let mut v = Vec::new();
                self.pula();
                if !self.come(b'}') { loop {
                    self.pula();
                    let chave = self.i;
                    let k = self.string()?;
                    self.pula();
                    if !self.come(b':') { return None }
                    let mut n = self.valor(fundo + 1)?;
                    n.chave = chave;
                    v.push((k, n));
                    self.pula();
                    if self.come(b'}') { break }
                    if !self.come(b',') { return None }
                } }
                Valor::Objeto(v)
            }
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                self.pula();
                if !self.come(b']') { loop {
                    v.push(self.valor(fundo + 1)?);
                    self.pula();
                    if self.come(b']') { break }
                    if !self.come(b',') { return None }
                } }
                Valor::Lista(v)
            }
            b'"' => Valor::Texto(self.string()?),
            _ => {
                while self.b.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || b"+-.".contains(c)) { self.i += 1 }
                let t = &self.s[ini..self.i];
                if !matches!(t, "true" | "false" | "null") && (t.parse::<f64>().is_err() || !t.starts_with(|c: char| c == '-' || c.is_ascii_digit())) { return None }
                Valor::Outro
            }
        };
        Some(No { chave: ini, ini, fim: self.i, v })
    }

    fn string(&mut self) -> Option<String> {
        if !self.come(b'"') { return None }
        let mut r = String::new();
        loop {
            let ini = self.i;
            while !matches!(self.b.get(self.i)?, b'"' | b'\\' | 0..=31) { self.i += 1 }
            r.push_str(&self.s[ini..self.i]);
            if self.come(b'"') { return Some(r) }
            if !self.come(b'\\') { return None }
            let c = *self.b.get(self.i)?;
            self.i += 1;
            r.push(match c {
                b'n' => '\n', b't' => '\t', b'r' => '\r', b'b' => '\u{8}', b'f' => '\u{c}', b'"' | b'\\' | b'/' => c as char,
                b'u' => {
                    let a = self.hexa()?;
                    // Emojis vêm em dois pedaços; um pedaço solto vira o sinal de "não sei".
                    if (0xD800..0xDC00).contains(&a) && self.b[self.i..].starts_with(b"\\u") {
                        let volta = self.i;
                        self.i += 2;
                        let b = self.hexa()?;
                        if (0xDC00..0xE000).contains(&b) { char::from_u32(0x10000 + ((a - 0xD800) << 10) + (b - 0xDC00))? } else { self.i = volta; '\u{FFFD}' }
                    } else { char::from_u32(a).unwrap_or('\u{FFFD}') }
                }
                _ => return None,
            });
        }
    }
    fn hexa(&mut self) -> Option<u32> { let t = self.s.get(self.i..self.i + 4)?; self.i += 4; if t.bytes().all(|c| c.is_ascii_hexdigit()) { u32::from_str_radix(t, 16).ok() } else { None } }
}

/// Um texto como valor JSON, com as aspas.
pub fn aspas(s: &str) -> String {
    let mut r = String::from("\"");
    for c in s.chars() { match c { '"' => r += "\\\"", '\\' => r += "\\\\", '\n' => r += "\\n", c if (c as u32) < 32 => r += &format!("\\u{:04x}", c as u32), c => r.push(c) } }
    r + "\""
}

#[cfg(test)]
mod testes {
    use super::*;
    #[test]
    fn le_o_que_e_json_e_recusa_o_resto() {
        let s = "\u{FEFF} {\"a\": [1, -2.5e3, true, null], \"b\": {\"c\": \"x\\n\\u00e9 \\ud83c\\udfb5 \\\\ \\\"\"}, \"d\":\"\"}\n";
        let n = le(s).unwrap();
        assert_eq!(n.campo("b").unwrap().diz("c"), "x\né 🎵 \\ \"");
        assert_eq!(n.campo("a").unwrap().lista().len(), 4);
        let b = n.campo("b").unwrap();
        assert!(s[b.ini..b.fim].starts_with("{\"c\"") && s[b.fim..].starts_with(", \"d\"") && s[b.chave..].starts_with("\"b\""));
        assert_eq!(le("\"\\ud83c x\"").unwrap().texto(), Some("\u{FFFD} x"));
        for ruim in ["", "{", "{\"a\":1,}", "[1 2]", "{a:1}", "// oi\n{}", "{} {}", "\"a\nb\"", "\"\\x\"", "nada", "[1,]", "inf", "\"\\u00\"", "\"\\u00é\""] { assert_eq!(le(ruim), None, "{ruim}") }
        assert_eq!(le(&"[".repeat(5000)), None);
        for t in ["C:\\a b\\\"x\".exe", "linha\nção\u{1}"] { assert_eq!(le(&aspas(t)).unwrap().texto(), Some(t)) }
    }
}
