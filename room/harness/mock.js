// Лише для розробки: підміна викликів Tauri даними з harness/fixtures.json (див. examples/dump.rs).
(function () {
  const q = new URLSearchParams(location.search);
  const xhr = new XMLHttpRequest();
  xhr.open('GET', './harness/' + (q.get('f') || 'fixtures') + '.json', false);
  xhr.send();
  const fx = JSON.parse(xhr.responseText);
  if (q.get('mood')) fx.status.room = { ...fx.status.room, auto_mood: false, mood: q.get('mood') };
  if (q.get('paused')) Object.assign(fx.status, { paused: true, paused_since_ms: fx.status.now_ms - 20 * 60000 });
  if (q.get('stopped')) fx.status.running = false;
  if (q.get('still')) fx.status.room = { ...fx.status.room, motion: false };
  // ?case=N — «Документи і ТЗ» рівно N хв (Word 57 %, Google Docs 26 %, Confluence 17 %): перевірка шаф.
  // ?grow=1 — кожне наступне читання дня додає «Документам» 5 хв: перевірка анімації нових книг.
  const setDocs = (n) => {
    const s = fx.day.summary;
    const parts = [['Word', 0.57], ['Google Docs', 0.26], ['Confluence', 0.17]];
    const old = s.categories.find((c) => c.id === 'docs');
    const before = old ? old.ms : 0;
    s.apps = s.apps.filter((a) => a.category !== 'docs');
    let left = n;
    parts.forEach(([app, k], i) => {
      const m = i === parts.length - 1 ? left : Math.round(n * k);
      left -= m;
      if (m > 0) s.apps.push({ app, category: 'docs', ms: m * 60000 });
    });
    s.apps.sort((a, b) => b.ms - a.ms);
    if (old) old.ms = n * 60000;
    else s.categories.push({ id: 'docs', name: 'Документи і ТЗ', color: '#E8AE35', ms: n * 60000 });
    s.categories.sort((a, b) => b.ms - a.ms);
    s.active_ms += n * 60000 - before;
  };
  let docs = q.get('case') !== null ? Number(q.get('case')) : null;
  if (docs !== null) setDocs(docs);
  window.__calls = [];
  const handlers = {
    day: () => {
      if (q.get('grow')) { docs = (docs ?? 0) + 5; setDocs(docs); }
      return fx.day;
    },
    week: () => fx.week,
    status: () => fx.status,
    rules: () => fx.rules,
    export_csv: (a) => (a.scope === 'all' ? 'biblioteka-chasu-all.csv' : 'biblioteka-chasu-week.csv'),
  };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
    invoke: (cmd, args) => {
      window.__calls.push([cmd, args]);
      if (handlers[cmd]) return Promise.resolve(structuredClone(handlers[cmd](args)));
      if (cmd === 'save_rules') { fx.rules = args.rules; return Promise.resolve(); }
      if (cmd === 'save_settings' && args.patch.cat_motion) { fx.status.cat_motion = args.patch.cat_motion; return Promise.resolve(); }
      return Promise.resolve();
    },
    transformCallback: () => 0,
  };
})();
