// Conversa só com o programa PC Island deste computador. Cada mensagem é um texto:
// daqui para lá, a lista de abas; de lá para cá, "v <aba> <0-100>", "m <aba> <0|1>" ou "lista".
// Para descansar abas: "conta <min>" recebe "paradas\n<quantas>\n<abertas>"; "descansa <min>" recebe
// "descanso\n<quantas dormiram>" e depois um "paradas" novo.
// "a <aba>" mostra a aba; "recarrega" troca esta extensão pela que a ilha acabou de gravar no disco.
// A instalada à mão. A da loja tem outro ID e se atualiza sozinha; o campo "key" não serve para saber, porque o Chrome
// também o põe na da loja.
const A_MAO = 'fdihpdmdogjbgmdajkdeioamjbclidbg';
let porta = null, espera = null, tentativa = null;

const guardados = async () => (await chrome.storage.session.get('v')).v ?? {};
const guarda = v => chrome.storage.session.set({ v });

// Reuniões ficam na lista enquanto a aba existir, mesmo com todos calados.
const REUNIAO = [
  /^https:\/\/meet\.google\.com\/[a-z]{3,4}-[a-z]{4}-[a-z]{3,4}/,
  /^https:\/\/([\w-]+\.)*zoom\.us\/(wc|j|s)\//,
  /^https:\/\/([\w-]+\.)*(webex\.com|whereby\.com|meet\.jit\.si)\/.+/,
];
// Estes passam o dia abertos sem ligação nenhuma: só ficam depois que tocarem algo pela primeira vez.
const CONVERSA = /^https:\/\/(teams\.(microsoft|live|cloud\.microsoft)(\.com)?|discord\.com|web\.whatsapp\.com|app\.slack\.com|app\.gather\.town)\//;
const ehReuniao = t => REUNIAO.some(r => r.test(t.url ?? ''));

function marca() {
  const m = (navigator.userAgentData?.brands ?? []).map(b => b.brand).filter(b => !/not|chromium/i.test(b));
  return m[0] ?? 'Chromium';
}

// A versão 1.1 forçava o volume a cada play. Desliga o que ela deixou nas páginas já abertas.
function desligaAntiga() { if (window.__pcIsland) window.__pcIsland.v = NaN; }

// injectImmediately: sem isso o Chrome espera todos os quadros da página carregarem, e basta um que nunca termine
// para a ordem nunca chegar.
const roda = (id, func, args = [], world = 'MAIN') =>
  chrome.scripting.executeScript({ target: { tabId: id, allFrames: true }, func, args, world, injectImmediately: true }).catch(() => null);

async function aplica(id, pct) {
  const arquivo = chrome.scripting.executeScript({ target: { tabId: id, allFrames: true }, files: ['pagina.js'], world: 'MAIN', injectImmediately: true }).catch(() => null);
  const muda = () => roda(id, f => window[Symbol.for('pc-island')]?.muda?.(f), [pct / 100]);
  muda(); // nas páginas de chamada o controle já está lá
  await arquivo;
  await muda();
}

// Descansar abas: o Chrome tira a página da memória e a recarrega quando a pessoa volta. O que estava digitado se perde,
// por isso cada página é olhada por dentro antes.
const acordada = t => !t.discarded && t.status !== 'unloaded';
// Sem lastAccessed (Chrome antigo) a conta dá NaN e nenhuma aba serve.
const parada = (t, v, min) => acordada(t) && t.status === 'complete' && t.autoDiscardable !== false
  && !t.active && !t.pinned && !t.audible && !t.mutedInfo?.muted && (v[t.id] ?? 100) === 100
  && /^https?:/.test(t.url ?? '') && !ehReuniao(t) && !CONVERSA.test(t.url)
  && Date.now() - t.lastAccessed > min * 60000;

