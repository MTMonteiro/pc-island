# PC Island

Uma ilha para Windows, no estilo do notch do iPhone. Ela fica sempre visível na borda da tela, mostra como está o PC
e abre quando você passa o mouse.

<img src="imagens/som.png" width="366" alt="Tela de som da ilha, com o volume de cada aba do navegador">

É escrita em Rust com as APIs nativas do Windows. Em repouso, usa de 5 a 12 MB de memória e até 0,4% de um núcleo do
processador, medidos com o Gerenciador de Tarefas no PC em que foi desenvolvida.

## O que ela faz

**Uso do PC**
- Mostra CPU, memória, placas de vídeo, internet e bateria.
- Lista os apps que mais pesam e permite encerrá-los.
- Liga e para o WSL.
- **Ver picos** lembra o que deixou o PC lento nos últimos 7 dias, e quem foi o culpado.
- Avisa na hora em que uma placa de vídeo falha, a tempo de você salvar tudo, e ajuda quando um monitor fica sem imagem.
- **Liberar memória** descansa abas paradas e recolhe a memória de programas em segundo plano. Os programas continuam
  abertos, e os que estão à vista não são tocados.

<img src="imagens/picos.png" width="366" alt="Tela de uso da ilha, com a lista do que deixou o PC lento">

**Som**
- Ajusta o volume de cada app e de cada aba do navegador.
- Troca a saída de som e o microfone.
- Mostra a música que está tocando.
- Avisa quando o microfone ou a câmera estão em uso e silencia o microfone. Um fone ligado depois disso também fica mudo.

**Foco**
- Tem pomodoro, lembrete de pausa e avisos de rotina.
- **Modo jogo:** quando um jogo abre, libera memória e segura os avisos até você sair dele. Passam só o que você pedir por
  atalho, o aviso de placa de vídeo falhando, o de um microfone novo que também ficou mudo e, se o jogo não cobrir a tela em
  que a ilha está, o de memória cheia.

**Claude Code**
- Avisa quando uma sessão termina, para com erro ou espera uma resposta sua. Um clique leva até ela.
- Funciona com sessões do app do Claude, do terminal e do VS Code, no Windows e no WSL.
- Mostra quanto do limite da sessão e da semana já foi usado, e quando renova. Avisa em 80%, em 95% e quando renova.
- Não deixa o PC dormir enquanto uma sessão trabalha, por até 3 horas sem notícia dela. Na bateria, o Windows ainda pode
  suspender, e com 15% ou menos a ilha deixa.

<img src="imagens/claude.png" width="366" alt="Lista de sessões do Claude Code na ilha">

**Serviços abertos, para quem programa**
- Mostra os servidores e bancos que estão rodando no Windows, no WSL e no Docker, com a porta, o projeto e há quanto tempo.
- Diz quais foram abertos pelo Claude, e avisa quando um deles fica três horas sem uso.
- Abre no navegador ou encerra com um clique.
- Tem busca por nome, porta ou tipo.

<img src="imagens/servicos.png" width="366" alt="Lista de serviços abertos na ilha, com botões para abrir e encerrar">

**Do seu jeito**
- Arraste a ilha para qualquer borda. Nas laterais, ela fica na vertical.
- Escolha o que aparece, a transparência, o tamanho, os cantos, um dos 8 temas e a cor de destaque.
- Por padrão, ela não aparece quando você compartilha ou captura a tela.

<img src="imagens/aparencia.png" width="366" alt="Tela de aparência, com os temas e as cores">

## Instalar

