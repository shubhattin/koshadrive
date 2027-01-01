<script lang="ts">
  import DocxViewer from '$lib/components/drive/docx-viewer.svelte';
  import { isDocx, isImage, isPdf, isText } from '$lib/components/drive/file-helpers';
  import PdfViewer from '$lib/components/drive/pdf-viewer.svelte';
  import TextViewer from '$lib/components/drive/text-viewer.svelte';
  import { Button } from '$lib/components/ui/button';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import { downloadFile, saveFromUrl, fetchFileBytes } from '$lib/drive-api';
  import { queryClient } from '$lib/query-client';
  import DownloadIcon from '@lucide/svelte/icons/download';
  import FileIcon from '@lucide/svelte/icons/file';
  import FileImageIcon from '@lucide/svelte/icons/file-image';
  import FileTextIcon from '@lucide/svelte/icons/file-text';
  import FileTypeIcon from '@lucide/svelte/icons/file-type';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
  import { createQuery } from '@tanstack/svelte-query';
  import type { Snippet } from 'svelte';
  import { useClerkContext } from 'svelte-clerk/client';
  import { toast } from 'svelte-sonner';

  /**
   * File preview (PDF, Word, text, image) with its header row. Shared by the
   * preview dialog and the stand-alone `/view` tab; `heading` lets the
   * dialog render its accessible title.
   */
  let {
    file,
    page = 1,
    highlight = '',
    passage = '',
    open = true,
    heading,
    actions,
    headerClass = '',
  }: {
    file: { id: string; name: string; mime_type: string } | null;
    page?: number;
    /** Query whose terms are marked. */
    highlight?: string;
    /** Cited text to find and land on. */
    passage?: string;
    /** Fetch only while shown. */
    open?: boolean;
    heading?: Snippet<[{ title: string; description: string }]>;
    /** Extra header buttons, before Download. */
    actions?: Snippet;
    headerClass?: string;
  } = $props();

  /** Re-land when the same (cached) file is opened at another hit. */
  const viewKey = $derived(`${file?.id}|${page}|${highlight}|${passage}`);

  // Same SPA gate as the home page: never fetch bytes before Clerk resolves
  // to a signed-in user (avoids a pointless 401 + error flash).
  const clerkUser = $derived(useClerkContext().auth.userId);

  const bytesQuery = createQuery(
    () => ({
      queryKey: ['drive', 'bytes', file?.id],
      queryFn: () => fetchFileBytes(file!.id),
      enabled: open && file !== null && clerkUser !== undefined && clerkUser !== null,
      staleTime: 20 * 60 * 1000,
      retry: 1,
    }),
    () => queryClient,
  );

  const kind = $derived.by(() => {
    if (!file) return 'other' as const;
    if (isPdf(file.mime_type, file.name)) return 'pdf' as const;
    if (isDocx(file.mime_type, file.name)) return 'docx' as const;
    if (isText(file.mime_type, file.name)) return 'text' as const;
    if (isImage(file.mime_type)) return 'image' as const;
    return 'other' as const;
  });

  const kindLabel: Record<string, string> = {
    pdf: 'PDF document',
    docx: 'Word document',
    text: 'Text file',
    image: 'Image',
    other: 'File',
  };

  const Icon = $derived.by(() => {
    if (kind === 'pdf') return FileTextIcon;
    if (kind === 'docx' || kind === 'text') return FileTypeIcon;
    if (kind === 'image') return FileImageIcon;
    return FileIcon;
  });

  let objectUrl: string | null = $state(null);
  $effect(() => {
    const blob = bytesQuery.data;
    if (open && file && kind === 'image' && blob) {
      const url = URL.createObjectURL(blob);
      objectUrl = url;
      return () => {
        URL.revokeObjectURL(url);
        objectUrl = null;
      };
    }
  });

  async function onDownload() {
    if (!file) return;
    try {
      const { download_url } = await downloadFile(file.id);
      saveFromUrl(download_url);
    } catch (e) {
      toast.error('Download failed', { description: e instanceof Error ? e.message : undefined });
    }
  }

  const description = $derived.by(() => {
    if (!file) return '';
    const findable = kind === 'pdf' || kind === 'docx' || kind === 'text';
    if (findable && highlight)
      return `${kindLabel[kind]} · matches for “${highlight}” are highlighted`;
    if (findable && passage) return `${kindLabel[kind]} · opened at the cited passage`;
    return kindLabel[kind];
  });
