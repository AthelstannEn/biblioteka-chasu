// Кімната: ізометрична сцена на SVG за макетом «Кімната: огляд дня».
// Геометрія перенесена з макета; розміри предметів беруться з реальних даних дня.

import type { CatMeta, DayView, Status } from './api';
import { clockLocal, hm, long, MIN, mins, plural } from './fmt';
import { color, esc, html, raw, Raw } from './h';
import { iconPath } from './icons';
import { bookUnit, newBooks, PER, ROWS, shelfBooks, type BookState } from './shelf';

export type Mood = 'evening' | 'day';

export interface Hit {
  key: string;
  x: number;
  y: number;
  w: number;
  hh: number;
  /** Контур у межах прямокутника (CSS clip-path), якщо предмет не прямокутний. */
  clip?: string;
  /** Категорія, яку відкриває клік (книга). */
  open?: string;
  title: string;
  value: string;
  rows: { a: string; b: string }[];
}

export interface RoomOut {
  svg: Raw;
  tags: Raw;
  hits: Hit[];
  sidebar: Raw;
  legend: Raw;
  card: Raw;
  paused: boolean;
  live: boolean;
  /** Що стоїть на полицях: передати в наступний renderRoom, щоб анімувати лише нові книги. */
  books: BookState;
}

const U = 46, OX = 780, OY = 312;
type Pt = [number, number];
const P = (x: number, y: number, z: number): Pt => [OX + (x - y) * U, OY + ((x + y) * U) / 2 - z * U];
const pts = (a: Pt[]) => a.map((p) => p[0].toFixed(1) + ',' + p[1].toFixed(1)).join(' ');
const shade = (h: string, k: number) =>
  '#' + [1, 3, 5].map((i) => Math.max(0, Math.min(255, Math.round(parseInt(h.slice(i, i + 2), 16) * k))).toString(16).padStart(2, '0')).join('');

class Polys {
  out: string[] = [];
  q(a: Pt[], f: string, o = 1) {
    this.out.push(`<polygon points="${pts(a)}" fill="${f}"${o !== 1 ? ` fill-opacity="${o}"` : ''}/>`);
  }
  box(x0: number, y0: number, z0: number, x1: number, y1: number, z1: number, t: string, r: string, l: string) {
    this.q([P(x0, y0, z1), P(x1, y0, z1), P(x1, y1, z1), P(x0, y1, z1)], t);
    this.q([P(x1, y0, z0), P(x1, y1, z0), P(x1, y1, z1), P(x1, y0, z1)], r);
    this.q([P(x0, y1, z0), P(x1, y1, z0), P(x1, y1, z1), P(x0, y1, z1)], l);
  }
  get s(): string {
    return this.out.join('');
  }
}

