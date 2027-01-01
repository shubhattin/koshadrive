<script lang="ts">
  import AppShell from '$lib/components/app-shell.svelte';
  import { Toaster } from '$lib/components/ui/sonner';

  let { children } = $props();
</script>

<AppShell>
  {@render children()}
</AppShell>
<Toaster richColors position="top-center" />
