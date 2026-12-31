# Privacidade

A PC Island e a extensão dela não coletam, vendem nem enviam seus dados a ninguém. Não há conta, anúncio nem
estatística de uso.

## A extensão do navegador

**O que ela lê:** o título, o endereço, o estado de som e a hora do último uso das abas abertas. O endereço serve para
reconhecer chamadas, como as do Meet e do Zoom.

**Campos digitados:** antes de descansar uma aba, ela confere dentro da página se há algo digitado e ainda não enviado,
para você não perder o texto. O que sai dessa conferência é só "sim" ou "não". O conteúdo não é guardado nem enviado,
nem para a ilha.

**Páginas que ficam como estão:** da versão 1.6 da extensão em diante, antes de descansar uma aba, ela também confere se a
página pediria confirmação para sair, como no meio de um envio, e se o site pode mandar notificações. Se for o caso, a aba
não descansa. Dessa conferência também só sai "sim" ou "não".

**Para que:** mostrar essas abas na ilha, ajustar o volume de cada uma e descansar as que você não está usando.

**Para onde vai:** os títulos, o som e a quantidade de abas paradas vão só para o programa PC Island, no seu próprio
computador, pela comunicação que o navegador oferece entre extensões e programas instalados. Nas versões da extensão até a
1.5.1, quando você muda um volume, vai também um resumo técnico de como a página toca o som, com o domínio do site, para
achar defeitos; da 1.6 em diante, isso não existe mais. Nada passa pela internet.

**O que fica guardado:** o volume escolhido para cada aba e quais abas de conversa já tocaram som, no próprio navegador,
enquanto ele estiver aberto.

A permissão para acessar todos os sites existe porque o volume é ajustado dentro de cada página, nos vídeos e áudios
dela, e porque as conferências acima acontecem na própria página. A extensão não lê o histórico de navegação.

O uso das informações recebidas das APIs do Chrome segue a
[Política de Dados do Usuário da Chrome Web Store](https://developer.chrome.com/docs/webstore/program-policies/user-data-faq),
inclusive os requisitos de uso limitado.

## O programa

- **Uso do PC, som, microfone e câmera:** o programa vê quais apps usam cada coisa, mas não grava áudio nem imagem. Quando
  você silencia o microfone pela ilha, ela guarda quais aparelhos calou e quais você deixou abertos, para saber religar
  depois. A lista fica em `%LOCALAPPDATA%\PC Island\calados.txt`.
- **Programa em uso e música:** a ilha vê qual programa está na frente, para reconhecer um jogo, e o nome da música que está
  tocando. Com os avisos do Claude Code ligados, lê também o título da janela do app do Claude, para saber qual conversa
  você está vendo. Nada disso é guardado.
- **Claude Code:** se você ligar os avisos, a ilha recebe das sessões o nome do projeto, o título e o começo da última
  resposta. Do seu pedido, ela só confere como ele começa, para saber se foi você que escreveu. Tudo isso fica só na memória
  e some quando a ilha fecha.
- **Limites do Claude:** se você ligar, a ilha pergunta ao Claude Code quanto do limite foi usado e lê, no arquivo
  `.claude.json`, o e-mail da conta, para mostrar de quem é. Quem consulta a Anthropic é o próprio Claude Code. A ilha não
  abre o arquivo de senhas dele. Nas preferências fica só um código curto por conta, para elas não trocarem de nome.
- **Serviços abertos:** se você ligar, a ilha lê quais programas esperam conexões e a linha de comando deles, só para dar
  um nome a cada um. A linha de comando não aparece na tela nem é guardada. No WSL, a leitura é feita como root, para ver
  também o que não é seu: ela passa pela linha de comando de todos os programas que rodam lá, e não só dos que esperam
  conexões, e confere no ambiente de cada serviço se foi o Claude que o abriu. Do ambiente sai só um "sim" ou "não".
- **Root no WSL:** além dessa leitura, a ilha usa root para liberar o cache do Linux e para encerrar um serviço, e só nessas
  horas. Um programa seu no Windows já pode fazer isso sem senha.
- **Internet:** a única conexão é com o GitHub, uma vez por dia, para saber se há versão nova. O GitHub recebe o que
  qualquer site recebe, como o seu endereço IP. Dá para desligar na engrenagem.
- **Picos:** a ilha guarda por 7 dias a hora em que o processador ou a memória chegou ao limite e o nome dos programas que
  mais pesaram, em `%LOCALAPPDATA%\PC Island\picos.txt`. Dá para desligar na engrenagem, e desligar apaga a lista.
- **Placa de vídeo:** o Windows avisa a ilha quando tira um aparelho que falhou, e ela descarta o aviso se não for uma
  placa de vídeo. O resto do registro de eventos ela não lê.
- **Preferências:** ficam em `%APPDATA%\pc-island\config.txt`.

## Dúvidas

Abra uma [issue no GitHub](https://github.com/MTMonteiro/pc-island/issues).
