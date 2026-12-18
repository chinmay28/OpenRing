/// <reference types="vitest/config" />
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// In development the client runs on Vite's server and `/api` goes to an
// engine (`openring serve`, default port 8788). Log in to that engine once
// in the same browser (`/_login?token=…` on the engine's port sets a cookie
// for 127.0.0.1, which the proxy forwards).
declare const process: { env: Record<string, string | undefined> };
const ENGINE = process.env.OPENRING_ENGINE ?? 'http://127.0.0.1:8788';

export default defineConfig({
  plugins: [react()],
  // Embedded by the engine (`engine/src/web.rs`), served from its root.
  base: '/',
  build: { outDir: 'dist', emptyOutDir: true, sourcemap: false },
  server: { proxy: { '/api': ENGINE, '/_login': ENGINE } },
  test: {
    environment: 'jsdom',
    globals: false,
    setupFiles: ['src/test/setup.ts'],
  },
});
