<script lang="ts">
  import {
    formatBytes,
    formatDate,
    hasNoTextLayer,
    imageHasNoText,
    isDocx,
    isImage,
    isOcrImage,
    isPdf,
    isText,
    statusKind,
  } from '$lib/components/drive/file-helpers';
  import FileInfoDialog from '$lib/components/drive/file-info-dialog.svelte';
  import * as AlertDialog from '$lib/components/ui/alert-dialog';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import * as Popover from '$lib/components/ui/popover';
  import { Separator } from '$lib/components/ui/separator';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import type { FileDto } from '$lib/drive-api';
  import { cn } from '$lib/utils';
  import BadgeCheckIcon from '@lucide/svelte/icons/badge-check';
  import BotIcon from '@lucide/svelte/icons/bot';
  import DownloadIcon from '@lucide/svelte/icons/download';
  import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
  import EyeIcon from '@lucide/svelte/icons/eye';
  import FileIcon from '@lucide/svelte/icons/file';
  import FileImageIcon from '@lucide/svelte/icons/file-image';
  import FileTextIcon from '@lucide/svelte/icons/file-text';
  import FileTypeIcon from '@lucide/svelte/icons/file-type';
  import FolderInputIcon from '@lucide/svelte/icons/folder-input';
  import FolderOpenIcon from '@lucide/svelte/icons/folder-open';
  import InfoIcon from '@lucide/svelte/icons/info';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import PencilIcon from '@lucide/svelte/icons/pencil';
  import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
  import ScanTextIcon from '@lucide/svelte/icons/scan-text';
  import Trash2Icon from '@lucide/svelte/icons/trash-2';
  import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';

  let {
    files,
    loading,
    busyId,
    liveStages = {},
    onPreview,
    onDownload,
    onRetry,
    onDelete,
    onAsk,
    onMove,
    onReindex,
    onRename,
  }: {
    files: FileDto[];
    loading: boolean;
    busyId: string | null;
    liveStages?: Record<string, string>;
    onPreview: (file: FileDto) => void;
    onDownload: (file: FileDto) => void;
    onRetry: (file: FileDto) => void;
    onDelete: (file: FileDto) => void;
    onAsk?: (file: FileDto) => void;
    onMove?: (file: FileDto) => void;
    onReindex?: (file: FileDto) => void;
    onRename?: (file: FileDto, name: string) => void;
  } = $props();

  const STAGE_LABELS: Record<string, string> = {
    download: 'Downloading',
    extract: 'Reading pages',
    ocr: 'Running OCR',
    embed: 'Embedding',
    insert: 'Saving',
  };

  function ingestLabel(fileId: string, kind: ReturnType<typeof statusKind>): string {
    if (kind === 'uploading') return 'Uploading';
    const stage = liveStages[fileId];
    return (stage && STAGE_LABELS[stage]) || 'Making searchable';
  }

  let renaming = $state<FileDto | null>(null);
  let renameValue = $state('');
  let renameInput = $state<HTMLInputElement | null>(null);

  function startRename(file: FileDto) {
    renaming = file;
    renameValue = file.name;
    menuFor = null;
  }

  // Focus the editor and select the name without its extension, so typing
  // replaces "BCA Syllabus 2022-23" and keeps ".pdf".
  $effect(() => {
    const el = renameInput;
    if (!el || !renaming) return;
    el.focus();
    const dot = el.value.lastIndexOf('.');
    el.setSelectionRange(0, dot > 0 ? dot : el.value.length);
  });

  function submitRename() {
    if (!renaming) return;
    const file = renaming;
    const name = renameValue.trim();
    renaming = null;
    if (name && name !== file.name) onRename?.(file, name);
  }

  let confirmOpen = $state(false);
  let pendingDelete = $state<FileDto | null>(null);
  let reindexOpen = $state(false);
  let pendingReindex = $state<FileDto | null>(null);
  let menuFor = $state<string | null>(null);
  let infoFile = $state<FileDto | null>(null);
  let infoOpen = $state(false);

  function iconFor(file: FileDto) {
    if (isPdf(file.mime_type, file.name)) return FileTextIcon;
    if (isDocx(file.mime_type, file.name) || isText(file.mime_type, file.name)) return FileTypeIcon;
    if (isImage(file.mime_type)) return FileImageIcon;
    return FileIcon;
  }

  function askDelete(file: FileDto) {
    pendingDelete = file;
    menuFor = null;
    confirmOpen = true;
  }

  function openInfo(file: FileDto) {
    infoFile = file;
    menuFor = null;
    infoOpen = true;
  }

  function askReindex(file: FileDto) {
    pendingReindex = file;
    menuFor = null;
    reindexOpen = true;
  }

  function confirmReindex() {
    if (pendingReindex) onReindex?.(pendingReindex);
    reindexOpen = false;
    pendingReindex = null;
  }

  function confirmDelete() {
    if (pendingDelete) onDelete(pendingDelete);
    confirmOpen = false;
    pendingDelete = null;
  }
