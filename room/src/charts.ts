// Звичайний режим: показники дня, категорії, години й таблиця програм.

import type { DayView, Status } from './api';
import { dayLabel, hm, long, MIN, mins, plural } from './fmt';
import { color, html, raw, type Raw } from './h';
import { iconPath } from './icons';
import { clockUtcRange } from './room';

export function renderCharts(v: DayView, st: Status): Raw {
  const S = v.summary;
  const meta = new Map(v.categories.map((c) => [c.id, c]));
  const act = mins(S.active_ms);
  const focus = S.longest_focus;
  const focusMin = focus ? mins(focus.end_ms - focus.start_ms) : 0;
  const longestPause = S.pauses.reduce((m, p) => Math.max(m, p.end_ms - p.start_ms), 0);
  const hours = S.active_ms / 3_600_000;
  const drags = S.inputs.drags;

  const stat = (label: string, big: string, sub: string) =>
    html`<div style="flex:1 1 0;min-width:0"><div class="muted" style="font-weight:700">${label}</div><div class="serif" style="font-size:28px;line-height:1.15">${big}</div><div class="ell" style="font-weight:600">${sub}</div></div>`;

  const cats = S.categories.filter((c) => c.ms >= MIN / 2);
  const maxCat = Math.max(1, ...cats.map((c) => c.ms));
  const catRows = cats.slice(0, 8).map(
    (c) =>
      html`<button class="k crow" type="button" data-open="${c.id}"><div class="cic" style="background:${color(c.color)}"><svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="#1B1511" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${iconPath(meta.get(c.id)?.icon)}"/></svg></div><div class="ell" style="font-weight:700;text-align:left">${c.name}</div><div style="height:14px;width:${Math.max(1, Math.round((c.ms / maxCat) * 100))}%;border-radius:0 4px 4px 0;background:${color(c.color)}"></div><div style="text-align:right;font-weight:800">${hm(mins(c.ms))}</div></button>`,
  );

  // Години: від першої до останньої активної, не більше 12 стовпчиків.
  const hs = S.hours.filter((h) => h.categories.some(([, ms]) => ms > 0) || h.pause_ms > 0).map((h) => h.hour);
  let cols: Raw[] = [];
  if (hs.length) {
    let from = Math.min(...hs);
    const to = Math.max(...hs);
    if (to - from > 11) from = to - 11;
    const n = Math.max(8, to - from + 1);
    const start = Math.max(0, Math.min(to - Math.min(12, n) + 1, 24 - Math.min(12, n)));
    const range = Array.from({ length: Math.min(12, n) }, (_, i) => start + i);
    const px = 240 / 60;
    cols = range.map((hour) => {
      const b = S.hours.find((x) => x.hour === hour);
      const parts = (b?.categories ?? [])
        .filter(([, ms]) => ms >= MIN / 2)
        .sort((x, y) => y[1] - x[1])
        .map(([id, ms]) => {
          const mn = mins(ms);
          const c = meta.get(id);
          const h = Math.max(2, mn * px - 2);
          return html`<div class="hseg" title="${c?.name ?? id}: ${long(mn)}" style="height:${h.toFixed(1)}px;background:${color(c?.color)};color:#1B1511">${h >= 22 ? html`<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${iconPath(c?.icon)}"/></svg>${range.length <= 9 ? String(mn) : ''}` : ''}</div>`;
        });
      const pm = b ? mins(b.pause_ms) : 0;
      if (pm >= 1) {
        const h = Math.max(2, pm * px - 2);
        parts.push(html`<div class="hseg" title="Пауза: ${long(pm)}" style="height:${h.toFixed(1)}px;border:2px solid #8FA3A6;background:transparent;color:var(--muted)">${h >= 22 && range.length <= 9 ? String(pm) : ''}</div>`);
      }
      return html`<div><div class="hstack">${parts}</div><div class="hax">${hour}:00</div></div>`;
    });
  }

  const apps = S.apps.filter((a) => a.ms >= MIN / 2);
  const rows = apps.map((a) => {
    const c = meta.get(a.category);
    return html`<tr><th scope="row" class="ell" style="max-width:150px">${a.app}</th><td><div style="display:flex;align-items:center;gap:8px;white-space:nowrap"><span class="dot" style="background:${color(c?.color)}"></span><span class="ell">${c?.name ?? a.category}</span></div></td><td style="text-align:right;font-weight:800">${hm(mins(a.ms))}</td><td style="text-align:right">${Math.round((a.ms / Math.max(1, S.active_ms)) * 100)}%</td></tr>`;
  });

  return html`<div class="abs" style="left:24px;top:68px;width:1232px;display:flex;gap:24px">
<div style="width:290px"><div class="muted" style="font-weight:700">${dayLabel(v.day, v.weekday)}</div><h1 class="serif" style="margin:0;font-size:42px;line-height:1.1;white-space:nowrap">${long(act)}</h1><div style="font-weight:600">активного часу</div></div>
${stat('Найдовший фокус', focus ? long(focusMin) : '—', focus ? `${meta.get(focus.category)?.name ?? focus.category}, ${clockUtcRange(focus.start_ms, focus.end_ms, v.tz_min)}` : 'ще не було')}
${stat('Паузи', hm(mins(S.pause_ms)), S.pauses.length ? `${S.pauses.length} ${plural(S.pauses.length, ['пауза', 'паузи', 'пауз'])}, найдовша ${long(mins(longestPause))}` : 'немає')}
${stat('Перемикання вікон', String(S.switches), Math.round(S.switches_per_hour) + ' на годину')}
${stat('Перетягування', st.count_mouse || drags ? String(drags) : '—', st.count_mouse || drags ? (hours > 0 ? Math.round(drags / hours) : 0) + ' на годину' : 'не рахуються')}
</div>
<section class="abs" style="left:24px;top:176px;width:640px"><h2 class="serif" style="margin:0 0 10px;font-size:20px">Час за категоріями</h2><div style="display:flex;flex-direction:column;gap:5px">${cats.length ? catRows : html`<div class="muted" style="font-weight:700">Записів ще немає</div>`}</div></section>
<section class="abs" style="left:24px;top:448px;width:640px"><h2 class="serif" style="margin:0;font-size:20px">День за годинами</h2><div class="muted" style="font-weight:600">хвилини кожної години, кольори ті самі, сірий контур: пауза</div>
<div style="margin-top:12px;display:grid;grid-template-columns:repeat(${Math.max(1, cols.length)},minmax(0,1fr));gap:${cols.length > 9 ? 8 : 12}px">${cols}</div></section>
<section class="abs" style="left:700px;top:176px;width:556px"><h2 class="serif" style="margin:0 0 10px;font-size:20px">Програми</h2>
<div class="scroll" data-sk="apps" style="max-height:556px;border-radius:10px;background:var(--panel)">
<table class="t" style="width:556px;font-size:14px;font-weight:600;table-layout:fixed"><thead><tr><th scope="col" style="width:30%">Програма</th><th scope="col" style="width:42%">Категорія</th><th scope="col" style="width:14%;text-align:right">Час</th><th scope="col" style="width:14%;text-align:right">Частка</th></tr></thead>
<tbody>${rows}${apps.length ? html`<tr><th scope="row">Разом</th><td>${apps.length} ${plural(apps.length, ['програма', 'програми', 'програм'])}</td><td style="text-align:right;font-weight:800">${hm(act)}</td><td style="text-align:right">100%</td></tr>` : raw('')}</tbody></table></div></section>`;
}
