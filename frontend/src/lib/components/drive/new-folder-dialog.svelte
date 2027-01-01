<script lang="ts">
  import { Button } from '$lib/components/ui/button';
  import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogHeader,
    DialogTitle,
  } from '$lib/components/ui/dialog';
  import { Input } from '$lib/components/ui/input';
  import FolderPlusIcon from '@lucide/svelte/icons/folder-plus';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';

  let {
    open = $bindable(false),
    busy = false,
    onCreate,
  }: {
    open?: boolean;
    busy?: boolean;
    onCreate: (name: string) => void;
  } = $props();

  let name = $state('');

  function submit(e: Event) {
    e.preventDefault();
    const v = name.trim();
    if (!v || busy) return;
    onCreate(v);
  }

  $effect(() => {
    if (open) name = '';
  });
</script>

<Dialog bind:open>
  <DialogContent class="max-w-sm">
    <DialogHeader>
      <div class="flex items-center gap-2 pr-10">
        <span class="grid size-9 shrink-0 place-items-center rounded-xl bg-primary/10 text-primary">
          <FolderPlusIcon class="size-4" aria-hidden="true" />
        </span>
        <div>
          <DialogTitle class="text-left">New folder</DialogTitle>
          <DialogDescription class="text-left">Organize files in this location</DialogDescription>
        </div>
      </div>
    </DialogHeader>
    <form onsubmit={submit} class="flex flex-col gap-3">
      <div class="flex flex-col gap-1.5">
        <label for="new-folder-name" class="text-[13px] font-medium">Folder name</label>
        <Input
          id="new-folder-name"
          bind:value={name}
          placeholder="e.g. Contracts"
          maxlength={255}
          autocomplete="off"
        />
      </div>
      <div class="flex justify-end gap-2">
        <Button type="button" variant="ghost" onclick={() => (open = false)}>Cancel</Button>
        <Button type="submit" disabled={busy || name.trim().length === 0}>
          {#if busy}
            <LoaderCircleIcon class="size-4 animate-spin" aria-hidden="true" /> Creating…
          {:else}
            Create
          {/if}
        </Button>
      </div>
    </form>
  </DialogContent>
</Dialog>
