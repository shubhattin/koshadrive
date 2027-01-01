<script lang="ts">
  import { Badge } from '$lib/components/ui/badge';
  import * as Pagination from '$lib/components/ui/pagination';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import type { FileDto, SearchHit } from '$lib/drive-api';
  import { queryTerms, termPattern } from '$lib/find-in-text';
  import { firstPage, highlightSegments, pageLabel } from '$lib/highlight';
  import BookOpenTextIcon from '@lucide/svelte/icons/book-open-text';
  import FileTextIcon from '@lucide/svelte/icons/file-text';
  import LayersIcon from '@lucide/svelte/icons/layers';
  import Link2Icon from '@lucide/svelte/icons/link-2';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import QuoteIcon from '@lucide/svelte/icons/quote';
  import SearchXIcon from '@lucide/svelte/icons/search-x';
  import SparklesIcon from '@lucide/svelte/icons/sparkles';
  import TextIcon from '@lucide/svelte/icons/text';

  let {
    query,
    hits,
    relatedHits = [],
    relatedTerms = [],
    relatedLoading = false,
    searching,
    searched,
    page,
    pageSize,
    hasNext,
    rankOffset,
    showMatchKind = true,
    onOpen,
    onPage,
  }: {
    query: string;
    hits: SearchHit[];
    /** Keyword hits for related terms; each carries its `matched_term`. */
    relatedHits?: SearchHit[];
    relatedTerms?: string[];
    relatedLoading?: boolean;
    searching: boolean;
    searched: boolean;
    page: number;
    pageSize: number;
    hasNext: boolean;
    rankOffset: number;
    /** Keyword / Semantic / Both pill. Only meaningful in hybrid search. */
    showMatchKind?: boolean;
    onOpen: (
      file: Pick<FileDto, 'id' | 'name' | 'mime_type'>,
      page: number,
      passage?: string,
      highlight?: string,
    ) => void;
    onPage: (page: number) => void;
  } = $props();

  // bits-ui pagination needs a total; without one we pretend the list ends
  // right after the current page (or one page later when more exist).
  const pagerCount = $derived(hasNext ? (page + 1) * pageSize : page * pageSize);

  // Related matches belong to the first page of results only, and never
  // repeat a chunk the main search already shows.
  const shownRelated = $derived(
    page === 1 ? relatedHits.filter((r) => !hits.some((h) => h.chunk_id === r.chunk_id)) : [],
  );
  const relatedPending = $derived(page === 1 && relatedLoading);

  /** What to highlight in a hit: the matched related term, else the query. */
  function hitTerms(hit: SearchHit): string {
    return hit.matched_term ?? query;
  }

  /** ~320 chars of the chunk, centred on the first match of `terms` when it is further in. */
  function snippet(content: string, terms: string): string {
    const clean = content.replace(/\s+/g, ' ').trim();
    if (clean.length <= 320) return clean;
    const pattern = termPattern(queryTerms(terms));
    const at = pattern ? (pattern.exec(clean)?.index ?? -1) : -1;
    if (at < 200) return `${clean.slice(0, 320)}…`;
    let start = Math.max(0, at - 120);
    const space = clean.indexOf(' ', start);
    if (space !== -1 && space < at) start = space + 1;
    const end = Math.min(clean.length, start + 320);
    return `…${clean.slice(start, end)}${end < clean.length ? '…' : ''}`;
  }

  /** 0–100 similarity for the meter, or null for plain word matches. */
  function similarity(hit: SearchHit): number | null {
    if (hit.vec_score == null) return null;
    return Math.round(Math.min(Math.max(hit.vec_score, 0), 1) * 100);
  }

  /**
   * Which retrieval paths produced this hit. `vec_score` is null for
   * keyword-only rows and `fts_rank` is 0 for semantic-only rows, so the two
   * flags together say exactly why a result is here.
   */
  function matchKinds(hit: SearchHit): { keyword: boolean; semantic: boolean } {
    return { keyword: (hit.fts_rank ?? 0) > 0, semantic: hit.vec_score != null };
  }
</script>

