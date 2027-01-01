<script lang="ts">
  import { Button } from '$lib/components/ui/button';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import {
    clearMarks,
    containsPassage,
    findPassage,
    focusPassage,
    markTerms,
    pickTarget,
    pulse,
    queryTerms,
    scrollToCenter,
    termPattern,
  } from '$lib/find-in-text';
  import ChevronLeftIcon from '@lucide/svelte/icons/chevron-left';
  import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import LocateFixedIcon from '@lucide/svelte/icons/locate-fixed';
  import MaximizeIcon from '@lucide/svelte/icons/maximize';
  import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
  import ZoomInIcon from '@lucide/svelte/icons/zoom-in';
  import ZoomOutIcon from '@lucide/svelte/icons/zoom-out';
  import type * as pdfjsTypes from 'pdfjs-dist';
  import type { PDFDocumentLoadingTask, PDFDocumentProxy, RenderTask } from 'pdfjs-dist';
  // oxlint-disable-next-line import/default -- Vite `?url` asset import (typed in asset-url.d.ts)
  import workerUrl from 'pdfjs-dist/build/pdf.worker.min.mjs?url';
  import { onDestroy, tick } from 'svelte';

  import MatchNav from './match-nav.svelte';

  // Heavy library loads on first preview open (keeps the main bundle lean).
  // `pdfjs` is set before any render work and torn down with the component.
  let pdfjs: typeof pdfjsTypes | null = null;

  async function ensureLib(): Promise<typeof pdfjsTypes> {
    if (!pdfjs) {
      const mod = await import('pdfjs-dist');
      if (mod.GlobalWorkerOptions.workerSrc !== workerUrl) {
        mod.GlobalWorkerOptions.workerSrc = workerUrl;
      }
      pdfjs = mod;
    }
    return pdfjs;
  }

  let {
    data,
    initialPage = 1,
    highlight = '',
    passage = '',
    title = 'PDF document',
  }: {
    data: Blob;
    initialPage?: number;
    /** Query whose terms are marked. */
    highlight?: string;
    /** Cited text to find and land on (a search hit or chat citation). */
    passage?: string;
    title?: string;
  } = $props();

  const ZOOMS = [0.5, 0.75, 1, 1.25, 1.5, 2, 2.5, 3];

  let doc: PDFDocumentProxy | null = $state(null);
  let loadingTask: PDFDocumentLoadingTask | null = null;
  let numPages = $state(0);
  let page = $state(1);
  let zoom = $state(1);
  let fitWidth = $state(true);
  let loading = $state(true);
  let rendering = $state(false);
  let error = $state<string | null>(null);
  let pageInput = $state('1');

  let scrollBox: HTMLDivElement | null = $state(null);
  let canvas: HTMLCanvasElement | null = $state(null);
  let textLayer: HTMLDivElement | null = $state(null);
  let renderTask: RenderTask | null = null;
  let textTask: { cancel: () => void } | null = null;
  let cancelled = false;
  let resizeTimer: ReturnType<typeof setTimeout> | null = null;

  const terms = $derived(queryTerms(highlight));

  // ------------------------------------------------------------ find state

  /** Text of each page's text items (same split the text layer renders). */
  const pageItems = new Map<number, string[]>();
  /** Term occurrences per page (1-based page → count), once indexed. */
  let pageCounts = $state<number[]>([]);
  let indexing = $state(false);
  /** Marks on the rendered page, in reading order. */
  let marks = $state<HTMLElement[]>([]);
  let currentMark = $state(-1);
  /** Where to land after the next render. */
  let land: 'best' | 'first' | 'last' | 'none' = 'best';
  /** Shown when the match was not on the page we were asked to open. */
  let notice = $state<string | null>(null);

  async function itemsOf(n: number): Promise<string[]> {
    const cached = pageItems.get(n);
    if (cached) return cached;
    if (!doc) return [];
    const pdfPage = await doc.getPage(n);
    const content = await pdfPage.getTextContent();
    const items = content.items.map((item) => ('str' in item ? item.str : ''));
    pageItems.set(n, items);
    return items;
  }

  function countIn(items: string[], pattern: RegExp | null): number {
    if (!pattern) return 0;
    let count = 0;
    for (const str of items) {
      pattern.lastIndex = 0;
      count += str.match(pattern)?.length ?? 0;
    }
    return count;
  }

  /** Pages to try, nearest to `from` first (forward before backward). */
  function nearestPages(from: number, limit = 400): number[] {
    const out: number[] = [];
    for (let d = 0; out.length < Math.min(numPages, limit) && d < numPages; d++) {
      if (from + d <= numPages) out.push(from + d);
      if (d > 0 && from - d >= 1) out.push(from - d);
    }
    return out;
  }

  /**
   * Opening page: the requested one when it holds the passage or a term,
   * else the nearest page that does. Indexes term counts on the way.
   */
  async function resolveStartPage(requested: number): Promise<number> {
    const pattern = termPattern(terms);
    if (!passage.trim() && !pattern) return requested;
    // The cited chunk may start on the page before or spill onto the next.
    if (passage.trim()) {
      for (const n of nearestPages(requested, 6)) {
        if (cancelled) return requested;
        if (containsPassage((await itemsOf(n)).join(''), passage)) return n;
      }
    }
    if (pattern) {
      for (const n of nearestPages(requested, 60)) {
        if (cancelled) return requested;
        if (countIn(await itemsOf(n), pattern) > 0) return n;
      }
    }
    return requested;
  }

  /** Count term matches on every page (background, after the first paint). */
  async function indexAllPages() {
    const pattern = termPattern(terms);
    if (!doc || !pattern) {
      pageCounts = [];
      return;
    }
    indexing = true;
    const counts: number[] = Array.from({ length: numPages + 1 }, () => 0);
    const cap = Math.min(numPages, 500);
    for (let n = 1; n <= cap; n++) {
      if (cancelled) return;
      counts[n] = countIn(await itemsOf(n), pattern);
      // Yield now and then so a long PDF never blocks the UI.
      if (n % 25 === 0) await new Promise((r) => setTimeout(r, 0));
    }
    pageCounts = counts;
    indexing = false;
  }

  const totalMatches = $derived(pageCounts.reduce((a, b) => a + b, 0));
  const matchesBefore = $derived(pageCounts.slice(1, page).reduce((a, b) => a + b, 0));
  const matchPosition = $derived(currentMark >= 0 ? matchesBefore + currentMark + 1 : 0);

  function setCurrentMark(index: number) {
    for (const mark of marks) mark.removeAttribute('data-current');
    currentMark = index;
    if (index >= 0) marks[index]?.setAttribute('data-current', '1');
  }

  /** Mark terms + the passage on the rendered page, then land per `land`. */
  function applyHighlight() {
    if (!textLayer || !scrollBox) return;
    clearMarks(textLayer);
    marks = markTerms(textLayer, terms);
    const passageEls = passage.trim() ? findPassage(textLayer, passage) : null;
    if (passageEls) focusPassage(passageEls);
    const mode = land;
    land = 'none';
    let target: HTMLElement | null = null;
    if (mode === 'best') target = pickTarget(marks, passageEls, terms);
    else if (mode === 'first') target = marks[0] ?? null;
    else if (mode === 'last') target = marks.at(-1) ?? null;
    setCurrentMark(target ? marks.indexOf(target) : -1);
    if (target) {
      const box = scrollBox;
      scrollToCenter(box, target, 'auto');
      pulse(target);
      // The dialog may still be animating in (scaled), which skews the first
      // measurement: settle on the target again once it has finished.
      setTimeout(() => {
        if (target.isConnected) scrollToCenter(box, target);
      }, 320);
    }
  }

  /** Step through matches, crossing pages when this page runs out. */
  function stepMatch(dir: 1 | -1) {
    if (!scrollBox) return;
    const next = currentMark + dir;
    if (currentMark >= 0 && next >= 0 && next < marks.length) {
      setCurrentMark(next);
      const mark = marks[next];
      scrollToCenter(scrollBox, mark);
      pulse(mark);
      return;
    }
    if (currentMark < 0 && marks.length > 0) {
      const index = dir === 1 ? 0 : marks.length - 1;
      setCurrentMark(index);
      scrollToCenter(scrollBox, marks[index]);
      pulse(marks[index]);
      return;
    }
    // Next page (wrapping) that has matches.
    for (let k = 1; k <= numPages; k++) {
      const n = ((page - 1 + dir * k + numPages * 2) % numPages) + 1;
      if ((pageCounts[n] ?? 0) > 0) {
        land = dir === 1 ? 'first' : 'last';
        notice = null;
        goTo(n, true);
        return;
      }
    }
  }

  async function render() {
    if (!doc || !canvas || !textLayer || cancelled) return;
    const lib = pdfjs ?? (await ensureLib());
    if (cancelled) return;
    renderTask?.cancel();
    textTask?.cancel();
    rendering = true;
    try {
      const pdfPage = await doc.getPage(page);
      const base = pdfPage.getViewport({ scale: 1 });
      let scale = fitWidth && scrollBox ? (scrollBox.clientWidth - 32) / base.width : zoom;
      scale = Math.min(Math.max(scale, 0.4), 4);
      if (!fitWidth) zoom = scale;
      const viewport = pdfPage.getViewport({ scale });
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      canvas.width = Math.floor(viewport.width * dpr);
      canvas.height = Math.floor(viewport.height * dpr);
      canvas.style.width = `${viewport.width}px`;
      canvas.style.height = `${viewport.height}px`;
      textLayer.innerHTML = '';
      textLayer.style.width = `${viewport.width}px`;
      textLayer.style.height = `${viewport.height}px`;
      // v6 renders into the canvas element (backing store above = crisp on hidpi).
      renderTask = pdfPage.render({ canvas, viewport });
      await renderTask.promise;
      if (cancelled) return;
      const layer = new lib.TextLayer({
        textContentSource: pdfPage.streamTextContent(),
        container: textLayer,
        viewport,
      });
      textTask = layer;
      await layer.render();
      if (cancelled) return;
      applyHighlight();
      pageInput = String(page);
    } catch (e) {
      if (e instanceof lib.RenderingCancelledException) return;
      if (!cancelled) error = e instanceof Error ? e.message : 'Could not render this page';
    } finally {
      if (!cancelled) rendering = false;
    }
  }

  async function load() {
    cancelled = false;
    loading = true;
    error = null;
    try {
      await loadingTask?.destroy().catch(() => undefined);
      loadingTask = null;
      const lib = await ensureLib();
      const bytes = new Uint8Array(await data.arrayBuffer());
      if (cancelled) return;
      loadingTask = lib.getDocument({ data: bytes });
      doc = await loadingTask.promise;
      if (cancelled) return;
      numPages = doc.numPages;
      pageItems.clear();
      const requested = Math.min(Math.max(initialPage, 1), numPages);
      const start = await resolveStartPage(requested);
      if (cancelled) return;
      page = start;
      notice =
        start !== requested
          ? `No match on p. ${requested} — showing the nearest match on p. ${start}.`
          : null;
      land = 'best';
      // The canvas and text layer only mount once `loading` is off: render
      // before that found no canvas and left a blank 300×150 box.
      loading = false;
      await tick();
      await render();
      void indexAllPages();
    } catch (e) {
      if (!cancelled) error = e instanceof Error ? e.message : 'Could not open this PDF';
    } finally {
      if (!cancelled) loading = false;
    }
  }

  function goTo(n: number, fromFind = false) {
    if (!doc) return;
    const next = Math.min(Math.max(Math.round(n) || 1, 1), numPages);
    if (next === page) {
      pageInput = String(page);
      if (fromFind) applyHighlight();
      return;
    }
    if (!fromFind) {
      land = 'none';
      notice = null;
    }
    page = next;
    scrollBox?.scrollTo({ top: 0 });
    void render();
  }

  /** Re-render at a new scale, staying on the selected match. */
  function rerenderInPlace() {
    land = currentMark >= 0 ? 'none' : land;
    const keep = currentMark;
    void render().then(() => {
      if (keep >= 0 && marks[keep] && scrollBox) {
        setCurrentMark(keep);
        scrollToCenter(scrollBox, marks[keep], 'auto');
      }
    });
  }

  function setZoom(next: number) {
    fitWidth = false;
    zoom = Math.min(Math.max(next, ZOOMS[0]), ZOOMS[ZOOMS.length - 1]);
    rerenderInPlace();
  }

  function stepZoom(dir: 1 | -1) {
    const idx = ZOOMS.findIndex((z) => z >= zoom - 0.001);
    const next = ZOOMS[Math.min(Math.max((idx < 0 ? 2 : idx) + dir, 0), ZOOMS.length - 1)];
    setZoom(next);
  }

  function onResize() {
    if (resizeTimer) clearTimeout(resizeTimer);
    resizeTimer = setTimeout(() => {
      if (fitWidth) rerenderInPlace();
    }, 150);
  }

  $effect(() => {
    void load();
    return () => {
      cancelled = true;
      renderTask?.cancel();
      textTask?.cancel();
      void loadingTask?.destroy().catch(() => undefined);
      loadingTask = null;
      doc = null;
    };
  });

  onDestroy(() => {
    cancelled = true;
    if (resizeTimer) clearTimeout(resizeTimer);
    renderTask?.cancel();
    textTask?.cancel();
    void loadingTask?.destroy().catch(() => undefined);
    loadingTask = null;
  });
