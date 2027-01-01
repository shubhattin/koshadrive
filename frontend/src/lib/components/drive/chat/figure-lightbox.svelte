<script lang="ts">
  /** Full-size view of one Python figure, with download and open-in-tab. */
  import { buttonVariants } from '$lib/components/ui/button';
  import * as Dialog from '$lib/components/ui/dialog';
  import type { ToolImage } from '$lib/tool-views';
  import { cn } from '$lib/utils';
  import DownloadIcon from '@lucide/svelte/icons/download';
  import ExternalLinkIcon from '@lucide/svelte/icons/external-link';

  let { image = $bindable(null) }: { image: ToolImage | null } = $props();

  const open = $derived(image !== null);

  function extension(mediaType: string): string {
    if (mediaType === 'image/jpeg') return 'jpg';
    if (mediaType === 'image/svg+xml') return 'svg';
    return mediaType.split('/')[1] || 'png';
  }

  /**
   * Cross-origin links ignore `download`, so fetch the bytes first. If the
   * bucket refuses the fetch (CORS), open the figure in a tab instead.
   */
  async function download(current: ToolImage) {
    const name = `figure-${current.id}.${extension(current.mediaType)}`;
    try {
      const res = await fetch(current.url);
      if (!res.ok) throw new Error(String(res.status));
      const href = URL.createObjectURL(await res.blob());
      const a = document.createElement('a');
      a.href = href;
      a.download = name;
      a.click();
      setTimeout(() => URL.revokeObjectURL(href), 1000);
    } catch {
      window.open(current.url, '_blank', 'noopener');
    }
  }
</script>

<Dialog.Root
  {open}
  onOpenChange={(next) => {
    if (!next) image = null;
  }}
>
  <Dialog.Content
    class="flex max-h-[92vh] w-[min(96vw,1100px)] max-w-none flex-col gap-3 sm:max-w-none"
  >
    <Dialog.Header>
      <Dialog.Title class="text-sm">Figure</Dialog.Title>
      <Dialog.Description class="text-xs">Rendered by Python in this chat.</Dialog.Description>
    </Dialog.Header>
    {#if image}
      <div
        class="flex min-h-0 flex-1 items-center justify-center overflow-auto rounded-lg bg-white p-2"
      >
        <img
          src={image.url}
          alt="Python figure"
          class="max-h-[72vh] w-auto max-w-full object-contain"
        />
      </div>
      <div class="flex justify-end gap-2">
        <a
          href={image.url}
          target="_blank"
          rel="noreferrer noopener"
          class={cn(buttonVariants({ variant: 'ghost', size: 'sm' }))}
        >
          <ExternalLinkIcon class="size-3.5" aria-hidden="true" />
          Open
        </a>
        <button
          type="button"
          class={cn(buttonVariants({ variant: 'outline', size: 'sm' }))}
          onclick={() => image && void download(image)}
        >
          <DownloadIcon class="size-3.5" aria-hidden="true" />
          Download
        </button>
      </div>
    {/if}
  </Dialog.Content>
</Dialog.Root>
