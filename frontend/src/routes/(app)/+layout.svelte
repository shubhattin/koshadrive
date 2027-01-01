<script lang="ts">
  import { PUBLIC_CLERK_PUBLISHABLE_KEY } from '$env/static/public';
  import AppShell from '$lib/components/app-shell.svelte';
  import { Toaster } from '$lib/components/ui/sonner';
  import { ClerkProvider } from 'svelte-clerk/client';

  let { children } = $props();
</script>

<ClerkProvider
  publishableKey={PUBLIC_CLERK_PUBLISHABLE_KEY}
  afterSignInUrl="/drive"
  afterSignUpUrl="/drive"
>
  <AppShell>
    {@render children()}
  </AppShell>
  <Toaster richColors position="top-center" />
</ClerkProvider>
