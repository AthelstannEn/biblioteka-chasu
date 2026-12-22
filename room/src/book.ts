// Відкрита книга: одна полиця, програми-закладки, вікна, години й сеанси.

import { api, type DayView, type Rules, type Seg } from './api';
import { clockLocal, dayLabel, dur, hm, long, MIN, mins, plural } from './fmt';
import { color, html, raw, type Raw } from './h';
import { iconPath } from './icons';
import type { Ctx } from './main';

export interface BookUi {
  app: number;
  /** Розгорнута дія під книгою: вибір полиці або підтвердження винятку. */
  mode: null | 'move' | 'exclude';
}

export interface AppStat {
  name: string;
  ms: number;
  exe: string;
  windows: [string | null, number][];
  hours: Map<number, number>;
  sessions: [number, number][];
}

/** Згрупувати відрізки полиці за програмами. Сеанс: шматки однієї програми з розривами до 2 хв. */
export function appStats(segs: Seg[], cat: string): AppStat[] {
  const by = new Map<string, { ms: number; exes: Map<string, number>; win: Map<string | null, number>; hours: Map<number, number>; parts: [number, number][] }>();
  for (const s of segs) {
    if (s.k !== 0 || s.c !== cat) continue;
    let a = by.get(s.a);
    if (!a) {
      a = { ms: 0, exes: new Map(), win: new Map(), hours: new Map(), parts: [] };
      by.set(s.a, a);
    }
    const d = s.e - s.s;
    a.ms += d;
    a.exes.set(s.x, (a.exes.get(s.x) ?? 0) + d);
    a.win.set(s.t, (a.win.get(s.t) ?? 0) + d);
    a.parts.push([s.s, s.e]);
    // розкласти по годинах
    let t = s.s;
    while (t < s.e) {
      const h = Math.floor(t / 3_600_000);
      const end = Math.min(s.e, (h + 1) * 3_600_000);
      a.hours.set(h, (a.hours.get(h) ?? 0) + (end - t));
      t = end;
    }
  }
  const out: AppStat[] = [];
  for (const [name, a] of by) {
    a.parts.sort((x, y) => x[0] - y[0]);
    const sessions: [number, number][] = [];
    for (const p of a.parts) {
      const last = sessions[sessions.length - 1];
      if (last && p[0] - last[1] <= 2 * MIN) last[1] = Math.max(last[1], p[1]);
      else sessions.push([p[0], p[1]]);
    }
    const exe = [...a.exes].sort((x, y) => y[1] - x[1])[0]?.[0] ?? '';
    out.push({ name, ms: a.ms, exe, windows: [...a.win].sort((x, y) => y[1] - x[1]), hours: a.hours, sessions });
  }
  return out.sort((x, y) => y.ms - x.ms);
}

/** Години для стовпчиків: від першої до останньої, не більше 12 (останні). */
export function hourRange(hours: Map<number, number>): number[] {
  const ks = [...hours.keys()].sort((a, b) => a - b);
  if (!ks.length) return [];
  let from = ks[0];
  const to = ks[ks.length - 1];
  if (to - from > 11) from = to - 11;
  const span = Math.max(8, to - from + 1);
  // Короткий день доповнюємо попередніми годинами, а не майбутніми.
  const start = Math.max(0, Math.min(to - span + 1, 24 - span));
  return Array.from({ length: Math.min(12, span) }, (_, i) => start + i);
}

