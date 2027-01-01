<script lang="ts">
  /**
   * Inline citation in an answer. A small pill (site or file name) replaces
   * `[W3]` / `[S1]`; hovering shows each cited source with its excerpt.
   * Clicking opens the source: the web page, or the document at that page.
   */
  import type { ChatSourceDto } from '$lib/chat-api';
  import type { OpenFileRef } from '$lib/components/drive/tool-result.svelte';
  import * as HoverCard from '$lib/components/ui/hover-card';
  import { pageFromLabel } from '$lib/tool-views';
  import FileTextIcon from '@lucide/svelte/icons/file-text';
  import GlobeIcon from '@lucide/svelte/icons/globe';

  let {
    sources,
    onOpenFile,
  }: {
    /** Sources for this citation, in the order the answer listed them. */
    sources: ChatSourceDto[];
    onOpenFile?: (ref: OpenFileRef) => void;
  } = $props();

  const first = $derived(sources[0]);

  function hostOf(url: string): string {
    try {
      return new URL(url).hostname.replace(/^www\./, '');
    } catch {
      return url;
    }
  }

  function label(source: ChatSourceDto): string {
    return source.kind === 'web' ? hostOf(source.reference) : source.title;
  }

  function openDoc(source: ChatSourceDto) {
    onOpenFile?.({
      id: source.reference,
      name: source.title,
      page: pageFromLabel(source.pages),
      passage: source.excerpt ?? undefined,
    });
  }

  const pill =
    'not-prose mx-0.5 inline-flex max-w-44 translate-y-[-1px] items-center gap-1 rounded-full border border-border/60 bg-muted/60 px-1.5 py-px align-middle text-[11px] leading-4 font-medium text-muted-foreground no-underline transition-colors hover:border-primary/40 hover:bg-primary/10 hover:text-foreground';
</script>

{#snippet sourceIcon(source: ChatSourceDto)}
  {#if source.kind === 'web'}
    <GlobeIcon class="size-3 shrink-0" aria-hidden="true" />
  {:else}
    <FileTextIcon class="size-3 shrink-0" aria-hidden="true" />
  {/if}
{/snippet}

{#if first}
  <HoverCard.Root openDelay={150} closeDelay={120}>
    <HoverCard.Trigger>
      {#snippet child({ props })}
        {#if first.kind === 'web'}
          <a
            {...props}
            href={first.reference}
            target="_blank"
            rel="noreferrer noopener"
            class={pill}
          >
            {@render sourceIcon(first)}
            <span class="truncate">{label(first)}</span>
            {#if sources.length > 1}<span class="shrink-0 opacity-70">+{sources.length - 1}</span
              >{/if}
          </a>
        {:else}
          <button {...props} type="button" class={pill} onclick={() => openDoc(first)}>
            {@render sourceIcon(first)}
            <span class="truncate">{label(first)}</span>
            {#if first.pages}<span class="shrink-0 opacity-70">{first.pages}</span>{/if}
            {#if sources.length > 1}<span class="shrink-0 opacity-70">+{sources.length - 1}</span
              >{/if}
          </button>
        {/if}
      {/snippet}
    </HoverCard.Trigger>
    <HoverCard.Content side="top" class="w-80 max-w-[calc(100vw-2rem)] rounded-xl p-1.5">
      <ul class="flex max-h-72 flex-col gap-0.5 overflow-y-auto">
        {#each sources as source, i (source.marker ?? i)}
          <li>
            {#if source.kind === 'web'}
              <a
                href={source.reference}
                target="_blank"
                rel="noreferrer noopener"
                class="flex flex-col gap-1 rounded-lg px-2.5 py-2 no-underline transition-colors hover:bg-muted"
              >
                {@render body(source)}
              </a>
            {:else}
              <button
                type="button"
                onclick={() => openDoc(source)}
                class="flex w-full flex-col gap-1 rounded-lg px-2.5 py-2 text-left transition-colors hover:bg-muted"
              >
                {@render body(source)}
              </button>
            {/if}
          </li>
        {/each}
      </ul>
    </HoverCard.Content>
  </HoverCard.Root>
{/if}

{#snippet body(source: ChatSourceDto)}
  <span class="flex items-center gap-1.5 text-[11px] text-muted-foreground">
    {@render sourceIcon(source)}
    <span class="truncate"
      >{source.kind === 'web' ? hostOf(source.reference) : 'Your document'}</span
    >
    {#if source.pages}<span class="shrink-0">· {source.pages}</span>{/if}
  </span>
  <span class="line-clamp-2 text-[13px] leading-snug font-medium text-foreground"
    >{source.title}</span
  >
  {#if source.excerpt}
    <span class="line-clamp-3 text-xs leading-relaxed text-muted-foreground">{source.excerpt}</span>
  {/if}
{/snippet}
