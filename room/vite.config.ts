import { defineConfig } from 'vite';

// Збірка для room.exe: усе локально, без зовнішніх адрес; шрифти беруться з assets/fonts.
export default defineConfig({
  base: './',
  clearScreen: false,
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'chrome120',
    sourcemap: false,
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
  },
  server: { fs: { allow: ['..'] } },
});