export function renderBook(ctx: Ctx, v: DayView, cat: string): Raw {
  const meta = v.categories.find((c) => c.id === cat);
  const apps = appStats(v.segs, cat);
  const ui = ctx.book;
  const i = Math.min(ui.app, Math.max(0, apps.length - 1));
  const a = apps[i];
  const catMs = apps.reduce((s, x) => s + x.ms, 0);
  const col = color(meta?.color);
  const titlesOff = ctx.st ? !ctx.st.store_titles : false;

  const tabs = apps.slice(0, 8).map((x, j) =>
    html`<button class="k booktab${j === i ? ' on' : ''}" type="button" data-act="book-tab" data-i="${j}" aria-pressed="${j === i}"><div class="ell">${x.name}</div><div class="serif" style="font-size:20px;line-height:1.1">${hm(mins(x.ms))}</div></button>`,
  );

  let left: Raw = raw(''), right: Raw = raw('');
  if (a) {
    const wins = a.windows.slice(0, 6).map(([t, ms]) => html`<div class="brow"><div class="ell">${t ?? (titlesOff ? 'Заголовки не зберігаються' : 'Без заголовка')}</div><b>${dur(ms)}</b></div>`);
    const more = a.windows.length > 6 ? html`<div class="bmore">і ще ${a.windows.length - 6} ${plural(a.windows.length - 6, ['вікно', 'вікна', 'вікон'])}</div>` : '';
    const range = hourRange(a.hours);
    const maxV = Math.max(10, ...range.map((h) => (a.hours.get(h) ?? 0) / MIN));
    const cols = range.map((h) => {
      const val = Math.round((a.hours.get(h) ?? 0) / MIN);
      return html`<div class="hcol"><div style="font-weight:800">${val || ''}</div><div class="hbar" style="height:${Math.round((val / maxV) * 180)}px"></div><div class="hlbl">${h}</div></div>`;
    });
    // Найдовші сеанси, у порядку часу.
    const top = [...a.sessions].sort((x, y) => y[1] - y[0] - (x[1] - x[0])).slice(0, 5).sort((x, y) => x[0] - y[0]);
    const ses = top.map(([s, e]) => html`<div class="brow"><div>${clockLocal(s)}–${clockLocal(e)}</div><b>${dur(e - s)}</b></div>`);
    const sesMore = a.sessions.length > 5 ? html`<div class="bmore">і ще ${a.sessions.length - 5} коротших</div>` : '';
    const actions =
      ui.mode === 'move'
        ? html`<div class="bact"><div style="font-weight:800;width:100%">На яку полицю поставити ${a.name}?</div>${v.categories
            .filter((c) => c.id !== cat)
            .map((c) => html`<button class="k pbtn line sm" type="button" data-act="book-move" data-cat="${c.id}"><span class="dot" style="background:${color(c.color)}"></span>${c.name}</button>`)}<button class="k pbtn line sm" type="button" data-act="book-cancel">Скасувати</button></div>`
        : ui.mode === 'exclude'
          ? html`<div class="bact"><div style="font-weight:800;width:100%">${a.name} більше не записуватиметься. Те, що вже є, лишиться.</div><button class="k pbtn sm" type="button" data-act="book-exclude">Не записувати</button><button class="k pbtn line sm" type="button" data-act="book-cancel">Залишити</button></div>`
          : html`<div class="bact"><button class="k pbtn line" type="button" data-act="book-mode" data-mode="move">Змінити категорію</button><button class="k pbtn line" type="button" data-act="book-mode" data-mode="exclude">Не записувати</button></div>`;

    left = html`<section class="bpage">
<div><div style="display:flex;align-items:center;gap:10px;font-weight:800;color:#6B4A12"><div class="bic" style="background:${col}"><svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="#1B1511" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${iconPath(meta?.icon)}"/></svg></div>${meta?.name ?? cat}</div>
<h1 class="serif ell" style="margin:14px 0 0;font-size:40px;line-height:1">${a.name}</h1>
<div class="serif" style="font-size:60px;line-height:1.1">${long(mins(a.ms))}</div>
<div style="font-size:15px;font-weight:600;color:#5C4A3C">${Math.round((a.ms / Math.max(1, catMs)) * 100)}% полиці, ${Math.round((a.ms / Math.max(1, v.summary.active_ms)) * 100)}% активного часу дня</div></div>
<div style="min-height:0"><h2 class="serif" style="margin:0 0 6px;font-size:22px">Вікна</h2>${wins}${more}</div>
${actions}</section>`;
    right = html`<section class="bpage" style="border-left:2px solid #E3D0A8">
<div><h2 class="serif" style="margin:0;font-size:22px">За годинами</h2><div style="font-weight:600;color:#5C4A3C">хвилини у програмі за кожну годину</div></div>
<div class="hgrid" style="grid-template-columns:repeat(${range.length},minmax(0,1fr))">${cols}</div>
<div><h2 class="serif" style="margin:0 0 6px;font-size:22px">Коли була відкрита</h2>${ses}${sesMore}</div></section>`;
  } else {
    left = html`<section class="bpage"><h1 class="serif" style="margin:0;font-size:36px">Полиця порожня</h1><p style="font-size:15px;font-weight:600">Цього дня тут немає жодної книги.</p></section>`;
  }

  return html`<div class="abs" style="left:60px;top:72px;display:flex;align-items:center;gap:16px">
<button class="btn k" type="button" data-nav="room"${v.today ? '' : raw(` data-date="${v.day}"`)}>До кімнати</button>
<div class="muted" style="font-weight:700">Полиця «${meta?.name ?? cat}», ${dayLabel(v.day, v.weekday).toLowerCase()}</div></div>
<div class="abs" style="left:60px;top:136px;width:1060px;height:616px;border-radius:14px;background:#8A5A1C;box-shadow:0 24px 50px rgba(0,0,0,.45)"></div>
<div class="abs" style="left:1100px;top:176px;display:flex;flex-direction:column;gap:10px">${tabs}</div>
<div class="abs book">${left}${right}</div>`;
}

