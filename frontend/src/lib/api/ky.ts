import ky from 'ky';

import { getApiToken } from './auth-token';

/** Shared ky instance: same-origin via Vite proxy / Vercel rewrites, Clerk JWT attached. */
export const api = ky.create({
  // ky defaults to a 10s request timeout (aborts slow responses mid-flight).
  // Our API can legitimately take longer (cold DB, 600s function limit), so
  // never abort client-side — a slow list/search just resolves late.
  // Upload-step retries are handled explicitly in drive-api (max 3).
  timeout: false,
  retry: 0,
  hooks: {
    beforeRequest: [
      async ({ request }) => {
        const token = await getApiToken();
        if (token) request.headers.set('Authorization', `Bearer ${token}`);
      },
    ],
  },
});
