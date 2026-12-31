# PC Island

Ilha no topo da tela do Windows com o uso do PC, em Rust com as APIs nativas (Win32 e Direct2D por software).

## Usar em outro PC

Basta o `pc-island.exe`, em qualquer pasta: ele não precisa de instalador nem de administrador (Windows 10 ou 11, 64 bits).
O volume por aba depende da extensão; a própria ilha ensina a instalar, em Som > Instalar extensão ou na engrenagem.

## Compilar

Copie esta pasta, com a `.cargo`, para o disco do Windows e rode, no Windows:

    cargo build --release

O executável sai em `target\release\pc-island.exe`. Rode sempre a partir do disco do Windows: se ele estiver
dentro do WSL, parar o WSL pela ilha derruba o acesso ao próprio arquivo.

## Onde está cada coisa

| Arquivo | O que faz |
|---|---|
| `src/main.rs` | Janela, mouse, animação e estados |
| `src/desenho.rs` | Tudo que aparece na tela e as zonas clicáveis |
| `src/leitura.rs` | CPU, memória e GPUs (roda sempre) |
| `src/processos.rs` | Lista de processos (só com a ilha aberta ou num alerta) |
| `src/trabalho.rs` | Encerrar apps e ações do WSL, fora da interface |
| `src/config.rs` | Preferências em `%APPDATA%\pc-island\config.txt` |
| `src/som.rs` | Volume geral, por app e dispositivos padrão, com a tela Som aberta; e o mudo do microfone, sempre, inclusive no fone que chega depois (`%LOCALAPPDATA%\PC Island\calados.txt`) |
| `src/abas.rs` | Volume por aba, ir até uma aba e recarregar a extensão que ficou para trás: ponte entre a extensão do navegador e a ilha |
| `extensao/` | A extensão. Vai embutida no executável, que a grava em `%LOCALAPPDATA%\PC Island\extensao` |
| `src/tema.rs` | Temas e cor de destaque, com teste de contraste em todas as combinações |
| `src/midia.rs` | O que está tocando, pelos controles de mídia do Windows |
| `src/sensores.rs` | Microfone e câmera em uso, internet e bateria |
| `src/atalhos.rs` | Atalhos de teclado globais |
| `src/claude.rs` | Avisos do Claude Code: o lado do gancho (`--claude`), a lista de sessões e a edição do `settings.json` |
| `src/guarda.rs` | As sessões do Claude e o pomodoro em `%LOCALAPPDATA%\PC Island\sessoes.txt`: continuar de onde parou e dizer o que uma queda interrompeu |
| `src/servicos.rs` | Serviços abertos no Windows, no WSL e no Docker: de quem são, como encerrar e quais foram esquecidos |
| `src/limites.rs` | Limites de uso do Claude, de todas as contas: pergunta ao Claude Code (`usage_report`, experimental) e lê o `.claude.json` dele |
| `src/picos.rs` | Picos de processador e memória e quem os causou, com os projetos ou o cache do WSL (a pergunta ao WSL fica em `servicos.rs` e `trabalho.rs`), guardados em `%LOCALAPPDATA%\PC Island\picos.txt` |
| `src/disco.rs` | Espaço livre, tamanho do WSL no disco e a sobra do Docker: medir, perguntar e apagar |
| `src/acordado.rs` | Não deixa o PC dormir enquanto uma sessão do Claude trabalha, nem a tela apagar no prazo pedido na tela Foco |
| `src/brilho.rs` | Brilho dos monitores externos pelo cabo de vídeo (DDC/CI), só com a tela Som aberta. Nunca lê a lista de capacidades do monitor |
| `src/monitor.rs` | Telas ligadas, procurar telas, reiniciar o vídeo e placa de vídeo que falhou |
| `src/jogo.rs` | O programa que está na frente, e se é um jogo |
| `src/atualiza.rs` | Versão nova: busca no GitHub, confere o SHA-256 e troca o executável |
| `src/json.rs` | Leitor de JSON que guarda a posição de cada valor, para editar um arquivo sem reescrevê-lo |
| `src/foco.rs` | Pomodoro e lembretes: só as contas de tempo |
| `src/avisos.rs` | Quanto um aviso fica na tela, e a espera quando não há ninguém no PC |
| `src/posicao.rs` | Lugar da ilha, arrasto e encaixe nas bordas (com testes: `cargo test`) |
| `src/recua.rs` | A pílula que sai da frente: o gesto com Ctrl, a linha fina e o Shift duas vezes que a liga e desliga |
| `src/inicio.rs` | Iniciar com o Windows (chave Run do usuário) |
| `build.rs` | Põe no executável o ícone, o nome e a versão. `src/ilha.ico` vem de `loja/icone.svg`, sem a margem |
| `testes/` | Roteiro de cliques, teste do mouse e medição |

