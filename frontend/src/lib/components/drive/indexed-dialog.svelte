<script lang="ts">
  import { formatBytes, formatDate } from '$lib/components/drive/file-helpers';
  import { Button } from '$lib/components/ui/button';
  import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogHeader,
    DialogTitle,
  } from '$lib/components/ui/dialog';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import type { FileDto } from '$lib/drive-api';
  import BadgeCheckIcon from '@lucide/svelte/icons/badge-check';
  import EyeIcon from '@lucide/svelte/icons/eye';
  import FileTextIcon from '@lucide/svelte/icons/file-text';
  import SearchXIcon from '@lucide/svelte/icons/search-x';

  let {
    open = $bindable(false),
    files,
    loading,
    onOpen,
    onRetry,
  }: {
    open?: boolean;
    files: FileDto[];
    loading: boolean;
    onOpen: (file: FileDto) => void;
    onRetry: () => void;
  } = $props();

  const indexed = $derived(files.filter((f) => f.indexing_status === 'ready'));
</script>

<Dialog bind:open>
  <DialogContent class="flex max-h-[85dvh] max-w-lg flex-col overflow-hidden">
    <DialogHeader class="shrink-0">
      <div class="flex items-center gap-2 pr-10">
        <span
          class="grid size-9 shrink-0 place-items-center rounded-xl bg-emerald-500/15 text-emerald-600 dark:text-emerald-400"
        >
          <BadgeCheckIcon class="size-4" aria-hidden="true" />
        </span>
        <div class="min-w-0 flex-1">
          <DialogTitle class="text-left">Indexed documents</DialogTitle>
          <DialogDescription class="text-left">
            {#if loading}
              Loading…
            {:else}
              {indexed.length} searchable{indexed.length === 1 ? '' : 's'} in this folder
            {/if}
          </DialogDescription>
        </div>
      </div>
    </DialogHeader>

    <div class="min-h-0 flex-1 overflow-y-auto">
      {#if loading}
        <div class="flex flex-col gap-2">
          {#each Array(4) as _, i (i)}
            <Skeleton class="h-[56px] w-full rounded-xl" />
          {/each}
        </div>
      {:else if indexed.length === 0}
        <div
          class="flex flex-col items-center gap-2 rounded-2xl border border-dashed px-6 py-10 text-center"
        >
          <span class="grid size-11 place-items-center rounded-2xl bg-muted text-muted-foreground">
            <SearchXIcon class="size-5" aria-hidden="true" />
          </span>
          <p class="font-semibold">Nothing searchable yet</p>
          <p class="max-w-sm text-sm text-muted-foreground">
            Uploaded documents appear here once they're prepared for search.
          </p>
          <Button size="sm" variant="outline" class="mt-1" onclick={onRetry}>Refresh</Button>
        </div>
      {:else}
        <ul class="flex flex-col gap-1.5">
          {#each indexed as file (file.id)}
            <li>
              <button
                type="button"
                onclick={() => {
                  open = false;
                  onOpen(file);
                }}
                class="group flex w-full cursor-pointer items-center gap-2.5 rounded-xl border bg-card/70 p-2.5 text-left transition-all duration-150 hover:border-primary/40 hover:shadow-sm"
              >
                <span
                  class="grid size-9 shrink-0 place-items-center rounded-lg bg-primary/10 text-primary"
                >
                  <FileTextIcon class="size-4" aria-hidden="true" />
                </span>
                <span class="min-w-0 flex-1">
                  <span class="flex items-center gap-1.5">
                    <span class="truncate text-[13px] font-medium">{file.name}</span>
                    <BadgeCheckIcon
                      class="size-3.5 shrink-0 text-emerald-600 dark:text-emerald-400"
                      aria-label="Indexed for search"
                    />
                  </span>
                  <span class="block truncate text-[11px] text-muted-foreground">
                    {formatBytes(file.size)} · {formatDate(file.created_at)}
                    {#if file.chunk_count > 0}
                      · {file.chunk_count} sections{/if}
                  </span>
                </span>
                <EyeIcon
                  class="size-4 shrink-0 text-muted-foreground transition-colors group-hover:text-primary"
                  aria-hidden="true"
                />
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  </DialogContent>
</Dialog>
