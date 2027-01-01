<script lang="ts">
  /**
   * Expanded body of a `python` step: the code (first lines, then the full
   * script in a scroll box on demand), what it printed, and its figures.
   * While the call streams, only the tail of the code is shown, live.
   */
  import type { ToolImage } from '$lib/tool-views';
  import { cn } from '$lib/utils';

  import CodeBlock from './code-block.svelte';
  import FigureLightbox from './figure-lightbox.svelte';

  let {
    code,
    logs,
    error,
    images = [],
  }: {
    code: string;
    logs: string | null;
    error: string | null;
    images?: ToolImage[];
  } = $props();

  const PREVIEW_LINES = 12;

  const lines = $derived(code.replace(/\s+$/, '').split('\n'));
  const clamped = $derived(lines.length > PREVIEW_LINES);
  let showAll = $state(false);

  const shown = $derived(
    clamped && !showAll ? lines.slice(0, PREVIEW_LINES).join('\n') : lines.join('\n'),
  );
  const output = $derived((logs ?? '').replace(/\s+$/, ''));

  let lightbox = $state<ToolImage | null>(null);
</script>

{#if code.trim()}
  <div class="flex min-w-0 flex-col gap-1">
    <div
      class={cn(
        'relative min-w-0',
        clamped && showAll && 'max-h-96 overflow-auto rounded-lg',
        clamped && !showAll && 'max-h-80 overflow-hidden',
      )}
    >
      <CodeBlock code={shown} language="python" copyable copyText={code} />
      {#if clamped && !showAll}
        <div
          class="pointer-events-none absolute inset-x-0 bottom-0 h-10 rounded-b-lg bg-gradient-to-t from-background/90 to-transparent"
          aria-hidden="true"
        ></div>
      {/if}
    </div>
    {#if clamped}
      <button
        type="button"
        class="self-start text-[11px] text-muted-foreground underline-offset-2 hover:text-foreground hover:underline"
        aria-expanded={showAll}
        onclick={() => (showAll = !showAll)}
      >
        {showAll ? 'Show less' : `View full code · ${lines.length} lines`}
      </button>
    {/if}
  </div>
{/if}

{#if error}
  <div class="flex min-w-0 flex-col gap-1">
    <span class="text-[10px] font-medium tracking-wide text-muted-foreground uppercase">Error</span>
    <pre
      class="max-h-64 overflow-auto rounded-lg border border-destructive/30 bg-destructive/10 px-3 py-2 font-mono text-[11px] leading-relaxed whitespace-pre-wrap text-destructive">{error}</pre>
  </div>
{:else if output}
  <div class="flex min-w-0 flex-col gap-1">
    <span class="text-[10px] font-medium tracking-wide text-muted-foreground uppercase">Output</span
    >
    <pre
      class="max-h-64 overflow-auto rounded-lg border border-border/60 bg-muted/30 px-3 py-2 font-mono text-[11px] leading-relaxed break-words whitespace-pre-wrap text-foreground/90">{output}</pre>
  </div>
{:else if images.length === 0}
  <p class="text-[11px] text-muted-foreground">No printed output.</p>
{/if}

{#if images.length > 0}
  <div class="flex min-w-0 flex-col gap-1">
    <span class="text-[10px] font-medium tracking-wide text-muted-foreground uppercase">
      {images.length === 1 ? 'Figure' : `Figures · ${images.length}`}
    </span>
    <div class="flex flex-wrap gap-1.5">
      {#each images as image, i (image.id)}
        <button
          type="button"
          onclick={() => (lightbox = image)}
          class="overflow-hidden rounded-md border border-border/60 bg-white transition-colors hover:border-primary/50"
          title="Open figure"
        >
          <img
            src={image.url}
            alt={`Figure ${i + 1}`}
            class="h-20 w-auto object-contain"
            loading="lazy"
          />
        </button>
      {/each}
    </div>
  </div>
{/if}

<FigureLightbox bind:image={lightbox} />
