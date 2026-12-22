// Безпечне складання HTML: усе, що підставляється, екранується (заголовки вікон — чужий текст).
// Готові фрагменти позначаються Raw і вставляються як є.

export class Raw {
  constructor(public readonly s: string) {}
  toString(): string {
    return this.s;
  }
}

export const raw = (s: string): Raw => new Raw(s);

export function esc(v: unknown): string {
  return String(v ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

type Part = Raw | string | number | boolean | null | undefined | Part[];

function emit(v: Part): string {
  if (v instanceof Raw) return v.s;
  if (Array.isArray(v)) return v.map(emit).join('');
  if (v === null || v === undefined || v === false) return '';
  return esc(v);
}

export function html(strings: TemplateStringsArray, ...vals: Part[]): Raw {
  let out = strings[0];
  for (let i = 0; i < vals.length; i++) out += emit(vals[i]) + strings[i + 1];
  return new Raw(out);
}

/// Колір із правил потрапляє в style: пропускаємо лише #RRGGBB.
export function color(c: string | undefined, fallback = '#A3AFBA'): string {
  return c && /^#[0-9a-fA-F]{6}$/.test(c) ? c : fallback;
}
