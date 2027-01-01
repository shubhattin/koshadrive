<script lang="ts">
  import type { FileDto, FolderDto } from '$lib/api';
  import { Button } from '$lib/components/ui/button';
  import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
  } from '$lib/components/ui/dialog';
  /**
   * "Move to…" picker: a lazy, expandable folder tree ending in one submit.
   *
   * Children load per node on expand (`GET /api/folders?parent_id=`) instead of
   * walking the whole drive up front, so opening the dialog on a large library
   * stays instant. When moving a *folder*, its own subtree is pruned — the
   * server rejects a move into the folder itself or any descendant, so
   * offering those rows would only produce an error.
   */
  import { listFolders } from '$lib/drive-api';
  import { cn } from '$lib/utils';
  import CheckIcon from '@lucide/svelte/icons/check';
  import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
  import FileTextIcon from '@lucide/svelte/icons/file-text';
  import FolderIcon from '@lucide/svelte/icons/folder';
  import FolderOpenIcon from '@lucide/svelte/icons/folder-open';
  import HardDriveIcon from '@lucide/svelte/icons/hard-drive';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';

  type Item = { kind: 'file'; item: FileDto } | { kind: 'folder'; item: FolderDto };

  let {
    open = $bindable(false),
    busy = false,
    target,
    /** Where it lives now; preselected and disabled (a no-op move). */
    currentFolderId = null,
    onMove,
  }: {
    open?: boolean;
    busy?: boolean;
    target: Item | null;
    currentFolderId?: string | null;
    onMove: (folderId: string | null) => void;
  } = $props();

  const ROOT = 'root';

  let children = $state<Record<string, FolderDto[]>>({});
  let loading = $state<Record<string, boolean>>({});
  let expanded = $state<Record<string, boolean>>({});
  /** `null` = drive root, `undefined` = nothing chosen yet. */
  let picked = $state<string | null | undefined>(undefined);

  const movingFolder = $derived(target?.kind === 'folder');
  const currentKey = $derived(currentFolderId ?? ROOT);

  async function load(parentKey: string, force = false) {
    if (!force && children[parentKey] !== undefined) return;
    loading[parentKey] = true;
    try {
      const rows = await listFolders(parentKey === ROOT ? null : parentKey);
      children[parentKey] = rows;
    } catch {
      children[parentKey] = [];
    } finally {
      loading[parentKey] = false;
    }
  }

  function toggle(key: string) {
    expanded[key] = !expanded[key];
    if (expanded[key]) void load(key);
  }

  function submit(e: Event) {
    e.preventDefault();
    if (busy || picked === undefined) return;
    onMove(picked);
  }

  // Reset per open: fresh tree, selection back to where the item lives now.
  $effect(() => {
    if (!open) return;
    void target;
    void load(ROOT);
    picked = currentKey === ROOT ? null : currentKey;
  });

  /** A folder can never move into itself or its own descendants. */
  function blocked(folder: FolderDto): boolean {
    return movingFolder && target?.kind === 'folder' && folder.id === target.item.id;
  }

  const label = $derived(
    target?.kind === 'folder'
      ? `Move folder “${target.item.name}”`
      : target?.kind === 'file'
        ? `Move “${target.item.name}”`
        : 'Move',
  );
</script>

