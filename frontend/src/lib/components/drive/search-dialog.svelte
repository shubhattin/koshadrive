<script lang="ts">
  import ScopePicker, {
    type ScopeFile,
    type ScopeValue,
  } from '$lib/components/drive/scope-picker.svelte';
  import SearchResults from '$lib/components/drive/search-results.svelte';
  import { Button } from '$lib/components/ui/button';
  import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogHeader,
    DialogTitle,
  } from '$lib/components/ui/dialog';
  import * as Select from '$lib/components/ui/select';
  import type { FileDto, SearchHit, SearchMode } from '$lib/drive-api';
  import { DEFAULT_THRESHOLD, THRESHOLDS } from '$lib/search-thresholds';
  import { cn } from '$lib/utils';
  import LayersIcon from '@lucide/svelte/icons/layers';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import SearchIcon from '@lucide/svelte/icons/search';
  import SparklesIcon from '@lucide/svelte/icons/sparkles';
  import TextIcon from '@lucide/svelte/icons/text';
  import XIcon from '@lucide/svelte/icons/x';

  /**
   * Minimum cosine similarity for semantic matches, as a select of 10%…90%.
   * 30% is the default: measured on this corpus, relevant queries land at
   * 0.32–0.63 while unrelated ones sit at 0.06–0.19, so 30% separates the two
   * where the old 50% floor hid correct answers scoring just under it.
   */
  let {
    open = $bindable(false),
    query = $bindable(''),
    mode = $bindable<SearchMode>('hybrid'),
    threshold = $bindable<number>(DEFAULT_THRESHOLD),
    hits,
    relatedHits = [],
    relatedTerms = [],
    relatedLoading = false,
    searching,
    searched,
    submitted,
    page,
    pageSize,
    hasNext,
    effectiveMode,
    resultMode = null,
    scope,
    scopeFiles,
    currentFolder = null,
    onScope,
    onSearch,
    onPage,
    onOpen,
    onClear,
  }: {
    open?: boolean;
    query: string;
    mode: SearchMode;
    threshold: number;
    hits: SearchHit[];
    /** Keyword hits for LLM-suggested related terms (short hybrid queries). */
    relatedHits?: SearchHit[];
    relatedTerms?: string[];
    relatedLoading?: boolean;
    searching: boolean;
    searched: boolean;
    submitted: string;
    page: number;
    pageSize: number;
    hasNext: boolean;
    effectiveMode: string | null;
    /** Mode the shown results ran in; the dropdown may have changed since. */
    resultMode?: string | null;
    scope: ScopeValue;
    scopeFiles: ScopeFile[];
    currentFolder?: { id: string; name: string } | null;
    onScope: (scope: ScopeValue, files: ScopeFile[]) => void;
    onSearch: () => void;
    onPage: (page: number) => void;
    onOpen: (
      file: Pick<FileDto, 'id' | 'name' | 'mime_type'>,
      page: number,
      passage?: string,
      highlight?: string,
    ) => void;
    onClear: () => void;
  } = $props();

  const modeHint: Record<SearchMode, string> = {
    hybrid: 'Keyword + Semantic combined — best all-round results',
    fts: 'Keyword only — exact words and phrases',
    vector: 'Semantic search — meaning over exact words',
  };

  function submit(e: Event) {
    e.preventDefault();
    onSearch();
  }
</script>