</script>

<div class="flex flex-col gap-2">
  {#if loading && files.length === 0}
    {#each Array(4) as _, i (i)}
      <Skeleton class="h-[68px] w-full rounded-xl" />
    {/each}
  {:else if files.length === 0}
    <div
      class="flex flex-col items-center gap-2 rounded-2xl border border-dashed bg-card/60 px-6 py-12 text-center"
    >
      <span
        class="grid size-12 place-items-center rounded-2xl bg-gradient-to-br from-primary/20 to-amber-500/20 text-primary"
      >
        <FolderOpenIcon class="size-6" aria-hidden="true" />
      </span>
      <p class="font-semibold">Nothing here yet</p>
      <p class="max-w-sm text-sm text-muted-foreground">
        Upload a PDF, a Word document, a text file or an image above — it becomes searchable
        automatically.
      </p>
    </div>
  {:else}
    {#each files as file, i (file.id)}
      {@const Icon = iconFor(file)}
      {@const kind = statusKind(file.indexing_status)}
      {@const image = isOcrImage(file.mime_type, file.name)}
      {@const searchable =
        image ||
        isPdf(file.mime_type, file.name) ||
        isDocx(file.mime_type, file.name) ||
        isText(file.mime_type, file.name)}
      <article
        style="animation-delay: {Math.min(i, 8) * 40}ms"
        class="drive-rise group flex items-center gap-3 rounded-xl border bg-card p-3 transition-all duration-150 hover:-translate-y-px hover:border-primary/40 hover:shadow-md hover:shadow-primary/5"
      >
        <span
          class="grid size-11 shrink-0 place-items-center rounded-xl bg-primary/10 text-primary ring-1 ring-border"
        >
          <Icon class="size-5" aria-hidden="true" />
        </span>
        <div class="min-w-0 flex-1">
          <div class="flex min-w-0 items-center gap-1.5">
            {#if renaming?.id === file.id}
              <Input
                bind:ref={renameInput}
                bind:value={renameValue}
                aria-label="File name"
                maxlength={255}
                class="h-7 max-w-sm text-sm"
                onkeydown={(e: KeyboardEvent) => {
                  if (e.key === 'Enter') submitRename();
                  if (e.key === 'Escape') renaming = null;
                }}
                onblur={submitRename}
              />
            {:else}
              <p class="truncate text-sm font-semibold">{file.name}</p>
            {/if}
            {#if searchable && renaming?.id !== file.id}
              {#if kind === 'ready' && (image ? imageHasNoText(file.debug_info) : hasNoTextLayer(file.debug_info))}
                <Badge
                  variant="outline"
                  class="shrink-0 gap-1 border-amber-500/40 text-amber-700 dark:text-amber-400"
                  title={image
                    ? 'No readable text found in this image (or OCR is off), so it is not searchable'
                    : 'Scanned or image-only file and OCR found no text to search'}
                >
                  <ScanTextIcon class="size-3" aria-hidden="true" /> No text found
                </Badge>
              {:else if kind === 'ready'}
                <span
                  role="img"
                  aria-label={`${file.name} is indexed for search`}
                  title="Indexed for search"
                  class="grid shrink-0 place-items-center rounded-full text-emerald-600 transition-transform duration-150 hover:scale-110 dark:text-emerald-400"
                >
                  <BadgeCheckIcon class="size-4" aria-hidden="true" />
                </span>
              {:else if kind === 'failed'}
                <Badge variant="destructive" class="shrink-0 gap-1">
                  <TriangleAlertIcon class="size-3" aria-hidden="true" /> Needs attention
                </Badge>
              {:else if kind !== 'stored'}
                <Badge variant="outline" class="shrink-0 gap-1 text-primary">
                  <LoaderCircleIcon
                    class="size-3 animate-spin motion-reduce:animate-none"
                    aria-hidden="true"
                  />
                  {ingestLabel(file.id, kind)}
                </Badge>
              {/if}
            {/if}
          </div>
          <p class="mt-0.5 truncate text-xs text-muted-foreground">
            {formatBytes(file.size)} · {formatDate(file.created_at)}
            {#if kind === 'failed' && file.indexing_error}
              · <span class="text-destructive">Something went wrong — try again below</span>
            {/if}
          </p>
        </div>
        <div class="flex shrink-0 items-center gap-0.5">
          <Button
            size="icon"
            variant="ghost"
            aria-label={`Open ${file.name}`}
            title="Open"
            onclick={() => onPreview(file)}
          >
            <EyeIcon aria-hidden="true" />
          </Button>
          {#if kind === 'failed'}
            <Button
              size="icon"
              variant="ghost"
              aria-label={`Try preparing ${file.name} for search again`}
              title="Try again"
              class="text-amber-600 dark:text-amber-400"
              disabled={busyId === file.id}
              onclick={() => onRetry(file)}
            >
              <RefreshCwIcon aria-hidden="true" />
            </Button>
          {/if}
          <Popover.Root
            open={menuFor === file.id}
            onOpenChange={(o) => {
              if (o) menuFor = file.id;
              else if (menuFor === file.id) menuFor = null;
            }}
          >
            <Popover.Trigger>
              {#snippet child({ props })}
                <Button
                  {...props}
                  size="icon"
                  variant="ghost"
                  aria-label={`More actions for ${file.name}`}
                  title="More actions"
                >
                  <EllipsisIcon aria-hidden="true" />
                </Button>
              {/snippet}
            </Popover.Trigger>
            <Popover.Content align="end" class="w-48 gap-1 p-1">
              <Button
                variant="ghost"
                class="w-full justify-start gap-2"
                onclick={() => {
                  menuFor = null;
                  onAsk?.(file);
                }}
              >
                <BotIcon aria-hidden="true" /> Ask about this file
              </Button>
              <Button
                variant="ghost"
                class="w-full justify-start gap-2"
                disabled={busyId === file.id}
                onclick={() => {
                  menuFor = null;
                  onDownload(file);
                }}
              >
                <DownloadIcon aria-hidden="true" /> Download
              </Button>
              {#if onRename}
                <Button
                  variant="ghost"
                  class="w-full justify-start gap-2"
                  disabled={busyId === file.id || file.indexing_status === 'uploading'}
                  onclick={() => startRename(file)}
                >
                  <PencilIcon aria-hidden="true" /> Rename
                </Button>
              {/if}
              {#if onMove}
                <Button
                  variant="ghost"
                  class="w-full justify-start gap-2"
                  disabled={busyId === file.id}
                  onclick={() => {
                    menuFor = null;
                    onMove(file);
                  }}
                >
                  <FolderInputIcon aria-hidden="true" /> Move to…
                </Button>
              {/if}
              {#if onReindex && searchable && file.indexing_status !== 'uploading'}
                <Button
                  variant="ghost"
                  class="w-full justify-start gap-2"
                  disabled={busyId === file.id ||
                    file.indexing_status === 'pending' ||
                    file.indexing_status === 'indexing'}
                  onclick={() => askReindex(file)}
                >
                  <RefreshCwIcon aria-hidden="true" /> Reindex
                </Button>
              {/if}
              <Button
                variant="ghost"
                class="w-full justify-start gap-2 text-destructive hover:text-destructive"
                disabled={busyId === file.id}
                onclick={() => askDelete(file)}
              >
                <Trash2Icon aria-hidden="true" /> Delete
              </Button>
              <Separator />
              <Button
                variant="ghost"
                class="w-full justify-start gap-2"
                onclick={() => openInfo(file)}
              >
                <InfoIcon aria-hidden="true" /> Info
              </Button>
            </Popover.Content>
          </Popover.Root>
        </div>
      </article>
    {/each}
  {/if}
</div>

<AlertDialog.Root bind:open={confirmOpen}>
  <AlertDialog.Content>
    <AlertDialog.Header>
      <AlertDialog.Title>Delete “{pendingDelete?.name ?? 'this file'}”?</AlertDialog.Title>
      <AlertDialog.Description>
        The file and its searchable text will be permanently removed. This can't be undone.
      </AlertDialog.Description>
    </AlertDialog.Header>
    <AlertDialog.Footer>
      <AlertDialog.Cancel>Keep file</AlertDialog.Cancel>
      <AlertDialog.Action variant="destructive" onclick={confirmDelete}>Delete</AlertDialog.Action>
    </AlertDialog.Footer>
  </AlertDialog.Content>
</AlertDialog.Root>

<AlertDialog.Root bind:open={reindexOpen}>
  <AlertDialog.Content>
    <AlertDialog.Header>
      <AlertDialog.Title>Reindex “{pendingReindex?.name ?? 'this file'}”?</AlertDialog.Title>
      <AlertDialog.Description>
        Its chunks and embeddings are deleted and rebuilt from the stored file. Use after changing
        the embedding model — no re-upload needed.
      </AlertDialog.Description>
    </AlertDialog.Header>
    <AlertDialog.Footer>
      <AlertDialog.Cancel>Cancel</AlertDialog.Cancel>
      <AlertDialog.Action onclick={confirmReindex}>Reindex</AlertDialog.Action>
    </AlertDialog.Footer>
  </AlertDialog.Content>
</AlertDialog.Root>

<FileInfoDialog file={infoFile} bind:open={infoOpen} />