</script>

<svelte:window onresize={onResize} />

<div
  class="flex h-full min-h-0 flex-col overflow-hidden rounded-xl border bg-muted/40"
  role="region"
  aria-label={title}
>
  <!-- Toolbar -->
  <div
    class="flex shrink-0 flex-wrap items-center gap-1 border-b bg-card/90 px-2 py-1.5 backdrop-blur"
  >
    <Button
      variant="ghost"
      size="icon"
      class="size-8"
      aria-label="Previous page"
      disabled={page <= 1 || loading}
      onclick={() => goTo(page - 1)}
    >
      <ChevronLeftIcon class="size-4" aria-hidden="true" />
    </Button>
    <span class="flex items-center gap-1 text-xs tabular-nums">
      <label for="pdf-page-input" class="sr-only">Page number</label>
      <input
        id="pdf-page-input"
        bind:value={pageInput}
        inputmode="numeric"
        autocomplete="off"
        class="h-7 w-11 rounded-md border bg-background text-center text-xs outline-none focus:border-primary/60 focus:ring-2 focus:ring-primary/20"
        onchange={() => goTo(Number(pageInput))}
      />
      <span class="text-muted-foreground">of {numPages || '…'}</span>
    </span>
    <Button
      variant="ghost"
      size="icon"
      class="size-8"
      aria-label="Next page"
      disabled={page >= numPages || loading}
      onclick={() => goTo(page + 1)}
    >
      <ChevronRightIcon class="size-4" aria-hidden="true" />
    </Button>
    <span class="mx-1 h-5 w-px bg-border" aria-hidden="true"></span>
    <Button
      variant="ghost"
      size="icon"
      class="size-8"
      aria-label="Zoom out"
      disabled={loading}
      onclick={() => stepZoom(-1)}
    >
      <ZoomOutIcon class="size-4" aria-hidden="true" />
    </Button>
    <span class="min-w-12 text-center text-xs tabular-nums" role="status">
      {fitWidth ? 'Fit' : `${Math.round(zoom * 100)}%`}
    </span>
    <Button
      variant="ghost"
      size="icon"
      class="size-8"
      aria-label="Zoom in"
      disabled={loading}
      onclick={() => stepZoom(1)}
    >
      <ZoomInIcon class="size-4" aria-hidden="true" />
    </Button>
    <Button
      variant={fitWidth ? 'secondary' : 'ghost'}
      size="icon"
      class="size-8"
      aria-label="Fit page to width"
      aria-pressed={fitWidth}
      disabled={loading}
      onclick={() => {
        fitWidth = true;
        rerenderInPlace();
      }}
    >
      <MaximizeIcon class="size-4" aria-hidden="true" />
    </Button>
    <span class="ml-auto flex items-center gap-1">
      {#if rendering}
        <LoaderCircleIcon
          class="size-4 animate-spin text-primary motion-reduce:animate-none"
          aria-hidden="true"
        />
      {/if}
      {#if passage.trim()}
        <Button
          variant="ghost"
          size="icon"
          class="size-8"
          aria-label="Back to the cited passage"
          title="Back to the cited passage"
          disabled={loading}
          onclick={() => {
            land = 'best';
            notice = null;
            void (async () => {
              const target = await resolveStartPage(page);
              if (target === page) applyHighlight();
              else goTo(target, true);
            })();
          }}
        >
          <LocateFixedIcon class="size-4" aria-hidden="true" />
        </Button>
      {/if}
      {#if terms.length > 0}
        <span class="mx-1 h-5 w-px bg-border" aria-hidden="true"></span>
        {#if indexing && pageCounts.length === 0}
          <span class="px-1 text-xs text-muted-foreground">Finding matches…</span>
        {:else}
          <MatchNav
            current={matchPosition}
            total={totalMatches}
            onPrev={() => stepMatch(-1)}
            onNext={() => stepMatch(1)}
          />
        {/if}
      {/if}
    </span>
  </div>
  {#if notice}
    <p
      class="shrink-0 border-b bg-amber-500/10 px-3 py-1 text-xs text-amber-800 dark:text-amber-300"
      role="status"
    >
      {notice}
    </p>
  {/if}

  <!-- Page -->
  <div bind:this={scrollBox} class="min-h-0 flex-1 overflow-auto p-4">
    {#if loading}
      <div class="flex flex-col items-center gap-3 pt-16">
        <LoaderCircleIcon
          class="size-6 animate-spin text-primary motion-reduce:animate-none"
          aria-hidden="true"
        />
        <p class="text-sm text-muted-foreground">Opening document…</p>
        <Skeleton class="h-[480px] w-full max-w-2xl" />
      </div>
    {:else if error}
      <div class="flex flex-col items-center gap-2 pt-16 text-center">
        <TriangleAlertIcon class="size-6 text-destructive" aria-hidden="true" />
        <p class="text-sm font-semibold">Couldn't show this preview</p>
        <p class="max-w-sm text-xs text-muted-foreground">{error}</p>
      </div>
    {:else}
      <div
        class="relative mx-auto w-fit overflow-hidden rounded-md bg-white shadow-lg ring-1 ring-black/10"
      >
        <canvas bind:this={canvas} class="block"></canvas>
        <div
          bind:this={textLayer}
          class="pdf-text-layer find-scope absolute inset-0 overflow-hidden"
        ></div>
      </div>
    {/if}
  </div>
</div>

<style>
  .pdf-text-layer {
    --pdf-mark: rgb(251 191 36 / 0.5);
    opacity: 1;
  }
  .pdf-text-layer :global(span) {
    position: absolute;
    white-space: pre;
    color: transparent;
    transform-origin: 0% 0%;
    cursor: text;
  }
  .pdf-text-layer :global(mark[data-hl]) {
    background: var(--pdf-mark);
    color: transparent;
    border-radius: 2px;
  }
  .pdf-text-layer :global(mark[data-hl][data-current]) {
    background: rgb(249 115 22 / 0.55);
  }
  .pdf-text-layer :global([data-focus]) {
    background-color: rgb(56 189 248 / 0.22);
  }
  .pdf-text-layer :global(::selection) {
    background: rgb(59 130 246 / 0.35);
  }
</style>