<Dialog bind:open>
  <DialogContent class="flex h-[min(88dvh,48rem)] max-w-2xl flex-col overflow-hidden sm:max-w-3xl">
    <DialogHeader class="shrink-0">
      <div class="flex items-center gap-2 pr-10">
        <span
          class="grid size-9 shrink-0 place-items-center rounded-xl bg-primary text-primary-foreground"
        >
          <SparklesIcon class="size-4" aria-hidden="true" />
        </span>
        <div class="min-w-0 flex-1">
          <DialogTitle class="text-left">Search your documents</DialogTitle>
          <DialogDescription class="text-left">
            Ask in plain words — results open at the quoted page
          </DialogDescription>
        </div>
      </div>
    </DialogHeader>

    <form onsubmit={submit} role="search" class="flex shrink-0 flex-col gap-3">
      <div class="relative">
        <label for="drive-search-dialog" class="sr-only">Search your documents</label>
        <SearchIcon
          class="pointer-events-none absolute top-1/2 left-3.5 size-4 -translate-y-1/2 text-muted-foreground"
          aria-hidden="true"
        />
        <input
          id="drive-search-dialog"
          bind:value={query}
          type="search"
          autocomplete="off"
          placeholder="Try “leave policy”, “syllabus chapter 3”…"
          class="h-11 w-full rounded-xl border bg-background pr-10 pl-10 text-sm shadow-inner transition-colors duration-150 outline-none placeholder:text-muted-foreground/70 focus:border-primary/60 focus:ring-2 focus:ring-primary/20"
        />
        {#if query}
          <button
            type="button"
            aria-label="Clear search"
            onclick={onClear}
            class="absolute top-1/2 right-3 -translate-y-1/2 cursor-pointer rounded-full p-1.5 text-muted-foreground transition-colors hover:bg-muted hover:text-foreground"
          >
            <XIcon class="size-4" aria-hidden="true" />
          </button>
        {/if}
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <ScopePicker {scope} selected={scopeFiles} folder={currentFolder} onChange={onScope} />
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <Select.Root type="single" bind:value={mode}>
          <Select.Trigger class="h-8 min-w-40 text-[13px]" aria-label="Search method">
            <span class="truncate">
              {#if mode === 'hybrid'}Hybrid search{:else if mode === 'fts'}Keyword only{:else}Semantic
                search{/if}
            </span>
          </Select.Trigger>
          <Select.Content>
            <Select.Item value="hybrid">Hybrid search</Select.Item>
            <Select.Item value="fts">Keyword only</Select.Item>
            <Select.Item value="vector">Semantic search</Select.Item>
          </Select.Content>
        </Select.Root>

        {#if mode !== 'fts'}
          <Select.Root
            type="single"
            value={String(Math.round(threshold * 100))}
            onValueChange={(v) => (threshold = Number(v) / 100)}
          >
            <Select.Trigger class="h-8 w-40 text-[13px]" aria-label="Minimum match">
              <span class="truncate">Match {Math.round(threshold * 100)}%+</span>
            </Select.Trigger>
            <Select.Content>
              {#each THRESHOLDS as t (t)}
                <Select.Item value={String(Math.round(t * 100))}>
                  {Math.round(t * 100)}%+
                </Select.Item>
              {/each}
            </Select.Content>
          </Select.Root>
        {/if}

        <Button
          type="submit"
          size="sm"
          disabled={searching || query.trim().length === 0}
          class="ml-auto h-8 gap-1.5"
        >
          {#if searching}
            <LoaderCircleIcon
              class="size-3.5 animate-spin motion-reduce:animate-none"
              aria-hidden="true"
            />
            Searching…
          {:else}
            <SearchIcon class="size-3.5" aria-hidden="true" /> Search
          {/if}
        </Button>
      </div>

      <p class="text-[11px] leading-relaxed text-muted-foreground">
        {modeHint[mode]}
        {#if mode !== 'fts'}
          · Semantic matches below {Math.round(threshold * 100)}% are hidden.{/if}
        {#if effectiveMode && searched}
          <span class="font-medium text-foreground">· {effectiveMode}</span>
        {/if}
      </p>
    </form>

    <div class="min-h-0 flex-1 overflow-y-auto pr-0.5 [&>div]:min-h-full">
      <SearchResults
        query={searching ? query : submitted}
        {hits}
        {relatedHits}
        {relatedTerms}
        {relatedLoading}
        {searching}
        {searched}
        {page}
        {pageSize}
        {hasNext}
        rankOffset={(page - 1) * pageSize}
        showMatchKind={resultMode === 'hybrid'}
        onOpen={(file, p, passage, highlight) => onOpen(file, p, passage, highlight)}
        {onPage}
      />
    </div>
  </DialogContent>
</Dialog>
