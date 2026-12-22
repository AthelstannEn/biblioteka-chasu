// Налаштування: правила полиць, винятки, приватність, вигляд, дані.

import { api, type CatMotion, type Rules, type SettingsPatch, type Status } from './api';
import { bytes } from './fmt';
import { color, html, raw, type Raw } from './h';
import { iconPath } from './icons';
import type { Ctx } from './main';

export interface SettingsUi {
  adding: boolean;
  reorder: boolean;
  addingEx: boolean;
  askDelete: boolean;
  deleteScope: 'today' | 'week' | 'all';
}

const sw = (key: string, on: boolean, label: string, sub: string) =>
  html`<div class="swrow"><div class="lbl"><b>${label}</b><span>${sub}</span></div><button class="k sw" type="button" role="switch" data-act="set" data-key="${key}" data-fk="sw-${key}" aria-checked="${on}" aria-label="${label}"><span></span></button></div>`;

const procLabel = (p: string) => (p.toLowerCase() === '@browser' ? 'браузер' : p);
const titleLabel = (p: string, t: string) => (t === '*' || t === '' ? (p.toLowerCase() === '@browser' ? 'решта вкладок' : 'будь-який') : t);

export function renderSettings(ctx: Ctx, rules: Rules, st: Status): Raw {
  const ui = ctx.settings;
  const cats = new Map(rules.categories.map((c) => [c.id, c]));

  const rows = rules.rules.map((r, i) => {
    const c = cats.get(r.category);
    const tools = ui.reorder
      ? html`<td style="width:96px;text-align:right;white-space:nowrap"><button class="k rbtn" type="button" data-act="rule-up" data-i="${i}" data-fk="up-${i}" aria-label="Вище" ${i === 0 ? raw('disabled') : ''}>↑</button><button class="k rbtn" type="button" data-act="rule-down" data-i="${i}" data-fk="down-${i}" aria-label="Нижче" ${i === rules.rules.length - 1 ? raw('disabled') : ''}>↓</button><button class="k rbtn" type="button" data-act="rule-del" data-i="${i}" aria-label="Видалити правило">×</button></td>`
      : '';
    return html`<tr><th scope="row" class="ell">${procLabel(r.process)}</th><td class="ell">${titleLabel(r.process, r.title)}</td><td><div style="display:flex;align-items:center;gap:8px;white-space:nowrap;overflow:hidden"><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="${color(c?.color)}" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" style="flex:none"><path d="${iconPath(c?.icon)}"/></svg><span class="ell">${c?.name ?? r.category}${r.app ? html` <span class="muted">(${r.app})</span>` : ''}</span></div></td>${tools}</tr>`;
  });

  const addForm = ui.adding
    ? html`<div class="addrow"><input class="inp" id="r-proc" placeholder="Програма: WINWORD.EXE або @browser" aria-label="Програма" data-fk="r-proc" /><input class="inp" id="r-title" placeholder="Заголовок: *Confluence* (порожньо — будь-який)" aria-label="Шаблон заголовка" /><select class="sel" id="r-cat" aria-label="Полиця">${rules.categories.map((c) => html`<option value="${c.id}">${c.name}</option>`)}</select>
<div style="display:flex;gap:8px"><button class="btn fill k" type="button" data-act="rule-add">Додати</button><button class="btn k" type="button" data-act="rule-cancel">Скасувати</button></div></div>`
    : html`<div style="margin-top:12px;display:flex;gap:10px"><button class="btn fill k" type="button" data-act="rule-new">Додати правило</button><button class="btn k" type="button" data-act="rule-reorder">${ui.reorder ? 'Готово' : 'Змінити порядок'}</button></div>`;

  const exChips = rules.exclusions.map(
    (e, i) => html`<div class="chip" title="${e.patterns.map((p) => [p.process, p.title].filter(Boolean).join(' · ')).join('\n')}">${e.name}<button class="k" type="button" data-act="ex-del" data-i="${i}" aria-label="Прибрати виняток ${e.name}">×</button></div>`,
  );
  const exForm = ui.addingEx
    ? html`<div class="addrow"><input class="inp" id="e-name" placeholder="Назва, наприклад «Особисте»" aria-label="Назва винятку" data-fk="e-name" /><select class="sel" id="e-kind" aria-label="Що перевіряти"><option value="title">Заголовок вікна містить</option><option value="process">Файл програми</option></select><input class="inp" id="e-val" placeholder="особисте або Telegram.exe" aria-label="Значення" />
<div style="display:flex;gap:8px"><button class="btn fill k" type="button" data-act="ex-add">Додати</button><button class="btn k" type="button" data-act="ex-cancel">Скасувати</button></div></div>`
    : html`<button class="k chip addchip" type="button" data-act="ex-new">+ Додати виняток</button>`;

  const keep = [30, 90, 365];
  if (!keep.includes(st.retention_days)) keep.push(st.retention_days);
  const keepLabel = (d: number) => (d === 365 ? 'Через рік' : `Через ${d} днів`);
  const scopeText = { today: 'Записи за сьогодні зникнуть назавжди.', week: 'Записи за останні 7 днів зникнуть назавжди.', all: 'Усі записи зникнуть назавжди.' }[ui.deleteScope];

  return html`<h1 class="serif abs" style="left:24px;top:66px;margin:0;font-size:32px;line-height:1.1">Налаштування</h1>
<div class="abs" style="left:24px;top:118px;width:1232px;display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:16px;align-items:start">
<div style="display:flex;flex-direction:column;gap:16px">
<section class="panel"><h2>Категорії</h2><div class="muted" style="margin-bottom:10px;font-weight:600">Перше правило, що збіглося, визначає полицю для вікна.</div>
<div class="scroll" data-sk="rules" style="max-height:${ui.adding ? 190 : 266}px;border-radius:8px;background:var(--panel2)">
<table class="t" style="width:100%;font-weight:600;table-layout:fixed"><thead><tr><th scope="col" style="width:28%">Програма</th><th scope="col" style="width:30%">Заголовок</th><th scope="col">Полиця</th>${ui.reorder ? html`<th scope="col" style="width:96px"></th>` : ''}</tr></thead><tbody>${rows}</tbody></table></div>
${addForm}</section>
<section class="panel"><h2>Винятки</h2><div class="muted" style="margin-bottom:10px;font-weight:600">Ці вікна не записуються зовсім, навіть як «Інше».</div>
<div style="display:flex;flex-wrap:wrap;gap:8px">${exChips}${ui.addingEx ? '' : exForm}</div>${ui.addingEx ? exForm : ''}</section>
</div>
<div class="settings-col" style="display:flex;flex-direction:column;gap:12px">
<section class="panel"><h2>Приватність</h2>
${sw('store_titles', st.store_titles, 'Зберігати заголовки вікон', 'Без них видно лише назву програми')}
${sw('count_mouse', st.count_mouse, 'Рахувати кліки й перетягування', 'Лише кількість, без координат')}
${sw('count_keys', st.count_keys, 'Рахувати натискання клавіш', 'Лише кількість. Текст не записується ніколи')}</section>
<section class="panel"><h2>Вигляд</h2>
${sw('room.motion', st.room.motion, 'Анімації', 'Полум’я, кіт і бібліотекар рухаються')}
${sw('room.auto_mood', st.room.auto_mood, 'Вечір і день за часом доби', 'Кімната темнішає після 18:00')}
<div style="font-weight:800;margin-top:6px">Рух кота у віджеті</div>
<div class="muted" style="font-weight:600;margin:2px 0 8px">${catHint(st.cat_motion ?? 'calm')}</div>
<div style="display:flex;gap:8px;padding-bottom:4px" role="group" aria-label="Рух кота у віджеті">${CAT_MOTIONS.map(([v, label]) => {
      const on = (st.cat_motion ?? 'calm') === v;
      return html`<button class="btn sm k" type="button" data-act="cat-motion" data-v="${v}" aria-pressed="${on}" style="${on ? 'border-color:var(--accent)' : ''}">${label}</button>`;
    })}</div>
${st.room.auto_mood ? '' : html`<div style="display:flex;gap:8px;padding-bottom:4px"><button class="btn sm k" type="button" data-act="mood" data-mood="evening" aria-pressed="${st.room.mood !== 'day'}" style="${st.room.mood !== 'day' ? 'border-color:var(--accent)' : ''}">Вечір</button><button class="btn sm k" type="button" data-act="mood" data-mood="day" aria-pressed="${st.room.mood === 'day'}" style="${st.room.mood === 'day' ? 'border-color:var(--accent)' : ''}">День</button></div>`}</section>
<section class="panel"><h2>Дані</h2><div class="muted" style="font-weight:600">Зберігаються на цьому комп’ютері, займають ${bytes(st.db_bytes)}. Нікуди не надсилаються. Версія ${st.version}.</div>
${sw('autostart', st.autostart, 'Запускати разом з Windows', 'Збирач стартує після входу в систему')}
<div style="margin-top:6px;display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:12px">
<label style="font-weight:800">Автоочищення<select class="sel" style="margin-top:5px" data-change="retention" aria-label="Автоочищення">${keep.map((d) => html`<option value="${d}" ${d === st.retention_days ? raw('selected') : ''}>${keepLabel(d)}</option>`)}</select></label>
<label style="font-weight:800">Видалити записи<select class="sel" style="margin-top:5px" data-change="del-scope" aria-label="Період для видалення"><option value="today" ${ui.deleteScope === 'today' ? raw('selected') : ''}>За сьогодні</option><option value="week" ${ui.deleteScope === 'week' ? raw('selected') : ''}>За останні 7 днів</option><option value="all" ${ui.deleteScope === 'all' ? raw('selected') : ''}>За весь час</option></select></label></div>
${ui.askDelete
      ? html`<div style="margin-top:14px;display:flex;align-items:center;gap:10px"><div style="flex-grow:1;font-weight:800">${scopeText}</div><button class="btn k" type="button" data-act="del-no" data-fk="del-no">Залишити</button><button class="btn danger k" type="button" data-act="del-yes">Видалити</button></div>`
      : html`<div style="margin-top:14px;display:flex;gap:10px"><button class="btn k" type="button" data-act="csv" data-scope="all" title="Усі записи в таблицю CSV (Excel, Google Таблиці)">Експорт CSV</button><button class="btn danger k" type="button" data-act="del-ask">Видалити записи</button></div>`}
</section>
</div></div>`;
}

