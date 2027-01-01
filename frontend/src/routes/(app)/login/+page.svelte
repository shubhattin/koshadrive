<script lang="ts">
  import { goto } from '$app/navigation';
  import Login from '$lib/components/auth/Login.svelte';
  import { Button } from '$lib/components/ui/button';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
  import { onMount } from 'svelte';
  import { ClerkLoaded, ClerkLoading, useClerkContext } from 'svelte-clerk/client';

  const ctx = useClerkContext();

  // OAuth providers return here after Google/GitHub. Detect our own
  // `sso_callback` marker (set as Clerk's redirectUrl; production Clerk adds
  // no params of its own) plus Clerk's `__clerk_*` / `rotating_token_nonce`
  // handshake params, and complete it explicitly so failures surface
  // as a message instead of a silent stuck page. New OAuth users are
  // transferred to a sign-up automatically by handleRedirectCallback.
  let isCallback = $state(false);
  let callbackError = $state<string | null>(null);
  let attempts = 0;
  let watchdog: ReturnType<typeof setTimeout> | null = null;

  // Give the callback (incl. a possible bot-protection challenge on sign-up)
  // a generous window, then fail visibly instead of spinning forever.
  const CALLBACK_TIMEOUT_MS = 45_000;

  onMount(() => {
    const { search, hash } = window.location;
    isCallback =
      search.includes('sso_callback') ||
      search.includes('__clerk') ||
      search.includes('rotating_token_nonce') ||
      hash.includes('__clerk');
    if (isCallback) {
      watchdog = setTimeout(() => {
        if (isCallback && !callbackError && !ctx.auth.userId) {
          callbackError = 'Sign-in took too long to finish — go back and try again';
        }
      }, CALLBACK_TIMEOUT_MS);
      void completeOAuth();
    }
    return () => {
      if (watchdog) clearTimeout(watchdog);
    };
  });

  async function completeOAuth(): Promise<void> {
    const clerk = ctx.clerk;
    // svelte-clerk exposes `ctx.clerk` *before* `clerk.load()` finishes, and
    // `handleRedirectCallback` silently returns while Clerk is not loaded —
    // so wait for the loaded flag, not just the object.
    if (!clerk || !ctx.isLoaded || !clerk.loaded) {
      attempts += 1;
      if (attempts > 60) {
        callbackError = 'The sign-in service did not load — check your connection and try again';
        return;
      }
      setTimeout(() => {
        if (isCallback && !callbackError) void completeOAuth();
      }, 250);
      return;
    }
    try {
      // Post-OAuth landing ("/" via ClerkProvider afterSignInUrl/afterSignUpUrl)
      // is handled inside; transfer-to-sign-up for new OAuth users included.
      await clerk.handleRedirectCallback({});
      // It navigates on its own on success; this is the backstop.
      if (ctx.auth.userId || clerk.user) await goto('/drive');
    } catch (e) {
      const first = (e as { errors?: { message?: string }[] })?.errors?.[0];
      callbackError =
        first?.message && first.message.length > 0
          ? first.message
          : e instanceof Error
            ? e.message
            : 'Sign-in did not complete';
    }
  }

  async function backToSignIn() {
    callbackError = null;
    isCallback = false;
    await goto('/login', { replaceState: true });
  }

  $effect(() => {
    if (ctx.auth.userId) goto('/drive');
  });
</script>

<svelte:head><title>Sign in – Koshadrive</title></svelte:head>

<div class="flex items-center justify-center py-8">
  {#if isCallback}
    {#if callbackError}
      <div
        class="flex w-full max-w-sm flex-col items-center gap-2 rounded-2xl border border-destructive/40 bg-destructive/5 px-6 py-8 text-center"
        role="alert"
      >
        <TriangleAlertIcon class="size-6 text-destructive" aria-hidden="true" />
        <p class="text-sm font-semibold">Sign-in did not complete</p>
        <p class="max-w-sm text-xs text-muted-foreground">{callbackError}</p>
        <Button size="sm" class="mt-1" onclick={() => void backToSignIn()}>Back to sign in</Button>
      </div>
    {:else}
      <div class="flex flex-col items-center gap-3" role="status">
        <LoaderCircleIcon
          class="size-8 animate-spin text-primary motion-reduce:animate-none"
          aria-hidden="true"
        />
        <p class="text-sm text-muted-foreground">Finishing sign-in…</p>
        <span class="sr-only">Loading</span>
        <!-- Bot protection for the new-user transfer-to-sign-up step. -->
        <div id="clerk-captcha" class="empty:hidden"></div>
      </div>
    {/if}
  {:else}
    <ClerkLoading>
      <Skeleton class="h-105 w-95 max-w-full" />
    </ClerkLoading>
    <ClerkLoaded>
      <Login />
    </ClerkLoaded>
  {/if}
</div>
