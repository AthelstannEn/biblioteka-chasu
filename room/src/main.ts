// Оболонка кімнати: шапка, перемикання екранів, оновлення даних раз на 30 с, поки вікно видно.

import { getCurrentWindow } from '@tauri-apps/api/window';
import { api, type DayView, type Rules, type Status, type WeekView } from './api';
import { renderBook, bookActions, type BookUi } from './book';
import { renderCharts } from './charts';
import { clockUtcRange, hitsHtml, renderRoom, tipHtml, type Hit, type Mood } from './room';
import type { BookState } from './shelf';
import { renderSettings, settingsActions, type SettingsUi } from './settings';
import { html, raw, type Raw } from './h';
import { renderWeek, weekActions } from './week';

export type ViewName = 'room' | 'week' | 'charts' | 'settings' | 'book';

export interface Ctx {
  view: ViewName;
  date?: string; // YYYY-MM-DD; без дати — сьогодні
  cat?: string;
  st: Status | null;
  day: DayView | null;
  week: WeekView | null;
  rules: Rules | null;
  error: string | null;
  weekCat: string | null;
  book: BookUi;
  settings: SettingsUi;
  render: () => void;
  reload: () => Promise<void>;
  toast: (text: string, err?: boolean) => void;
  go: (view: ViewName, opts?: { date?: string; cat?: string }) => void;
}

const stage = document.getElementById('stage')!;
const win = getCurrentWindow();

const ctx: Ctx = {
  view: 'room',
  st: null,
  day: null,
  week: null,
  rules: null,
  error: null,
  weekCat: null,
  book: { app: 0, mode: null },
  settings: { adding: false, reorder: false, addingEx: false, askDelete: false, deleteScope: 'today' },
  render,
  reload,
  toast,
  go,
};

let hits: Hit[] = [];
let tipKey: string | null = null;
/** Книги, що вже стоять на полицях: нові з’являються з анімацією (shelf.ts). */
let bookState: BookState | null = null;
const endDismissed = new Set<string>();
let toastMsg: { text: string; err: boolean } | null = null;
let toastTimer = 0;

function mood(): Mood {
  const st = ctx.st;
  if (!st) return 'evening';
  if (!st.room.auto_mood) return st.room.mood === 'day' ? 'day' : 'evening';
  const local = st.now_ms + st.tz_min * 60_000;
  const h = Math.floor((((local % 86_400_000) + 86_400_000) % 86_400_000) / 3_600_000);
  return h >= 18 || h < 7 ? 'evening' : 'day';
}

function fit() {
  const s = Math.min(window.innerWidth / 1280, window.innerHeight / 800);
  stage.style.transform = `translate(-50%, -50%) scale(${s})`;
}

function toast(text: string, err = false) {
  toastMsg = { text, err };
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    toastMsg = null;
    render();
  }, err ? 6000 : 3000);
  render();
}

function go(view: ViewName, opts: { date?: string; cat?: string } = {}) {
  ctx.view = view;
  ctx.date = opts.date;
  ctx.cat = opts.cat;
  ctx.book = { app: 0, mode: null };
  tipKey = null;
  ctx.error = null;
  void reload();
}

async function reload() {
  try {
    const st = await api.status();
    ctx.st = st;
    if (ctx.view === 'room' || ctx.view === 'charts' || ctx.view === 'book') {
      ctx.day = await api.day(ctx.date);
    } else if (ctx.view === 'week') {
      ctx.week = await api.week(ctx.date);
    } else if (ctx.view === 'settings') {
      ctx.rules = await api.rules();
    }
    if (ctx.view === 'book' && !ctx.rules) ctx.rules = await api.rules();
    ctx.error = null;
  } catch (e) {
    ctx.error = String(e);
  }
  render();
}

