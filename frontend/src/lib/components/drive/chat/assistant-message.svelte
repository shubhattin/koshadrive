<script lang="ts">
  import type { DriveUIMessage } from '$lib/chat-session';
  /** One agent turn: step traces and replies in the order they happened. */
  import type { OpenFileRef } from '$lib/components/drive/tool-result.svelte';
  import { pageFromLabel } from '$lib/tool-views';
  import CheckIcon from '@lucide/svelte/icons/check';
  import CopyIcon from '@lucide/svelte/icons/copy';
  import FileTextIcon from '@lucide/svelte/icons/file-text';
  import GlobeIcon from '@lucide/svelte/icons/globe';

  import ChatMarkdown from './chat-markdown.svelte';
  import FigureGallery from './figure-gallery.svelte';
  import {
    groupParts,
    isWaitingForNextStep,
    messageSources,
    messageText,
    sourcesByMarker,
    uniqueSources,
  } from './message-parts';
  import ReasoningStep from './reasoning-step.svelte';
  import ThinkingLine from './thinking-line.svelte';
  import ToolStep from './tool-step.svelte';

  let {
    message,
    streaming,
    onOpenFile,
  }: {
    message: DriveUIMessage;
    /** This is the live tail of an in-flight reply. */
    streaming: boolean;
    onOpenFile: (ref: OpenFileRef) => void;
  } = $props();

  const groups = $derived(groupParts(message, streaming));
  const waiting = $derived(streaming && isWaitingForNextStep(message));
  const allSources = $derived(messageSources(message));
  const cited = $derived(sourcesByMarker(allSources));
  const sources = $derived(uniqueSources(allSources));
  const text = $derived(messageText(message));

  const hostOf = (url: string) => {
    try {
      return new URL(url).hostname.replace(/^www\./, '');
    } catch {
      return url;
    }
  };

  let copied = $state(false);
  let copyTimer: ReturnType<typeof setTimeout> | undefined;
  async function copy() {
    try {
      await navigator.clipboard.writeText(text);
      copied = true;
      clearTimeout(copyTimer);
      copyTimer = setTimeout(() => (copied = false), 1500);
    } catch {
      // Clipboard can be blocked (insecure origin, permissions): stay quiet.
    }
  }
</script>

<div class="flex w-full min-w-0 flex-col gap-2.5">
  {#each groups as group (group.key)}
    {#if group.kind === 'steps'}
      <div class="flex min-w-0 flex-col gap-0.5 border-l-2 border-border/70 pl-2">
        {#each group.items as item (item.key)}
          {#if item.kind === 'reasoning'}
            <ReasoningStep text={item.text} running={item.running} />
          {:else}
            <ToolStep tool={item.tool} {streaming} {onOpenFile} />
          {/if}
        {/each}
      </div>
      {#if group.images.length > 0}
        <FigureGallery images={group.images} />
      {/if}
    {:else}
      <ChatMarkdown text={group.text} streaming={group.streaming} sources={cited} {onOpenFile} />
    {/if}
  {/each}

  {#if waiting}
    <ThinkingLine />
  {/if}

  {#if !streaming && (sources.length > 0 || text)}
    <div class="flex min-w-0 flex-wrap items-center gap-1.5 pt-0.5">
      {#if text}
        <button
          type="button"
          onclick={() => void copy()}
          aria-label={copied ? 'Copied' : 'Copy reply as markdown'}
          title={copied ? 'Copied' : 'Copy reply as markdown'}
          class="inline-flex size-6 items-center justify-center rounded-md text-muted-foreground/70 transition-colors hover:bg-muted hover:text-foreground"
        >
          {#if copied}
            <CheckIcon class="size-3.5" aria-hidden="true" />
          {:else}
            <CopyIcon class="size-3.5" aria-hidden="true" />
          {/if}
        </button>
      {/if}
      {#each sources as source, i (source.kind + source.reference + i)}
        {#if source.kind === 'doc'}
          <button
            type="button"
            onclick={() =>
              onOpenFile({
                id: source.reference,
                name: source.title,
                page: pageFromLabel(source.pages),
                passage: source.excerpt ?? undefined,
              })}
            title={`Open ${source.title}${source.pages ? ` at ${source.pages}` : ''}`}
            class="inline-flex max-w-56 items-center gap-1.5 rounded-full border border-border/70 bg-muted/40 px-2 py-0.5 text-[11px] text-muted-foreground transition-colors hover:border-primary/40 hover:text-foreground"
          >
            <FileTextIcon class="size-3 shrink-0" aria-hidden="true" />
            <span class="truncate">{source.title}</span>
            {#if source.pages}<span class="shrink-0 opacity-70">{source.pages}</span>{/if}
          </button>
        {:else}
          <a
            href={source.reference}
            target="_blank"
            rel="noreferrer noopener"
            title={source.title}
            class="inline-flex max-w-56 items-center gap-1.5 rounded-full border border-border/70 bg-muted/40 px-2 py-0.5 text-[11px] text-muted-foreground no-underline transition-colors hover:border-primary/40 hover:text-foreground"
          >
            <GlobeIcon class="size-3 shrink-0" aria-hidden="true" />
            <span class="truncate">{hostOf(source.reference)}</span>
          </a>
        {/if}
      {/each}
    </div>
  {/if}
</div>