{#snippet hitCard(hit: SearchHit, rank: number, i: number, related: boolean)}
  {@const label = pageLabel(hit.page_start, hit.page_end)}
  {@const sim = similarity(hit)}
  {@const kinds = matchKinds(hit)}
  {@const terms = hitTerms(hit)}
  <li>
    <button
      type="button"
      style="animation-delay: {Math.min(i, 8) * 40}ms"
      onclick={() =>
        onOpen(
          { id: hit.file_id, name: hit.file_name, mime_type: hit.mime_type },
          firstPage(hit.page_start),
          hit.content,
          hit.matched_term ?? undefined,
        )}
      aria-label={`Open ${hit.file_name}${label ? `, ${label}` : ''} (${related ? `related match for ${hit.matched_term}` : `result ${rank}`})`}
      class="drive-rise group flex w-full cursor-pointer gap-3 rounded-2xl border bg-card/85 p-4 text-left shadow-sm backdrop-blur transition-all duration-200 hover:-translate-y-0.5 hover:border-primary/50 hover:shadow-lg hover:shadow-primary/10"
    >
      {#if related}
        <span
          class="grid size-8 shrink-0 place-items-center rounded-xl bg-amber-500/15 text-amber-700 dark:text-amber-300"
          aria-hidden="true"
        >
          <Link2Icon class="size-4" />
        </span>
      {:else}
        <span
          class="grid size-8 shrink-0 place-items-center rounded-xl bg-gradient-to-br from-primary to-amber-500 text-xs font-bold text-white tabular-nums"
          aria-hidden="true"
        >
          {rank}
        </span>
      {/if}
      <span class="min-w-0 flex-1">
        <span class="mb-1 flex flex-wrap items-center gap-1.5">
          <FileTextIcon class="size-3.5 shrink-0 text-primary" aria-hidden="true" />
          <span class="max-w-55 truncate text-sm font-semibold group-hover:text-primary">
            {hit.file_name}
          </span>
          {#if label}
            <Badge class="gap-1 bg-primary/10 text-primary hover:bg-primary/15">
              <BookOpenTextIcon class="size-3" aria-hidden="true" />
              {label}
            </Badge>
          {/if}
          {#if related}
            <Badge
              class="gap-1 bg-amber-500/10 text-amber-700 hover:bg-amber-500/15 dark:text-amber-300"
              title={`Contains “${hit.matched_term}”, a term related to “${query}”`}
            >
              <Link2Icon class="size-3" aria-hidden="true" /> Related · {hit.matched_term}
            </Badge>
          {:else if !showMatchKind}
            <!-- Single-mode search: every hit matched the same way. -->
          {:else if kinds.keyword && kinds.semantic}
            <Badge
              class="gap-1 bg-primary/10 text-primary hover:bg-primary/15"
              title="Matched by both keyword and semantic search"
            >
              <LayersIcon class="size-3" aria-hidden="true" /> Both
            </Badge>
          {:else if kinds.semantic}
            <Badge
              class="gap-1 bg-violet-500/10 text-violet-700 hover:bg-violet-500/15 dark:text-violet-300"
              title="Matched by meaning (embedding similarity), not by keywords"
            >
              <SparklesIcon class="size-3" aria-hidden="true" /> Semantic
            </Badge>
          {:else if kinds.keyword}
            <Badge
              class="gap-1 bg-sky-500/10 text-sky-700 hover:bg-sky-500/15 dark:text-sky-300"
              title="Matched because it contains your search words"
            >
              <TextIcon class="size-3" aria-hidden="true" /> Keyword
            </Badge>
          {/if}
          {#if sim !== null}
            <span
              class="ml-auto flex items-center gap-1.5"
              role="meter"
              aria-label="Similarity"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={sim}
              title={`${sim}% similar`}
            >
              <span class="h-1.5 w-14 overflow-hidden rounded-full bg-muted" aria-hidden="true">
                <span
                  class="block h-full rounded-full bg-gradient-to-r from-primary to-amber-500"
                  style="width: {sim}%"
                ></span>
              </span>
              <span class="text-[11px] font-medium text-muted-foreground tabular-nums">
                {sim}%
              </span>
            </span>
          {:else}
            <span class="ml-auto text-[11px] text-muted-foreground"></span>
          {/if}
        </span>
        <span class="block text-[13px] leading-relaxed text-muted-foreground">
          <QuoteIcon class="mr-1 inline size-3 text-primary/60" aria-hidden="true" />
          {#each highlightSegments(snippet(hit.content, terms), queryTerms(terms).join(' ')) as seg, j (j)}
            {#if seg.hit}
              <mark class="rounded bg-primary/25 px-0.5 font-medium text-foreground"
                >{seg.text}</mark
              >
            {:else}
              {seg.text}
            {/if}
          {/each}
        </span>
      </span>
    </button>
  </li>
{/snippet}

{#snippet relatedSection(standalone: boolean)}
  {#if shownRelated.length > 0}
    <section aria-label="Related matches" class={standalone ? '' : 'pt-2'}>
      <div class="mb-2 flex flex-wrap items-center gap-1.5 px-1">
        <Link2Icon class="size-3.5 text-amber-600 dark:text-amber-400" aria-hidden="true" />
        <h3 class="text-xs font-semibold">
          {standalone ? `No direct matches for “${query}” — related matches` : 'Related matches'}
        </h3>
        {#if relatedTerms.length > 0}
          <span class="text-[11px] text-muted-foreground">
            via {relatedTerms.slice(0, 5).join(', ')}
          </span>
        {/if}
      </div>
      <ol class="flex flex-col gap-2.5">
        {#each shownRelated as hit, i (hit.chunk_id)}
          {@render hitCard(hit, 0, i, true)}
        {/each}
      </ol>
    </section>
  {:else if relatedPending}
    <p class="flex items-center gap-1.5 px-1 pt-1 text-[11px] text-muted-foreground" role="status">
      <LoaderCircleIcon class="size-3 animate-spin motion-reduce:animate-none" aria-hidden="true" />
      Looking for related terms…
    </p>
  {/if}
{/snippet}

<div class="flex min-h-full flex-col gap-2.5">
  {#if searching && hits.length === 0}
    {#each Array(3) as _, i (i)}
      <div class="rounded-2xl border bg-card/70 p-4">
        <Skeleton class="mb-2 h-4 w-2/3" />
        <Skeleton class="h-3 w-full" />
        <Skeleton class="mt-1.5 h-3 w-5/6" />
      </div>
    {/each}
  {:else if searched && hits.length === 0 && !searching && (relatedPending || shownRelated.length > 0)}
    <!-- No direct hits yet: wait for, then show, related-term matches. -->
    {#if shownRelated.length > 0}
      {@render relatedSection(true)}
    {:else}
      <div class="rounded-2xl border bg-card/70 p-4">
        <Skeleton class="mb-2 h-4 w-2/3" />
        <Skeleton class="h-3 w-full" />
      </div>
      {@render relatedSection(true)}
    {/if}
  {:else if searched && hits.length === 0 && !searching}
    <div
      class="flex flex-col items-center gap-2 rounded-2xl border border-dashed bg-card/60 px-6 py-10 text-center"
    >
      <span class="grid size-11 place-items-center rounded-2xl bg-muted text-muted-foreground">
        <SearchXIcon class="size-5" aria-hidden="true" />
      </span>
      <p class="font-semibold">No matches for “{query}”</p>
      <p class="max-w-sm text-sm text-muted-foreground">
        Try fewer or different words. New uploads show up here once they're ready.
      </p>
    </div>
  {:else if !searched && !searching}
    <div class="flex flex-1 flex-col items-center justify-center gap-3 px-6 py-10 text-center">
      <span
        class="grid size-12 place-items-center rounded-2xl bg-gradient-to-br from-primary/15 to-amber-500/15 text-primary"
      >
        <SparklesIcon class="size-5" aria-hidden="true" />
      </span>
      <p class="font-semibold">Search across everything you've uploaded</p>
      <p class="max-w-md text-sm text-muted-foreground">
        Describe what you're after in plain words. Results open in a new tab, scrolled to the quoted
        passage with your words highlighted.
      </p>
    </div>
  {:else if hits.length > 0}
    <div>
      <ol class="flex flex-col gap-2.5">
        {#each hits as hit, i (hit.chunk_id)}
          {@render hitCard(hit, rankOffset + i + 1, i, false)}
        {/each}
      </ol>
    </div>

    {@render relatedSection(false)}

    {#if searched && (page > 1 || hasNext)}
      <Pagination.Root
        count={pagerCount}
        perPage={pageSize}
        {page}
        onPageChange={(p) => {
          if (!searching) onPage(p);
        }}
        siblingCount={1}
        class="pt-1"
      >
        {#snippet children({ pages, currentPage })}
          <Pagination.Content>
            <Pagination.Item>
              <Pagination.Previous />
            </Pagination.Item>
            {#each pages as p (p.key)}
              <Pagination.Item>
                {#if p.type === 'ellipsis'}
                  <Pagination.Ellipsis />
                {:else}
                  <Pagination.Link page={p} isActive={p.value === currentPage} />
                {/if}
              </Pagination.Item>
            {/each}
            <Pagination.Item>
              <Pagination.Next />
            </Pagination.Item>
          </Pagination.Content>
        {/snippet}
      </Pagination.Root>
    {/if}
  {/if}
</div>