const CAT_MOTIONS: [CatMotion, string][] = [['lively', 'Жвавий'], ['calm', 'Спокійний'], ['still', 'Без руху']];

function catHint(v: CatMotion): string {
  if (v === 'lively') return 'Кліпає, махає хвостом і перебирає лапами, поки ви працюєте';
  if (v === 'still') return 'Лише поза: сидить, коли запис іде, спить, коли ні';
  return 'Дихає, кліпає, зрідка махає хвостом';
}

async function patchSettings(ctx: Ctx, p: SettingsPatch) {
  await api.saveSettings(p);
  await ctx.reload();
}

async function saveRules(ctx: Ctx, r: Rules, msg?: string) {
  await api.saveRules(r);
  ctx.rules = await api.rules();
  if (msg) ctx.toast(msg);
  ctx.render();
}

const val = (id: string) => (document.getElementById(id) as HTMLInputElement | HTMLSelectElement | null)?.value.trim() ?? '';

export const settingsActions: Record<string, (ctx: Ctx, el: HTMLElement) => Promise<void> | void> = {
  set: async (ctx, el) => {
    const st = ctx.st;
    if (!st) return;
    const key = el.dataset.key!;
    const on = el.getAttribute('aria-checked') !== 'true';
    if (key.startsWith('room.')) {
      const room = { ...st.room, [key.slice(5)]: on };
      await patchSettings(ctx, { room });
    } else {
      await patchSettings(ctx, { [key]: on } as SettingsPatch);
    }
  },
  'cat-motion': async (ctx, el) => {
    await patchSettings(ctx, { cat_motion: el.dataset.v as CatMotion });
  },
  mood: async (ctx, el) => {
    if (!ctx.st) return;
    await patchSettings(ctx, { room: { ...ctx.st.room, mood: el.dataset.mood! } });
  },
  retention: async (ctx, el) => {
    await patchSettings(ctx, { retention_days: Number((el as HTMLSelectElement).value) });
    ctx.toast('Автоочищення змінено');
  },
  'del-scope': (ctx, el) => {
    ctx.settings.deleteScope = (el as HTMLSelectElement).value as SettingsUi['deleteScope'];
    ctx.settings.askDelete = false;
    ctx.render();
  },
  'del-ask': (ctx) => {
    ctx.settings.askDelete = true;
    ctx.render();
  },
  'del-no': (ctx) => {
    ctx.settings.askDelete = false;
    ctx.render();
  },
  // Кнопка «Експорт CSV» тут (усі записи) і на тижні (data-scope="week:…").
  csv: async (ctx, el) => {
    const name = await api.exportCsv(el.dataset.scope ?? 'all');
    if (name) ctx.toast(`Збережено: ${name}`);
  },
  'del-yes': async (ctx) => {
    ctx.settings.askDelete = false;
    await api.deleteRecords(ctx.settings.deleteScope);
    ctx.toast('Записи видалено');
    await ctx.reload();
  },
  'rule-new': (ctx) => {
    ctx.settings.adding = true;
    ctx.settings.reorder = false;
    ctx.render();
    document.getElementById('r-proc')?.focus();
  },
  'rule-cancel': (ctx) => {
    ctx.settings.adding = false;
    ctx.render();
  },
  'rule-add': async (ctx) => {
    if (!ctx.rules) return;
    const process = val('r-proc');
    const title = val('r-title') || '*';
    const category = val('r-cat');
    if (!process) {
      ctx.toast('Вкажіть програму, наприклад WINWORD.EXE', true);
      return;
    }
    const r = structuredClone(ctx.rules);
    r.rules.unshift({ process, title, category });
    ctx.settings.adding = false;
    await saveRules(ctx, r, 'Правило додано першим у списку');
  },
  'rule-reorder': (ctx) => {
    ctx.settings.reorder = !ctx.settings.reorder;
    ctx.render();
  },
  'rule-up': async (ctx, el) => {
    if (!ctx.rules) return;
    const i = Number(el.dataset.i);
    if (i <= 0) return;
    const r = structuredClone(ctx.rules);
    [r.rules[i - 1], r.rules[i]] = [r.rules[i], r.rules[i - 1]];
    await saveRules(ctx, r);
  },
  'rule-down': async (ctx, el) => {
    if (!ctx.rules) return;
    const i = Number(el.dataset.i);
    if (i >= ctx.rules.rules.length - 1) return;
    const r = structuredClone(ctx.rules);
    [r.rules[i + 1], r.rules[i]] = [r.rules[i], r.rules[i + 1]];
    await saveRules(ctx, r);
  },
  'rule-del': async (ctx, el) => {
    if (!ctx.rules) return;
    const r = structuredClone(ctx.rules);
    r.rules.splice(Number(el.dataset.i), 1);
    await saveRules(ctx, r, 'Правило видалено');
  },
  'ex-new': (ctx) => {
    ctx.settings.addingEx = true;
    ctx.render();
    document.getElementById('e-name')?.focus();
  },
  'ex-cancel': (ctx) => {
    ctx.settings.addingEx = false;
    ctx.render();
  },
  'ex-add': async (ctx) => {
    if (!ctx.rules) return;
    const kind = val('e-kind');
    const v = val('e-val');
    const name = val('e-name') || v;
    if (!v) {
      ctx.toast('Вкажіть, що саме не записувати', true);
      return;
    }
    const pattern = kind === 'process' ? { process: v } : { title: v.includes('*') ? v : `*${v}*` };
    const r = structuredClone(ctx.rules);
    r.exclusions.push({ name, patterns: [pattern] });
    ctx.settings.addingEx = false;
    await saveRules(ctx, r, 'Виняток додано');
  },
  'ex-del': async (ctx, el) => {
    if (!ctx.rules) return;
    const r = structuredClone(ctx.rules);
    const [gone] = r.exclusions.splice(Number(el.dataset.i), 1);
    await saveRules(ctx, r, `Виняток «${gone?.name ?? ''}» прибрано`);
  },
};
