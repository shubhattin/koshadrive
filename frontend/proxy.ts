import type { ProxyOptions } from 'vite';

// The axum server listens here in local dev.
// Override with AXUM_DEV_ORIGIN=http://127.0.0.1:<port> if needed.
const AXUM_DEV_PORT = 5778;
const AXUM_DEV_TARGET = process.env.AXUM_DEV_ORIGIN ?? `http://127.0.0.1:${AXUM_DEV_PORT}`;

// Mirror the root vercel.json rewrites during local dev: only /api/*
// goes to axum. Everything else is served by SvelteKit unchanged.
const axumProxy: ProxyOptions = {
  target: AXUM_DEV_TARGET,
  changeOrigin: true,
  secure: false,
};

export const proxy: Record<string, ProxyOptions> = {
  '^/api(?:/.*)?$': axumProxy,
};
