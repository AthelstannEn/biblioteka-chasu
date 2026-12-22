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
  window.__calls = [];
  const handlers = {
    day: () => fx.day,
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
      return Promise.resolve();
    },
    transformCallback: () => 0,
  };
})();
