// Розкладка книг у шафі. Запуск: pnpm test (node --test, TypeScript без збірки).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { bookUnit, newBooks, shelfBooks, type Book } from '../src/shelf.ts';

/** Коротко: скільки книг на кожній полиці знизу (0–4) і зверху (5), ширина останньої. */
function shape(books: Book[]) {
  const rows = [0, 0, 0, 0, 0, 0];
  for (const b of books) rows[b.row]++;
  return { n: books.length, rows, last: books.length ? books[books.length - 1].frac : null };
}
const one = (min: number) => shape(shelfBooks(min, [min], bookUnit(min)));

test('масштаб: 5 хв до 3 год включно, понад 3 год — 10 хв', () => {
  for (const m of [0, 3, 27, 30, 50, 125, 150, 180]) assert.equal(bookUnit(m), 5, `${m} хв`);
  assert.equal(bookUnit(181), 10);
  assert.equal(bookUnit(360), 10);
  assert.equal(bookUnit(361), 20);
  assert.equal(bookUnit(24 * 60), 40);
});

test('0 хв: шафа порожня', () => {
  assert.deepEqual(one(0), { n: 0, rows: [0, 0, 0, 0, 0, 0], last: null });
});

test('3 хв: одна вужча книга, 60 %', () => {
  assert.deepEqual(one(3), { n: 1, rows: [1, 0, 0, 0, 0, 0], last: 0.6 });
});

test('1 хв видно: книга не вужча за 45 %', () => {
  assert.deepEqual(one(1), { n: 1, rows: [1, 0, 0, 0, 0, 0], last: 0.45 });
  assert.equal(one(2).last, 0.45);
});

test('27 хв: 5 повних і одна на 2 хв (45 %) на нижній полиці', () => {
  assert.deepEqual(one(27), { n: 6, rows: [6, 0, 0, 0, 0, 0], last: 0.45 });
});

test('30 хв: повна нижня полиця', () => {
  assert.deepEqual(one(30), { n: 6, rows: [6, 0, 0, 0, 0, 0], last: 1 });
});

test('50 хв: повна полиця і 4 книги на другій', () => {
  assert.deepEqual(one(50), { n: 10, rows: [6, 4, 0, 0, 0, 0], last: 1 });
});

test('125 хв: чотири повні полиці й одна книга', () => {
  assert.deepEqual(one(125), { n: 25, rows: [6, 6, 6, 6, 1, 0], last: 1 });
});

test('150 хв: повна шафа, зверху нічого', () => {
  assert.deepEqual(one(150), { n: 30, rows: [6, 6, 6, 6, 6, 0], last: 1 });
});

test('180 хв: повна шафа й 6 книг зверху', () => {
  assert.deepEqual(one(180), { n: 36, rows: [6, 6, 6, 6, 6, 6], last: 1 });
});

test('181 хв: 1 книга = 10 хв, 19 книг, остання на 1 хв — 45 %', () => {
  assert.deepEqual(one(181), { n: 19, rows: [6, 6, 6, 1, 0, 0], last: 0.45 });
});

test('понад 3 год в одній шафі: інші шафи теж рахують по 10 хв', () => {
  const unit = bookUnit(Math.max(181, 50));
  assert.deepEqual(shape(shelfBooks(50, [50], unit)), { n: 5, rows: [5, 0, 0, 0, 0, 0], last: 1 });
});

test('книги однієї програми стоять поруч, програми за спаданням часу', () => {
  const books = shelfBooks(97, [57, 25, 15], 5);
  const owners = books.map((b) => b.app);
  assert.deepEqual(owners, [...owners].sort((a, b) => a - b), 'власники не перемішані');
  assert.equal(owners.filter((a) => a === 0).length, 11);
  assert.equal(owners.filter((a) => a === 1).length, 5);
  assert.equal(owners.filter((a) => a === 2).length, 4);
  assert.equal(books.length, 20);
});

test('нові книги: лише після попереднього показу того самого дня й масштабу', () => {
  const prev = { day: '2026-12-22', unit: 5, counts: { docs: 3 } };
  assert.equal(newBooks(null, '2026-12-22', 5, 'docs', 4), 0);
  assert.equal(newBooks(prev, '2026-12-22', 5, 'docs', 4), 1);
  assert.equal(newBooks(prev, '2026-12-22', 5, 'meetings', 2), 2);
  assert.equal(newBooks(prev, '2026-12-21', 5, 'docs', 4), 0);
  assert.equal(newBooks(prev, '2026-12-22', 10, 'docs', 4), 0);
  assert.equal(newBooks(prev, '2026-12-22', 5, 'docs', 2), 0);
});
