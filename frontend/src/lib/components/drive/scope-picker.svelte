<script lang="ts">
  import { Input } from '$lib/components/ui/input';
  import * as Popover from '$lib/components/ui/popover';
  import { findFilesByName, type FileDto } from '$lib/drive-api';
  import { cn } from '$lib/utils';
  import CheckIcon from '@lucide/svelte/icons/check';
  import FolderIcon from '@lucide/svelte/icons/folder';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import XIcon from '@lucide/svelte/icons/x';

  export type ScopeFile = { id: string; name: string };
  export type ScopeValue =
    | { kind: 'all' }
    | { kind: 'folder'; folder_id: string }
    | { kind: 'files'; file_ids: string[] };

  let {
    scope,
    folder = null,
    selected = [],
    onChange,
  }: {
    scope: ScopeValue;
    /** Folder the user currently has open. Enables "This folder". */
    folder?: { id: string; name: string } | null;
    selected?: ScopeFile[];
    onChange: (scope: ScopeValue, selected: ScopeFile[]) => void;
  } = $props();

  let pickerOpen = $state(false);
  let query = $state('');
  let hits = $state<FileDto[]>([]);
  let loading = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;

  function chooseAll() {
    onChange({ kind: 'all' }, []);
  }

  function folderSelected() {
    return scope.kind === 'folder' && folder?.id === scope.folder_id;
  }

  function chooseFolder() {
    if (!folder) return;
    onChange({ kind: 'folder', folder_id: folder.id }, []);
  }

  function chooseFiles() {
    pickerOpen = true;
  }

  function toggleFile(file: ScopeFile) {
    const exists = selected.some((item) => item.id === file.id);
    const next = exists
      ? selected.filter((item) => item.id !== file.id)
      : [...selected, file].slice(0, 20);
    onChange(
      next.length === 0
        ? { kind: 'all' }
        : { kind: 'files', file_ids: next.map((item) => item.id) },
      next,
    );
  }

  function onType(value: string) {
    query = value;
    clearTimeout(timer);
    const trimmed = value.trim();
    if (trimmed.length === 0) {
      hits = [];
      loading = false;
      return;
    }
    loading = true;
    timer = setTimeout(async () => {
      try {
        hits = await findFilesByName(trimmed);
      } catch {
        hits = [];
      } finally {
        loading = false;
      }
    }, 200);
  }
</script>

<div class="flex flex-col gap-1.5">
  <div class="flex flex-wrap items-center gap-1" role="group" aria-label="Limit to">
    <button
      type="button"
      class={cn(
        'cursor-pointer rounded-lg px-2 py-1 text-xs font-medium',
        scope.kind === 'all'
          ? 'bg-primary text-primary-foreground'
          : 'text-muted-foreground hover:bg-muted hover:text-foreground',
      )}
      aria-pressed={scope.kind === 'all'}
      onclick={chooseAll}
    >
      All files
    </button>
    <button
      type="button"
      class={cn(
        'cursor-pointer rounded-lg px-2 py-1 text-xs font-medium',
        folderSelected()
          ? 'bg-primary text-primary-foreground'
          : 'text-muted-foreground hover:bg-muted hover:text-foreground',
        !folder && 'cursor-not-allowed opacity-50',
      )}
      aria-pressed={folderSelected()}
      disabled={!folder}
      title={folder ? 'This folder and its subfolders' : 'Open a folder to limit to it'}
      onclick={chooseFolder}
    >
      <FolderIcon class="mr-1 inline size-3" aria-hidden="true" />
      {folder ? folder.name : 'This folder'}
    </button>
    <Popover.Root bind:open={pickerOpen}>
      <Popover.Trigger>
        {#snippet child({ props })}
          <button
            {...props}
            type="button"
            class={cn(
              'cursor-pointer rounded-lg px-2 py-1 text-xs font-medium',
              scope.kind === 'files'
                ? 'bg-primary text-primary-foreground'
                : 'text-muted-foreground hover:bg-muted hover:text-foreground',
            )}
            aria-pressed={scope.kind === 'files'}
            onclick={chooseFiles}
          >
            {scope.kind === 'files' && selected.length > 0
              ? `${selected.length} file${selected.length === 1 ? '' : 's'}`
              : 'Choose files'}
          </button>
        {/snippet}
      </Popover.Trigger>
      <Popover.Content align="start" class="w-72 p-2">
        <Input
          value={query}
          placeholder="Find a file by name"
          aria-label="Find a file by name"
          class="h-8 text-xs"
          oninput={(event) => onType(event.currentTarget.value)}
        />
        <ul class="mt-2 flex max-h-52 flex-col gap-0.5 overflow-y-auto">
          {#if loading}
            <li class="flex items-center gap-2 px-2 py-2 text-xs text-muted-foreground">
              <LoaderCircleIcon class="size-3.5 animate-spin" aria-hidden="true" /> Searching…
            </li>
          {:else if query.trim().length === 0}
            <li class="px-2 py-2 text-xs text-muted-foreground">Type a file name.</li>
          {:else if hits.length === 0}
            <li class="px-2 py-2 text-xs text-muted-foreground">No files named like that.</li>
          {:else}
            {#each hits as file (file.id)}
              {@const on = selected.some((item) => item.id === file.id)}
              <li>
                <button
                  type="button"
                  class="flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs hover:bg-muted"
                  aria-pressed={on}
                  onclick={() => toggleFile({ id: file.id, name: file.name })}
                >
                  <CheckIcon class={cn('size-3.5 shrink-0', on ? 'opacity-100' : 'opacity-0')} />
                  <span class="min-w-0 flex-1 truncate">{file.name}</span>
                </button>
              </li>
            {/each}
          {/if}
        </ul>
      </Popover.Content>
    </Popover.Root>
  </div>
  {#if scope.kind === 'files' && selected.length > 0}
    <ul class="flex flex-wrap gap-1" aria-label="Selected files">
      {#each selected as file (file.id)}
        <li>
          <button
            type="button"
            class="inline-flex max-w-48 cursor-pointer items-center gap-1 rounded-full bg-muted px-2 py-0.5 text-[11px]"
            onclick={() => toggleFile(file)}
            aria-label={`Remove ${file.name}`}
          >
            <span class="truncate">{file.name}</span>
            <XIcon class="size-3 shrink-0" aria-hidden="true" />
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</div>
