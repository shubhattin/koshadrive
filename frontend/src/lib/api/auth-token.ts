/** Provides the Clerk session token to API calls without coupling modules to Svelte context. */

type TokenProvider = () => Promise<string | null>;

let provider: TokenProvider | null = null;

/** Registered once by the root layout from inside `ClerkProvider`. */
export function setTokenProvider(fn: TokenProvider) {
  provider = fn;
}

/** Fresh token per call (Clerk caches internally); null when signed out. */
export async function getApiToken(): Promise<string | null> {
  if (!provider) return null;
  try {
    return await provider();
  } catch {
    return null;
  }
}
