<script lang="ts">
  import { cn } from '$lib/utils';
  import ArrowLeft from '@lucide/svelte/icons/arrow-left';
  import type { HTMLButtonAttributes } from 'svelte/elements';

  import { getCarouselContext } from './carousel-context.svelte.js';

  type Props = HTMLButtonAttributes & {
    class?: string;
  };

  let { class: className, ...restProps }: Props = $props();

  const carouselContext = getCarouselContext();

  function handleClick() {
    const api = carouselContext?.getApi();
    if (api) {
      api.scrollPrev();
    }
  }
</script>

<button
  aria-label="Previous"
  class={cn('shrink-0', className)}
  onclick={handleClick}
  type="button"
  {...restProps}
>
  <ArrowLeft class="size-4 text-muted-foreground" />
</button>
