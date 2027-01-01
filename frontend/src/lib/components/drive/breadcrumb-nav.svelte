<script lang="ts">
  import * as Breadcrumb from '$lib/components/ui/breadcrumb';
  import { driveNav } from '$lib/drive-navigation.svelte';
  import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
  import FolderIcon from '@lucide/svelte/icons/folder';
  import HardDriveIcon from '@lucide/svelte/icons/hard-drive';

  let { pending = false }: { pending?: boolean } = $props();
</script>

<Breadcrumb.Root class="min-w-0">
  <Breadcrumb.List class="flex-nowrap gap-1 overflow-x-auto sm:gap-1.5">
    <Breadcrumb.Item>
      {#if driveNav.currentFolderId === null}
        <Breadcrumb.Page class="flex items-center gap-1.5 font-semibold">
          <HardDriveIcon class="size-4 shrink-0 text-primary" aria-hidden="true" />
          My Drive
        </Breadcrumb.Page>
      {:else}
        <Breadcrumb.Link
          href="#"
          onclick={(e: Event) => {
            e.preventDefault();
            driveNav.goRoot();
          }}
          class="flex cursor-pointer items-center gap-1.5 rounded-md px-1 py-0.5 transition-colors duration-150 hover:bg-muted hover:text-foreground"
        >
          <HardDriveIcon class="size-4 shrink-0 text-primary" aria-hidden="true" />
          My Drive
        </Breadcrumb.Link>
      {/if}
    </Breadcrumb.Item>
    {#each driveNav.trail as crumb, i (crumb.id)}
      <Breadcrumb.Separator class="shrink-0">
        <ChevronRightIcon class="size-3.5" aria-hidden="true" />
      </Breadcrumb.Separator>
      <Breadcrumb.Item>
        {#if i === driveNav.trail.length - 1}
          <Breadcrumb.Page
            class="flex max-w-40 items-center gap-1.5 truncate font-semibold sm:max-w-56"
          >
            <FolderIcon class="size-4 shrink-0 text-primary" aria-hidden="true" />
            <span class="truncate">{crumb.name}</span>
          </Breadcrumb.Page>
        {:else}
          <Breadcrumb.Link
            href="#"
            onclick={(e: Event) => {
              e.preventDefault();
              driveNav.openFolder(crumb.id);
            }}
            class="flex max-w-32 cursor-pointer items-center gap-1.5 rounded-md px-1 py-0.5 transition-colors duration-150 hover:bg-muted hover:text-foreground sm:max-w-44"
          >
            <FolderIcon class="size-4 shrink-0 text-muted-foreground" aria-hidden="true" />
            <span class="truncate">{crumb.name}</span>
          </Breadcrumb.Link>
        {/if}
      </Breadcrumb.Item>
    {/each}
    {#if pending}
      <span
        class="ml-1 inline-block size-3.5 animate-pulse rounded-full bg-primary/40"
        aria-hidden="true"
      ></span>
    {/if}
  </Breadcrumb.List>
</Breadcrumb.Root>