// Roda dentro da página, no mundo isolado: o site não vê nem atrapalha. Na dúvida, diz que tem algo digitado.
function digitada() {
  // O leitor de PDF não deixa ver se há um formulário preenchido.
  if (document.contentType === 'application/pdf') return true;
  // E-mail e agenda param de avisar quando a página sai da memória. O próprio Chrome também poupa estas.
  if (window === top && globalThis.Notification?.permission === 'granted') return true;
  const casa = (e, s) => { try { return e.matches(s); } catch { return false; } }; // seletor que o Chrome antigo não conhece
  // O valor de fábrica que o navegador daria ao campo: uma barra sem valor, por exemplo, começa no meio.
  // O tipo vai por último, para o meio sair já dos limites certos.
  const fabrica = e => {
    const n = document.createElement('input');
    for (const a of ['min', 'max', 'step', 'value', 'type']) if (e.hasAttribute(a)) n.setAttribute(a, e.getAttribute(a));
    return n.value;
  };
  const mexido = (e, foco) => {
    // O React iguala defaultValue ao que se digita; só o próprio navegador ainda sabe que a pessoa passou por ali.
    const tocado = casa(e, ':user-valid, :user-invalid');
    if (e instanceof HTMLSelectElement) {
      const o = [...e.options];
      if (tocado || e.multiple) return tocado || o.some(x => x.selected !== x.defaultSelected);
      const marcada = o.findLastIndex(x => x.defaultSelected);
      return e.selectedIndex !== (marcada >= 0 || e.size > 1 ? marcada : o.findIndex(x => !x.disabled && !x.parentNode.disabled));
    }
    if (e.type === 'checkbox' || e.type === 'radio') return tocado || e.checked !== e.defaultChecked;
    if (/^(hidden|submit|reset|button|image)$/.test(e.type)) return false;
    return (e.value !== e.defaultValue && (e instanceof HTMLTextAreaElement || e.value !== fabrica(e))) || (e.value !== '' && (tocado || foco));
  };
  const olha = raiz => {
    for (const e of raiz.querySelectorAll('*')) {
      if (!(e instanceof HTMLElement)) continue;
      const foco = raiz.activeElement === e;
      if (e instanceof HTMLInputElement || e instanceof HTMLTextAreaElement || e instanceof HTMLSelectElement) { if (mexido(e, foco)) return true; }
      // Não há como saber se o texto de uma área editável veio pronto: com foco ou com algo dentro, fica.
      else if (e.isContentEditable && (foco || e.textContent.trim() || e.localName === 'img')) return true;
      const dentro = chrome.dom?.openOrClosedShadowRoot(e);
      if (dentro && olha(dentro)) return true;
    }
    return false;
  };
  return document.designMode === 'on' || olha(document); // designMode: página inteira editável, dos editores antigos
}

// A página perguntaria "quer mesmo sair?" É o que fazem as que têm um envio no meio, um desenho ou um texto por salvar.
// O descarte pedido por extensão pula essa pergunta, então ela é feita aqui, com um evento igual ao do navegador.
// Só vem depois que nada digitado apareceu: há páginas que se desmontam ao receber este aviso.
// Um envio em página que não pergunta nada continua sem proteção: daqui não dá para saber que ele existe.
function perguntaria() {
  const e = document.createEvent('BeforeUnloadEvent');
  e.initEvent('beforeunload', false, true);
  window.dispatchEvent(e);
  return e.defaultPrevented || !!e.returnValue;
}

// Só vale o "não" de todos os quadros, e a tempo. Na dúvida, a aba fica acordada.
async function nenhum(id, func) {
  const r = await Promise.race([roda(id, func, [], 'ISOLATED'), new Promise(f => setTimeout(f, 2000))]);
  return !!r?.some(q => q.frameId === 0) && r.every(q => q.result === false);
}

// As que perguntariam ao sair, pela hora do último uso. Há páginas que se desmontam a cada aviso de saída: ele só se repete
// se a pessoa voltar à aba, ou depois de uma hora, quando um envio já pode ter acabado.
const perguntou = new Map();
const serve = (t, v, min) => parada(t, v, min) && perguntou.get(t.id) !== t.lastAccessed;

// Conta sem abrir as páginas, para ser barato: é o máximo que pode dormir. As que têm algo digitado só aparecem na hora.
async function conta(min) {
  const v = await guardados(), todas = await chrome.tabs.query({});
  porta?.postMessage(['paradas', todas.filter(t => serve(t, v, min)).length, todas.filter(acordada).length].join('\n'));
}

async function descansa(min) {
  const v = await guardados();
  const fila = (await chrome.tabs.query({})).filter(t => serve(t, v, min));
  let n = 0;
  // De poucas em poucas, para o navegador não engasgar.
  while (fila.length) await Promise.all(fila.splice(0, 4).map(async ({ id, lastAccessed }) => {
    // A pessoa pode ter voltado à aba enquanto a página era olhada.
    const segue = async () => { const t = await chrome.tabs.get(id).catch(() => null); return !!t && parada(t, await guardados(), min); };
    if (!await nenhum(id, digitada) || !await segue()) return;
    if (!await nenhum(id, perguntaria)) { perguntou.set(id, lastAccessed); setTimeout(() => perguntou.delete(id), 3600000); return; }
    if (!await segue()) return;
    if ((await chrome.tabs.discard(id).catch(() => null))?.discarded) n++;
  }));
  porta?.postMessage('descanso\n' + n);
  await conta(min);
}

async function lista() {
  if (!porta) return;
  const v = await guardados();
  const ouvidas = (await chrome.storage.session.get('ouvidas')).ouvidas ?? {};
  const todas = await chrome.tabs.query({});
  const novas = todas.filter(t => t.audible && CONVERSA.test(t.url ?? '') && !ouvidas[t.id]);
  if (novas.length) {
    for (const t of novas) ouvidas[t.id] = 1;
    await chrome.storage.session.set({ ouvidas });
  }
  const fica = t => ehReuniao(t) || (t.id in ouvidas && CONVERSA.test(t.url ?? ''));
  const abas = todas.filter(t => t.audible || t.mutedInfo?.muted || t.id in v || fica(t));
  // Reuniões primeiro: é o que se procura com pressa.
  abas.sort((a, b) => fica(b) - fica(a));
  const linhas = abas.map(t => {
    const pct = v[t.id] ?? 100;
    const titulo = (t.title || t.url || 'Aba').replace(/[\t\n\r]+/g, ' ').slice(0, 120);
    return [t.id, pct, t.mutedInfo?.muted ? 1 : 0, t.audible ? 1 : 0, titulo].join('\t');
  });
  porta?.postMessage([marca() + '\t' + chrome.runtime.getManifest().version, ...linhas].join('\n'));
}
function logo() { clearTimeout(espera); espera = setTimeout(lista, 200); }

