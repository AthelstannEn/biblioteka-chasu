// Формати часу й чисел українською.

export const MIN = 60_000;
export const HOUR = 3_600_000;

const MONTHS_GEN = ['січня', 'лютого', 'березня', 'квітня', 'травня', 'червня', 'липня', 'серпня', 'вересня', 'жовтня', 'листопада', 'грудня'];
const WEEKDAYS = ['Понеділок', 'Вівторок', 'Середа', 'Четвер', 'Пʼятниця', 'Субота', 'Неділя'];
export const WEEKDAYS_SHORT = ['Пн', 'Вт', 'Ср', 'Чт', 'Пт', 'Сб', 'Нд'];

/** Хвилини з мілісекунд (округлення до найближчої хвилини). */
export const mins = (ms: number): number => Math.round(ms / MIN);

/** «2:05» */
export function hm(min: number): string {
  min = Math.max(0, Math.round(min));
  return Math.floor(min / 60) + ':' + String(min % 60).padStart(2, '0');
}

/** «2 год 5 хв», «47 хв» */
export function long(min: number): string {
  min = Math.max(0, Math.round(min));
  return (min >= 60 ? Math.floor(min / 60) + ' год ' : '') + (min % 60) + ' хв';
}

/** Тривалість із мс: «<1 хв», «47 хв», «2 год 5 хв». */
export const dur = (ms: number): string => (ms < 30_000 ? '<1 хв' : long(mins(ms)));

/** Мілісекунди від місцевої півночі → «9:25». */
export function clockLocal(ms: number): string {
  const m = Math.floor(ms / MIN);
  return Math.floor(m / 60) % 24 + ':' + String(m % 60).padStart(2, '0');
}

/** UTC мс → «9:25» за зсувом поясу. */
export function clockUtc(utc: number, tzMin: number): string {
  const local = utc + tzMin * MIN;
  return clockLocal(((local % 86_400_000) + 86_400_000) % 86_400_000);
}

export function parseIso(iso: string): { y: number; m: number; d: number } {
  const [y, m, d] = iso.split('-').map(Number);
  return { y, m, d };
}

/** «Вівторок, 22 грудня» */
export function dayLabel(iso: string, weekday: number): string {
  const { m, d } = parseIso(iso);
  return `${WEEKDAYS[weekday]}, ${d} ${MONTHS_GEN[m - 1]}`;
}

export const monthGen = (m: number): string => MONTHS_GEN[m - 1];

/** «16–22 грудня» або «29 грудня – 4 січня» */
export function rangeLabel(a: string, b: string): string {
  const x = parseIso(a), y = parseIso(b);
  return x.m === y.m ? `${x.d}–${y.d} ${MONTHS_GEN[y.m - 1]}` : `${x.d} ${MONTHS_GEN[x.m - 1]} – ${y.d} ${MONTHS_GEN[y.m - 1]}`;
}

/** Українська множина: plural(3, ['пауза','паузи','пауз']) */
export function plural(n: number, forms: [string, string, string]): string {
  const a = Math.abs(n) % 100, b = a % 10;
  if (a > 10 && a < 20) return forms[2];
  if (b === 1) return forms[0];
  if (b >= 2 && b <= 4) return forms[1];
  return forms[2];
}

export function isoAdd(iso: string, days: number): string {
  const { y, m, d } = parseIso(iso);
  const t = new Date(Date.UTC(y, m - 1, d) + days * 86_400_000);
  return t.toISOString().slice(0, 10);
}

export function bytes(n: number): string {
  if (n < 1024 * 1024) return Math.max(1, Math.round(n / 1024)) + ' КБ';
  return (n / 1024 / 1024).toFixed(n < 10 * 1024 * 1024 ? 1 : 0).replace('.', ',') + ' МБ';
}