</script>

<div class="flex h-full min-h-0 flex-col gap-4">
  <div class="flex shrink-0 items-center gap-2 {headerClass}">
    <span
      class="grid size-9 shrink-0 place-items-center rounded-xl bg-gradient-to-br from-primary/20 to-amber-500/20 text-primary"
    >
      <Icon class="size-4" aria-hidden="true" />
    </span>
    <div class="min-w-0 flex-1">
      {#if heading}
        {@render heading({ title: file?.name ?? 'Preview', description })}
      {:else}
        <h1 class="truncate text-base font-semibold">{file?.name ?? 'Preview'}</h1>
        <p class="truncate text-sm text-muted-foreground">{description}</p>
      {/if}
    </div>
    {@render actions?.()}
    <Button
      variant="outline"
      size="sm"
      class="shrink-0 gap-1.5"
      disabled={!file}
      onclick={() => void onDownload()}
    >
      <DownloadIcon class="size-4" aria-hidden="true" /> Download
    </Button>
  </div>

  <div class="min-h-0 flex-1">
    {#if !file}
      <p class="pt-8 text-center text-sm text-muted-foreground">Nothing to show.</p>
    {:else if bytesQuery.isPending}
      <div class="flex h-full flex-col items-center justify-center gap-3">
        <LoaderCircleIcon
          class="size-6 animate-spin text-primary motion-reduce:animate-none"
          aria-hidden="true"
        />
        <p class="text-sm text-muted-foreground" role="status">
          Opening {kindLabel[kind].toLowerCase()}…
        </p>
        <Skeleton class="h-64 w-full max-w-2xl" />
      </div>
    {:else if bytesQuery.isError || !bytesQuery.data}
      <div class="flex h-full flex-col items-center justify-center gap-2 text-center">
        <TriangleAlertIcon class="size-6 text-destructive" aria-hidden="true" />
        <p class="text-sm font-semibold">Couldn't open this preview</p>
        <p class="max-w-sm text-xs text-muted-foreground">
          Check your connection and try again — or grab the file directly.
        </p>
        <Button size="sm" class="mt-1 gap-1.5" onclick={() => void onDownload()}>
          <DownloadIcon class="size-4" aria-hidden="true" /> Download instead
        </Button>
      </div>
    {:else if kind === 'pdf'}
      {#key viewKey}
        <PdfViewer
          data={bytesQuery.data}
          initialPage={page}
          {highlight}
          {passage}
          title={file.name}
        />
      {/key}
    {:else if kind === 'docx'}
      {#key viewKey}
        <DocxViewer data={bytesQuery.data} {highlight} {passage} />
      {/key}
    {:else if kind === 'text'}
      {#key viewKey}
        <TextViewer data={bytesQuery.data} {highlight} {passage} />
      {/key}
    {:else if kind === 'image' && objectUrl}
      <div
        class="flex h-full min-h-0 items-center justify-center overflow-auto rounded-xl border bg-muted/40 p-4"
      >
        <!-- eslint-disable-next-line svelte/no-img-element -->
        <img
          src={objectUrl}
          alt={file.name}
          class="max-h-full max-w-full rounded-lg object-contain shadow-md"
        />
      </div>
    {:else if kind === 'image'}
      <div class="flex h-full flex-col items-center justify-center gap-3">
        <LoaderCircleIcon
          class="size-6 animate-spin text-primary motion-reduce:animate-none"
          aria-hidden="true"
        />
      </div>
    {:else}
      <div class="flex h-full flex-col items-center justify-center gap-3 text-center">
        <span class="grid size-14 place-items-center rounded-2xl bg-muted text-muted-foreground">
          <FileIcon class="size-7" aria-hidden="true" />
        </span>
        <p class="max-w-sm text-sm text-muted-foreground">
          There's no in-app preview for this kind of file yet. Download it to take a look — the link
          stays valid for 30 minutes.
        </p>
        <Button
          class="gap-1.5 bg-gradient-to-r from-primary to-amber-600 text-white"
          onclick={() => void onDownload()}
        >
          <DownloadIcon class="size-4" aria-hidden="true" /> Download file
        </Button>
      </div>
    {/if}
  </div>
</div>
