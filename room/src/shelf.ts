// Як час стає книгами на полиці (макет «Як росте шафа» і «Специфікація для розробки»).
// Чиста логіка без SVG і DOM: її перевіряють тести в room/tests.

/** Книг на одній полиці. */
export const PER = 6;
/** Полиць у шафі. */
export const ROWS = 5;
/** Книг усередині шафи; решта стоїть зверху. */
export const INSIDE = PER * ROWS;
/** Книг зверху шафи (ще одна «полиця»). */
export const ON_TOP = PER;
/** Найвужча неповна книга, частка повної. */
export const MIN_FRAC = 0.45;

/**
 * Хвилин в одній книзі для всієї кімнати.
 * 5 хв, а якщо хоч одна категорія понад 3 год — 10 хв (так у макеті).
 * Далі за тим самим правилом, щоб будь-який день уміщався в шафу разом із верхом:
 * понад 6 год — 20 хв, понад 12 — 30, понад 18 — 40 (24 год = 36 книг).
 */
export function bookUnit(maxCategoryMinutes: number): number {
  for (const u of [5, 10, 20, 30, 40]) if (maxCategoryMinutes <= u * (INSIDE + ON_TOP)) return u;
  return 60;
}

export interface Book {
  /** Порядковий номер книги в шафі, від 0. */
  i: number;
  /** Полиця знизу, 0–4; 5 — зверху шафи. */
  row: number;
  /** Місце на полиці зліва, 0–5. */
  col: number;
  /** Ширина як частка повної книги: 1, а в останньої неповної — хвилини / одиниця, не менше 0,45. */
  frac: number;
  /** Чия книга: індекс програми в списку за спаданням часу. */
  app: number;
}

/**
 * Книги однієї шафи. `minutes` — час категорії в цілих хвилинах (як на табличці шафи),
 * `apps` — хвилини програм за спаданням. Книги заповнюють полиці знизу вгору, зліва направо;
 * книги однієї програми стоять поруч, програми йдуть за спаданням часу. Будь-який час від
 * 1 хв дає щонайменше одну книгу.
 */
export function shelfBooks(minutes: number, apps: number[], unit: number): Book[] {
  const m = Math.max(0, Math.round(minutes));
  const count = Math.min(INSIDE + ON_TOP, Math.ceil(m / unit));
  // Межі програм у хвилинах категорії: частки програм, зведені до часу на табличці.
  const sum = apps.reduce((a, b) => a + Math.max(0, b), 0);
  const bounds: number[] = [];
  let acc = 0;
  for (const a of apps) {
    acc += sum > 0 ? (Math.max(0, a) / sum) * m : 0;
    bounds.push(acc);
  }
  const owner = (at: number) => {
    const j = bounds.findIndex((b) => at < b);
    return j < 0 ? Math.max(0, apps.length - 1) : j;
  };
  const out: Book[] = [];
  for (let i = 0; i < count; i++) {
    const left = Math.min(unit, m - i * unit);
    out.push({
      i,
      row: Math.floor(i / PER),
      col: i % PER,
      frac: left >= unit ? 1 : Math.max(MIN_FRAC, left / unit),
      app: owner(i * unit + left / 2),
    });
  }
  return out;
}

/** Що вже стоїть на полицях: щоб анімувати лише нові книги. */
export interface BookState {
  day: string;
  unit: number;
  counts: Record<string, number>;
}

/**
 * Скільки книг шафи нові відносно попереднього показу. Перший показ, інший день чи
 * зміна масштабу — нових немає: книги просто стоять на місці.
 */
export function newBooks(prev: BookState | null, day: string, unit: number, cat: string, count: number): number {
  if (!prev || prev.day !== day || prev.unit !== unit) return 0;
  return Math.max(0, count - (prev.counts[cat] ?? 0));
}
