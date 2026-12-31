//! Ícone, nome e versão dentro do executável: é o que o Windows mostra na pasta, no Gerenciador de Tarefas e no registro
//! de erros. A versão vem do `Cargo.toml`. O ícone foi gerado de `loja/icone.svg`, sem a margem que a loja pede.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/ilha.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") { return }
    let mut r = winresource::WindowsResource::new();
    r.set_icon("src/ilha.ico").set("ProductName", "PC Island").set("FileDescription", "PC Island").set("LegalCopyright", "MIT");
    // Quem compila em casa pode não ter o rc.exe, que vem no SDK do Windows: a ilha funciona igual sem isto.
    if let Err(e) = r.compile() { println!("cargo:warning=Compilado sem ícone e sem versão no arquivo: falta o rc.exe do SDK do Windows ({e})") }
}
