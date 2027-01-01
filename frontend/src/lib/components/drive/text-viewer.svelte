<script lang="ts">
  /**
   * Plain-text preview. Marks the query terms, tints the cited passage, and
   * lands on the best match (the passage, else the most specific term) —
   * then lets the reader step through every match.
   */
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
  import { tick } from 'svelte';

  import MatchNav from './match-nav.svelte';

  let {
    data,
    highlight = '',
    passage = '',
  }: { data: Blob; highlight?: string; passage?: string } = $props();

  let text = $state<string | null>(null);
  let scrollBox: HTMLDivElement | null = $state(null);
  let body: HTMLDivElement | null = $state(null);
  let marks = $state<HTMLElement[]>([]);
  let current = $state(-1);
  let passageFound = $state(false);

  const terms = $derived(queryTerms(highlight));
  const paragraphs = $derived((text ?? '').split(/\n{2,}/).filter((p) => p.trim()));

  $effect(() => {
    let alive = true;
    text = null;
    data
      .text()
      .then((t) => {
        if (alive) text = t;
      })
      .catch(() => {
        if (alive) text = '';
      });
    return () => {
      alive = false;
    };
  });

  // Mark and land whenever the document, the terms, or the passage change.
  $effect(() => {
    void text;
    const list = terms;
    const cited = passage;
    void tick().then(() => {
      if (!body || !scrollBox) return;
      clearMarks(body);
      marks = markTerms(body, list);
      const passageEls = findPassage(body, cited);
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
  {#if terms.length > 0 || passage}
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
  <div bind:this={scrollBox} class="min-h-0 flex-1 overflow-y-auto p-3 sm:p-6">
    {#if text === null}
      <div class="flex flex-col items-center gap-3 pt-16">
        <LoaderCircleIcon
          class="size-6 animate-spin text-primary motion-reduce:animate-none"
          aria-hidden="true"
        />
        <p class="text-sm text-muted-foreground">Opening document…</p>
      </div>
    {:else}
      {#key text}
        <div
          bind:this={body}
          role="document"
          aria-label="Text preview"
          class="find-scope mx-auto max-w-prose rounded-xl bg-card px-5 py-6 shadow-sm ring-1 ring-border sm:px-8"
        >
          {#each paragraphs as para, i (i)}
            <p
              class="mb-4 text-[15px] leading-relaxed whitespace-pre-wrap text-foreground/90 last:mb-0"
            >
              {para.trim()}
            </p>
          {/each}
        </div>
      {/key}
    {/if}
  </div>
</div>
