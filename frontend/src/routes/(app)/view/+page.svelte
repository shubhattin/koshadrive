<script lang="ts">
  /**
   * Stand-alone file view: `/view?file=<id>&page=<n>&q=<query>&passage=<text>`.
   * Search results and chat citations open here in a new tab.
   */
  import { page } from '$app/state';
  import FilePreview from '$lib/components/drive/file-preview.svelte';
  import { Button } from '$lib/components/ui/button';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import { getFile } from '$lib/drive-api';
  import { queryClient } from '$lib/query-client';
  import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
  import { createQuery } from '@tanstack/svelte-query';
  import { useClerkContext } from 'svelte-clerk/client';

  const clerk = useClerkContext();
  const authReady = $derived(clerk.auth.userId !== undefined && clerk.auth.userId !== null);

  const fileId = $derived(page.url.searchParams.get('file') ?? '');
  const startPage = $derived(Math.max(1, Number(page.url.searchParams.get('page')) || 1));
  const highlight = $derived(page.url.searchParams.get('q') ?? '');
  const passage = $derived(page.url.searchParams.get('passage') ?? '');

  const fileQuery = createQuery(
    () => ({
      queryKey: ['drive', 'file', fileId],
      queryFn: () => getFile(fileId),
      enabled: authReady && fileId !== '',
      retry: 1,
    }),
    () => queryClient,
  );
</script>

<svelte:head>
  <title>{fileQuery.data?.name ?? 'File'} – Koshadrive</title>
</svelte:head>

<div class="h-[calc(100dvh-5.5rem)] min-h-[28rem]">
  {#if !fileId || fileQuery.isError}
    <div class="flex h-full flex-col items-center justify-center gap-2 text-center">
      <TriangleAlertIcon class="size-6 text-destructive" aria-hidden="true" />
      <p class="text-sm font-semibold">This file couldn't be opened</p>
      <p class="max-w-sm text-xs text-muted-foreground">
        It may have been moved or deleted, or the link is incomplete.
      </p>
      <Button href="/drive" size="sm" variant="outline" class="mt-1">Back to your files</Button>
    </div>
  {:else if fileQuery.isPending}
    <div class="flex h-full flex-col gap-4" aria-busy="true">
      <div class="flex items-center gap-2">
        <Skeleton class="size-9 rounded-xl" />
        <div class="flex flex-1 flex-col gap-1.5">
          <Skeleton class="h-4 w-56" />
          <Skeleton class="h-3 w-40" />
        </div>
      </div>
      <Skeleton class="min-h-0 flex-1 rounded-xl" />
    </div>
  {:else}
    <FilePreview
      file={fileQuery.data ?? null}
      page={startPage}
      {highlight}
      {passage}
      open={authReady}
    />
  {/if}
</div>
