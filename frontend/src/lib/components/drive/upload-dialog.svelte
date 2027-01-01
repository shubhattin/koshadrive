<script lang="ts">
  import { formatBytes } from '$lib/components/drive/file-helpers';
  import { Button } from '$lib/components/ui/button';
  import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogHeader,
    DialogTitle,
  } from '$lib/components/ui/dialog';
  import { queryClient } from '$lib/query-client';
  import { uploads } from '$lib/uploads.svelte';
  import { usageQueryOptions } from '$lib/usage';
  import { cn } from '$lib/utils';
  import CloudUploadIcon from '@lucide/svelte/icons/cloud-upload';
  import FileUpIcon from '@lucide/svelte/icons/file-up';
  import FolderIcon from '@lucide/svelte/icons/folder';
  import XIcon from '@lucide/svelte/icons/x';
  import { createQuery } from '@tanstack/svelte-query';

  let {
    open = $bindable(false),
    folderName,
    onPick,
  }: {
    open?: boolean;
    folderName: string;
    onPick: (files: File[]) => void;
  } = $props();

  let dragOver = $state(false);
  let picker: HTMLInputElement | null = $state(null);
  let staged = $state<File[]>([]);

  const usageQuery = createQuery(
    () => ({ ...usageQueryOptions, enabled: open }),
    () => queryClient,
  );
  const usage = $derived(usageQuery.data);
  const maxBytes = $derived(usage?.max_file_bytes ?? Infinity);
  const bytesLeft = $derived(
    usage?.storage_limit == null ? Infinity : Math.max(0, usage.storage_limit - usage.storage_used),
  );
  const stagedBytes = $derived(staged.reduce((n, f) => n + f.size, 0));
  /** Why these files can't be uploaded as they are, if so. */
  const problem = $derived(
    staged.some((f) => f.size > maxBytes)
      ? `Files can be up to ${formatBytes(maxBytes)} each. Remove the larger ones to continue.`
      : stagedBytes > bytesLeft
        ? `These files need ${formatBytes(stagedBytes)}, and you have ${formatBytes(bytesLeft)} left.`
        : null,
  );

  function addFiles(files: File[]) {
    const valid = files.filter((f) => f.size > 0);
    if (valid.length) staged = [...staged, ...valid];
  }

  function onDrop(e: DragEvent) {
    e.preventDefault();
    dragOver = false;
    if (e.dataTransfer?.files?.length) addFiles([...e.dataTransfer.files]);
  }

  function removeAt(i: number) {
    staged = staged.filter((_, j) => j !== i);
  }

  function submit() {
    if (!staged.length || problem) return;
    onPick(staged);
    staged = [];
    open = false;
  }

  $effect(() => {
    if (!open) {
      staged = [];
      dragOver = false;
    }
  });
</script>

<Dialog bind:open>
  <DialogContent class="max-h-[85dvh] max-w-lg overflow-y-auto">
    <DialogHeader>
      <div class="flex items-center gap-2 pr-10">
        <span class="grid size-9 shrink-0 place-items-center rounded-xl bg-primary/10 text-primary">
          <CloudUploadIcon class="size-4" aria-hidden="true" />
        </span>
        <div class="min-w-0 flex-1">
          <DialogTitle class="text-left">Upload files</DialogTitle>
          <DialogDescription class="flex items-center gap-1 text-left">
            <FolderIcon class="size-3 shrink-0" aria-hidden="true" />
            <span class="truncate">to {folderName}</span>
            {#if uploads.activeCount > 0}
              <span class="shrink-0">· {uploads.activeCount} in progress</span>
            {/if}
          </DialogDescription>
        </div>
      </div>
    </DialogHeader>

    <div
      role="button"
      tabindex={0}
      aria-label="Drop files here or browse"
      onkeydown={(e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          picker?.click();
        }
      }}
      onclick={() => {
        picker?.click();
      }}
      ondragover={(e) => {
        e.preventDefault();
        dragOver = true;
      }}
      ondragleave={() => (dragOver = false)}
      ondrop={onDrop}
      class={cn(
        'group cursor-pointer rounded-2xl border-2 border-dashed p-6 text-center transition-all duration-150 outline-none focus-visible:ring-2 focus-visible:ring-ring/40',
        dragOver
          ? 'scale-[1.01] border-primary bg-primary/5'
          : 'border-border bg-muted/30 hover:border-primary/50 hover:bg-muted/50',
      )}
    >
      <div class="flex flex-col items-center gap-2">
        <span
          class="grid size-11 place-items-center rounded-2xl bg-primary text-primary-foreground transition-transform duration-150 group-hover:scale-105"
        >
          <CloudUploadIcon class="size-5" aria-hidden="true" />
        </span>
        <p class="text-sm font-semibold">{dragOver ? 'Drop to add' : 'Drag & drop, or browse'}</p>
        <p class="text-xs text-muted-foreground">
          PDFs, Word, text and images — searchable automatically
        </p>
        {#if usage}
          <p class="text-xs text-muted-foreground">
            {`Up to ${formatBytes(usage.max_file_bytes)} per file`}{Number.isFinite(bytesLeft)
              ? ` · ${formatBytes(bytesLeft)} free`
              : ''}
          </p>
        {/if}
        <Button size="sm" variant="secondary" class="pointer-events-none mt-1" tabindex={-1}>
          <FileUpIcon aria-hidden="true" /> Choose files
        </Button>
      </div>
      <input
        bind:this={picker}
        type="file"
        multiple
        class="hidden"
        tabindex={-1}
        onclick={(e) => e.stopPropagation()}
        onchange={(e) => {
          const files = e.currentTarget.files;
          if (files?.length) addFiles([...files]);
          e.currentTarget.value = '';
        }}
      />
    </div>

    {#if staged.length > 0}
      <ul class="flex max-h-56 flex-col gap-1 overflow-y-auto rounded-xl border bg-muted/20 p-1.5">
        {#each staged as file, i (i)}
          <li class="flex items-center gap-2 rounded-lg px-2 py-1.5 hover:bg-muted/50">
            <FileUpIcon class="size-4 shrink-0 text-primary" aria-hidden="true" />
            <div class="min-w-0 flex-1">
              <p class="truncate text-[13px] font-medium">{file.name}</p>
              <p
                class={cn(
                  'text-[11px]',
                  file.size > maxBytes ? 'font-medium text-destructive' : 'text-muted-foreground',
                )}
              >
                {formatBytes(file.size)}{file.size > maxBytes ? ' · too large' : ''}
              </p>
            </div>
            <Button
              variant="ghost"
              size="icon"
              class="size-7 shrink-0"
              aria-label={`Remove ${file.name}`}
              onclick={() => removeAt(i)}
            >
              <XIcon class="size-3.5" aria-hidden="true" />
            </Button>
          </li>
        {/each}
      </ul>
    {/if}

    {#if problem}
      <p class="text-sm text-destructive" role="alert">{problem}</p>
    {/if}

    <div class="flex items-center justify-end gap-2">
      <Button variant="ghost" onclick={() => (open = false)}>Cancel</Button>
      <Button disabled={staged.length === 0 || problem !== null} onclick={submit}>
        Upload {staged.length > 0 ? `(${staged.length})` : ''}
      </Button>
    </div>
  </DialogContent>
</Dialog>
