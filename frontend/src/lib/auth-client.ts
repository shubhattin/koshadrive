/**
 * Client of the self-hosted Better Auth server. It sets a session cookie that
 * this app's API can read too, so API calls need no token: the browser sends
 * the cookie along, and the API checks it with the auth server.
 */
import { PUBLIC_BETTER_AUTH_URL } from '$env/static/public';
import { createAuthClient } from 'better-auth/svelte';

export const authClient = createAuthClient({ baseURL: PUBLIC_BETTER_AUTH_URL });

export type Provider = 'google' | 'github';

/** Leaves for the provider; new people get an account on the way back. */
export async function signInWith(provider: Provider): Promise<void> {
  const { error } = await authClient.signIn.social({
    provider,
    // Absolute: the auth server lives on another origin.
    callbackURL: new URL('/drive', window.location.href).href,
    errorCallbackURL: new URL('/login', window.location.href).href,
  });
  if (error) throw new Error(signInError(error.code) ?? error.message ?? 'Sign-in failed');
}

/** Readable text for the error codes people can actually run into. */
export function signInError(code: string | null | undefined): string | null {
  switch (code?.toLowerCase()) {
    case undefined:
    case '':
      return null;
    case 'access_denied':
      return 'Sign-in was cancelled.';
    case 'provider_not_found':
      return 'This sign-in method is not available here. Try the other one.';
    case 'account_not_linked':
      return 'This email already has an account with the other sign-in method. Use that one.';
    case 'banned':
      return 'This account has been suspended.';
    default:
      return 'Sign-in did not complete. Try again.';
  }
}
