<script lang="ts">
  import * as AlertDialog from '$lib/components/ui/alert-dialog';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import * as Popover from '$lib/components/ui/popover';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import type { FolderDto } from '$lib/drive-api';
  import { cn } from '$lib/utils';
  import BotIcon from '@lucide/svelte/icons/bot';
  import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
  import FolderIcon from '@lucide/svelte/icons/folder';
  import FolderInputIcon from '@lucide/svelte/icons/folder-input';
  import FolderOpenIcon from '@lucide/svelte/icons/folder-open';
  import PencilIcon from '@lucide/svelte/icons/pencil';
  import Trash2Icon from '@lucide/svelte/icons/trash-2';

  let {
    folders,
    loading,
    busyId,
    onOpen,
    onRename,
    onDelete,
    onAsk,
    onMove,
  }: {
    folders: FolderDto[];
    loading: boolean;
    busyId: string | null;
    onOpen: (folder: FolderDto) => void;
    onRename: (folder: FolderDto, name: string) => void;
    onDelete: (folder: FolderDto) => void;
    onAsk?: (folder: FolderDto) => void;
    onMove?: (folder: FolderDto) => void;
  } = $props();

  let menuFor = $state<string | null>(null);
  let renaming = $state<FolderDto | null>(null);
  let renameValue = $state('');
  let confirmTarget = $state<FolderDto | null>(null);
  let confirmOpen = $state(false);

  function startRename(folder: FolderDto) {
    renaming = folder;
    renameValue = folder.name;
    menuFor = null;
  }

  function submitRename() {
    if (!renaming) return;
    const name = renameValue.trim();
    if (!name || name === renaming.name) {
      renaming = null;
      return;
    }
    onRename(renaming, name);
    renaming = null;
  }

  function askDelete(folder: FolderDto) {
    confirmTarget = folder;
    menuFor = null;
    confirmOpen = true;
  }
</script>

<div class="flex flex-col gap-2">
  {#if loading && folders.length === 0}
    <div class="grid grid-cols-2 gap-2 sm:grid-cols-3 lg:grid-cols-4">
      {#each Array(4) as _, i (i)}
        <Skeleton class="h-[64px] w-full rounded-xl" />
      {/each}
    </div>
  {:else if folders.length === 0}
    <!-- Empty: parent renders contextual empty states; render nothing here. -->
  {:else}
    <div class="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-3">
      {#each folders as folder, i (folder.id)}
        <article
          style="animation-delay: {Math.min(i, 8) * 35}ms"
          class="drive-rise group flex items-center gap-2.5 rounded-xl border bg-card/80 p-2.5 transition-all duration-150 hover:-translate-y-px hover:border-primary/40 hover:shadow-md hover:shadow-primary/5"
        >
          <button
            type="button"
            onclick={() => onOpen(folder)}
            aria-label={`Open folder ${folder.name}`}
            class="flex min-w-0 flex-1 cursor-pointer items-center gap-2.5 rounded-lg text-left outline-none focus-visible:ring-2 focus-visible:ring-ring/40"
          >
            <span
              class="grid size-10 shrink-0 place-items-center rounded-xl bg-primary/10 text-primary ring-1 ring-border transition-colors duration-150 group-hover:bg-primary/15"
            >
              <FolderIcon class="size-5" aria-hidden="true" />
            </span>
            <span class="min-w-0 flex-1">
              {#if renaming?.id === folder.id}
                <!-- rename editor replaces label inline -->
                <span
                  class="block"
                  onclick={(e) => e.stopPropagation()}
                  onkeydown={(e) => e.stopPropagation()}
                  role="presentation"
                >
                  <Input
                    bind:value={renameValue}
                    aria-label="Folder name"
                    class="h-7 text-sm"
                    onkeydown={(e: KeyboardEvent) => {
                      if (e.key === 'Enter') submitRename();
                      if (e.key === 'Escape') renaming = null;
                    }}
                    onblur={submitRename}
                  />
                </span>
              {:else}
                <span class="block truncate text-sm font-medium">{folder.name}</span>
                <span class="block text-[11px] text-muted-foreground">Folder</span>
              {/if}
            </span>
          </button>
          <Popover.Root
            open={menuFor === folder.id}
            onOpenChange={(o) => {
              if (o) menuFor = folder.id;
              else if (menuFor === folder.id) menuFor = null;
            }}
          >
            <Popover.Trigger>
              {#snippet child({ props })}
                <Button
                  {...props}
                  size="icon"
                  variant="ghost"
                  class="size-7 shrink-0"
                  aria-label={`More actions for ${folder.name}`}
                >
                  <EllipsisIcon aria-hidden="true" />
                </Button>
              {/snippet}
            </Popover.Trigger>
            <Popover.Content align="end" class="w-44 gap-1 p-1">
              <Button
                variant="ghost"
                class="w-full justify-start gap-2"
                onclick={() => {
                  menuFor = null;
                  onOpen(folder);
                }}
              >
                <FolderOpenIcon aria-hidden="true" /> Open
              </Button>
              <Button
                variant="ghost"
                class="w-full justify-start gap-2"
                onclick={() => {
                  menuFor = null;
                  onAsk?.(folder);
                }}
              >
                <BotIcon aria-hidden="true" /> Ask about this folder
              </Button>
              <Button
                variant="ghost"
                class="w-full justify-start gap-2"
                disabled={busyId === folder.id}
                onclick={() => startRename(folder)}
              >
                <PencilIcon aria-hidden="true" /> Rename
              </Button>
              {#if onMove}
                <Button
                  variant="ghost"
                  class="w-full justify-start gap-2"
                  disabled={busyId === folder.id}
                  onclick={() => {
                    menuFor = null;
                    onMove(folder);
                  }}
                >
                  <FolderInputIcon aria-hidden="true" /> Move to…
                </Button>
              {/if}
              <Button
                variant="ghost"
                class={cn('w-full justify-start gap-2 text-destructive hover:text-destructive')}
                disabled={busyId === folder.id}
                onclick={() => askDelete(folder)}
              >
                <Trash2Icon aria-hidden="true" /> Delete
              </Button>
            </Popover.Content>
          </Popover.Root>
        </article>
      {/each}
    </div>
  {/if}
</div>

<AlertDialog.Root bind:open={confirmOpen}>
  <AlertDialog.Content>
    <AlertDialog.Header>
      <AlertDialog.Title>Delete “{confirmTarget?.name ?? 'this folder'}”?</AlertDialog.Title>
      <AlertDialog.Description>
        Everything inside it — subfolders and files — will be permanently removed. This can't be
        undone.
      </AlertDialog.Description>
    </AlertDialog.Header>
    <AlertDialog.Footer>
      <AlertDialog.Cancel>Keep folder</AlertDialog.Cancel>
      <AlertDialog.Action
        variant="destructive"
        onclick={() => {
          if (confirmTarget) onDelete(confirmTarget);
          confirmOpen = false;
          confirmTarget = null;
        }}
      >
        Delete
      </AlertDialog.Action>
    </AlertDialog.Footer>
  </AlertDialog.Content>
</AlertDialog.Root>
