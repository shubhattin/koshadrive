<script lang="ts">
  import { goto } from '$app/navigation';
  import Login from '$lib/components/auth/Login.svelte';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import { session } from '$lib/session.svelte';

  $effect(() => {
    if (session.user) void goto('/drive', { replaceState: true });
  });
</script>

<svelte:head><title>Sign in – Koshadrive</title></svelte:head>

<div class="flex items-center justify-center py-8">
  {#if session.user === null}
    <Login />
  {:else}
    <Skeleton class="h-72 w-full max-w-sm rounded-2xl" />
  {/if}
</div>
