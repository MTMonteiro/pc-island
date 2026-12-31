// Roda dentro da página. O volume daqui multiplica o que o site escolheu, sem substituir: o YouTube, por exemplo,
// baixa sozinho as músicas gravadas muito alto, e continua mandando nisso. O site segue vendo o valor que ele pôs.
//
// Nas páginas de chamada entra antes de tudo (veja content_scripts no manifesto): a voz costuma tocar em elementos que
// nunca aparecem na página, ou direto pelo Web Audio, e isso só dá para alcançar no momento em que é criado.
(() => {
  const chave = Symbol.for('pc-island');
  if (window[chave]) return;
  const s = { fator: 1, ganhos: new WeakMap() };
  Object.defineProperty(window, chave, { value: s });
  const troca = (p, nome, d) => Object.defineProperty(p, nome, { configurable: true, enumerable: true, ...d });

  // <audio> e <video>, inclusive os que nunca entram na página.
  const P = HTMLMediaElement.prototype;
  const volume = Object.getOwnPropertyDescriptor(P, 'volume');
  const fonte = Object.getOwnPropertyDescriptor(P, 'srcObject');
  const play = P.play;
  const doSite = new WeakMap(), elementos = new Set();
  // Os que o site ligou a um Web Audio que passa pelo nosso controle: lá o volume já é reduzido, aqui seria em dobro.
  const naSaida = new WeakSet();
  const poe = e => volume.set.call(e, doSite.get(e) * (naSaida.has(e) ? 1 : s.fator));
  const guarda = (e, v) => { if (!doSite.has(e)) elementos.add(new WeakRef(e)); doSite.set(e, v); };
  const adota = e => { if (e instanceof HTMLMediaElement && !doSite.has(e)) { guarda(e, volume.get.call(e)); poe(e); } };
  troca(P, 'volume', {
    get() { return doSite.has(this) ? doSite.get(this) : volume.get.call(this); },
    set(v) {
      const n = Number(v);
      if (!(n >= 0 && n <= 1)) return volume.set.call(this, v); // deixa o navegador reclamar como sempre
      guarda(this, n);
      poe(this);
    },
  });
  if (fonte) troca(P, 'srcObject', { get: fonte.get, set(v) { fonte.set.call(this, v); adota(this); } });
  troca(P, 'play', { writable: true, value: function play_() { adota(this); return play.apply(this, arguments); } });
  for (const ev of ['play', 'loadeddata']) document.addEventListener(ev, e => adota(e.target), true);

  // Web Audio: o que iria para o alto-falante passa antes por um controle nosso. Só a saída de som; o microfone
  // e o que é enviado aos outros vão por outro destino e não mudam.
  const saidas = new Set();
  const A = window.AudioNode?.prototype;
  if (A) {
    const liga = A.connect, desliga = A.disconnect;
    // Só num AudioContext criado depois de nós é certo que toda a saída passa pelo nosso controle.
    const novos = new WeakSet(), C = window.AudioContext;
    // A página pode ter tirado, embrulhado ou travado o AudioContext antes de nós. Aí ele fica como está: um erro aqui
    // deixaria a página inteira sem controle de volume.
    try {
      const Novo = new Proxy(C, { construct(...a) { const c = Reflect.construct(...a); novos.add(c); return c; } });
      for (const nome of ['AudioContext', 'webkitAudioContext']) if (window[nome] === C) Object.defineProperty(window, nome, { configurable: true, writable: true, enumerable: false, value: Novo });
      Object.defineProperty(C.prototype, 'constructor', { configurable: true, writable: true, enumerable: false, value: Novo });
    } catch {}
    const alto = d => d instanceof AudioDestinationNode && !(d.context instanceof OfflineAudioContext);
    const ganho = d => {
      let g = s.ganhos.get(d);
      if (!g) {
        g = d.context.createGain();
        g.gain.value = s.fator;
        liga.call(g, d);
        s.ganhos.set(d, g);
        saidas.add(new WeakRef(g));
      }
      return g;
    };
    troca(A, 'connect', { writable: true, value: function connect(d, ...r) {
      if (this instanceof MediaElementAudioSourceNode && novos.has(this.context)) {
        const e = this.mediaElement;
        naSaida.add(e);
        if (doSite.has(e)) poe(e);
      }
      if (!alto(d)) return liga.call(this, d, ...r);
      liga.call(this, ganho(d), ...r);
      return d; // o site espera receber de volta o destino que passou
    } });
    troca(A, 'disconnect', { writable: true, value: function disconnect(d, ...r) {
      if (!arguments.length) return desliga.call(this);
      if (!alto(d) || !s.ganhos.has(d)) return desliga.call(this, d, ...r);
      // O som pode ter sido ligado depois de nós (passa pelo nosso controle) ou antes (vai direto). Só é erro se nenhum existia.
      let saiu = false, erro;
      for (const x of [s.ganhos.get(d), d]) try { desliga.call(this, x, ...r); saiu = true; } catch (e) { erro = e; }
      if (!saiu) throw erro;
    } });
  }

  // Há players dentro de componentes (shadow DOM), onde a busca na página não entra. Achar esses cantos é olhar a página
  // inteira: durante o arrasto valem os já achados, e a procura se repete uma vez quando ele para.
  let cantos = [], olhou = -Infinity, depois = 0;
  const adotaTodos = () => { for (const c of [document, ...cantos.map(r => r.deref())]) c?.querySelectorAll('audio,video').forEach(adota); };
  const procura = () => {
    olhou = performance.now();
    depois = 0;
    cantos = [];
    const entra = c => { for (const e of c.querySelectorAll('*')) if (e.shadowRoot) { cantos.push(new WeakRef(e.shadowRoot)); entra(e.shadowRoot); } };
    entra(document);
    adotaTodos();
  };
  s.muda = f => {
    s.fator = f;
    if (!depois && performance.now() - olhou > 1000) procura();
    else { adotaTodos(); clearTimeout(depois); depois = setTimeout(procura, 500); }
    for (const r of elementos) { const e = r.deref(); if (e) poe(e); else elementos.delete(r); }
    for (const r of saidas) { const g = r.deref(); if (g) g.gain.value = f; else saidas.delete(r); }
  };
})();
