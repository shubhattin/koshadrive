<script lang="ts" module>
  /** A file the chat can open in the preview, at a page, with a passage to find. */
  export type OpenFileRef = { id: string; name: string; page?: number; passage?: string };
</script>

<script lang="ts">
  /**
   * Renders one tool step's result. The Rust agent returns compact
   * line-oriented text (see `$lib/tool-views`); this turns each known shape
   * into hit cards, chunk blocks, or file rows so an expanded step reads like
   * a report rather than a raw dump. File references open in the preview.
   */
  import { MessageResponse } from '$lib/components/ai-elements/message';
  import type { ToolView } from '$lib/tool-views';
  import { entryMeta, pageFromLabel } from '$lib/tool-views';
  import { cn } from '$lib/utils';
  import ArrowUpRightIcon from '@lucide/svelte/icons/arrow-up-right';
  import FileTextIcon from '@lucide/svelte/icons/file-text';
  import FolderIcon from '@lucide/svelte/icons/folder';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';

  let {
    view,
    onOpen,
    class: className = '',
  }: { view: ToolView; onOpen?: (ref: OpenFileRef) => void; class?: string } = $props();

  const panel = $derived(
    cn(
      'rounded-lg border border-border/60 bg-muted/30 px-3 py-2',
      'text-xs leading-relaxed text-muted-foreground',
      className,
    ),
  );

  const hostOf = (url: string) => {
    try {
      return new URL(url).hostname.replace(/^www\./, '');
    } catch {
      return url;
    }
  };
</script>