`esconder_na_captura=0` mostra a ilha em compartilhamentos e capturas de tela (o `--fixa` dos testes também).
`abas_descansam_sozinhas=1` descansa as abas quando a memória passa de `limite_alerta`.
`abas_paradas_min` define depois de quantos minutos uma aba parada pode descansar (padrão: 60).
`limite_alerta` no arquivo de preferências define a partir de quantos % a ilha avisa (padrão: 90).

`modo_jogo=1` libera memória quando um jogo abre e segura os avisos enquanto ele está na frente.
`procurar_versoes=0` desliga a consulta diária ao GitHub.
`encolhe_sobre_janela=1` deixa só uma linha fina quando a ilha cobre a janela da frente. `linha_fina=sempre` e
`linha_fina=nunca`, o que o Shift grava, valem por cima disso.

Nos testes, compile com `PC_ISLAND_WSL_TESTE=<programa>` para trocar o `wsl.exe` por um programa inofensivo.
`--fixa` impede a ilha de fechar quando o mouse sai.

Com `PC_ISLAND_SOM_TESTE` a ilha nunca aparece na tela e convive com a de verdade; o `roteiro.ps1 -Classe PCIslandTeste`
clica nela e captura cada tela. `PC_ISLAND_VERSAO_TESTE=0.0.9` finge uma versão velha, para testar a atualização, e
`PC_ISLAND_CLAUDE_TESTE=<pasta>` troca as pastas do Claude Code por cópias. Um `sessoes.txt` ao lado do `config.txt` de teste
dá sessões de exemplo a ela, e só nesse caso ela o regrava.

`PC_ISLAND_SOM_TESTE=<app>` faz a tela Som enxergar só um app e não mexer nos dispositivos. Use sempre que testar com
cliques simulados, para não alterar o som de quem está usando o PC. `cargo test -- --ignored` roda os testes que mudam
o som por um instante e devolvem.

## Volume por aba

A extensão pede acesso a todos os sites porque o volume é ajustado nos vídeos e áudios da própria página. Ela só
conversa com a ilha, por um canal local. Nas páginas de chamada (lista em `content_scripts`) o Web Audio
também é controlado; nos outros sites, som gerado sem `<audio>` ou `<video>` (alguns jogos) só pode ser silenciado.

## Publicar uma versão

1. Mude `version` no `Cargo.toml`.
2. Compile sem o caminho da sua pasta pessoal dentro do executável, no PowerShell:

       cargo build --release --config "target.x86_64-pc-windows-msvc.rustflags=['--remap-path-prefix=$env:USERPROFILE\.cargo=cargo']"

3. Crie a versão `vX.Y.Z` no GitHub com o arquivo `pc-island.exe`. As ilhas abertas avisam em até um dia.

## Acrescentar uma tela

As abas do topo vêm da lista `TELAS`, em `src/main.rs`. Para uma tela nova: crie uma `Vista`, diga a altura dela em
`tam` e desenhe-a em `src/desenho.rs`, e acrescente uma linha na lista. A troca pelo mouse já vem junto.

## Acrescentar um tema

Uma linha em `TEMAS`, em `src/tema.rs`. `cargo test` recusa se algum texto ficar difícil de ler, com qualquer destaque.
