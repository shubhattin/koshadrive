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
  import { Separator } from '$lib/components/ui/separator';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import { downloadFile, saveFromUrl, getFile, type FileDto } from '$lib/drive-api';
  import { queryClient } from '$lib/query-client';
  import DownloadIcon from '@lucide/svelte/icons/download';
  import InfoIcon from '@lucide/svelte/icons/info';
  import { createQuery } from '@tanstack/svelte-query';
  import { useClerkContext } from 'svelte-clerk/client';
  import { toast } from 'svelte-sonner';

  /** Loose mirror of the backend `debugInfo` JSON (see `schema/schema_zod.ts`). */
  type DebugInfo = {
    time_taken?: {
      total?: number;
      download?: number;
      extract?: number;
      ocr?: number;
      insert?: number;
      embed?: number;
      write?: number;
    } | null;
    attempt?: number | null;
    ocr_pages?: number | null;
    failed_stage?: string | null;
    queued_at?: string | null;
    started_at?: string | null;
    finished_at?: string | null;
    download_info?: {
      bytes?: number;
      parts?: number;
      concurrency?: number;
      retries?: number;
      stalls?: number;
    } | null;
    ocr_info?: {
      model?: string;
      pages?: number[];
      failed_pages?: number[];
      reused_pages?: number[];
      retries?: number;
      latency_p50?: number;
      latency_max?: number;
      input_tokens?: number;
      output_tokens?: number;
      saved?: boolean;
    } | null;
    extract_info?: {
      extractor?: string;
      pages?: number;
      empty_pages?: number;
      failed_pages?: number[];
      fallback_pages?: number;
      text_layer?: 'none' | 'partial' | 'full' | null;
      chunks?: number;
    } | null;
  };

  let {
    file,
    open = $bindable(false),
  }: {
    file: FileDto | null;
    open?: boolean;
  } = $props();

  const clerkUser = $derived(useClerkContext().auth.userId);

  // Fresh detail on open (list rows can be stale mid-indexing).
  const detailQuery = createQuery(
    () => ({
      queryKey: ['drive', 'file', file?.id],
      queryFn: () => getFile(file!.id),
      enabled: open && file !== null && clerkUser !== undefined && clerkUser !== null,
      staleTime: 0,
      retry: 1,
    }),
    () => queryClient,
  );

  const detail = $derived(detailQuery.data ?? file);

  function asDebugInfo(raw: unknown): DebugInfo {
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {};
    return raw as DebugInfo;
  }

  const debug = $derived(asDebugInfo(detail?.debug_info));
  const timings = $derived(debug.time_taken ?? null);
  const dl = $derived(debug.download_info ?? null);
  const ex = $derived(debug.extract_info ?? null);
  const ocrInfo = $derived(debug.ocr_info ?? null);

  const TEXT_LAYER_LABEL: Record<string, string> = {
    none: 'None (scanned / image-only)',
    partial: 'Partial (some pages have no text)',
    full: 'Full',
  };

  function fmtSecs(v: number | null | undefined): string {
    return typeof v === 'number' && Number.isFinite(v) ? `${v}s` : '—';
  }

  function fmtDateTime(iso: string | null | undefined): string {
    if (!iso) return '—';
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return iso;
    // Stored as UTC; render in IST for readability.
    const s = d.toLocaleString('en-IN', {
      timeZone: 'Asia/Kolkata',
      day: 'numeric',
      month: 'short',
      year: 'numeric',
      hour: 'numeric',
      minute: '2-digit',
      second: '2-digit',
      hour12: true,
    });
    return `${s} IST`;
  }

  async function onDownload() {
    if (!detail) return;
    try {
      const { download_url } = await downloadFile(detail.id);
      saveFromUrl(download_url);
    } catch (e) {
      toast.error('Download failed', { description: e instanceof Error ? e.message : undefined });
    }
  }
</script>