/** Прямокутник і контур (опукла оболонка) точок на екрані — для кнопки наведення. */
function outline(points: Pt[]): { x: number; y: number; w: number; hh: number; clip: string } {
  const ps = [...points].sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const cross = (o: Pt, a: Pt, b: Pt) => (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
  const half = (list: Pt[]) => {
    const h: Pt[] = [];
    for (const p of list) {
      while (h.length >= 2 && cross(h[h.length - 2], h[h.length - 1], p) <= 0) h.pop();
      h.push(p);
    }
    h.pop();
    return h;
  };
  const hull = [...half(ps), ...half([...ps].reverse())];
  const x = Math.min(...ps.map((p) => p[0])), y = Math.min(...ps.map((p) => p[1]));
  const w = Math.max(...ps.map((p) => p[0])) - x, hh = Math.max(...ps.map((p) => p[1])) - y;
  return { x, y, w, hh, clip: hull.map((p) => `${(p[0] - x).toFixed(1)}px ${(p[1] - y).toFixed(1)}px`).join(',') };
}

export function palette(mood: Mood) {
  const night = mood === 'evening';
  const c = night
    ? { halo: '#1B3039', sign: '#FBE9C6', plate: '#E2BC73', plateInk: '#2A1A0E', clockRim: '#C99A4B', clockFace: '#F7ECD3', clockInk: '#33261E', leaf: '#5E9A6B', shade: '#FFD98A', tag: '#FFF8E8', catRim: '#D5DEDA' }
    : { halo: '#CBDCD6', sign: '#FFF6E2', plate: '#F4DDA6', plateInk: '#2A1A0E', clockRim: '#A87434', clockFace: '#FFFBF0', clockInk: '#33261E', leaf: '#4F8F5F', shade: '#F6E7C4', tag: '#FFFDF6', catRim: '#5F5868' };
  const m = night
    ? { wL: '#2F5257', wR: '#274549', trimL: '#3C666B', trimR: '#33595D', edge: '#1D3539', fl: '#9A673F', fl2: '#8E5D38', flE: '#5F3B22', top: '#A9713F', r: '#8B5831', l: '#744726', nich: '#3B2417', shelf: '#6A4326', corn: '#5B351D', sky: '#24365E', sky2: '#3A4E7D', hill: '#1B2A47', frame: '#C08A52', rug: '#7C3646', rug2: '#C98C5A', step: '#F3D9B0' }
    : { wL: '#A9C6B8', wR: '#9ABAAC', trimL: '#C4DACE', trimR: '#B5CFC1', edge: '#7FA091', fl: '#DDB07C', fl2: '#D4A56F', flE: '#A8784A', top: '#D79F63', r: '#BE8449', l: '#A8703A', nich: '#6E4526', shelf: '#99683A', corn: '#7A4722', sky: '#9FD3EC', sky2: '#D6EEF6', hill: '#7FB585', frame: '#F6E8CC', rug: '#B4574F', rug2: '#F2C68E', step: '#FFF1D6' };
  return { c, m, night };
}

/** Розбити назву полиці на два рядки якомога рівніше. */
export function splitName(name: string): [string, string] {
  const w = name.split(' ');
  if (w.length < 2) return ['', name];
  let best: [string, string] = ['', name], score = Infinity;
  for (let i = 1; i < w.length; i++) {
    const a = w.slice(0, i).join(' '), b = w.slice(i).join(' ');
    const s = Math.max(a.length, b.length);
    if (s < score) { score = s; best = [a, b]; }
  }
  return best;
}

/** Місця шаф: 4 на лівій стіні, 4 на правій, ширина 1,6 і проміжок 0,12 клітинки (макет). */
const SLOTS: { w: 'L' | 'R'; t: number }[] = [
  { w: 'L', t: 0.85 }, { w: 'L', t: 2.57 }, { w: 'L', t: 6.5 }, { w: 'L', t: 8.22 },
  { w: 'R', t: 0.82 }, { w: 'R', t: 2.54 }, { w: 'R', t: 6.6 }, { w: 'R', t: 8.32 },
];
const PREFERRED: Record<string, number> = { data: 0, docs: 1, proto: 2, learning: 3, meetings: 4, comms: 5, browser: 6, other: 7 };

export function assignSlots(cats: CatMeta[]): (CatMeta & { slot: number })[] {
  const used = new Set<number>();
  const out: (CatMeta & { slot: number })[] = [];
  for (const c of cats) {
    const p = PREFERRED[c.id];
    if (p !== undefined && !used.has(p)) { used.add(p); out.push({ ...c, slot: p }); }
  }
  for (const c of cats) {
    if (out.some((o) => o.id === c.id)) continue;
    const free = SLOTS.findIndex((_, i) => !used.has(i));
    if (free < 0) break; // більше 8 полиць кімната не вміщає; решта видно в «Графіках»
    used.add(free);
    out.push({ ...c, slot: free });
  }
  return out;
}

interface Arc { a: number; b: number; key: string }

/** Стрічка дня для годинника: останні 12 годин до `end`, суміжні шматки однієї категорії злиті. */
export function dayArcs(v: DayView, end: number): Arc[] {
  const from = Math.max(0, end - 12 * 60 * MIN);
  const arcs: Arc[] = [];
  for (const s of v.segs) {
    if (s.k === 2) continue;
    const a = Math.max(s.s, from), b = Math.min(s.e, end);
    if (b <= a) continue;
    const key = s.k === 1 ? 'p' : s.c;
    const last = arcs[arcs.length - 1];
    if (last && last.key === key && a - last.b < 2 * MIN) last.b = Math.max(last.b, b);
    else arcs.push({ a, b, key });
  }
  return arcs.filter((x) => x.b - x.a >= MIN);
}

export function renderRoom(v: DayView, st: Status, mood: Mood, motion: boolean, endDismissed: boolean, prev: BookState | null = null): RoomOut {
  const { c, m, night } = palette(mood);
  const S = v.summary;
  const hasData = S.active_ms > 0;
  const isEmpty = !hasData;
  const paused = v.today && st.paused;
  const catById = new Map(v.categories.map((k) => [k.id, k]));
  const catMin = new Map(S.categories.map((k) => [k.id, mins(k.ms)]));
  const appsBy = new Map<string, [string, number][]>();
  for (const a of S.apps) {
    const list = appsBy.get(a.category) ?? [];
    list.push([a.app, a.ms / MIN]);
    appsBy.set(a.category, list);
  }

  const polys = new Polys();
  const A = polys;
  const W = 5.2;
  A.box(0, 0, -0.28, 10, 10, 0, m.fl, m.flE, shade(m.flE, 0.85));
  for (let i = 0; i < 10; i += 2) A.q([P(0, i, 0), P(10, i, 0), P(10, i + 1, 0), P(0, i + 1, 0)], m.fl2);
  A.q([P(0, 0, 0), P(0, 10, 0), P(0, 10, W), P(0, 0, W)], m.wL);
  A.q([P(0, 0, 0), P(10, 0, 0), P(10, 0, W), P(0, 0, W)], m.wR);
  A.q([P(0, 0, W), P(0, 10, W), P(-0.25, 10, W), P(-0.25, -0.25, W), P(10, -0.25, W), P(10, 0, W)], m.trimL);
  A.q([P(-0.25, 10, 0), P(0, 10, 0), P(0, 10, W), P(-0.25, 10, W)], m.edge);
  A.q([P(10, -0.25, 0), P(10, 0, 0), P(10, 0, W), P(10, -0.25, W)], m.edge);
  A.q([P(0, 0, 4.7), P(0, 10, 4.7), P(0, 10, 4.85), P(0, 0, 4.85)], m.trimL);
  A.q([P(0, 0, 4.7), P(10, 0, 4.7), P(10, 0, 4.85), P(0, 0, 4.85)], m.trimR);
  // вікно
  const wq = (a: number, b: number, z0: number, z1: number, col: string, o = 1) => A.q([P(0, a, z0), P(0, b, z0), P(0, b, z1), P(0, a, z1)], col, o);
  wq(4.5, 6.1, 1.3, 4.45, m.frame); wq(4.62, 5.98, 1.42, 4.33, m.sky); wq(4.62, 5.98, 1.42, 2.7, m.sky2);
  A.q([P(0, 4.62, 1.42), P(0, 5.98, 1.42), P(0, 5.98, 2.0), P(0, 5.5, 2.35), P(0, 5.1, 2.0), P(0, 4.62, 2.3)], m.hill);
  if (night) ([[5.0, 3.8], [5.7, 3.5], [5.35, 4.1], [4.85, 3.2]] as const).forEach(([y, z]) => wq(y, y + 0.06, z, z + 0.06, '#FFF3C9'));
  const disc: Pt[] = [];
  for (let i = 0; i < 16; i++) disc.push(P(0, 5.62 + 0.2 * Math.cos((i * Math.PI) / 8), 3.75 + 0.2 * Math.sin((i * Math.PI) / 8)));
  A.q(disc, night ? '#FFF0C2' : '#FFE27A');
  wq(5.26, 5.34, 1.42, 4.33, m.frame); wq(4.62, 5.98, 2.85, 2.93, m.frame);
  A.box(0, 4.4, 1.15, 0.3, 6.2, 1.3, m.frame, shade(m.frame, 0.85), shade(m.frame, 0.7));
  if (!night) A.q([P(1.4, 4.5, 0), P(4.6, 4.9, 0), P(4.6, 6.7, 0), P(1.4, 6.1, 0)], '#FFF4C8', 0.5);

  // шафи й книги: 1 книга = 5 хв (понад 3 год у будь-якій шафі — 10 хв), 6 книг на полиці, 5 полиць,
  // третя година зверху шафи. Шафи малюються від кута кімнати до глядача, кожна повністю
  // (корпус, книги, стінки, напис), щоб ближча перекривала дальшу, а не навпаки.
  const DD = 0.8, TOP = 4.32, Z0 = 0.78, RH = 0.575, OP = 0.505, BW = 0.226, SW = 1.6;
  const shelves = assignSlots(v.categories).sort((p, q) => SLOTS[p.slot].t - SLOTS[q.slot].t);
  const bookMin = bookUnit(Math.max(0, ...catMin.values()));
  const books: BookState = { day: v.day, unit: bookMin, counts: {} };
  const hits: Hit[] = [];
  const cabinets: string[] = [];
  for (const k of shelves) {
    const slot = SLOTS[k.slot];
    const L = slot.w === 'L', t0 = slot.t, t1 = slot.t + SW;
    const M = (t: number, d: number, z: number) => (L ? P(d, t, z) : P(t, d, z));
    const front = L ? m.r : m.l, side = L ? m.l : m.r;
    const kc = color(k.color);
    const C = new Polys();
    const fq = (a: number, b: number, z0: number, z1: number, d: number, cl: string, o = 1) => C.q([M(a, d, z0), M(b, d, z0), M(b, d, z1), M(a, d, z1)], cl, o);
    C.q([M(t0, 0, TOP), M(t1, 0, TOP), M(t1, DD, TOP), M(t0, DD, TOP)], m.top);
    fq(t0, t1, 0, TOP, DD, front);
    C.q([M(t1, 0, 0), M(t1, DD, 0), M(t1, DD, TOP), M(t1, 0, TOP)], side);
    const minutes = catMin.get(k.id) ?? 0;
    const apps = (appsBy.get(k.id) ?? []).sort((p, q) => q[1] - p[1]);
    const list = shelfBooks(minutes, apps.map((a) => a[1]), bookMin);
    books.counts[k.id] = list.length;
    const fresh = motion ? newBooks(prev, v.day, bookMin, k.id, list.length) : 0;
    for (let row = 0; row <= ROWS; row++) {
      const z = row < ROWS ? Z0 + row * RH : TOP, d = row < ROWS ? DD - 0.02 : DD - 0.2, dp = row < ROWS ? 0.1 : 0.2;
      if (row < ROWS) {
        fq(t0 + 0.08, t1 - 0.08, z, z + OP, DD, m.nich);
        C.q([M(t0 + 0.08, DD, z), M(t1 - 0.08, DD, z), M(t1 - 0.3, DD - 0.26, z), M(t0 + 0.08, DD - 0.26, z)], m.shelf);
      }
      // Книги стоять зліва направо на екрані; на лівій стіні це від дальнього краю шафи.
      const onRow = list.filter((b) => b.row === row).map((b) => {
        const w = BW * b.frac;
        const x = L ? t1 - 0.12 - b.col * BW - w : t0 + 0.12 + b.col * BW;
        return { b, x, w, h: 0.37 + [0, 0.06, 0.03, 0.08, 0.05][(b.i * 3 + row) % 5], c: shade(kc, [1, 0.72, 1.22][b.app % 3]) };
      });
      // У межах полиці — від дальньої книги до ближчої (x уздовж стіни росте до глядача).
      onRow.sort((p, q) => p.x - q.x).forEach((o) => {
        const isNew = o.b.i >= list.length - fresh;
        if (isNew) C.out.push(`<g class="bt-book" style="animation-delay:${(o.b.i - (list.length - fresh)) * 60}ms">`);
        C.q([M(o.x, d, z + o.h), M(o.x + o.w, d, z + o.h), M(o.x + o.w, d - dp, z + o.h), M(o.x, d - dp, z + o.h)], '#F3E6C6');
        if (row === ROWS) C.q([M(o.x + o.w, d - 0.2, z), M(o.x + o.w, d, z), M(o.x + o.w, d, z + o.h), M(o.x + o.w, d - 0.2, z + o.h)], shade(o.c, 0.7));
        fq(o.x, o.x + o.w, z, z + o.h, d, L ? o.c : shade(o.c, 0.95));
        fq(o.x + o.w - 0.03, o.x + o.w, z, z + o.h, d, shade(o.c, 0.62));
        if (o.w > 0.15) fq(o.x + 0.04, o.x + o.w - 0.065, z + o.h * 0.6, z + o.h * 0.78, d, '#FFF4DA', 0.85);
        if (isNew) C.out.push('</g>');
      });
    }
    fq(t0, t0 + 0.08, Z0, 3.66, DD, front);
    fq(t1 - 0.08, t1, Z0, 3.66, DD, front);
    fq(t0, t1, 3.66, TOP, DD, m.corn);
    fq(t0, t1, 3.6, 3.68, DD, kc);
    const a = M((t0 + t1) / 2, DD, 3.98), bb = M((t0 + t1) / 2, DD, 0.4), sk = L ? -0.5 : 0.5;
    const [l1, l2] = splitName(k.name);
    const nameY = l1 ? a[1] : a[1] - 6;
    cabinets.push(
      `<g data-cab="${esc(k.id)}">` + C.s +
        html`<g transform="matrix(1 ${sk} 0 1 ${a[0].toFixed(1)} ${nameY.toFixed(1)})"><text x="0" y="-3" text-anchor="middle" font-size="11.5" font-weight="800" fill="${c.sign}">${l1}</text><text x="0" y="10" text-anchor="middle" font-size="11.5" font-weight="800" fill="${c.sign}">${l2}</text></g>` +
        html`<g transform="matrix(1 ${sk} 0 1 ${bb[0].toFixed(1)} ${bb[1].toFixed(1)})"><rect x="-31" y="-13" width="62" height="25" rx="5" fill="${c.plate}"/><path d="${iconPath(k.icon)}" transform="translate(-27 -8) scale(.68)" fill="none" stroke="${c.plateInk}" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"/><text x="10" y="5" text-anchor="middle" font-size="14" font-weight="800" fill="${c.plateInk}">${hm(minutes)}</text></g>`.s +
        '</g>',
    );
    // Наведення — точно за контуром шафи (разом із книгами зверху), щоб підказка стала поруч, а не на ній.
    const zTop = list.some((b) => b.row === ROWS) ? TOP + 0.48 : TOP;
    const corners: Pt[] = [];
    for (const t of [t0, t1]) for (const dd of [0, DD]) for (const zz of [0, zTop]) corners.push(M(t, dd, zz));
    hits.push({
      key: 'cat:' + k.id,
      ...outline(corners),
      open: minutes > 0 ? k.id : undefined,
      title: k.name,
      value: minutes > 0 ? long(minutes) : 'Немає записів',
      rows: apps.slice(0, 5).map(([app, mm]) => ({ a: app, b: long(mins(mm * MIN)) })),
    });
  }

  // тумба під годинником
  const B = new Polys();
  B.box(4.35, 0, 0, 5.95, 0.7, 1.15, m.top, m.r, m.l);
  B.q([P(4.45, 0.7, 0.15), P(5.11, 0.7, 0.15), P(5.11, 0.7, 1), P(4.45, 0.7, 1)], shade(m.l, 0.82));
  B.q([P(5.19, 0.7, 0.15), P(5.85, 0.7, 0.15), P(5.85, 0.7, 1), P(5.19, 0.7, 1)], shade(m.l, 0.82));

  // годинник: стрілки показують «зараз» (або кінець запису для минулого дня)
  const ck = P(4.97, 0, 3.62);
  const endLocal = v.today ? v.now_local : (v.segs.filter((s) => s.k === 0).pop()?.e ?? 0);
  const nowMin = Math.floor(endLocal / MIN);
  const R = 37, e = 0.012;
  const g = (vMs: number) => ((vMs / MIN) / 720) * 2 * Math.PI - Math.PI / 2;
  const pp = (ang: number) => (R * Math.cos(ang)).toFixed(2) + ' ' + (R * Math.sin(ang)).toFixed(2);
  const arcs = dayArcs(v, endLocal)
    .map((x) => {
      const col = x.key === 'p' ? '#CFC4AE' : color(catById.get(x.key)?.color);
      const a0 = g(x.a) + e, a1 = g(Math.min(x.b, x.a + 719 * MIN)) - e;
      const large = a1 - a0 > Math.PI ? 1 : 0;
      return `<path d="M${pp(a0)}A${R} ${R} 0 ${large} 1 ${pp(Math.max(a0, a1))}" fill="none" stroke="${col}" stroke-width="13"/>`;
    })
    .join('');

  // підлога: килим, сліди, стіл, крісло, коробки
  const F = new Polys();
  const rug = (d: number, cl: string) => F.q([P(2.2 + d, 5 + d, 0), P(7.9 - d, 5 + d, 0), P(7.9 - d, 9.3 - d, 0), P(2.2 + d, 9.3 - d, 0)], cl);
  rug(0, m.rug2); rug(0.14, m.rug); rug(0.4, m.rug2); rug(0.46, m.rug);
  const swn = S.switches;
  const per = swn > 400 ? 20 : 10;
  const N = isEmpty ? 0 : Math.round(swn / per);
  const ring = Math.max(31, N);
  for (let i = 0; i < N; i++) {
    const ang = -2.2 + (i / ring) * 2 * Math.PI, off = i % 2 ? 0.13 : -0.13, ex = 2.15 + off, ey = 1.45 + off;
    const cx = 5.05 + ex * Math.cos(ang), cy = 7.15 + ey * Math.sin(ang), dx = -2.15 * Math.sin(ang), dy = 1.45 * Math.cos(ang), n = Math.hypot(dx, dy), ux = dx / n, uy = dy / n;
    const foot = (o: number, rl: number, rw: number) => {
      const r: Pt[] = [];
      for (let j = 0; j < 10; j++) {
        const t = (j * Math.PI) / 5, u = o + rl * Math.cos(t), vv = rw * Math.sin(t);
        r.push(P(cx + ux * u - uy * vv, cy + uy * u + ux * vv, 0));
      }
      F.q(r, m.step, 0.92);
    };
    foot(0.06, 0.11, 0.075); foot(-0.12, 0.055, 0.055);
  }
  F.q([P(3.8, 3.3, 0), P(6.8, 3.3, 0), P(6.8, 4.75, 0), P(3.8, 4.75, 0)], '#000', 0.16);
  ([[4.0, 3.25], [6.3, 3.25], [4.0, 4.25], [6.3, 4.25]] as const).forEach(([x, y]) => F.box(x, y, 0, x + 0.2, y + 0.2, 1.05, m.top, m.r, m.l));
  F.box(3.9, 3.15, 1.0, 6.6, 4.55, 1.18, m.top, m.r, m.l);
  const ar = ['#D9785A', '#BF5F43', '#A44C33'] as const;
  F.q([P(8.2, 6.4, 0), P(9.8, 6.4, 0), P(9.8, 8.1, 0), P(8.2, 8.1, 0)], '#000', 0.16);
  F.box(8.15, 6.3, 0, 9.65, 6.65, 1.55, ...ar); F.box(8.15, 6.65, 0, 8.45, 7.75, 0.95, ...ar); F.box(8.45, 6.65, 0, 9.35, 7.7, 0.55, '#E89478', ar[1], ar[2]); F.box(9.35, 6.65, 0, 9.65, 7.75, 0.95, ...ar);
  // коробки: 1 = 10 перетягувань; понад 120 — ящик на 100
  const dr = st.count_mouse || S.inputs.drags > 0 ? S.inputs.drags : 0;
  const crates = dr > 120;
  const unit = crates ? 100 : 10;
  const nb = isEmpty ? 0 : Math.min(12, Math.floor(dr / unit));
  const part = isEmpty || nb >= 12 ? 0 : (dr % unit) / unit;
  const z = 0.56, spots: [number, number, number][] = [];
  [0, 1].forEach((lv) => [0, 1].forEach((yy) => [0, 1, 2].forEach((xx) => spots.push([8 + xx * 0.62, 2.5 + yy * 0.62, lv * z]))));
  const bx = (sx: number, sy: number, sz: number, h: number, open: boolean) => {
    if (crates && !open) {
      F.box(sx, sy, sz, sx + z, sy + z, sz + z * h, '#B9884F', '#9C6E3C', '#82592F');
      F.q([P(sx, sy + z, sz + 0.17), P(sx + z, sy + z, sz + 0.17), P(sx + z, sy + z, sz + 0.22), P(sx, sy + z, sz + 0.22)], '#5E3F20', 0.6);
      F.q([P(sx, sy + z, sz + 0.36), P(sx + z, sy + z, sz + 0.36), P(sx + z, sy + z, sz + 0.41), P(sx, sy + z, sz + 0.41)], '#5E3F20', 0.6);
      return;
    }
    F.box(sx, sy, sz, sx + z, sy + z, sz + z * h, open ? '#8A5F37' : '#D9AE7B', '#C4935D', '#A97B49');
    if (!open) {
      F.q([P(sx + 0.22, sy, sz + z), P(sx + 0.34, sy, sz + z), P(sx + 0.34, sy + z, sz + z), P(sx + 0.22, sy + z, sz + z)], '#F0D9AC');
      F.q([P(sx + 0.22, sy + z, sz + z), P(sx + 0.34, sy + z, sz + z), P(sx + 0.34, sy + z, sz + 0.34), P(sx + 0.22, sy + z, sz + 0.34)], '#D8BC8A');
    }
  };
  for (let i = 0; i < nb; i++) bx(...spots[i], 1, false);
  if (part > 0.05) bx(...spots[nb], part, true);

  const tr = (x: number, y: number, z0: number) => {
    const p = P(x, y, z0);
    return `translate(${p[0].toFixed(1)} ${p[1].toFixed(1)})`;
  };
  const at = { globe: tr(4.8, 0.35, 1.15), vase: tr(5.6, 0.35, 1.15), plant: tr(9.5, 9.5, 0), lamp: tr(5.15, 3.45, 1.18), openbook: tr(5.75, 4.0, 1.18), candle: tr(4.4, 4.0, 1.18), lib: tr(7.35, 4.3, 0), cat: tr(5.05, 7.15, 0) };

  // свічка: 1 px = 1 хв найдовшого фокусу, поділка кожні 15 хв; понад 90 хв — друга свічка
  const focus = S.longest_focus;
  const focusMin = focus ? mins(focus.end_ms - focus.start_ms) : 0;
  const lit = hasData && !paused;
  const candle = (h: number, dx: number, dy: number, flame: boolean) => {
    const marks = [];
    for (let v15 = 15; v15 < h; v15 += 15) marks.push(`<path d="M-7 ${-2 - v15}h9" stroke="#8A5A1F" stroke-width="2"/>`);
    return `<g transform="translate(${dx} ${dy})"><ellipse cx="0" cy="0" rx="17" ry="8" fill="#B98A3E"/><ellipse cx="0" cy="-2" rx="13" ry="5.5" fill="#8C642A"/><rect x="-7" y="${-2 - h}" width="14" height="${h}" rx="3" fill="#F7E9C8"/>${marks.join('')}${
      flame ? `<g transform="translate(0 ${-2 - h})"><g class="bt-flame"><path d="M0 0C-9 -8 -4 -16 0 -25C4 -16 9 -8 0 0z" fill="#FF9B3D"/><path d="M0 -1C-4 -6 -2 -10 0 -15C2 -10 4 -6 0 -1z" fill="#FFE9A3"/></g></g>` : ''
    }</g>`;
  };
  const h1 = isEmpty ? 14 : Math.max(6, Math.min(90, focusMin || 6));
  let candles = candle(h1, 0, 0, lit);
  if (focusMin > 90) candles = candle(Math.min(90, focusMin - 90), -26, 10, lit) + candles;

  // кіт не спить, поки день триває й іде запис
  const lastEnd = v.segs.filter((s) => s.k === 0).pop()?.e ?? 0;
  const catAwake = isEmpty || (v.today && st.running && !st.paused && v.now_local - lastEnd < 5 * MIN);

  const pauses = S.pauses;
  const pauseMin = mins(S.pause_ms);
  const longestPause = pauses.reduce((mx, p) => Math.max(mx, p.end_ms - p.start_ms), 0);

  const lp = P(5.15, 3.45, 2), cp = P(4.4, 4.0, 2.3), sp = P(5.3, 0.6, 3.2), wp = P(0.6, 3.3, 3);
  const lights = [
    { x: lp[0], y: lp[1], rx: 210, ry: 150 },
    { x: sp[0], y: sp[1], rx: 170, ry: 150 },
    { x: wp[0], y: wp[1], rx: 200, ry: 160 },
    ...(lit ? [{ x: cp[0], y: cp[1], rx: 100, ry: 90 }] : []),
  ];

  const firstLocal = v.segs.find((s) => s.k === 0)?.s;
  const obj = (key: string, x: number, y: number, z0: number, w: number, hh: number, title: string, value: string, rows: { a: string; b: string }[]) => {
    const p = P(x, y, z0);
    hits.push({ key, x: p[0] - w / 2, y: p[1] - hh, w, hh, title, value, rows });
  };
  if (hasData) {
    obj('clock', 4.97, 0, 2.45, 84, 112, 'Стрічка дня', (firstLocal !== undefined ? clockLocal(firstLocal) : '') + '–' + clockLocal(endLocal), [
      { a: 'Активно', b: long(mins(S.active_ms)) },
      { a: 'Паузи', b: long(pauseMin) },
    ]);
    obj('steps', 2.9, 7.6, -0.3, 110, 80, 'Перемикання між вікнами', swn + ' ' + plural(swn, ['раз', 'рази', 'разів']), [
      { a: 'У середньому', b: Math.round(S.switches_per_hour) + ' на годину' },
      { a: 'Один слід', b: per + ' перемикань' },
    ]);
    obj('boxes', 8.9, 3.4, -0.3, 130, 96, 'Перетягування мишею', st.count_mouse ? dr + ' ' + plural(dr, ['раз', 'рази', 'разів']) : 'Не рахуються', [
      { a: crates ? 'Ящиків по 100' : 'Повних коробок', b: String(nb) },
    ]);
    obj('candle', 4.4, 4.0, 1, 50, 100, 'Найдовший фокус', focus ? long(focusMin) : 'Ще не було', focus
      ? [{ a: catById.get(focus.category)?.name ?? focus.category, b: clockUtcRange(focus.start_ms, focus.end_ms, v.tz_min) }]
      : [{ a: 'Фокус', b: '15+ хв в одній полиці' }]);
    obj('cat', 5.05, 7.15, -0.5, 110, 74, 'Паузи', long(pauseMin), [
      { a: 'Кількість', b: String(pauses.length) },
      { a: 'Найдовша', b: long(mins(longestPause)) },
    ]);
  }

  const catSvg = catAwake ? CAT_AWAKE(c.catRim) : CAT_SLEEP(c.catRim);
  const svg = raw(`<svg width="1280" height="800" viewBox="0 0 1280 800" aria-hidden="true" style="position:absolute;left:0;top:0;display:block">
<defs><radialGradient id="glow"><stop offset="0" stop-color="#FFC966" stop-opacity=".55"/><stop offset=".45" stop-color="#FFB347" stop-opacity=".18"/><stop offset="1" stop-color="#FFB347" stop-opacity="0"/></radialGradient></defs>
<ellipse cx="780" cy="556" rx="484" ry="240" fill="${c.halo}"/>
${polys.s}
${cabinets.join('')}
${B.s}
<g transform="matrix(.84 .42 0 .84 ${ck[0].toFixed(1)} ${ck[1].toFixed(1)})">
<circle r="50" fill="${c.clockRim}"/><circle r="45" fill="${c.clockFace}"/>${arcs}
<g fill="${c.clockInk}" font-size="12.5" font-weight="800" text-anchor="middle"><text x="0" y="-18">12</text><text x="24" y="4">3</text><text x="0" y="28">6</text><text x="-24" y="4">9</text></g>
<g stroke="${c.clockInk}" stroke-width="3" stroke-linecap="round"><path d="M0 0V-15" transform="rotate(${((nowMin % 720) / 2).toFixed(1)})"/><path d="M0 0V-24" transform="rotate(${(nowMin % 60) * 6})" stroke-width="2"/></g>
<circle r="3" fill="${c.clockInk}"/></g>
${F.s}
<g transform="${at.globe}"><path d="M-9 0h18l-3-5h-12z" fill="#5B3823"/><circle cx="0" cy="-19" r="14" fill="#4E8C96"/><path d="M-10 -26q6 -5 10 0q-1 6 -7 7q-5 -2 -3 -7zM2 -18q8 -3 10 3q-3 8 -8 7q-4 -4 -2 -10z" fill="#A8C686"/><path d="M-12 -32a18 18 0 0 0 24 26" fill="none" stroke="#C99A4B" stroke-width="2.5"/></g>
<g transform="${at.vase}"><path d="M-8 0h16l3 -16h-22z" fill="#C4694A"/><path d="M0 -15C-3 -30 -16 -30 -18 -40C-6 -42 0 -32 0 -15C2 -34 8 -44 18 -44C18 -32 8 -28 0 -15C0 -30 -4 -42 2 -54C8 -42 4 -28 0 -15z" fill="${c.leaf}"/></g>
<g transform="${at.plant}"><ellipse cx="0" cy="2" rx="22" ry="8" fill="#000" fill-opacity=".18"/><path d="M-17 -22h34l-5 24h-24z" fill="#C4694A"/><path d="M-19 -28h38v8h-38z" fill="#D67F5C"/><path d="M0 -26C-8 -52 -34 -48 -38 -70C-14 -72 -2 -52 0 -26C4 -60 22 -74 40 -72C38 -50 18 -46 0 -26C-6 -60 -14 -82 -2 -104C14 -84 8 -54 0 -26z" fill="${c.leaf}"/><path d="M0 -28C-2 -60 -2 -80 -2 -98M0 -28C10 -50 22 -62 34 -68M0 -28C-10 -48 -22 -58 -32 -66" fill="none" stroke="#000" stroke-opacity=".18" stroke-width="2"/></g>
<g transform="${at.lamp}"><path d="M-10 0h20l-4 -5h-12z" fill="#7A5A2C"/><path d="M0 -4V-30" stroke="#C99A4B" stroke-width="4"/><path d="M-19 -28h38l-9 -24h-20z" fill="${c.shade}"/></g>
<g transform="${at.openbook}"><path d="M0 2L-24 -10L-2 -21L22 -9z" fill="#6A3E2A"/><path d="M-1 0L-22 -10L-11 -16L10 -5z" fill="#F6EBD0"/><path d="M0 -1L10 -5L-11 -16L-1 -20L20 -9z" fill="#E7D8B4"/></g>
<g transform="${at.candle}">${candles}</g>
<g transform="${at.lib}">${LIBRARIAN}</g>
<g transform="${at.cat}"><ellipse cx="0" cy="8" rx="52" ry="23" fill="#000" fill-opacity=".2"/><ellipse cx="0" cy="3" rx="50" ry="22" fill="#2F6F78"/><ellipse cx="0" cy="-2" rx="44" ry="17" fill="#418C95"/>${catSvg}</g>
${night ? `<g style="mix-blend-mode:screen">${lights.map((g2) => `<ellipse cx="${g2.x.toFixed(1)}" cy="${g2.y.toFixed(1)}" rx="${g2.rx}" ry="${g2.ry}" fill="url(#glow)"/>`).join('')}</g>` : ''}
${paused ? '<rect x="300" y="48" width="980" height="752" fill="#0D151C" fill-opacity=".55"/>' : ''}
</svg>`);

  // ярлики на підлозі
  const tg = (x: number, y: number, z0: number, text: string) => {
    const p = P(x, y, z0);
    return html`<div class="tag" style="left:${Math.round(p[0])}px;top:${Math.round(p[1])}px;background:${c.tag}">${text}</div>`;
  };
  const showTags = hasData && !paused;
  const tags = showTags
    ? html`${focus ? tg(3.9, 4.9, 2.2, 'Фокус ' + long(focusMin)) : ''}${st.count_mouse && dr > 0 ? tg(9.6, 4.35, 0, dr + ' ' + plural(dr, ['перетягування', 'перетягування', 'перетягувань'])) : ''}${tg(5.05, 7.15, -0.62, 'Паузи ' + hm(pauseMin))}${swn > 0 ? tg(2.35, 8.6, 0.1, swn + ' ' + plural(swn, ['перемикання', 'перемикання', 'перемикань'])) : ''}`
    : raw('');

  // бічна панель
  const sorted = S.categories.filter((k) => k.ms >= MIN / 2);
  const maxMs = sorted.reduce((a, k) => Math.max(a, k.ms), 1);
  const row3 = (k: (typeof sorted)[number]) => {
    const meta = catById.get(k.id);
    const col = color(k.color);
    return html`<button class="k sidecat" data-open="${k.id}" type="button" title="Відкрити полицю">
<div class="ic" style="background:${col}"><svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="#1B1511" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${iconPath(meta?.icon)}"/></svg></div>
<div class="nm">${k.name}</div><div class="serif tm">${hm(mins(k.ms))}</div>
<div class="tr"><div style="width:${Math.max(2, Math.round((k.ms / maxMs) * 100))}%;background:${col}"></div></div></button>`;
  };
  const restRow = (k: (typeof sorted)[number]) =>
    html`<button class="k siderest" data-open="${k.id}" type="button"><svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${iconPath(catById.get(k.id)?.icon)}"/></svg><div style="flex-grow:1;font-weight:700;text-align:left">${k.name}</div><div style="font-weight:800">${hm(mins(k.ms))}</div></button>`;

  const focusPanel = focus
    ? html`<div class="serif" style="font-size:26px;line-height:1.15">${long(focusMin)}</div><div style="font-weight:600">${catById.get(focus.category)?.name ?? focus.category}, ${clockUtcRange(focus.start_ms, focus.end_ms, v.tz_min)}</div>`
    : html`<div class="serif" style="font-size:26px;line-height:1.15">Ще не було</div><div style="font-weight:600">Фокус — 15+ хв в одній полиці</div>`;

  const sidebar = html`<aside class="side">
<div><div class="muted" style="font-weight:700">${v.today ? 'Сьогодні, ' : ''}${dateText(v)}</div>
<h1 class="serif" style="margin:6px 0 0;font-size:42px;line-height:1;white-space:nowrap">${long(mins(S.active_ms))}</h1>
<div class="muted" style="margin-top:4px;font-weight:700">активного часу</div></div>
${hasData ? html`<div style="display:flex;flex-direction:column;gap:12px">${sorted.slice(0, 3).map(row3)}</div>
<div style="padding:12px 14px;border-radius:10px;background:var(--panel)"><div class="muted" style="font-weight:700">Найдовший фокус</div>${focusPanel}</div>
<div style="display:flex;flex-direction:column;gap:7px">${sorted.slice(3).map(restRow)}</div>` : ''}
</aside>`;

  const legend = hasData
    ? html`<div class="legend"><div style="font-weight:800;color:var(--ink)">Як читати кімнату</div><div>1 книга: ${bookMin} хв, повна полиця: ${shelfText(bookMin * PER)}</div><div>Відтінок книги: інша програма</div><div>Поділка свічки: 15 хв фокусу</div><div>1 коробка: ${crates ? '100' : '10'} перетягувань</div><div>1 слід: ${per} перемикань вікон</div></div>`
    : raw('');

  // картки: порожньо, пауза, минулий день
  let card = raw('');
  if (paused) {
    const since = st.paused_since_ms ? clockUtcRange(st.paused_since_ms, null, st.tz_min) : '';
    const until = st.paused_until_ms ? ' до ' + clockUtcRange(st.paused_until_ms, null, st.tz_min) : '';
    const nextHour = Math.ceil((st.now_ms + 60_000) / 3_600_000) * 3_600_000;
    card = html`<section class="card" style="left:570px;top:350px;width:420px;padding:24px 28px 26px">
<h2>Запис на паузі${since ? ' з ' + since : ''}${until}</h2>
<p>Вікна, кліки й час зараз не записуються. Цей проміжок не потрапить у звіт.</p>
<div class="row" style="margin-top:18px"><button class="pbtn" type="button" data-act="resume">Продовжити</button>${st.paused_until_ms ? '' : html`<button class="pbtn line" type="button" data-act="pause-until" data-until="${nextHour}">Продовжити о ${clockUtcRange(nextHour, null, st.tz_min)}</button>`}</div></section>`;
  } else if (isEmpty && v.today) {
    card = html`<section class="card" style="left:540px;top:398px;width:480px">
<h2>Полиці ще порожні</h2>
<p>Перші книги з’являться за кілька хвилин після старту. Записуємо назви програм і вікон, час у них, кількість кліків та перетягувань.</p>
<p style="margin-top:8px">Не записуємо текст, який ви вводите. Усі дані лишаються на цьому комп’ютері.</p>
<div class="row">${st.running ? '' : html`<button class="pbtn" type="button" data-act="start">Почати запис</button>`}<button class="pbtn line" type="button" data-nav="settings">Налаштувати винятки</button></div></section>`;
  } else if (isEmpty) {
    card = html`<section class="card" style="left:560px;top:380px;width:440px"><h2>Цього дня записів немає</h2><p>Збирач не працював або все потрапило у винятки.</p><div class="row"><button class="pbtn" type="button" data-nav="room">До сьогодні</button><button class="pbtn line" type="button" data-nav="week">До тижня</button></div></section>`;
  } else if (!v.today && !endDismissed) {
    const top = S.categories[0];
    const topApp = top ? S.apps.find((a) => a.category === top.id) : undefined;
    const others = S.categories.slice(1, 3).map((k) => `${k.name.toLowerCase()}, ${long(mins(k.ms))}`).join(', і ');
    card = html`<section class="card" style="left:520px;top:330px;width:520px">
<h2>День записано: ${firstLocal !== undefined ? clockLocal(firstLocal) : ''}–${clockLocal(endLocal)}</h2>
<div style="margin-top:16px;display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:16px">
<div><div class="serif" style="font-size:30px;line-height:1">${hm(mins(S.active_ms))}</div><div style="margin-top:4px;font-weight:700">активно</div></div>
<div><div class="serif" style="font-size:30px;line-height:1">${hm(pauseMin)}</div><div style="margin-top:4px;font-weight:700">паузи</div></div>
<div><div class="serif" style="font-size:30px;line-height:1">${focus ? long(focusMin) : '—'}</div><div style="margin-top:4px;font-weight:700">найдовший фокус</div></div></div>
${top ? html`<p style="margin-top:18px">Найбільше часу: ${top.name}, ${long(mins(top.ms))}${topApp ? html`, з них ${long(mins(topApp.ms))} у ${topApp.app}` : ''}.${others ? ' Далі ' + others + '.' : ''}</p>` : ''}
<div class="row"><button class="pbtn" type="button" data-act="dismiss-end">Оглянути кімнату</button><button class="pbtn line" type="button" data-nav="week" data-date="${v.day}">Порівняти з тижнем</button></div></section>`;
  }

  return { svg, tags, hits, sidebar, legend, card, paused, live: motion && !paused, books };
}

/** «30 хв», «1 год», «1,5 год» — місткість полиці для легенди. */
function shelfText(min: number): string {
  if (min < 60) return min + ' хв';
  return String(min / 60).replace('.', ',') + ' год';
}

function dateText(v: DayView): string {
  const names = ['понеділок', 'вівторок', 'середа', 'четвер', 'пʼятниця', 'субота', 'неділя'];
  const [, mm, dd] = v.day.split('-').map(Number);
  const months = ['січня', 'лютого', 'березня', 'квітня', 'травня', 'червня', 'липня', 'серпня', 'вересня', 'жовтня', 'листопада', 'грудня'];
  const s = `${names[v.weekday]}, ${dd} ${months[mm - 1]}`;
  return v.today ? s : s[0].toUpperCase() + s.slice(1);
}

/** «9:25–10:12» або «9:25», якщо кінця немає. */
export function clockUtcRange(a: number, b: number | null, tz: number): string {
  const f = (t: number) => {
    const local = (((t + tz * MIN) % 86_400_000) + 86_400_000) % 86_400_000;
    return clockLocal(local);
  };
  return b === null ? f(a) : f(a) + '–' + f(b);
}

export function tipHtml(h: Hit | undefined): Raw {
  if (!h) return raw('');
  const x = Math.round(h.x + h.w + 250 > 1270 ? h.x - 244 : h.x + h.w + 8);
  const y = Math.round(Math.min(640, Math.max(60, h.y + 30)));
  return html`<div class="tip" role="tooltip" style="left:${x}px;top:${y}px"><div style="font-weight:800;font-size:15px">${h.title}</div><div class="serif" style="font-size:24px;line-height:1.2">${h.value}</div>${h.rows.map((r) => html`<div class="r"><div class="ell">${r.a}</div><b>${r.b}</b></div>`)}</div>`;
}

export function hitsHtml(hits: Hit[]): Raw {
  return raw(
    hits
      .map((h) => {
        const label = h.title + ': ' + h.value + (h.rows.length ? '. ' + h.rows.map((r) => r.a + ' ' + r.b).join(', ') : '');
        return `<button type="button" class="bt-hit${h.open ? '' : ' static'}" data-hit="${esc(h.key)}"${h.open ? ` data-open="${esc(h.open)}"` : ''} aria-label="${esc(label)}" style="left:${h.x.toFixed(1)}px;top:${h.y.toFixed(1)}px;width:${h.w.toFixed(1)}px;height:${h.hh.toFixed(1)}px${h.clip ? `;clip-path:polygon(${h.clip})` : ''}"></button>`;
      })
      .join(''),
  );
}

const LIBRARIAN = `<ellipse cx="0" cy="2" rx="27" ry="10" fill="#000" fill-opacity=".22"/><g class="bt-bob">
<path d="M-13 0v-20h11v20zM3 0v-20h11v20z" fill="#2B3A4A"/><path d="M-15 1h14v-5h-9q-5 0 -5 5zM2 1h14q0 -5 -5 -5h-9z" fill="#5A3322"/>
<path d="M-20 -18Q-23 -54 -9 -60H10Q24 -54 21 -18z" fill="#C88A2B"/><path d="M-3 -60h8l-1 42h-6z" fill="#F3E7CF"/>
<path d="M-18 -46Q-26 -32 -12 -28M19 -46Q27 -32 14 -28" fill="none" stroke="#A86F1D" stroke-width="9" stroke-linecap="round"/>
<path d="M-15 -44h31v22h-31z" fill="#B98556"/><path d="M-15 -44h31v5h-31z" fill="#D2A06F"/><path d="M-3 -44h7v22h-7z" fill="#E7CFA0" fill-opacity=".8"/>
<circle cx="-15" cy="-30" r="4.5" fill="#E9B48C"/><circle cx="17" cy="-30" r="4.5" fill="#E9B48C"/><circle cx="1" cy="-76" r="17" fill="#E9B48C"/>
<path d="M-17 -76Q-18 -97 2 -96Q21 -96 19 -74Q14 -86 2 -86Q-10 -86 -17 -76z" fill="#54606B"/><circle cx="4" cy="-101" r="8.5" fill="#54606B"/><path d="M-7 -106L15 -96" stroke="#E0A526" stroke-width="3" stroke-linecap="round"/>
<g fill="#FFF" fill-opacity=".35" stroke="#33261E" stroke-width="1.8"><circle cx="-6" cy="-75" r="5.5"/><circle cx="8" cy="-75" r="5.5"/></g><path d="M-.5 -75h3" stroke="#33261E" stroke-width="1.8"/>
<circle cx="-6" cy="-75" r="1.8" fill="#33261E"/><circle cx="8" cy="-75" r="1.8" fill="#33261E"/><path d="M-3 -66q4 3 8 0" fill="none" stroke="#8A4B33" stroke-width="1.8" stroke-linecap="round"/></g>`;

export const CAT_SLEEP = (rim: string) => `<g class="bt-breath">
<path d="M-34 -4Q-36 -32 0 -33Q36 -32 35 -6Q30 8 0 8Q-30 8 -34 -4z" fill="#231F28" stroke="${rim}" stroke-width="1.8"/><path d="M30 -8Q38 10 8 9Q-10 9 -14 2" fill="none" stroke="${rim}" stroke-width="12.6" stroke-linecap="round"/><path d="M30 -8Q38 10 8 9Q-10 9 -14 2" fill="none" stroke="#231F28" stroke-width="9" stroke-linecap="round"/><path d="M0 8.5Q-10 7.5 -14 2" fill="none" stroke="#F8F4EA" stroke-width="9" stroke-linecap="round"/><path d="M-33 -22L-31 -34L-21 -27L-13 -34L-9 -21Q-7 -4 -21 -3Q-36 -4 -33 -22z" fill="#231F28" stroke="${rim}" stroke-width="1.8" stroke-linejoin="round"/><path d="M-21.5 -25Q-20.5 -17 -18.5 -14Q-12.5 -12 -14 -7.5Q-21 -2.5 -28 -7.5Q-30.5 -12 -24.5 -14Q-22.5 -17 -21.5 -25z" fill="#F8F4EA"/><path d="M-30.5 -16q2.5 3 5.5 0M-18 -16q2.5 3 5.5 0" fill="none" stroke="#F8F4EA" stroke-width="2" stroke-linecap="round"/><path d="M-23 -11h3.5l-1.75 2.2z" fill="#E58F86"/></g>`;

const CAT_AWAKE = (rim: string) => `<g>
<path d="M20 2Q42 -2 36 -24" fill="none" stroke="${rim}" stroke-width="11.6" stroke-linecap="round"/><path d="M20 2Q42 -2 36 -24" fill="none" stroke="#231F28" stroke-width="8" stroke-linecap="round"/><path d="M37 -17Q37 -21 36 -24" fill="none" stroke="#F8F4EA" stroke-width="8" stroke-linecap="round"/><path d="M-18 4Q-20 -30 -4 -38H6Q22 -28 20 4z" fill="#231F28" stroke="${rim}" stroke-width="1.8" stroke-linejoin="round"/><path d="M-7 -33Q1 -29 9 -33Q12 -18 6 -9Q1 -5 -4 -9Q-10 -18 -7 -33z" fill="#F8F4EA"/><ellipse cx="-7" cy="2.5" rx="7" ry="4" fill="#F8F4EA"/><ellipse cx="9" cy="2.5" rx="7" ry="4" fill="#F8F4EA"/><path d="M-17 -48L-16 -66L-5 -57H7L18 -66L19 -48Q18 -32 1 -32Q-16 -32 -17 -48z" fill="#231F28" stroke="${rim}" stroke-width="1.8" stroke-linejoin="round"/><path d="M-13 -57l-.5 -4.5l4 3.5zM15 -57l.5 -4.5l-4 3.5z" fill="#E58F86"/><path d="M1 -56Q2.5 -47 4 -44Q11 -41 8 -36.5Q1 -32 -6 -36.5Q-9 -41 -2 -44Q-.5 -47 1 -56z" fill="#F8F4EA"/><ellipse cx="-8" cy="-48" rx="3.8" ry="4.5" fill="#FFD36B"/><ellipse cx="10" cy="-48" rx="3.8" ry="4.5" fill="#FFD36B"/><path d="M-8 -51v6M10 -51v6" stroke="#231F28" stroke-width="2"/><path d="M-1 -42.5h4l-2 2.5z" fill="#E58F86"/></g>`;