1. Baixe o [pc-island.exe](https://github.com/MTMonteiro/pc-island/releases/latest/download/pc-island.exe).
2. Coloque o arquivo na pasta em que ele vai ficar. Se mudar de pasta depois, ligue de novo o início automático.
3. Abra. Não há instalador, e ele não pede administrador.

O programa ainda não tem assinatura digital, então o Windows pode mostrar "O Windows protegeu o computador". Para
continuar, clique em **Mais informações** e em **Executar assim mesmo**. Se preferir não confiar em um executável
pronto, [compile você mesmo](#compilar).

Para abrir junto com o PC, clique na engrenagem e ligue **Iniciar com o Windows**.

Precisa do Windows de 64 bits. Até agora, só foi testado no Windows 11.

Quando sai uma versão nova, a ilha avisa e se atualiza com um clique.

## Volume por aba

O volume de cada aba e o descanso de abas dependem de uma extensão para Chrome, Edge ou Brave. Ela já vem dentro do
programa, e a ilha mostra o passo a passo em **Som > Instalar extensão**:

1. Abra a página de extensões do navegador.
2. Ligue o **Modo do desenvolvedor**.
3. Clique em **Carregar sem compactação** e cole o caminho que a ilha copia para você.

Depois, recarregue as abas que já estavam abertas. Até agora, a extensão só foi testada no Chrome.

Quando uma versão nova da ilha trouxer uma extensão nova, clique em recarregar nessa mesma página. A tela **Som** lembra
disso enquanto a antiga estiver em uso.

A extensão pede acesso a todos os sites porque ajusta o volume dentro de cada página. Ela só conversa com a ilha, no
próprio PC, e não envia nada para a internet.

## Avisos do Claude Code

Clique na engrenagem, abra **Programar** e marque **Avisos do Claude Code**. A ilha acrescenta ganchos ao `settings.json` do Claude Code, no
Windows e no WSL, sem mexer no que já está lá, e guarda uma cópia do arquivo anterior em `settings.json.antes-da-ilha`.
Desmarcar tira os ganchos. Para incluir o WSL, ele precisa estar ligado na hora de marcar.

Sessões que já estavam abertas costumam pegar a mudança sozinhas; se alguma não avisar, abra de novo.

## Limites de uso do Claude

Clique na engrenagem, abra **Programar** e marque **Limites de uso do Claude**. Para ver também na ilha fechada, ao lado de CPU e memória,
marque **Limites do Claude** na aba **Mostrar**.

<img src="imagens/limites.png" width="366" alt="Limites de duas contas do Claude na ilha">

A ilha pergunta os números ao Claude Code, com `/usage`, de tempos em tempos. Isso não gasta nada do seu limite. Cada
conta conectada nele aparece separada: a do Windows, a do WSL e as de outros perfis do WSL, em pastas como
`~/.claude-trabalho`. Se uma delas perder o login, o botão **Entrar** abre o login do próprio Claude Code. Para acrescentar uma conta num perfil novo:

```bash
CLAUDE_CONFIG_DIR=~/.claude-trabalho claude auth login
```

O app do Claude tem um login só dele. Para ver os limites daquela conta, entre com ela no Claude Code também.

## Serviços abertos

Clique na engrenagem, abra **Programar** e marque **Serviços abertos no Windows e no WSL**. A ilha separa o que é seu do que é do Windows, de
apps instalados e de ferramentas como editores. **Mostrar todos** exibe o resto, que também dá para encerrar: a
confirmação avisa o que acontece. O que é do próprio Windows, ou exige administrador, aparece sem esse botão.

Só entram programas que esperam conexões em alguma porta. Um processo sem porta, como um `watch` de testes, não aparece.
A ilha nunca liga o WSL para procurar.

## PC lento e monitor sem imagem

Em **Uso**, o botão **Ver picos** troca a lista de apps pelo que levou o processador ou a memória ao limite por mais de 20
segundos. A ilha grava isso num arquivo só no seu PC; dá para desligar em **Lembrar o que deixou o PC lento**, e desligar
apaga a lista.

Na engrenagem, a linha **Monitor sem imagem** tem dois botões. **Procurar telas** faz o Windows conferir as saídas de vídeo
e acender o que estiver ligado. **Reiniciar o vídeo** usa o atalho Win+Ctrl+Shift+B do Windows.

Nenhum dos dois resolve uma placa de vídeo que falhou, como pode acontecer com uma placa externa ligada com o PC em uso.
Nesse caso a ilha avisa na primeira falha. Salve tudo e reinicie o PC com a placa ligada, sem tirar e recolocar o cabo:
mexer nele nessa hora pode travar o Windows. Enquanto a placa estiver assim, **Reiniciar o vídeo** some e **Procurar
telas** só avisa, pelo mesmo motivo.

## Atalhos

| Atalho | O que faz |
|---|---|
| `Ctrl+Alt+F9` | Abre e fecha a ilha |
| `Ctrl+Alt+F10` | Silencia o microfone |
| `Ctrl+Alt+F11` | Libera memória |

Dá para trocar os três na engrenagem.

## Compilar

Você precisa do [Git](https://git-scm.com/downloads/win) e do [Rust](https://rustup.rs), que na instalação também pede
as ferramentas de C++ do Visual Studio. No PowerShell, em uma pasta do disco do Windows (não dentro do WSL):

```powershell
git clone https://github.com/MTMonteiro/pc-island.git
cd pc-island\app
cargo build --release
```

O programa fica em `target\release\pc-island.exe`.

## Privacidade

Nada do que a ilha vê sai do seu PC. A única conexão é com o GitHub, uma vez por dia, para saber se há versão nova, e dá
para desligar. Os detalhes estão em [PRIVACIDADE.md](PRIVACIDADE.md).

## Para desenvolver

O [README do app](app/README.md) explica o que cada arquivo faz, como testar e como criar uma tela ou um tema.

| Pasta | Conteúdo |
|---|---|
| `app/` | O programa e a extensão do navegador |
| `bench/` | Comparativo entre Rust e [Blood](https://blood-lang.org/), feito antes de escolher a linguagem |
| `imagens/` | Capturas usadas neste README |
| `prototipo/` | Primeiro desenho da ilha, em HTML |

## Licença

[MIT](LICENSE). Você pode usar, modificar e distribuir, desde que mantenha o aviso de autoria.
