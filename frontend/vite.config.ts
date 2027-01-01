import adapterStatic from '@sveltejs/adapter-static';
import adapterVercel from '@sveltejs/adapter-vercel';
import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vite';

import { proxy } from './proxy.js';

// SERVE_STATIC=true → plain static bundle in `build/` (served by the axum
// binary in Docker, see Dockerfile). Otherwise the Vercel adapter, as before.
const serveStatic = ['1', 'true', 'yes'].includes(
  (process.env.SERVE_STATIC ?? '').trim().toLowerCase(),
);
const adapter = serveStatic
  ? adapterStatic({ pages: 'build', assets: 'build', fallback: '200.html' })
  : adapterVercel();

// Detect Vercel builds reliably: vercel.json sets VITE_VERCEL=true, and Vercel
// itself always injects VERCEL=1 during builds. On Docker / VPS / local dev
// this resolves to 'false'.
const isVercelBuild =
  ['1', 'true', 'yes'].includes((process.env.VITE_VERCEL ?? '').trim().toLowerCase()) ||
  process.env.VERCEL === '1';

export default defineConfig(({ command }) => ({
  define: {
    'import.meta.env.VITE_VERCEL': JSON.stringify(isVercelBuild ? 'true' : 'false'),
  },
  plugins: [
    tailwindcss(),
    sveltekit({
      compilerOptions: {
        // Force runes mode for the project, except for libraries. Can be removed in svelte 6.
        runes: ({ filename }) =>
          filename.split(/[/\\]/).includes('node_modules') ? undefined : true,
      },

      adapter,
    }),
  ],
  ...(command === 'serve'
    ? {
        server: {
          proxy,
          // proxy only during development
        },
      }
    : {}),
}));