function exeFor(v: DayView, cat: string, i: number): AppStat | undefined {
  return appStats(v.segs, cat)[i];
}

/** Змінити полицю програми: правило з такою «програмою» або правило для її файлу. */
export function moveApp(rules: Rules, app: AppStat, to: string): Rules {
  const r: Rules = structuredClone(rules);
  const named = r.rules.filter((x) => x.app === app.name);
  if (named.length) {
    named.forEach((x) => (x.category = to));
    return r;
  }
  const same = r.rules.find((x) => x.process.toLowerCase() === app.exe.toLowerCase() && (x.title === '*' || x.title === ''));
  if (same) {
    same.category = to;
    return r;
  }
  const rule = { process: app.exe, title: '*', category: to };
  const isBrowser = r.browsers.some((b) => b.toLowerCase() === app.exe.toLowerCase());
  if (isBrowser) {
    // Вкладки з власними правилами (Google Docs тощо) мають і далі спрацьовувати раніше.
    const idx = r.rules.findIndex((x) => x.process.toLowerCase() === '@browser' && (x.title === '*' || x.title === ''));
    if (idx >= 0) r.rules.splice(idx, 0, rule);
    else r.rules.push(rule);
  } else {
    r.rules.unshift(rule);
  }
  return r;
}

/** Виняток для програми: шаблони її правил або файл програми. */
export function excludeApp(rules: Rules, app: AppStat): Rules {
  const r: Rules = structuredClone(rules);
  const named = r.rules.filter((x) => x.app === app.name);
  const patterns = named.length
    ? named.map((x) => ({ process: x.process, title: x.title === '*' ? undefined : x.title }))
    : [{ process: app.exe }];
  r.exclusions.push({ name: app.name, patterns });
  return r;
}

export const bookActions: Record<string, (ctx: Ctx, el: HTMLElement) => Promise<void> | void> = {
  'book-tab': (ctx, el) => {
    ctx.book = { app: Number(el.dataset.i), mode: null };
    ctx.render();
  },
  'book-mode': (ctx, el) => {
    ctx.book.mode = el.dataset.mode as BookUi['mode'];
    ctx.render();
  },
  'book-cancel': (ctx) => {
    ctx.book.mode = null;
    ctx.render();
  },
  'book-move': async (ctx, el) => {
    if (!ctx.day || !ctx.cat || !ctx.rules) return;
    const app = exeFor(ctx.day, ctx.cat, ctx.book.app);
    if (!app) return;
    const to = el.dataset.cat!;
    await api.saveRules(moveApp(ctx.rules, app, to));
    ctx.rules = await api.rules();
    const name = ctx.day.categories.find((c) => c.id === to)?.name ?? to;
    ctx.toast(`${app.name} тепер на полиці «${name}»`);
    ctx.go('book', { cat: to, date: ctx.date });
  },
  'book-exclude': async (ctx) => {
    if (!ctx.day || !ctx.cat || !ctx.rules) return;
    const app = exeFor(ctx.day, ctx.cat, ctx.book.app);
    if (!app) return;
    await api.saveRules(excludeApp(ctx.rules, app));
    ctx.rules = await api.rules();
    ctx.toast(`${app.name} додано до винятків`);
    ctx.book = { app: 0, mode: null };
    await ctx.reload();
  },
};
