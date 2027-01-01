<script lang="ts">
  /**
   * Figures from the Python steps just above, shown in the reply itself so
   * nobody has to expand the step to see the chart. Click to enlarge.
   */
  import type { ToolImage } from '$lib/tool-views';
  import { cn } from '$lib/utils';

  import FigureLightbox from './figure-lightbox.svelte';

  let { images }: { images: ToolImage[] } = $props();

  let lightbox = $state<ToolImage | null>(null);
  /** Hide figures whose link failed (e.g. expired) instead of a broken icon. */
  let broken = $state<Record<string, boolean>>({});
  const visible = $derived(images.filter((image) => !broken[image.id]));
</script>

{#if visible.length > 0}
  <div class={cn('grid min-w-0 gap-2', visible.length > 1 && 'sm:grid-cols-2')}>
    {#each visible as image, i (image.id)}
      <button
        type="button"
        onclick={() => (lightbox = image)}
        title="Enlarge figure"
        class="group/figure min-w-0 overflow-hidden rounded-xl border border-border/70 bg-white shadow-xs transition hover:border-primary/40 hover:shadow-sm focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none"
      >
        <img
          src={image.url}
          alt={`Figure ${i + 1} from Python`}
          loading="lazy"
          class="block h-auto max-h-[420px] w-full object-contain"
          onerror={() => (broken = { ...broken, [image.id]: true })}
        />
      </button>
    {/each}
  </div>
{/if}

<FigureLightbox bind:image={lightbox} />
