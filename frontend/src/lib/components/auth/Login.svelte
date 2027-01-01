<script lang="ts">
  /**
   * Sign-in card: Google or GitHub, through the self-hosted auth server.
   * Signing in and signing up are the same step.
   */
  import { page } from '$app/state';
  import { signInError, signInWith, type Provider } from '$lib/auth-client';
  import BrandMark from '$lib/components/brand-mark.svelte';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import { onMount } from 'svelte';

  import BrandIcon from './brand-icon.svelte';

  const LAST_USED_KEY = 'koshadrive:last-sign-in-method';
  const PROVIDERS: { id: Provider; label: string }[] = [
    { id: 'google', label: 'Google' },
    { id: 'github', label: 'GitHub' },
  ];

  let busy = $state<Provider | null>(null);
  // The auth server comes back with `?error=<code>` when the provider step failed.
  let error = $state(signInError(page.url.searchParams.get('error')));
  let lastUsed = $state<string | null>(null);

  onMount(() => {
    try {
      lastUsed = localStorage.getItem(LAST_USED_KEY);
    } catch {
      // Storage blocked: no "Last used" label.
    }
    // Back button from the provider can restore this page with the spinner on.
    const reset = (e: PageTransitionEvent) => {
      if (e.persisted) busy = null;
    };
    window.addEventListener('pageshow', reset);
    return () => window.removeEventListener('pageshow', reset);
  });

  async function start(provider: Provider) {
    if (busy) return;
    busy = provider;
    error = null;
    try {
      await signInWith(provider); // navigates away
      try {
        localStorage.setItem(LAST_USED_KEY, provider);
      } catch {
        // Only a convenience.
      }
    } catch (e) {
      busy = null;
      error =
        e instanceof TypeError || !(e instanceof Error)
          ? 'The sign-in service is not reachable. Check your connection and try again.'
          : e.message;
    }
  }
</script>

<div
  class="w-full max-w-sm rounded-2xl border border-border bg-popover px-6 pt-8 pb-7 text-popover-foreground shadow-xl sm:px-8"
>
  <BrandMark class="mx-auto size-11" />
  <h1 class="mt-4 text-center text-xl font-semibold tracking-tight">Sign in to Koshadrive</h1>
  <p class="mt-1 text-center text-sm text-muted-foreground">
    New here? This creates your account too.
  </p>

  <div class="mt-6 flex flex-col gap-3">
    {#if error}
      <p
        class="rounded-xl border border-destructive/30 bg-destructive/10 px-3 py-2 text-[13px] text-destructive"
        role="alert"
      >
        {error}
      </p>
    {/if}
    {#each PROVIDERS as provider (provider.id)}
      <button
        type="button"
        disabled={busy !== null}
        onclick={() => void start(provider.id)}
        class="relative flex h-11 w-full cursor-pointer items-center justify-center gap-2.5 rounded-xl border border-border bg-muted/40 text-sm font-medium transition-colors outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-primary focus-visible:ring-offset-2 focus-visible:ring-offset-popover disabled:cursor-wait disabled:opacity-70"
      >
        {#if busy === provider.id}
          <LoaderCircleIcon
            class="size-5 animate-spin motion-reduce:animate-none"
            aria-hidden="true"
          />
        {:else}
          <BrandIcon brand={provider.id} class="size-5" />
        {/if}
        Continue with {provider.label}
        {#if lastUsed === provider.id && busy === null}
          <span
            class="absolute -top-2.5 right-3 rounded-full border border-border bg-popover px-2 py-0.5 text-[11px] text-muted-foreground"
          >
            Last used
          </span>
        {/if}
      </button>
    {/each}
  </div>
</div>
