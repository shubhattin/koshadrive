<script lang="ts">
  /**
   * Word preview (docx-preview). After rendering it marks the query terms,
   * tints the cited passage, lands on the best match, and lets the reader
   * step through every match.
   */
  import { Skeleton } from '$lib/components/ui/skeleton';
  import {
    clearMarks,
    findPassage,
    focusPassage,
    markTerms,
    pickTarget,
    pulse,
    queryTerms,
    scrollToCenter,
  } from '$lib/find-in-text';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';
  import { tick } from 'svelte';

  import MatchNav from './match-nav.svelte';

  let {
    data,
    highlight = '',
    passage = '',
  }: { data: Blob; highlight?: string; passage?: string } = $props();

  let scrollBox: HTMLDivElement | null = $state(null);
  let host: HTMLDivElement | null = $state(null);
  let loading = $state(true);
  let error = $state<string | null>(null);
  let rendered = $state(0);
  let marks = $state<HTMLElement[]>([]);
  let current = $state(-1);
  let passageFound = $state(false);

  const terms = $derived(queryTerms(highlight));

  $effect(() => {
    let alive = true;
    loading = true;
    error = null;
    if (host) host.innerHTML = '';
    // Heavy library loads on first Word preview (keeps the main bundle lean).
    import('docx-preview')
      .then(({ renderAsync }) => {
        if (!alive || !host) return;
        return renderAsync(data, host, undefined, { breakPages: true });
      })
      .then(() => {
        if (!alive) return;
        loading = false;
        rendered += 1;
      })
      .catch((e: unknown) => {
        if (!alive) return;
        loading = false;
        error = e instanceof Error ? e.message : 'Could not open this document';
      });
    return () => {
      alive = false;
      if (host) host.innerHTML = '';
    };
  });

  // Mark and land once rendered, and again if the terms or passage change.
  $effect(() => {
    if (rendered === 0) return;
    const list = terms;
    const cited = passage;
    void tick().then(() => {
      if (!host || !scrollBox) return;
      clearMarks(host);
      marks = markTerms(host, list);
      const passageEls = findPassage(host, cited);
      passageFound = passageEls !== null;
      if (passageEls) focusPassage(passageEls);
      const target = pickTarget(marks, passageEls, list);
      current = target ? marks.indexOf(target) : -1;
      setCurrent(current);
      if (target) {
        const box = scrollBox;
        scrollToCenter(box, target, 'auto');
        pulse(target);
        // Re-center once the dialog's open animation has settled.
        setTimeout(() => {
          if (target.isConnected) scrollToCenter(box, target);
        }, 320);
      }
    });
  });

  function setCurrent(index: number) {
    for (const mark of marks) mark.removeAttribute('data-current');
    if (index >= 0) marks[index]?.setAttribute('data-current', '1');
  }

  function step(dir: 1 | -1) {
    if (marks.length === 0 || !scrollBox) return;
    current =
      current < 0
        ? dir === 1
          ? 0
          : marks.length - 1
        : (current + dir + marks.length) % marks.length;
    setCurrent(current);
    const mark = marks[current];
    if (mark) {
      scrollToCenter(scrollBox, mark);
      pulse(mark);
    }
  }
</script>

<div class="flex h-full min-h-0 flex-col overflow-hidden rounded-xl border bg-muted/40">
  {#if !loading && !error && (terms.length > 0 || passage)}
    <div
      class="flex shrink-0 items-center gap-2 border-b bg-card/90 px-3 py-1.5 text-xs backdrop-blur"
    >
      <span class="min-w-0 flex-1 truncate text-muted-foreground">
        {#if terms.length > 0}
          Highlighting <span class="font-medium text-foreground">{terms.join(', ')}</span>
        {:else if passageFound}
          Showing the cited passage
        {:else}
          Cited passage not found in this file
        {/if}
      </span>
      {#if terms.length > 0}
        <MatchNav
          current={current + 1}
          total={marks.length}
          onPrev={() => step(-1)}
          onNext={() => step(1)}
        />
      {/if}
    </div>
  {/if}
  <div bind:this={scrollBox} class="min-h-0 flex-1 overflow-auto p-3 sm:p-5">
    {#if loading}
      <div class="flex flex-col items-center gap-3 pt-10">
        <LoaderCircleIcon
          class="size-6 animate-spin text-primary motion-reduce:animate-none"
          aria-hidden="true"
        />
        <p class="text-sm text-muted-foreground">Opening document…</p>
        <Skeleton class="h-96 w-full max-w-2xl" />
      </div>
    {:else if error}
      <div class="flex flex-col items-center gap-2 pt-16 text-center">
        <TriangleAlertIcon class="size-6 text-destructive" aria-hidden="true" />
        <p class="text-sm font-semibold">Couldn't show this preview</p>
        <p class="max-w-sm text-xs text-muted-foreground">{error}</p>
      </div>
    {/if}
    <div
      bind:this={host}
      class="docx-frame find-scope mx-auto w-fit max-w-full {loading || error ? 'hidden' : ''}"
      role="document"
      aria-label="Word document preview"
    ></div>
  </div>
</div>

<style>
  .docx-frame :global(.docx-wrapper) {
    background: transparent !important;
    padding: 0 !important;
  }
  .docx-frame :global(.docx-wrapper > .docx) {
    margin-bottom: 1rem;
    border-radius: 0.5rem;
  }
</style>
