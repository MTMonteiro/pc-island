// Roda dentro da página. O volume daqui multiplica o que o site escolheu, sem substituir: o YouTube, por exemplo,
// baixa sozinho as músicas gravadas muito alto, e continua mandando nisso. O site segue vendo o valor que ele pôs.
//
// Nas páginas de chamada entra antes de tudo (veja content_scripts no manifesto): a voz costuma tocar em elementos que
// nunca aparecem na página, ou direto pelo Web Audio, e isso só dá para alcançar no momento em que é criado.
(() => {
  const chave = Symbol.for('pc-island');
  if (window[chave]) return;
  const s = { fator: 1, ganhos: new WeakMap() }, cedo = !document.body;
  Object.defineProperty(window, chave, { value: s });
  const troca = (p, nome, d) => Object.defineProperty(p, nome, { configurable: true, enumerable: true, ...d });

  // <audio> e <video>, inclusive os que nunca entram na página.
  const P = HTMLMediaElement.prototype;
  const volume = Object.getOwnPropertyDescriptor(P, 'volume');
  const fonte = Object.getOwnPropertyDescriptor(P, 'srcObject');
  const play = P.play;
  const doSite = new WeakMap(), elementos = new Set();
  const poe = e => volume.set.call(e, doSite.get(e) * s.fator);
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
      if (!alto(d)) return liga.call(this, d, ...r);
      liga.call(this, ganho(d), ...r);
      return d; // o site espera receber de volta o destino que passou
    } });
    troca(A, 'disconnect', { writable: true, value: function disconnect(d, ...r) {
      if (!arguments.length) return desliga.call(this);
      return desliga.call(this, d instanceof AudioNode && alto(d) && s.ganhos.has(d) ? s.ganhos.get(d) : d, ...r);
    } });
  }

  s.resumo = () => {
    const e = [...elementos].map(r => r.deref()).filter(Boolean);
    const dom = [...document.querySelectorAll('audio,video')];
    return {
      quadro: location.host, topo: window === window.top, cedo, fator: s.fator,
      elementos: [...new Set([...e, ...dom])].map(x => ({ tipo: x.tagName, real: volume.get.call(x), mudo: x.muted, parado: x.paused, ao_vivo: !!x.srcObject, na_pagina: x.isConnected })),
      saidas: [...saidas].map(r => r.deref()).filter(Boolean).map(g => ({ ganho: g.gain.value, estado: g.context.state })),
    };
  };
  s.muda = f => {
    s.fator = f;
    document.querySelectorAll('audio,video').forEach(adota);
    for (const r of elementos) { const e = r.deref(); if (e) poe(e); else elementos.delete(r); }
    for (const r of saidas) { const g = r.deref(); if (g) g.gain.value = f; else saidas.delete(r); }
  };
})();
