<script lang="ts" module>
  export type PreviewFile = { id: string; name: string; mime_type: string };
</script>

<script lang="ts">
  import FilePreview from '$lib/components/drive/file-preview.svelte';
  import { Dialog, DialogContent, DialogDescription, DialogTitle } from '$lib/components/ui/dialog';

  let {
    file,
    page = 1,
    highlight = '',
    passage = '',
    open = $bindable(false),
  }: {
    file: PreviewFile | null;
    page?: number;
    /** Query whose terms are marked. */
    highlight?: string;
    /** Cited text to find and land on. */
    passage?: string;
    open?: boolean;
  } = $props();
</script>

<Dialog bind:open>
  <DialogContent
    class="flex h-[85dvh] max-w-3xl flex-col overflow-hidden sm:max-w-4xl lg:max-w-5xl"
  >
    <div class="min-h-0 flex-1">
      <!-- pr-12 clears the floating dialog close button (absolute top-4 right-4). -->
      <FilePreview {file} {page} {highlight} {passage} {open} headerClass="pr-12">
        {#snippet heading({ title, description })}
          <DialogTitle class="truncate text-left">{title}</DialogTitle>
          <DialogDescription class="truncate text-left">{description}</DialogDescription>
        {/snippet}
      </FilePreview>
    </div>
  </DialogContent>
</Dialog>
