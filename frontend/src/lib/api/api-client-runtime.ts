import { api } from '$lib/api/ky';

/**
 * Runtime config for the generated Hey API ky client.
 */
import type { CreateClientConfig } from './generated/client.gen';

export const createClientConfig: CreateClientConfig = (config) => ({
  ...config,
  ky: api,
  // Match `api` in ky.ts: Hey API's default `timeout: 10000` would otherwise
  // override `api`'s `timeout: false` and abort inline Vercel indexing calls.
  timeout: false,
});