function recState(): { label: string; btn: Raw } {
  const st = ctx.st;
  if (!st) return { label: '', btn: raw('') };
  if (!st.running) return { label: 'Збирач не запущено', btn: html`<button class="btn-line k" type="button" data-act="start">Запустити</button>` };
  if (st.paused) {
    const since = st.paused_since_ms ? ' з ' + clockUtcRange(st.paused_since_ms, null, st.tz_min) : '';
    const until = st.paused_until_ms ? ' до ' + clockUtcRange(st.paused_until_ms, null, st.tz_min) : '';
    return { label: 'На паузі' + (until || since), btn: html`<button class="btn-line k" type="button" data-act="resume">Продовжити</button>` };
  }
  return { label: 'Записую, ' + clockUtcRange(st.now_ms, null, st.tz_min), btn: html`<button class="btn-line k" type="button" data-act="pause">Пауза</button>` };
}

function header(): Raw {
  const nav = (v: ViewName, label: string) =>
    html`<button class="nav" type="button" data-nav="${v}"${ctx.view === v || (v === 'room' && ctx.view === 'book') ? raw(' aria-current="page"') : ''}>${label}</button>`;
  const r = recState();
  return html`<header class="bar" data-tauri-drag-region>
<div class="brand" data-tauri-drag-region>Бібліотека часу</div>
<nav data-tauri-drag-region>${nav('room', 'Кімната')}${nav('week', 'Тиждень')}${nav('charts', 'Графіки')}${nav('settings', 'Налаштування')}</nav>
<div class="rec" data-tauri-drag-region>${r.label}</div>${r.btn}
<div style="display:flex;gap:2px">
<button class="winbtn" type="button" aria-label="Згорнути" data-act="min"><svg width="14" height="14" viewBox="0 0 14 14" aria-hidden="true"><path d="M2 7h10" stroke="currentColor" stroke-width="1.8"/></svg></button>
<button class="winbtn close" type="button" aria-label="Закрити" data-act="close"><svg width="14" height="14" viewBox="0 0 14 14" aria-hidden="true"><path d="M2 2l10 10M12 2L2 12" stroke="currentColor" stroke-width="1.8"/></svg></button>
</div></header>`;
}

function body(): Raw {
  const st = ctx.st;
  if (ctx.error) {
    return html`<section class="card" style="left:400px;top:300px;width:480px"><h2>Не вдалося показати дані</h2><p>${ctx.error}</p><div class="row"><button class="pbtn" type="button" data-act="retry">Спробувати ще</button></div></section>`;
  }
  if (!st) return raw('');
  const m = mood();
  switch (ctx.view) {
    case 'room': {
      if (!ctx.day) return raw('');
      const out = renderRoom(ctx.day, st, m, st.room.motion, endDismissed.has(ctx.day.day), bookState);
      hits = out.hits;
      bookState = out.books;
      return html`<div class="${out.live ? 'bt-live' : 'bt-still'}">${out.svg}${out.paused ? '' : html`${out.tags}${hitsHtml(out.hits)}`}</div>${out.sidebar}${out.legend}<div id="tip">${tipHtml(hits.find((h) => h.key === tipKey))}</div>${out.card}`;
    }
    case 'book':
      return ctx.day && ctx.cat ? renderBook(ctx, ctx.day, ctx.cat) : raw('');
    case 'charts':
      return ctx.day ? renderCharts(ctx.day, st) : raw('');
    case 'week':
      return ctx.week ? renderWeek(ctx, ctx.week, st) : raw('');
    case 'settings':
      return ctx.rules ? renderSettings(ctx, ctx.rules, st) : raw('');
  }
}

function render() {
  const cls = mood() === 'day' ? 'dy' : 'ev';
  document.documentElement.className = cls;
  const t = toastMsg ? html`<div class="toast${toastMsg.err ? ' err' : ''}" role="status">${toastMsg.text}</div>` : '';
  // Зберегти фокус клавіатури між перемальовуваннями.
  const active = document.activeElement as HTMLElement | null;
  const focusKey = active?.dataset?.fk;
  const scrolls = [...stage.querySelectorAll<HTMLElement>('[data-sk]')].map((e) => [e.dataset.sk, e.scrollTop] as const);
  stage.innerHTML = html`<div class="root ${cls}">${header()}${body()}${t}</div>`.s;
  for (const [k, top] of scrolls) {
    const el = stage.querySelector<HTMLElement>(`[data-sk="${k}"]`);
    if (el) el.scrollTop = top;
  }
  if (focusKey) stage.querySelector<HTMLElement>(`[data-fk="${focusKey}"]`)?.focus();
}

