<script lang="ts">
  import { goto } from '$app/navigation';
  import { env } from '$env/dynamic/public';
  import * as InputOTP from '$lib/components/ui/input-otp';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import PenLineIcon from '@lucide/svelte/icons/pen-line';
  import { onDestroy, onMount } from 'svelte';
  import { useClerkContext } from 'svelte-clerk/client';

  import BrandIcon from './brand-icon.svelte';

  /**
   * Self-contained sign-in card (replaces Clerk's `<SignIn/>`): Google, GitHub,
   * and email one-time codes — no Clerk branding. Sign-in and sign-up are one
   * flow: an unknown email gets a sign-up code instead of an error, and new
   * OAuth users are transferred to sign-up in `/login`'s callback. After any
   * success the user lands on `/`. The hosted sign-up page URL comes from
   * `PUBLIC_CLERK_SIGN_UP_URL` (never hardcoded); the link hides when unset.
   */

  const LAST_USED_KEY = 'koshadrive:last-sign-in-method';
  const RESEND_SECONDS = 30;

  type Method = 'google' | 'github' | 'email';
  type View = 'methods' | 'code';
  /** Which Clerk resource the current email code belongs to. */
  type Flow = 'signIn' | 'signUp';
  type ClerkFailure = { errors?: { code?: string; message?: string }[] };

  const ctx = useClerkContext();
  // Sign-up link: explicit env override first, otherwise whatever Clerk
  // itself resolves (dashboard "Paths" per environment — same source the
  // prebuilt <SignIn/> used, so nothing needs manual per-env setting).
  // Hidden when neither yields a URL.
  const envSignUpUrl = (env.PUBLIC_CLERK_SIGN_UP_URL ?? '').trim() || null;
  const signUpUrl = $derived.by(() => {
    if (envSignUpUrl) return envSignUpUrl;
    try {
      return ctx.clerk?.buildSignUpUrl?.() || null;
    } catch {
      return null;
    }
  });

  let view = $state<View>('methods');
  let flow = $state<Flow>('signIn');
  let email = $state('');
  let emailError = $state<string | null>(null);
  let sending = $state(false);
  let code = $state('');
  let lastTriedCode = $state('');
  let codeError = $state<string | null>(null);
  let verifying = $state(false);
  let oauthBusy = $state<Method | null>(null);
  let oauthError = $state<string | null>(null);
  let resendIn = $state(0);
  let lastUsed = $state<Method | null>(null);
  let timer: ReturnType<typeof setInterval> | null = null;

  onMount(() => {
    const stored = localStorage.getItem(LAST_USED_KEY);
    if (stored === 'google' || stored === 'github' || stored === 'email') lastUsed = stored;
  });
  onDestroy(stopTimer);

  function stopTimer() {
    if (timer) clearInterval(timer);
    timer = null;
  }

  function startTimer() {
    stopTimer();
    resendIn = RESEND_SECONDS;
    timer = setInterval(() => {
      resendIn -= 1;
      if (resendIn <= 0) stopTimer();
    }, 1000);
  }

  function remember(method: Method) {
    lastUsed = method;
    try {
      localStorage.setItem(LAST_USED_KEY, method);
    } catch {
      // Private mode etc: the badge is a nicety, not a requirement.
    }
  }

  function friendlyError(e: unknown, fallback: string): { message: string; code?: string } {
    const first = (e as ClerkFailure)?.errors?.[0];
    // One copy map for every step (email, code, OAuth) so messages stay
    // consistent wherever they surface.
    const known: Record<string, string> = {
      form_identifier_not_found:
        'No account uses this email address yet — go back and check it, or sign up',
      form_identifier_exists: 'An account already uses this email — go back and sign in',
      form_identifier_invalid: 'That email address does not look right — check it and try again',
      form_param_format_invalid: 'Check what you typed and try again',
      form_code_incorrect: 'That code is not right — check the email and try again',
      too_many_requests: 'Too many tries — wait a minute, then try again',
    };
    if (first?.code && known[first.code]) return { message: known[first.code], code: first.code };
    const message =
      first?.message && first.message.length > 0
        ? first.message
        : e instanceof Error
          ? e.message
          : fallback;
    return { message, code: first?.code };
  }

  function getSignIn() {
    const clerk = ctx.clerk;
    const signIn = clerk?.client?.signIn;
    const signUp = clerk?.client?.signUp;
    if (!clerk || !signIn || !signUp) {
      throw new Error('Sign-in is still loading — try again in a moment');
    }
    return { clerk, signIn, signUp };
  }

  function errorCode(e: unknown): string | undefined {
    return (e as ClerkFailure)?.errors?.[0]?.code;
  }

  /** Existing account: email a sign-in code. Throws `form_identifier_not_found` for new emails. */
  async function sendSignInCode(to: string) {
    const { signIn } = getSignIn();
    const created = await signIn.create({ identifier: to });
    const factor = (created.supportedFirstFactors ?? []).find(
      (f: { strategy?: string }) => f?.strategy === 'email_code',
    ) as { emailAddressId?: string } | undefined;
    if (!factor?.emailAddressId) {
      throw new Error('Email code sign-in is not turned on — use Google or GitHub');
    }
    await signIn.prepareFirstFactor({
      strategy: 'email_code',
      emailAddressId: factor.emailAddressId,
    });
  }

  /**
   * New account: start a sign-up and email a verification code. Bot
   * protection renders into `#clerk-captcha`, which must be in the DOM here.
   */
  async function sendSignUpCode(to: string) {
    const { signUp } = getSignIn();
    await signUp.create({ emailAddress: to });
    await signUp.prepareEmailAddressVerification({ strategy: 'email_code' });
  }

  async function finishSession(status: unknown, createdSessionId: unknown) {
    if (status !== 'complete' || typeof createdSessionId !== 'string') {
      throw new Error('This account needs an extra step — try Google or GitHub instead');
    }
    const { clerk } = getSignIn();
    await clerk.setActive({ session: createdSessionId });
    await goto('/drive');
  }

  async function oauth(strategy: 'oauth_google' | 'oauth_github', method: Method) {
    if (oauthBusy) return;
    let signIn;
    try {
      ({ signIn } = getSignIn());
    } catch (e) {
      oauthError = friendlyError(e, 'Could not start sign-in').message;
      return;
    }
    oauthBusy = method;
    oauthError = null;
    try {
      remember(method);
      await signIn.authenticateWithRedirect({
        strategy,
        // Our own marker: production Clerk returns here with no `__clerk*`
        // params, so /login could not otherwise tell a new OAuth user
        // (needs the transfer-to-sign-up step) from a plain visit.
        redirectUrl: `${window.location.origin}/login?sso_callback=1`,
        redirectUrlComplete: `${window.location.origin}/`,
      });
    } catch (e) {
      oauthBusy = null;
      oauthError = friendlyError(e, 'Could not start sign-in').message;
    }
  }

  function validEmail(value: string): boolean {
    return /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(value);
  }

  async function sendCode(resend = false) {
    const to = email.trim();
    if (!validEmail(to)) {
      emailError = 'Enter a valid email address';
      return;
    }
    emailError = null;
    if (!resend) sending = true;
    try {
      if (resend && flow === 'signUp') {
        // Same sign-up attempt; just mail a fresh code.
        await getSignIn().signUp.prepareEmailAddressVerification({ strategy: 'email_code' });
      } else {
        try {
          await sendSignInCode(to);
          flow = 'signIn';
        } catch (e) {
          // Unknown email: sign them up instead (Better Auth–style).
          if (errorCode(e) !== 'form_identifier_not_found') throw e;
          await sendSignUpCode(to);
          flow = 'signUp';
        }
      }
      remember('email');
      view = 'code';
      code = '';
      lastTriedCode = '';
      codeError = null;
      startTimer();
    } catch (e) {
      const { message } = friendlyError(e, 'Could not send a code');
      if (resend) codeError = message;
      else emailError = message;
    } finally {
      sending = false;
    }
  }

  async function verify(attempt: string) {
    const digits = attempt.replace(/\D/g, '').slice(0, 6);
    if (digits.length !== 6 || verifying) return;
    lastTriedCode = digits;
    verifying = true;
    codeError = null;
    try {
      const { signIn, signUp } = getSignIn();
      if (flow === 'signUp') {
        const res = await signUp.attemptEmailAddressVerification({ code: digits });
        if (res.status === 'missing_requirements') {
          // The Clerk instance demands more than an email (e.g. "Sign-up with
          // password" left on in the dashboard), which this card doesn't collect.
          console.warn('Clerk sign-up missing fields:', res.missingFields);
          throw new Error(
            'New accounts cannot be created with an email code yet — use Google or GitHub',
          );
        }
        await finishSession(res.status, res.createdSessionId);
      } else {
        const res = await signIn.attemptFirstFactor({ strategy: 'email_code', code: digits });
        await finishSession(res.status, res.createdSessionId);
      }
    } catch (e) {
      codeError = friendlyError(e, 'That code did not work').message;
      code = '';
    } finally {
      verifying = false;
    }
  }

  // Freshly completed codes submit themselves; the button covers the rest.
  $effect(() => {
    const digits = code.replace(/\D/g, '');
    if (view === 'code' && digits.length === 6 && digits !== lastTriedCode && !verifying) {
      void verify(digits);
    }
  });

  function backToMethods() {
    stopTimer();
    view = 'methods';
    code = '';
    codeError = null;
  }
