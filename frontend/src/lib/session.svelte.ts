/** Who is signed in, as reactive state. */
import { authClient } from '$lib/auth-client';
import { fromStore } from 'svelte/store';

const HINT_KEY = 'koshadrive:signed-in';

class SessionState {
  #query = fromStore(authClient.useSession());

  /** The signed-in user; `null` when signed out, `undefined` while unknown. */
  get user() {
    const { data, isPending, error } = this.#query.current;
    if (data?.user) return data.user;
    return isPending || error ? undefined : null;
  }

  /** The auth server could not be asked, so nobody knows who this is. */
  get unreachable(): boolean {
    const { data, isPending, error } = this.#query.current;
    return !data && !isPending && !!error;
  }

  retry() {
    return this.#query.current.refetch();
  }
}

export const session = new SessionState();

/**
 * Remember in this browser whether someone is signed in. The landing page reads
 * it to label its buttons without loading the auth client.
 */
export function rememberSignedIn(signedIn: boolean) {
  try {
    if (signedIn) localStorage.setItem(HINT_KEY, '1');
    else localStorage.removeItem(HINT_KEY);
  } catch {
    // Storage blocked: the landing page just says "Sign in".
  }
}