function setTip(key: string | null) {
  if (key === tipKey) return;
  tipKey = key;
  const el = document.getElementById('tip');
  if (el) el.innerHTML = tipHtml(hits.find((h) => h.key === key)).s;
}

async function act(name: string, el: HTMLElement) {
  try {
    switch (name) {
      case 'min':
        await win.minimize();
        return;
      case 'close':
        await win.close();
        return;
      case 'retry':
        await reload();
        return;
      case 'pause':
        await api.pause(0);
        break;
      case 'pause-until':
        await api.pause(Number(el.dataset.until));
        break;
      case 'resume':
        await api.resume();
        break;
      case 'start':
        await api.startCollector();
        toast('Збирач запускається…');
        setTimeout(() => void reload(), 1500);
        return;
      case 'dismiss-end':
        if (ctx.day) endDismissed.add(ctx.day.day);
        render();
        return;
      default: {
        const h = bookActions[name] ?? settingsActions[name] ?? weekActions[name];
        if (h) await h(ctx, el);
        return;
      }
    }
    await reload();
  } catch (e) {
    toast(String(e), true);
  }
}

stage.addEventListener('click', (ev) => {
  const t = ev.target as HTMLElement;
  const a = t.closest<HTMLElement>('[data-act]');
  if (a) {
    void act(a.dataset.act!, a);
    return;
  }
  const n = t.closest<HTMLElement>('[data-nav]');
  if (n) {
    go(n.dataset.nav as ViewName, { date: n.dataset.date });
    return;
  }
  const o = t.closest<HTMLElement>('[data-open]');
  if (o) go('book', { cat: o.dataset.open, date: ctx.day && !ctx.day.today ? ctx.day.day : undefined });
});

stage.addEventListener('change', (ev) => {
  const t = ev.target as HTMLElement;
  const a = t.closest<HTMLElement>('[data-change]');
  if (a) void act(a.dataset.change!, a);
});

stage.addEventListener('mouseover', (ev) => {
  const h = (ev.target as HTMLElement).closest<HTMLElement>('[data-hit]');
  setTip(h ? h.dataset.hit! : null);
});
stage.addEventListener('mouseleave', () => setTip(null));
stage.addEventListener('focusin', (ev) => {
  const h = (ev.target as HTMLElement).closest<HTMLElement>('[data-hit]');
  if (h) setTip(h.dataset.hit!);
});
stage.addEventListener('focusout', () => setTip(null));

window.addEventListener('keydown', (ev) => {
  if (ev.key === 'Escape' && ctx.view === 'book') go('room', { date: ctx.date });
  // Перезавантаження й інструменти розробника в готовій програмі не потрібні.
  if (ev.key === 'F5' || (ev.ctrlKey && (ev.key === 'r' || ev.key === 'R'))) ev.preventDefault();
});
window.addEventListener('contextmenu', (ev) => {
  if (!(ev.target as HTMLElement).closest('input')) ev.preventDefault();
});
window.addEventListener('resize', fit);

// Оновлення: раз на 30 с (збирач пише пакет раз на 15 с) і щойно вікно знову видно.
// Сховане чи згорнуте вікно нічого не читає.
let lastReload = 0;
setInterval(() => {
  if (document.visibilityState !== 'visible') return;
  const editing = document.activeElement?.tagName === 'INPUT' || document.activeElement?.tagName === 'SELECT';
  if (editing) return;
  if (Date.now() - lastReload >= 29_000) {
    lastReload = Date.now();
    void reload();
  }
}, 5_000);
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'visible' && Date.now() - lastReload > 5_000) {
    lastReload = Date.now();
    void reload();
  }
});

fit();
lastReload = Date.now();
api
  .initialView()
  .then((v) => {
    if (v === 'settings') ctx.view = 'settings';
  })
  .catch(() => {})
  .finally(() => void reload());