{#snippet row(key: string, folder: FolderDto, depth: number)}
  {@const isBlocked = blocked(folder)}
  {@const isPicked = picked === folder.id}
  <div class={cn(isBlocked && 'opacity-50')}>
    <div
      class={cn(
        'flex items-center gap-1 rounded-md pr-1 transition-colors',
        isPicked && 'bg-primary/10',
      )}
    >
      <Button
        variant="ghost"
        size="icon"
        class="size-6 shrink-0"
        tabindex={isBlocked ? -1 : 0}
        aria-label={expanded[key] ? `Collapse ${folder.name}` : `Expand ${folder.name}`}
        onclick={() => !isBlocked && toggle(key)}
      >
        {#if loading[key]}
          <LoaderCircleIcon class="size-3.5 animate-spin" aria-hidden="true" />
        {:else}
          <ChevronRightIcon
            class={cn('size-3.5 transition-transform', expanded[key] && 'rotate-90')}
            aria-hidden="true"
          />
        {/if}
      </Button>
      <button
        type="button"
        disabled={isBlocked || key === currentKey}
        style:padding-left={`${8 + depth * 14}px`}
        class="flex min-w-0 flex-1 cursor-pointer items-center gap-2 rounded-md py-1.5 text-left text-[13px] transition-colors hover:bg-muted/60 disabled:cursor-not-allowed disabled:hover:bg-transparent"
        onclick={() => (picked = folder.id)}
      >
        {#if isPicked}
          <CheckIcon class="size-3.5 shrink-0 text-primary" aria-hidden="true" />
        {:else}
          <span class="size-3.5 shrink-0"></span>
        {/if}
        {#if expanded[key]}
          <FolderOpenIcon class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
        {:else}
          <FolderIcon class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
        {/if}
        <span class="min-w-0 flex-1 truncate">{folder.name}</span>
        {#if key === currentKey}
          <span class="shrink-0 text-[10px] tracking-wide text-muted-foreground uppercase">
            Current
          </span>
        {:else if isBlocked}
          <span class="shrink-0 text-[10px] tracking-wide text-muted-foreground uppercase">
            Inside itself
          </span>
        {/if}
      </button>
    </div>
    {#if expanded[key] && !isBlocked}
      {@render tree(key, depth + 1)}
    {/if}
  </div>
{/snippet}

{#snippet tree(parentKey: string, depth: number)}
  {#if loading[parentKey] && !children[parentKey]}
    <p class="px-3 py-2 text-xs text-muted-foreground" style:padding-left={`${30 + depth * 14}px`}>
      Loading…
    </p>
  {:else if (children[parentKey] ?? []).length === 0}
    <p class="px-3 py-2 text-xs text-muted-foreground" style:padding-left={`${30 + depth * 14}px`}>
      No subfolders
    </p>
  {:else}
    {#each children[parentKey] ?? [] as folder (folder.id)}
      {@render row(folder.id, folder, depth)}
    {/each}
  {/if}
{/snippet}

<Dialog bind:open>
  <DialogContent class="max-w-md">
    <DialogHeader>
      <div class="flex items-center gap-2 pr-10">
        <span class="grid size-9 shrink-0 place-items-center rounded-xl bg-primary/10 text-primary">
          {#if movingFolder}
            <FolderOpenIcon class="size-4" aria-hidden="true" />
          {:else}
            <FileTextIcon class="size-4" aria-hidden="true" />
          {/if}
        </span>
        <div class="min-w-0">
          <DialogTitle class="text-left">{label}</DialogTitle>
          <DialogDescription class="text-left">Choose a destination folder</DialogDescription>
        </div>
      </div>
    </DialogHeader>

    <form onsubmit={submit} class="flex flex-col gap-3">
      <div
        class="max-h-72 min-h-32 overflow-y-auto rounded-lg border border-border/70 bg-background p-1"
      >
        {#snippet rootRow()}
          <div
            class={cn(
              'flex items-center gap-1 rounded-md pr-1 transition-colors',
              picked === null && 'bg-primary/10',
            )}
          >
            <Button
              variant="ghost"
              size="icon"
              class="size-6 shrink-0"
              aria-label={expanded[ROOT] ? 'Collapse My Drive' : 'Expand My Drive'}
              onclick={() => toggle(ROOT)}
            >
              {#if loading[ROOT]}
                <LoaderCircleIcon class="size-3.5 animate-spin" aria-hidden="true" />
              {:else}
                <ChevronRightIcon
                  class={cn('size-3.5 transition-transform', expanded[ROOT] && 'rotate-90')}
                  aria-hidden="true"
                />
              {/if}
            </Button>
            <button
              type="button"
              disabled={currentFolderId === null}
              class="flex min-w-0 flex-1 cursor-pointer items-center gap-2 rounded-md py-1.5 pl-2 text-left text-[13px] transition-colors hover:bg-muted/60 disabled:cursor-not-allowed disabled:hover:bg-transparent"
              onclick={() => (picked = null)}
            >
              {#if picked === null}
                <CheckIcon class="size-3.5 shrink-0 text-primary" aria-hidden="true" />
              {:else}
                <span class="size-3.5 shrink-0"></span>
              {/if}
              <HardDriveIcon class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span class="min-w-0 flex-1 truncate">My Drive</span>
              {#if currentFolderId === null}
                <span class="shrink-0 text-[10px] tracking-wide text-muted-foreground uppercase">
                  Current
                </span>
              {/if}
            </button>
          </div>
        {/snippet}
        {@render rootRow()}
        {#if expanded[ROOT]}
          {@render tree(ROOT, 1)}
        {/if}
      </div>

      <DialogFooter>
        <Button type="button" variant="ghost" onclick={() => (open = false)}>Cancel</Button>
        <Button type="submit" disabled={busy || picked === undefined || picked === currentKey}>
          {#if busy}
            <LoaderCircleIcon class="size-4 animate-spin" aria-hidden="true" /> Moving…
          {:else}
            Move here
          {/if}
        </Button>
      </DialogFooter>
    </form>
  </DialogContent>
</Dialog>
