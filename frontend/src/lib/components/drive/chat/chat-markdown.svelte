<script lang="ts">
  /**
   * Assistant markdown: streamdown (GFM, Shiki, KaTeX, Mermaid) with chat
   * typography. `streaming` keeps half-written markdown parseable and shows
   * a caret; finished text renders statically. With `sources`, citation
   * markers like `[W3]` / `[S1]` become hover cards.
   */
  import type { ChatSourceDto } from '$lib/chat-api';
  import { MessageResponse } from '$lib/components/ai-elements/message';
  import type { OpenFileRef } from '$lib/components/drive/tool-result.svelte';
  import { cn } from '$lib/utils';

  import CitationChip from './citation-chip.svelte';

  let {
    text,
    streaming = false,
    size = 'sm',
    muted = false,
    sources,
    onOpenFile,
    class: className,
  }: {
    text: string;
    streaming?: boolean;
    size?: 'sm' | 'xs';
    muted?: boolean;
    /** Citation key (`S1`, `W3`) → source. */
    sources?: Record<string, ChatSourceDto>;
    onOpenFile?: (ref: OpenFileRef) => void;
    class?: string;
  } = $props();

  const hasSources = $derived(!!sources && Object.keys(sources).length > 0);
  /** `[W1][W2]` → `[W1] [W2]`: back-to-back brackets otherwise parse as a link. */
  const content = $derived(
    hasSources ? text.replace(/(\[[SW]\d+[^\]\n]*\])(?=\[[SW]\d+)/g, '$1 ') : text,
  );
</script>

{#snippet citation({ token }: { token: { keys: string[] } })}
  <CitationChip
    sources={token.keys.flatMap((key) => (sources?.[key] ? [sources[key]] : []))}
    {onOpenFile}
  />
{/snippet}

<MessageResponse
  {content}
  mode={streaming ? 'streaming' : 'static'}
  isAnimating={streaming}
  parseIncompleteMarkdown={streaming}
  animated={false}
  caret={streaming ? 'block' : undefined}
  sources={hasSources ? sources : undefined}
  inlineCitation={hasSources ? citation : undefined}
  class={cn(
    'prose max-w-none min-w-0 leading-relaxed text-foreground dark:prose-invert',
    'prose-headings:mt-4 prose-headings:mb-2 prose-headings:font-semibold prose-h2:text-base prose-h3:text-[15px]',
    'prose-p:my-2 prose-a:text-primary prose-a:underline-offset-2 prose-strong:font-semibold',
    'prose-code:before:content-none prose-code:after:content-none prose-pre:my-3 prose-pre:max-w-full',
    'prose-ol:my-2 prose-ul:my-2 prose-li:my-0.5 prose-table:my-3 prose-th:px-2 prose-td:px-2',
    size === 'xs' ? 'prose-sm text-xs prose-p:my-1.5' : 'prose-sm text-[14.5px]',
    muted && 'text-muted-foreground',
    className,
  )}
/>
