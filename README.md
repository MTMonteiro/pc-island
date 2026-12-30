# PC Island

Uma ilha para Windows, no estilo do notch do iPhone. Ela fica sempre visível na borda da tela, mostra como está o PC
e abre quando você passa o mouse.

É escrita em Rust com as APIs nativas do Windows. Em repouso, usa cerca de 5 MB de memória e 0,3% de um núcleo do
processador, medidos no PC em que foi desenvolvida.

## O que ela faz

**Uso do PC**
- Mostra CPU, memória, placas de vídeo, internet e bateria.
- Lista os apps que mais pesam e permite encerrá-los.
- Liga e para o WSL.
- **Liberar memória** descansa abas paradas e recolhe a memória de programas em segundo plano. Os programas continuam
  abertos, e os que estão à vista não são tocados.

**Som**
- Ajusta o volume de cada app e de cada aba do navegador.
- Troca a saída de som e o microfone.
- Mostra a música que está tocando.
- Avisa quando o microfone ou a câmera estão em uso e silencia o microfone.

**Foco**
- Tem pomodoro, lembrete de pausa e avisos de rotina.

**Do seu jeito**
- Arraste a ilha para qualquer borda. Nas laterais, ela fica na vertical.
- Escolha o que aparece, a transparência, o tamanho, os cantos, um dos 8 temas e a cor de destaque.
- Por padrão, ela não aparece quando você compartilha ou captura a tela.

## Instalar

1. Baixe o [pc-island.exe](https://github.com/MTMonteiro/pc-island/releases/latest/download/pc-island.exe).
2. Coloque o arquivo na pasta em que ele vai ficar. Se mudar de pasta depois, ligue de novo o início automático.
3. Abra. Não há instalador, e ele não pede administrador.

O programa ainda não tem assinatura digital, então o Windows pode mostrar "O Windows protegeu o computador". Para
continuar, clique em **Mais informações** e em **Executar assim mesmo**. Se preferir não confiar em um executável
pronto, [compile você mesmo](#compilar).

Para abrir junto com o PC, clique na engrenagem e ligue **Iniciar com o Windows**.

Precisa do Windows de 64 bits. Até agora, só foi testado no Windows 11.

## Volume por aba

O volume de cada aba e o descanso de abas dependem de uma extensão para Chrome, Edge ou Brave. Ela já vem dentro do
programa, e a ilha mostra o passo a passo em **Som > Instalar extensão**:

1. Abra a página de extensões do navegador.
2. Ligue o **Modo do desenvolvedor**.
3. Clique em **Carregar sem compactação** e cole o caminho que a ilha copia para você.

Depois, recarregue as abas que já estavam abertas. Até agora, a extensão só foi testada no Chrome.

A extensão pede acesso a todos os sites porque ajusta o volume dentro de cada página. Ela só conversa com a ilha, no
próprio PC, e não envia nada para a internet.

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

## Para desenvolver

O [README do app](app/README.md) explica o que cada arquivo faz, como testar e como criar uma tela ou um tema.

| Pasta | Conteúdo |
|---|---|
| `app/` | O programa e a extensão do navegador |
| `bench/` | Comparativo entre Rust e [Blood](https://blood-lang.org/), feito antes de escolher a linguagem |
| `prototipo/` | Primeiro desenho da ilha, em HTML |

## Licença

[MIT](LICENSE). Você pode usar, modificar e distribuir, desde que mantenha o aviso de autoria.