</script>

<div
  class="w-full max-w-sm overflow-hidden rounded-2xl border border-border bg-card text-card-foreground shadow-2xl"
>
  <div class="px-6 pt-7 pb-6 sm:px-8">
    {#if view === 'methods'}
      <h1 class="text-center text-xl font-semibold tracking-tight">Sign in to Koshadrive</h1>
      <p class="mt-1 text-center text-sm text-muted-foreground">
        Sign in or create an account to continue
      </p>

      <div class="mt-6 flex flex-col gap-2.5">
        {#if oauthError}
          <p
            class="rounded-xl border border-destructive/30 bg-destructive/10 px-3 py-2 text-[13px] text-destructive"
            role="alert"
          >
            {oauthError}
          </p>
        {/if}
        <button
          type="button"
          disabled={oauthBusy !== null}
          onclick={() => void oauth('oauth_google', 'google')}
          class="relative flex h-11 w-full cursor-pointer items-center justify-center gap-2.5 rounded-xl border border-border bg-muted/40 text-sm font-medium transition-all duration-200 outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-primary focus-visible:ring-offset-2 focus-visible:ring-offset-card disabled:cursor-wait disabled:opacity-70"
        >
          {#if oauthBusy === 'google'}
            <LoaderCircleIcon
              class="size-5 animate-spin motion-reduce:animate-none"
              aria-hidden="true"
            />
          {:else}
            <BrandIcon brand="google" class="size-5" />
          {/if}
          Continue with Google
          {#if lastUsed === 'google' && oauthBusy === null}
            <span
              class="absolute -top-2.5 right-3 rounded-full border border-border bg-popover px-2 py-0.5 text-[11px] text-muted-foreground"
            >
              Last used
            </span>
          {/if}
        </button>
        <button
          type="button"
          disabled={oauthBusy !== null}
          onclick={() => void oauth('oauth_github', 'github')}
          class="relative flex h-11 w-full cursor-pointer items-center justify-center gap-2.5 rounded-xl border border-border bg-muted/40 text-sm font-medium transition-all duration-200 outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-primary focus-visible:ring-offset-2 focus-visible:ring-offset-card disabled:cursor-wait disabled:opacity-70"
        >
          {#if oauthBusy === 'github'}
            <LoaderCircleIcon
              class="size-5 animate-spin motion-reduce:animate-none"
              aria-hidden="true"
            />
          {:else}
            <BrandIcon brand="github" class="size-5 text-foreground" />
          {/if}
          Continue with GitHub
          {#if lastUsed === 'github' && oauthBusy === null}
            <span
              class="absolute -top-2.5 right-3 rounded-full border border-border bg-popover px-2 py-0.5 text-[11px] text-muted-foreground"
            >
              Last used
            </span>
          {/if}
        </button>
      </div>

      <div class="my-5 flex items-center gap-3" aria-hidden="true">
        <span class="h-px flex-1 bg-border"></span>
        <span class="text-xs text-muted-foreground">or</span>
        <span class="h-px flex-1 bg-border"></span>
      </div>

      <form
        onsubmit={(e) => {
          e.preventDefault();
          void sendCode(false);
        }}
        class="flex flex-col gap-3"
      >
        <div>
          <label for="login-email" class="mb-1.5 block text-sm font-medium text-foreground/90">
            Email address
          </label>
          <input
            id="login-email"
            type="email"
            autocomplete="email"
            inputmode="email"
            placeholder="Enter your email address"
            bind:value={email}
            disabled={sending}
            aria-invalid={emailError !== null}
            aria-describedby={emailError ? 'login-email-error' : undefined}
            class="h-11 w-full rounded-xl border border-border bg-muted/40 px-3.5 text-sm text-foreground outline-none placeholder:text-muted-foreground focus:border-primary focus:bg-background focus:ring-2 focus:ring-primary/50 disabled:opacity-60"
          />
          {#if emailError}
            <p id="login-email-error" class="mt-1.5 text-[13px] text-destructive" role="alert">
              {emailError}
            </p>
          {/if}
        </div>
        <button
          type="submit"
          disabled={sending || email.trim().length === 0}
          class="flex h-11 w-full cursor-pointer items-center justify-center gap-2 rounded-xl bg-foreground text-sm font-semibold text-background transition-all duration-200 outline-none hover:bg-foreground/85 focus-visible:ring-2 focus-visible:ring-primary focus-visible:ring-offset-2 focus-visible:ring-offset-card disabled:cursor-wait disabled:opacity-70"
        >
          {#if sending}
            <LoaderCircleIcon
              class="size-4 animate-spin motion-reduce:animate-none"
              aria-hidden="true"
            />
            Sending code…
          {:else}
            Continue <span aria-hidden="true">▸</span>
          {/if}
        </button>
        <!-- Clerk bot protection (sign-up only) mounts here; empty otherwise. -->
        <div id="clerk-captcha" class="empty:hidden"></div>
      </form>
    {:else}
      <h1 class="text-center text-xl font-semibold tracking-tight">Check your email</h1>
      <p class="mt-1 text-center text-sm text-muted-foreground">
        {flow === 'signUp' ? 'to create your Koshadrive account' : 'to continue to Koshadrive'}
      </p>
      <p class="mt-1 flex items-center justify-center gap-1.5 text-sm text-foreground/80">
        <span class="max-w-60 truncate font-medium">{email.trim()}</span>
        <button
          type="button"
          onclick={backToMethods}
          aria-label="Change email address"
          class="rounded-md p-1 text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
        >
          <PenLineIcon class="size-3.5" aria-hidden="true" />
        </button>
      </p>

      <div class="mt-5 flex justify-center" role="group" aria-label="Six digit verification code">
        <InputOTP.Root
          bind:value={code}
          maxlength={6}
          disabled={verifying}
          class="gap-2.5"
          aria-label="Verification code"
        >
          {#snippet children({ cells })}
            <InputOTP.Group class="gap-2.5">
              {#each cells as cell (cell)}
                <InputOTP.Slot
                  {cell}
                  class="size-12 rounded-xl border-border bg-muted/40 text-lg text-foreground data-active:border-primary data-active:bg-muted data-active:ring-2 data-active:ring-primary/60"
                />
              {/each}
            </InputOTP.Group>
          {/snippet}
        </InputOTP.Root>
      </div>
      {#if codeError}
        <p class="mt-2 text-center text-[13px] text-destructive" role="alert">{codeError}</p>
      {/if}

      <p class="mt-3 text-center text-[13px] text-muted-foreground">
        Didn't receive a code?
        {#if resendIn > 0}
          <span class="text-muted-foreground tabular-nums">Resend ({resendIn})</span>
        {:else}
          <button
            type="button"
            onclick={() => void sendCode(true)}
            class="cursor-pointer font-medium text-foreground/90 underline-offset-2 hover:underline"
          >
            Resend
          </button>
        {/if}
      </p>

      <button
        type="button"
        disabled={verifying || code.replace(/\D/g, '').length !== 6}
        onclick={() => void verify(code)}
        class="mt-4 flex h-11 w-full cursor-pointer items-center justify-center gap-2 rounded-xl bg-foreground text-sm font-semibold text-background transition-all duration-200 outline-none hover:bg-foreground/85 focus-visible:ring-2 focus-visible:ring-primary focus-visible:ring-offset-2 focus-visible:ring-offset-card disabled:cursor-wait disabled:opacity-70"
      >
        {#if verifying}
          <LoaderCircleIcon
            class="size-4 animate-spin motion-reduce:animate-none"
            aria-hidden="true"
          />
          Checking…
        {:else}
          Continue <span aria-hidden="true">▸</span>
        {/if}
      </button>

      <button
        type="button"
        onclick={backToMethods}
        class="mt-3 w-full cursor-pointer text-center text-sm font-medium text-foreground/80 transition-colors hover:text-foreground"
      >
        Use another method
      </button>
    {/if}
  </div>

  {#if signUpUrl && view === 'methods'}
    <div class="border-t border-border px-6 py-4 text-center text-sm text-muted-foreground">
      Don't have an account?
      <a href={signUpUrl} class="font-semibold text-foreground underline-offset-2 hover:underline">
        Sign up
      </a>
    </div>
  {/if}
</div>
