// Іконки категорій 24×24, обведення 2.2 (зі специфікації). Ключ — поле icon у rules.json.
const PATHS: Record<string, string> = {
  doc: 'M6 3h9l4 4v14H6zM9 12h7M9 16h7',
  chart: 'M5 20V11M11 20V5M17 20v-7M2 20h20',
  screen: 'M4 5h16v11H4zM9 20h6M12 16v4',
  camera: 'M3 7h12v10H3zM15 11l6-3v8l-6-3',
  chat: 'M4 5h16v11H10l-5 4v-4H4z',
  cap: 'M2 9l10-5 10 5-10 5zM6 11v5c3 3 9 3 12 0v-5',
  globe: 'M12 3a9 9 0 1 0 0 18a9 9 0 1 0 0-18M3 12h18M12 3c-4 5-4 13 0 18M12 3c4 5 4 13 0 18',
  dots: 'M5 12h.01M12 12h.01M19 12h.01',
};

export const iconPath = (name: string | undefined): string => PATHS[name ?? ''] ?? PATHS.dots;
