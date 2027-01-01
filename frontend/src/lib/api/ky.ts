import ky from 'ky';

/** Shared ky instance: same-origin via Vite proxy / Vercel rewrites. The session cookie goes along by itself. */
export const api = ky.create({
  // ky defaults to a 10s request timeout (aborts slow responses mid-flight).
  // Our API can legitimately take longer (cold DB, 600s function limit), so
  // never abort client-side — a slow list/search just resolves late.
  // Upload-step retries are handled explicitly in drive-api (max 3).
  timeout: false,
  retry: 0,
});
