# Publicar a extensão na Chrome Web Store

Rode `python3 loja/monta.py` para gerar o pacote `loja/pc-island-extensao-<versão>.zip`.

## Passos

1. Entre no [painel do desenvolvedor](https://chrome.google.com/webstore/devconsole) com a sua conta do Google, com a
   verificação em duas etapas ligada. Aceite o contrato e pague a taxa única de registro (era de US$ 5).
2. Preencha o nome de editor e confirme o e-mail de contato. Declare se você é comerciante ("trader"); um projeto
   gratuito e pessoal normalmente não é.
3. Clique em **Novo item**, envie o zip e copie os textos abaixo. **Ainda não envie para análise.**
4. Copie o **ID do item** e acrescente-o em `allowed_origins`, em `app/src/abas.rs`. Sem isso, o navegador não deixa a
   versão da loja falar com a ilha. Publique uma versão da ilha com essa mudança.
5. Envie para análise. Costuma levar alguns dias, e pode passar de uma semana porque a extensão acessa todos os sites.

## Textos

**Nome:** PC Island: volume por aba

**Resumo:** Mostra as abas com som na PC Island e ajusta o volume de cada uma. Não envia nada para a internet.

**Descrição:**

> Dá um volume para cada aba do navegador e descansa as abas paradas, tudo pela PC Island.
>
> A PC Island é um programa gratuito para Windows que fica na borda da tela. Esta extensão liga o navegador a ela:
>
> - veja as abas que estão tocando som e as reuniões abertas;
> - abaixe a música sem mexer no volume da reunião;
> - silencie uma aba sem precisar achá-la;
> - descanse abas paradas quando a memória encher. Abas com texto digitado, fixadas ou com som ficam como estão.
>
> Precisa do programa PC Island instalado. Sozinha, a extensão não faz nada.
> Baixe em https://github.com/MTMonteiro/pc-island
>
> Nada sai do seu computador, e o código é aberto.

**Categoria:** Ferramentas. **Idioma:** Português (Brasil).

**Imagens:** ícone `icones/128.png` e captura `tela-1.png`.

## Privacidade

**Finalidade única:** mostrar e controlar as abas do navegador (volume e descanso) pelo programa PC Island, instalado no
mesmo computador.

| Permissão | Justificativa |
|---|---|
| `tabs` | Ler título, endereço e estado de som das abas, para listar as que tocam som ou estão numa reunião, e descansar as paradas |
| `scripting` | Ajustar o volume dos vídeos e áudios dentro da página, e conferir se há texto digitado antes de descansar a aba |
| `storage` | Lembrar o volume de cada aba enquanto o navegador está aberto |
| `nativeMessaging` | Conversar com o programa PC Island, no mesmo computador |
| Acesso a todos os sites | O som pode vir de qualquer site, e o volume só pode ser ajustado dentro da própria página |

**Código remoto:** não. Tudo vem no pacote.

**Dados:** marque **Histórico da Web** (endereço e título das abas) e **Conteúdo do site** (o que a página toca, e se há
texto digitado). Marque também as três declarações: não vender, não usar para outra finalidade e não usar para crédito.

**Política de privacidade:** https://github.com/MTMonteiro/pc-island/blob/main/PRIVACIDADE.md
