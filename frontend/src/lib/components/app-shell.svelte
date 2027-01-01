<script lang="ts">
  import { dev } from '$app/environment';
  import { goto } from '$app/navigation';
  import { page } from '$app/state';
  import { authClient } from '$lib/auth-client';
  import BrandMark from '$lib/components/brand-mark.svelte';
  import { Avatar, AvatarFallback, AvatarImage } from '$lib/components/ui/avatar';
  import { Button } from '$lib/components/ui/button';
  import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
  } from '$lib/components/ui/dropdown-menu';
  import { Popover, PopoverContent, PopoverTrigger } from '$lib/components/ui/popover';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import UsageDialog from '$lib/components/usage-dialog.svelte';
  import { queryClient } from '$lib/query-client';
  import { rememberSignedIn, session } from '$lib/session.svelte';
  import { Gauge, LogOut, Monitor, Moon, Sun } from '@lucide/svelte';
  import { QueryClientProvider } from '@tanstack/svelte-query';
  import { SvelteQueryDevtools } from '@tanstack/svelte-query-devtools';
  import { setMode, userPrefersMode } from 'mode-watcher';
  import { toast } from 'svelte-sonner';

  let { children } = $props();

  const user = $derived(session.user);
  const userId = $derived(user === undefined ? undefined : (user?.id ?? null));
  const loaded = $derived(userId !== undefined);

  // True while an explicit auth navigation (sign-out) is in flight.
  // Suppresses the guard below so it can't fire a competing redirect.
  let authTransition = $state(false);
  let accountOpen = $state(false);
  let usageOpen = $state(false);

  const displayName = $derived(user?.name || 'Account');
  const email = $derived(user?.email ?? '');
  const initials = $derived(
    displayName
      .split(/\s+/)
      .slice(0, 2)
      .map((word) => word[0] ?? '')
      .join('')
      .toUpperCase(),
  );

  $effect(() => {
    if (userId === undefined) return;
    rememberSignedIn(userId !== null);
    if (authTransition) return;
    if (userId === null && page.url.pathname !== '/login') goto('/login');
  });

  async function signOut() {
    if (authTransition) return;
    authTransition = true;
    try {
      const { error } = await authClient.signOut();
      if (error) throw new Error(error.message);
      // The next person on this device must not see cached files.
      queryClient.clear();
      await goto('/login');
    } catch {
      // Stay put: the session is still valid.
      toast.error('Could not log out', { description: 'Check your connection and try again.' });
    } finally {
      authTransition = false;
    }
  }
</script>

<QueryClientProvider client={queryClient}>
  <div class="flex min-h-svh flex-col overflow-x-clip bg-background text-foreground">
    <header class="border-b">
      <div class="mx-auto flex h-14 w-full max-w-5xl items-center justify-between px-4">
        <a href={userId ? '/drive' : '/'} class="flex items-center gap-2 text-lg font-semibold">
          <BrandMark class="size-7" />
          Koshadrive
        </a>
        <div class="flex items-center gap-2">
          <DropdownMenu>
            <DropdownMenuTrigger>
              {#snippet child({ props })}
                <Button {...props} variant="ghost" size="icon" aria-label="Theme">
                  <Sun class="hidden dark:block" />
                  <Moon class="dark:hidden" />
                </Button>
              {/snippet}
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem onSelect={() => setMode('system')}>
                <Monitor /> System{userPrefersMode.current === 'system' ? ' ✓' : ''}
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={() => setMode('light')}>
                <Sun /> Light{userPrefersMode.current === 'light' ? ' ✓' : ''}
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={() => setMode('dark')}>
                <Moon /> Dark{userPrefersMode.current === 'dark' ? ' ✓' : ''}
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
          {#if userId}
            <Popover bind:open={accountOpen}>
              <PopoverTrigger>
                {#snippet child({ props })}
                  <button {...props} class="rounded-full" aria-label="Account">
                    <Avatar class="h-8 w-8">
                      {#if user?.image}
                        <AvatarImage
                          src={user.image}
                          alt={displayName}
                          referrerpolicy="no-referrer"
                        />
                      {/if}
                      <AvatarFallback>{initials}</AvatarFallback>
                    </Avatar>
                  </button>
                {/snippet}
              </PopoverTrigger>
              <PopoverContent align="end" class="w-64">
                <div class="flex items-center gap-3">
                  <Avatar class="h-10 w-10">
                    {#if user?.image}
                      <AvatarImage
                        src={user.image}
                        alt={displayName}
                        referrerpolicy="no-referrer"
                      />
                    {/if}
                    <AvatarFallback>{initials}</AvatarFallback>
                  </Avatar>
                  <div class="flex min-w-0 flex-col">
                    <span class="truncate text-sm font-medium">{displayName}</span>
                    {#if email}
                      <span class="truncate text-xs text-muted-foreground">{email}</span>
                    {/if}
                  </div>
                </div>
                <Button
                  variant="ghost"
                  class="mt-3 w-full justify-start"
                  onclick={() => {
                    accountOpen = false;
                    usageOpen = true;
                  }}
                >
                  <Gauge /> Usage and limits
                </Button>
                <Button
                  variant="ghost"
                  class="w-full justify-start"
                  disabled={authTransition}
                  onclick={signOut}
                >
                  <LogOut /> Log out
                </Button>
              </PopoverContent>
            </Popover>
          {:else if loaded && !authTransition}
            <Button href="/login" size="sm">Sign in</Button>
          {:else}
            <Skeleton class="h-8 w-8 rounded-full" />
          {/if}
        </div>
      </div>
    </header>
    <!-- The stand-alone file view uses the full width and height. -->
    <main
      class={page.url.pathname.startsWith('/view')
        ? 'mx-auto w-full max-w-7xl flex-1 px-3 py-3 sm:px-4'
        : 'mx-auto w-full max-w-5xl flex-1 px-4 py-8'}
    >
      {#if session.unreachable}
        <div class="flex flex-col items-center gap-3 py-20 text-center" role="alert">
          <p class="font-semibold">The sign-in service is not reachable</p>
          <p class="max-w-sm text-sm text-muted-foreground">
            Your files are safe. Check your connection, or try again in a moment.
          </p>
          <Button size="sm" variant="outline" onclick={() => void session.retry()}>Try again</Button
          >
        </div>
      {:else}
        {@render children()}
      {/if}
    </main>
  </div>
  {#if userId}
    <UsageDialog bind:open={usageOpen} />
  {/if}
  {#if dev}
    <SvelteQueryDevtools />
  {/if}
</QueryClientProvider>