{#if view.kind === 'pending'}
  <p class="flex items-center gap-2 text-xs text-muted-foreground">
    <LoaderCircleIcon class="size-3.5 animate-spin motion-reduce:animate-none" aria-hidden="true" />
    Working…
  </p>
{:else if view.kind === 'error'}
  <p
    class="rounded-lg border border-destructive/30 bg-destructive/10 px-3 py-2 text-xs leading-relaxed break-words whitespace-pre-wrap text-destructive"
  >
    {view.text}
  </p>
{:else if view.kind === 'hits'}
  {#if view.empty || view.hits.length === 0}
    <p class={panel}>No relevant passages in your documents.</p>
  {:else}
    <ul class="flex max-h-80 flex-col gap-1.5 overflow-y-auto pr-0.5">
      {#each view.hits as hit (hit.marker + hit.chunkId)}
        <li>
          <button
            type="button"
            disabled={!onOpen}
            onclick={() =>
              onOpen?.({
                id: hit.fileId,
                name: hit.title,
                page: pageFromLabel(hit.pages),
                passage: hit.snippet,
              })}
            class={cn(
              panel,
              'group/hit block w-full text-left transition-colors enabled:cursor-pointer enabled:hover:border-primary/40 enabled:hover:bg-muted/60',
            )}
            title={onOpen ? `Open ${hit.title}${hit.pages ? ` at ${hit.pages}` : ''}` : undefined}
          >
            <span class="flex flex-wrap items-center gap-x-2 gap-y-1">
              <span
                class="shrink-0 rounded bg-primary/10 px-1.5 py-0.5 font-mono text-[10px] font-medium text-primary"
              >
                {hit.marker}
              </span>
              <span class="min-w-0 truncate font-medium text-foreground">{hit.title}</span>
              {#if hit.pages}
                <span class="shrink-0">{hit.pages}</span>
              {/if}
              {#if hit.score}
                <span class="ml-auto shrink-0 text-[10px] tracking-wide uppercase opacity-70">
                  {hit.score === 'keyword' ? 'keyword' : `${hit.score} match`}
                </span>
              {/if}
              {#if onOpen}
                <ArrowUpRightIcon
                  class="size-3 shrink-0 opacity-0 transition-opacity group-hover/hit:opacity-70"
                  aria-hidden="true"
                />
              {/if}
            </span>
            {#if hit.snippet}
              <span class="mt-1 line-clamp-3 block leading-relaxed">{hit.snippet}</span>
            {/if}
          </button>
        </li>
      {/each}
    </ul>
  {/if}
{:else if view.kind === 'web'}
  <div class="flex flex-col gap-2">
    {#if view.answer}
      <!-- The grounding call answers in markdown with inline citations. -->
      <div
        class="max-h-56 overflow-y-auto rounded-lg border border-border/60 bg-muted/30 px-3 py-2"
      >
        <MessageResponse
          content={view.answer}
          class="prose prose-sm max-w-none text-xs text-muted-foreground dark:prose-invert prose-p:my-1 prose-a:text-foreground"
          mode="static"
          animated={false}
        />
      </div>
    {/if}
    {#if view.sources.length > 0}
      <ul class="flex flex-col gap-1">
        {#each view.sources as source (source.url)}
          <li class="min-w-0">
            <a
              href={source.url}
              target="_blank"
              rel="noreferrer noopener"
              class="group/src flex min-w-0 items-center gap-2 rounded-md px-1 py-0.5 text-xs no-underline hover:bg-muted/60"
            >
              <span class="shrink-0 font-mono text-[10px] text-primary">{source.marker}</span>
              <img
                src={`https://www.google.com/s2/favicons?domain=${hostOf(source.url)}&sz=32`}
                alt=""
                class="size-3.5 shrink-0 rounded-sm"
                loading="lazy"
              />
              <span class="min-w-0 truncate text-foreground group-hover/src:underline">
                {source.title}
              </span>
              <span class="ml-auto shrink-0 text-muted-foreground/70">{source.host}</span>
            </a>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
{:else if view.kind === 'chunks'}
  <div class="flex flex-col gap-2">
    <button
      type="button"
      disabled={!onOpen}
      onclick={() =>
        onOpen?.({
          id: view.fileId,
          name: view.title,
          page: pageFromLabel(view.blocks[0]?.meta),
          passage: view.blocks[0]?.text,
        })}
      class="flex min-w-0 items-center gap-2 self-start rounded-md text-xs enabled:cursor-pointer enabled:hover:text-primary"
    >
      <FileTextIcon class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
      <span class="min-w-0 truncate font-medium text-foreground">{view.title}</span>
      {#if view.meta}
        <span
          class="shrink-0 rounded-full bg-muted px-1.5 py-0.5 text-[10px] tracking-wide uppercase"
        >
          {view.meta}
        </span>
      {/if}
    </button>
    {#if view.blocks.length === 0}
      <p class={panel}>No indexed text in that range.</p>
    {:else}
      <div class="flex max-h-72 flex-col gap-1.5 overflow-y-auto pr-0.5">
        {#each view.blocks as block, i (i)}
          <div class={panel}>
            <div class="flex items-center gap-2 font-mono text-[10px] tracking-wide uppercase">
              <span class="text-primary/80">{block.label}</span>
              {#if block.meta}
                <span class="opacity-70">{block.meta}</span>
              {/if}
            </div>
            <p class="mt-1 leading-relaxed break-words whitespace-pre-wrap">{block.text}</p>
          </div>
        {/each}
      </div>
    {/if}
    {#if view.more}
      <p class="text-[11px] text-muted-foreground">{view.more}</p>
    {/if}
  </div>
{:else if view.kind === 'entries'}
  <div class="flex flex-col gap-1.5">
    <p class="text-xs font-medium text-foreground">{view.heading}</p>
    {#if view.entries.length === 0}
      <p class={panel}>Nothing here yet.</p>
    {:else}
      <ul class="flex max-h-64 flex-col gap-0.5 overflow-y-auto">
        {#each view.entries as entry, i (i)}
          {@const meta = entryMeta(entry)}
          {@const Icon = entry.isFile ? FileTextIcon : FolderIcon}
          <li>
            <button
              type="button"
              disabled={!onOpen || !entry.isFile}
              onclick={() => onOpen?.({ id: entry.fileId, name: entry.name })}
              class="flex w-full min-w-0 items-center gap-2 rounded-md px-1 py-0.5 text-left text-xs enabled:cursor-pointer enabled:hover:bg-muted/60"
            >
              <Icon class="size-3.5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <span class="min-w-0 truncate text-foreground">{entry.name}</span>
              {#if meta}
                <span class="ml-auto shrink-0 text-[10px] whitespace-nowrap text-muted-foreground">
                  {meta}
                </span>
              {/if}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
{:else if view.text}
  <p
    class="max-h-64 overflow-y-auto rounded-lg border border-border/60 bg-muted/30 px-3 py-2 font-mono text-[11px] leading-relaxed break-words whitespace-pre-wrap text-muted-foreground"
  >
    {view.text}
  </p>
{/if}