// Focar a janela também a tira da barra de tarefas, e a que estava maximizada volta maximizada.
async function mostra(id) {
  const t = await chrome.tabs.update(id, { active: true }).catch(() => null);
  if (t) await chrome.windows.update(t.windowId, { focused: true }).catch(() => {});
}

// Recarregar apaga a sessão, e uma aba que dorme não tem página de onde o volume volte. Passa pelo disco, só até a volta.
async function recarrega() {
  await chrome.storage.local.set(await chrome.storage.session.get(['v', 'ouvidas'])).catch(() => {});
  chrome.runtime.reload();
}

async function recebe(msg) {
  const [o, a, b] = String(msg).split(' ');
  if (o === 'lista') return logo();
  if (o === 'recarrega') return chrome.runtime.id === A_MAO ? recarrega() : undefined;
  if (o === 'a') return /^\d+$/.test(a) ? mostra(Number(a)) : undefined;
  if (o === 'conta' || o === 'descansa') return /^\d+$/.test(a) ? (o === 'conta' ? conta : descansa)(Number(a)) : undefined;
  const id = Number(a), n = Number(b);
  if (!Number.isInteger(id) || !Number.isFinite(n)) return;
  if (o === 'm') await chrome.tabs.update(id, { muted: n === 1 }).catch(() => {});
  if (o === 'v') {
    const pct = Math.max(0, Math.min(100, Math.round(n)));
    const v = await guardados();
    v[id] = pct;
    await guarda(v);
    await aplica(id, pct);
  }
  logo();
}

function conecta() {
  clearTimeout(tentativa);
  if (porta) return;
  porta = chrome.runtime.connectNative('com.pcisland.abas');
  porta.onMessage.addListener(recebe);
  porta.onDisconnect.addListener(() => {
    void chrome.runtime.lastError; // a ilha pode ainda não estar instalada
    porta = null;
    tentativa = setTimeout(conecta, 20000);
  });
  logo();
}

chrome.tabs.onUpdated.addListener(async (id, m) => {
  conecta();
  // No começo, para não tocar a 100% enquanto carrega (há página que nunca termina); no fim, para pegar o que veio depois.
  if (m.status === 'loading' || m.status === 'complete') {
    const v = await guardados();
    if (id in v) aplica(id, v[id]);
  }
  if ('audible' in m || 'mutedInfo' in m || 'title' in m || 'url' in m) logo();
});
chrome.tabs.onRemoved.addListener(async id => {
  perguntou.delete(id);
  const v = await guardados();
  if (id in v) { delete v[id]; await guarda(v); }
  logo();
});
// Quando o próprio Chrome tira uma aba da memória, ela pode voltar com outro número.
chrome.tabs.onReplaced.addListener(async (novo, antigo) => {
  const { v = {}, ouvidas = {} } = await chrome.storage.session.get(['v', 'ouvidas']);
  if (!(antigo in v || antigo in ouvidas)) return;
  for (const o of [v, ouvidas]) if (antigo in o) { o[novo] = o[antigo]; delete o[antigo]; }
  await chrome.storage.session.set({ v, ouvidas });
  logo();
});
chrome.runtime.onStartup.addListener(conecta);
chrome.runtime.onInstalled.addListener(async () => {
  conecta();
  const antes = await chrome.storage.local.get(null), abas = await chrome.tabs.query({});
  await chrome.storage.local.clear();
  for (const t of abas) roda(t.id, desligaAntiga, [], 'ISOLATED');
  // Recarregar a extensão apaga os volumes guardados, mas as páginas abertas continuam baixas: o número volta delas, para a
  // próxima página da mesma aba não tocar a 100%. Uma aba travada não responde, e não pode segurar as outras.
  const lidos = await Promise.all(abas.map(t => Promise.race([roda(t.id, () => window[Symbol.for('pc-island')]?.fator), new Promise(f => setTimeout(f, 2000))])));
  const v = await guardados();
  abas.forEach(({ id }, i) => {
    const f = lidos[i]?.find(q => q.frameId === 0)?.result;
    if (typeof f === 'number' && f >= 0 && f < 1 && !(id in v)) v[id] = Math.round(f * 100);
    else if (antes.v && id in antes.v && !(id in v)) v[id] = antes.v[id];
  });
  await guarda(v);
  if (antes.ouvidas) await chrome.storage.session.set({ ouvidas: { ...antes.ouvidas, ...(await chrome.storage.session.get('ouvidas')).ouvidas } });
  logo();
});
conecta();
