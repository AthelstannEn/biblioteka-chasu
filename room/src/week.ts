// Тиждень: сім полиць, книга = категорія дня, ширина = час.

import type { Status, WeekView } from './api';
import { hm, isoAdd, long, MIN, mins, parseIso, rangeLabel, WEEKDAYS_SHORT, monthGen } from './fmt';
import { color, html, raw, type Raw } from './h';
import { iconPath } from './icons';
import type { Ctx } from './main';
import { CAT_SLEEP } from './room';

export function renderWeek(ctx: Ctx, w: WeekView, st: Status): Raw {
  const sel = ctx.weekCat;
  const meta = new Map(w.categories.map((c) => [c.id, c]));
  const todayIso = new Date(st.now_ms + st.tz_min * MIN).toISOString().slice(0, 10);
  const of = (d: WeekView['days'][number]) => (sel ? d.categories.find((c) => c.id === sel)?.ms ?? 0 : d.active_ms);
  const total = w.days.reduce((s, d) => s + of(d), 0);
  const withData = w.days.filter((d) => d.active_ms > 0);
  const avg = withData.length ? w.days.reduce((s, d) => s + d.active_ms, 0) / withData.length : 0;
  const summary = sel
    ? `${meta.get(sel)?.name ?? sel}: ${long(mins(total))} за 7 днів`
    : withData.length
      ? `Активно ${long(mins(total))}, у середньому ${long(mins(avg))} за робочий день`
      : 'Цього тижня записів немає';

  // Ширина полиці для книг ~ 860 px: 1 хв = 1,85 px, а довші дні стискаються.
  const maxDay = Math.max(1, ...w.days.map((d) => d.categories.reduce((s, c) => s + mins(c.ms), 0) + d.categories.length * 1.2));
  const pxPerMin = Math.min(1.85, 850 / maxDay);

  const legend = w.categories.map(
    (c) =>
      html`<button class="k wleg" type="button" data-act="week-cat" data-cat="${c.id}" aria-pressed="${sel === c.id}" style="border-color:${sel === c.id ? 'var(--accent)' : 'transparent'}"><span style="background:${color(c.color)}"><svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="#1B1511" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${iconPath(c.icon)}"/></svg></span>${c.name}</button>`,
  );

  const rows = w.days.map((d, j) => {
    const { m, d: dd } = parseIso(d.day);
    const isToday = d.day === todayIso;
    const future = d.day > todayIso;
    const t = of(d);
    const books = d.categories
      .filter((c) => c.ms >= MIN / 2)
      .map((c, k) => {
        const mn = mins(c.ms);
        const wpx = Math.max(6, mn * pxPerMin);
        const cm = meta.get(c.id);
        const op = !sel || sel === c.id ? 1 : 0.22;
        return html`<div class="wbook" title="${c.name}: ${long(mn)}" style="width:${wpx.toFixed(1)}px;height:${52 + ((j + k) * 7) % 13}px;background:${color(c.color)};opacity:${op}">${wpx > 22 ? html`<svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${iconPath(cm?.icon)}"/></svg>` : ''}${wpx >= 46 ? hm(mn) : ''}</div>`;
      });
    const none = d.active_ms === 0;
    const focus = d.longest_focus ? mins(d.longest_focus.end_ms - d.longest_focus.start_ms) : 0;
    return html`<div class="wrow">
<button class="k wday" type="button" data-nav="room" data-date="${d.day}" ${future || none ? raw('disabled') : ''} style="background:${isToday ? '#F0B64A' : '#5B351D'};color:${isToday ? '#241708' : '#FFF3D6'}" title="Відкрити кімнату цього дня"><div class="serif" style="font-size:24px;line-height:1">${WEEKDAYS_SHORT[d.weekday]}</div><div style="font-weight:700">${dd} ${monthGen(m)}</div></button>
<div class="wshelf">${none
      ? html`<div style="display:flex;align-items:flex-end;gap:18px">${future ? '' : raw(`<svg width="88" height="52" viewBox="-42 -37 88 52" aria-hidden="true">${CAT_SLEEP('#E3CDA6').replace('class="bt-breath"', '')}</svg>`)}<div style="padding-bottom:16px;font-weight:700;color:#F0DDBB">${future ? '' : 'Записів немає'}</div></div>`
      : books}</div>
<div class="wtot"><div><div class="serif" style="font-size:26px;line-height:1">${none ? '—' : hm(mins(t))}</div><div class="wsub">${sel ? 'у полиці' : 'активно'}</div></div><div style="text-align:right"><div style="font-weight:800;font-size:16px">${focus ? focus + ' хв' : '—'}</div><div class="wsub">найдовший фокус</div></div></div>
</div>`;
  });

  const thisWeek = w.days.some((d) => d.day === todayIso);
  return html`<div class="abs" style="left:24px;right:24px;top:66px;display:flex;align-items:flex-end;justify-content:space-between">
<div><h1 class="serif" style="margin:0;font-size:32px;line-height:1.1">${rangeLabel(w.first, w.last)}</h1><div class="muted" style="font-weight:700">${summary}</div></div>
<div style="display:flex;gap:8px"><button class="btn k" type="button" data-nav="week" data-date="${isoAdd(w.first, -7)}">Попередній тиждень</button>${thisWeek ? '' : html`<button class="btn k" type="button" data-nav="week" data-date="${isoAdd(w.first, 7)}">Наступний тиждень</button>`}<button class="btn k" type="button" data-act="csv" data-scope="week:${w.first}" title="Цей тиждень у таблицю CSV">Експорт CSV</button></div></div>
<div role="group" aria-label="Виділити полицю" class="abs" style="left:24px;top:134px;display:flex;gap:6px">${legend}</div>
<div class="abs wwall">${rows}</div>`;
}

export const weekActions: Record<string, (ctx: Ctx, el: HTMLElement) => void> = {
  'week-cat': (ctx, el) => {
    const c = el.dataset.cat!;
    ctx.weekCat = ctx.weekCat === c ? null : c;
    ctx.render();
  },
};