<Dialog bind:open>
  <DialogContent class="max-h-[85dvh] max-w-lg overflow-y-auto">
    <DialogHeader>
      <div class="flex items-center gap-2 pr-12">
        <span
          class="grid size-9 shrink-0 place-items-center rounded-xl bg-linear-to-br from-primary/20 to-amber-500/20 text-primary"
        >
          <InfoIcon class="size-4" aria-hidden="true" />
        </span>
        <div class="min-w-0 flex-1">
          <DialogTitle class="truncate text-left">File info</DialogTitle>
          <DialogDescription class="truncate text-left">
            {detail?.name ?? 'Loading…'}
          </DialogDescription>
        </div>
      </div>
    </DialogHeader>

    {#if !detail}
      <div class="flex flex-col gap-2">
        <Skeleton class="h-4 w-full" />
        <Skeleton class="h-4 w-2/3" />
        <Skeleton class="h-4 w-1/2" />
      </div>
    {:else}
      <div class="flex flex-col gap-3 text-sm">
        <section class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1.5">
          <span class="text-muted-foreground">ID</span>
          <span class="font-mono text-xs break-all">{detail.id}</span>
          <span class="text-muted-foreground">MIME type</span>
          <span class="break-all">{detail.mime_type}</span>
          <span class="text-muted-foreground">Size</span>
          <span>{formatBytes(detail.size)}</span>
          <span class="text-muted-foreground">Storage key</span>
          <span class="font-mono text-xs break-all">{detail.s3_key}</span>
          <span class="text-muted-foreground">Chunks</span>
          <span>{detail.chunk_count}</span>
          <span class="text-muted-foreground">Embedding model</span>
          <span class="break-all">{detail.embedding_model ?? '—'}</span>
          <span class="text-muted-foreground">Status</span>
          <span>
            {detail.indexing_status}
            {#if detail.indexing_error}
              <span class="block text-xs text-destructive">{detail.indexing_error}</span>
            {/if}
          </span>
          <span class="text-muted-foreground">Created</span>
          <span>{formatDate(detail.created_at)}</span>
        </section>

        <Separator />

        <section class="flex flex-col gap-1.5">
          <h3 class="text-xs font-bold tracking-wide text-muted-foreground uppercase">
            Indexing debug
          </h3>
          {#if detailQuery.isPending}
            <div class="flex flex-col gap-2">
              <Skeleton class="h-4 w-full" />
              <Skeleton class="h-4 w-2/3" />
            </div>
          {:else if detailQuery.isError}
            <p class="text-xs text-destructive">Couldn't refresh debug info.</p>
          {:else if !timings && debug.attempt == null}
            <p class="text-xs text-muted-foreground">No indexing run recorded yet.</p>
          {:else}
            <div class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1.5">
              {#if timings}
                <span class="text-muted-foreground">Total</span>
                <span class="font-semibold">{fmtSecs(timings.total)}</span>
                <span class="text-muted-foreground">Download</span>
                <span>{fmtSecs(timings.download)}</span>
                <span class="text-muted-foreground">Extract</span>
                <span>{fmtSecs(timings.extract)}</span>
                {#if typeof timings.ocr === 'number' && (timings.ocr > 0 || (debug.ocr_pages ?? 0) > 0)}
                  <span class="text-muted-foreground">OCR</span>
                  <span>
                    {fmtSecs(timings.ocr)}
                    {#if debug.ocr_pages}
                      <span class="text-muted-foreground">
                        · {debug.ocr_pages}
                        {debug.ocr_pages === 1 ? 'page' : 'pages'}
                      </span>
                    {/if}
                  </span>
                {/if}
                <span class="text-muted-foreground">Insert</span>
                <span>{fmtSecs(timings.insert)}</span>
                <span class="text-muted-foreground">Embed</span>
                <span>{fmtSecs(timings.embed)}</span>
                {#if timings.write}
                  <span class="text-muted-foreground">Write</span>
                  <span>{fmtSecs(timings.write)}</span>
                {/if}
              {/if}
              {#if dl}
                <span class="text-muted-foreground">Download parts</span>
                <span>
                  {dl.parts ?? '—'} × {dl.concurrency ?? '—'} parallel
                  {#if dl.retries}
                    · {dl.retries} retried{#if dl.stalls}&nbsp;({dl.stalls} stalled){/if}
                  {/if}
                </span>
              {/if}
              {#if ocrInfo}
                <span class="text-muted-foreground">OCR model</span>
                <span class="font-mono text-xs">{ocrInfo.model ?? '—'}</span>
                <span class="text-muted-foreground">OCR pages</span>
                <span>
                  {ocrInfo.pages?.length ?? 0}
                  {#if ocrInfo.reused_pages?.length}
                    · {ocrInfo.reused_pages.length} reused
                  {/if}
                  {#if ocrInfo.retries}· {ocrInfo.retries} retried{/if}
                </span>
                {#if ocrInfo.failed_pages && ocrInfo.failed_pages.length > 0}
                  <span class="text-muted-foreground">OCR failed pages</span>
                  <span class="text-destructive">{ocrInfo.failed_pages.join(', ')}</span>
                {/if}
                <span class="text-muted-foreground">OCR latency / page</span>
                <span>
                  median {fmtSecs(ocrInfo.latency_p50)} · max {fmtSecs(ocrInfo.latency_max)}
                </span>
                <span class="text-muted-foreground">OCR tokens</span>
                <span>
                  {(ocrInfo.input_tokens ?? 0).toLocaleString()} in · {(
                    ocrInfo.output_tokens ?? 0
                  ).toLocaleString()} out
                </span>
              {/if}
              {#if ex}
                <span class="text-muted-foreground">Extractor</span>
                <span class="font-mono text-xs">{ex.extractor ?? '—'}</span>
                <span class="text-muted-foreground">Pages</span>
                <span>
                  {ex.pages ?? '—'}
                  {#if ex.empty_pages}· {ex.empty_pages} without text{/if}
                  {#if ex.fallback_pages && ex.extractor !== 'pdf_extract'}
                    · {ex.fallback_pages} via fallback
                  {/if}
                </span>
                {#if ex.failed_pages && ex.failed_pages.length > 0}
                  <span class="text-muted-foreground">Unreadable pages</span>
                  <span class="text-amber-600 dark:text-amber-400"
                    >{ex.failed_pages.join(', ')}</span
                  >
                {/if}
                {#if ex.text_layer}
                  <span class="text-muted-foreground">Text layer</span>
                  <span class:text-amber-600={ex.text_layer !== 'full'}>
                    {TEXT_LAYER_LABEL[ex.text_layer] ?? ex.text_layer}
                  </span>
                {/if}
              {/if}
              {#if debug.attempt != null}
                <span class="text-muted-foreground">Attempt</span>
                <span>#{debug.attempt}</span>
              {/if}
              {#if debug.failed_stage}
                <span class="text-muted-foreground">Failed stage</span>
                <span class="text-destructive">{debug.failed_stage}</span>
              {/if}
              <span class="text-muted-foreground">Queued</span>
              <span>{fmtDateTime(debug.queued_at)}</span>
              <span class="text-muted-foreground">Started</span>
              <span>{fmtDateTime(debug.started_at)}</span>
              <span class="text-muted-foreground">Finished</span>
              <span>{fmtDateTime(debug.finished_at)}</span>
            </div>
          {/if}
        </section>

        <div class="flex justify-end">
          <Button variant="outline" size="sm" class="gap-1.5" onclick={() => void onDownload()}>
            <DownloadIcon class="size-4" aria-hidden="true" /> Download
          </Button>
        </div>
      </div>
    {/if}
  </DialogContent>
</Dialog>
