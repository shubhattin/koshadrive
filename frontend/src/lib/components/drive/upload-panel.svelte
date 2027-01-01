<script lang="ts">
  import { formatBytes } from '$lib/components/drive/file-helpers';
  import { Button } from '$lib/components/ui/button';
  import { Progress } from '$lib/components/ui/progress';
  import { uploads, type UploadItem, type UploadStage } from '$lib/uploads.svelte';
  import { cn } from '$lib/utils';
  import CheckIcon from '@lucide/svelte/icons/check';
  import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
  import CloudUploadIcon from '@lucide/svelte/icons/cloud-upload';
  import FileUpIcon from '@lucide/svelte/icons/file-up';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
  import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
  import XIcon from '@lucide/svelte/icons/x';

  let { onRetry }: { onRetry: (item: UploadItem) => void } = $props();

  function stageLabel(stage: UploadStage): string {
    switch (stage) {
      case 'preparing':
        return 'Preparing';
      case 'uploading':
        return 'Uploading';
      case 'confirming':
        return 'Finishing';
      case 'done':
        return 'Uploaded';
      case 'error':
        return 'Needs attention';
    }
  }

  const busy = $derived(uploads.activeCount > 0);
  const clearable = $derived(uploads.finishedCount > 0);
</script>

{#if uploads.hasItems}
  <aside
    aria-label="Uploads"
    class="fixed right-4 bottom-4 z-50 w-[calc(100vw-2rem)] max-w-sm overflow-hidden rounded-2xl border bg-card/95 shadow-xl shadow-black/10 backdrop-blur transition-transform duration-200"
  >
    <div class="flex items-center gap-2 border-b px-3 py-2.5">
      <span
        class={cn(
          'grid size-8 shrink-0 place-items-center rounded-xl',
          busy ? 'bg-primary/15 text-primary' : 'bg-muted text-muted-foreground',
        )}
      >
        {#if busy}
          <LoaderCircleIcon
            class="size-4 animate-spin motion-reduce:animate-none"
            aria-hidden="true"
          />
        {:else}
          <CloudUploadIcon class="size-4" aria-hidden="true" />
        {/if}
      </span>
      <div class="min-w-0 flex-1" role="status">
        <p class="truncate text-sm font-semibold">
          {busy
            ? `Uploading ${uploads.activeCount} file${uploads.activeCount === 1 ? '' : 's'}…`
            : uploads.finishedCount > 0
              ? `${uploads.finishedCount} finished`
              : 'Uploads'}
        </p>
      </div>
      <Button
        variant="ghost"
        size="sm"
        class="h-7 shrink-0 px-2 text-xs"
        disabled={!clearable}
        onclick={() => uploads.clearFinished()}
      >
        Clear all
      </Button>
      <Button
        variant="ghost"
        size="icon"
        class="h-7 w-7 shrink-0"
        aria-label={uploads.collapsed ? 'Expand uploads panel' : 'Collapse uploads panel'}
        aria-expanded={!uploads.collapsed}
        onclick={() => (uploads.collapsed = !uploads.collapsed)}
      >
        <ChevronDownIcon
          class={cn('size-4 transition-transform duration-200', uploads.collapsed && 'rotate-180')}
          aria-hidden="true"
        />
      </Button>
    </div>

    {#if !uploads.collapsed}
      <ul class="flex max-h-72 flex-col gap-1 overflow-y-auto p-2">
        {#each uploads.items as item (item.id)}
          {@const finished = item.stage === 'done' || item.stage === 'error'}
          {@const showTrack = item.stage === 'uploading' && item.progress !== null}
          <li
            class="flex items-center gap-2.5 rounded-xl px-2 py-2 transition-colors hover:bg-muted/50"
          >
            <span
              class={cn(
                'grid size-8 shrink-0 place-items-center rounded-lg',
                item.stage === 'error'
                  ? 'bg-destructive/10 text-destructive'
                  : item.stage === 'done'
                    ? 'bg-emerald-500/15 text-emerald-600 dark:text-emerald-400'
                    : 'bg-primary/10 text-primary',
              )}
            >
              {#if item.stage === 'done'}
                <CheckIcon class="size-4" aria-hidden="true" />
              {:else if item.stage === 'error'}
                <TriangleAlertIcon class="size-4" aria-hidden="true" />
              {:else if item.stage === 'preparing' || item.stage === 'uploading' || item.stage === 'confirming'}
                <LoaderCircleIcon
                  class="size-4 animate-spin motion-reduce:animate-none"
                  aria-hidden="true"
                />
              {:else}
                <FileUpIcon class="size-4" aria-hidden="true" />
              {/if}
            </span>
            <div class="min-w-0 flex-1">
              <div class="flex items-baseline justify-between gap-2">
                <p class="truncate text-[13px] font-medium">{item.name}</p>
                {#if showTrack}
                  <span class="shrink-0 text-[11px] font-semibold text-primary tabular-nums">
                    {item.progress}%
                  </span>
                {/if}
              </div>
              <p
                class={cn(
                  'truncate text-xs',
                  item.stage === 'error' ? 'text-destructive' : 'text-muted-foreground',
                )}
              >
                {formatBytes(item.size)} · {item.note}
              </p>
              {#if showTrack}
                <Progress value={item.progress ?? 0} class="mt-1.5 h-1.5" />
              {/if}
            </div>
            {#if item.stage === 'error'}
              <Button
                variant="ghost"
                size="icon"
                class="h-7 w-7 shrink-0 text-amber-600 dark:text-amber-400"
                aria-label={`Try uploading ${item.name} again`}
                title="Try again"
                onclick={() => onRetry(item)}
              >
                <RefreshCwIcon class="size-3.5" aria-hidden="true" />
              </Button>
            {/if}
            {#if finished}
              <Button
                variant="ghost"
                size="icon"
                class="h-7 w-7 shrink-0"
                aria-label={`Dismiss ${item.name}`}
                title="Dismiss"
                onclick={() => uploads.dismiss(item.id)}
              >
                <XIcon class="size-3.5" aria-hidden="true" />
              </Button>
            {:else}
              <span
                class="shrink-0 rounded-full bg-primary/10 px-2 py-0.5 text-[11px] font-semibold text-primary"
              >
                {stageLabel(item.stage)}
              </span>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </aside>
{/if}
