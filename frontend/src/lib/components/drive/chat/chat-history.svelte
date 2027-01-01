<script lang="ts">
  /**
   * Conversation history: search across titles and message text, grouped by
   * last activity, paged from the server (loads more as you scroll), with
   * inline rename and a confirm-before-delete.
   */
  import {
    deleteChat,
    listChats,
    regenerateChatTitle,
    renameChat,
    type ChatListItemDto,
    type ChatListPageDto,
  } from '$lib/chat-api';
  import { Button } from '$lib/components/ui/button';
  import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
  import * as InputGroup from '$lib/components/ui/input-group';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import { queryClient } from '$lib/query-client';
  import { cn } from '$lib/utils';
  import CheckIcon from '@lucide/svelte/icons/check';
  import EllipsisIcon from '@lucide/svelte/icons/ellipsis';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import MessageSquareTextIcon from '@lucide/svelte/icons/message-square-text';
  import PencilIcon from '@lucide/svelte/icons/pencil';
  import SearchIcon from '@lucide/svelte/icons/search';
  import SquarePenIcon from '@lucide/svelte/icons/square-pen';
  import Trash2Icon from '@lucide/svelte/icons/trash-2';
  import WandSparklesIcon from '@lucide/svelte/icons/wand-sparkles';
  import XIcon from '@lucide/svelte/icons/x';
  import { createInfiniteQuery } from '@tanstack/svelte-query';
  import { toast } from 'svelte-sonner';

  import { groupChatsByDate, relativeTime } from './chat-groups';

  const PAGE = 20;

  let {
    enabled,
    activeId,
    onSelect,
    onNew,
    onDeleted,
    onRenamed,
  }: {
    enabled: boolean;
    activeId: string | null;
    onSelect: (id: string) => void;
    onNew: () => void;
    onDeleted: (id: string) => void;
    onRenamed?: (id: string) => void;
  } = $props();

  let search = $state('');
  let debounced = $state('');
  let renamingId = $state<string | null>(null);
  let renameValue = $state('');
  let confirmingId = $state<string | null>(null);
  let busyId = $state<string | null>(null);
  /** Row whose ⋯ menu is open (keeps its actions visible). */
  let menuId = $state<string | null>(null);

  $effect(() => {
    const value = search.trim();
    const timer = setTimeout(() => (debounced = value), 220);
    return () => clearTimeout(timer);
  });

  const chats = createInfiniteQuery(
    () => ({
      queryKey: ['chat', 'list', debounced],
      queryFn: ({ pageParam }: { pageParam: number }) =>
        listChats({ q: debounced, limit: PAGE, offset: pageParam }),
      initialPageParam: 0,
      getNextPageParam: (last: ChatListPageDto, pages: ChatListPageDto[]) =>
        last.has_more ? pages.reduce((n, page) => n + page.items.length, 0) : undefined,
      enabled,
      staleTime: 5_000,
    }),
    () => queryClient,
  );

  const items = $derived<ChatListItemDto[]>(chats.data?.pages.flatMap((page) => page.items) ?? []);
  const total = $derived(chats.data?.pages[0]?.total ?? 0);
  const groups = $derived(groupChatsByDate(items));

  // Load the next page when the sentinel at the end of the list scrolls in.
  let sentinel = $state<HTMLElement | null>(null);
  $effect(() => {
    if (!sentinel) return;
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((e) => e.isIntersecting) && chats.hasNextPage && !chats.isFetchingNextPage) {
        void chats.fetchNextPage();
      }
    });
    observer.observe(sentinel);
    return () => observer.disconnect();
  });

  function refresh() {
    void queryClient.invalidateQueries({ queryKey: ['chat', 'list'] });
  }

  function startRename(chat: ChatListItemDto) {
    confirmingId = null;
    renamingId = chat.id;
    renameValue = chat.title;
  }

  async function submitRename(id: string) {
    const title = renameValue.trim();
    const current = items.find((c) => c.id === id)?.title;
    renamingId = null;
    if (!title || title === current) return;
    busyId = id;
    try {
      await renameChat(id, title);
      refresh();
      onRenamed?.(id);
    } catch (e) {
      toast.error('Rename failed', { description: e instanceof Error ? e.message : undefined });
    } finally {
      busyId = null;
    }
  }

  async function regenerate(id: string) {
    busyId = id;
    try {
      const chat = await regenerateChatTitle(id);
      toast.success('Title updated', { description: chat.title });
      refresh();
      onRenamed?.(id);
    } catch (e) {
      toast.error('Could not regenerate the title', {
        description: e instanceof Error ? e.message : undefined,
      });
    } finally {
      busyId = null;
    }
  }

  async function remove(id: string) {
    busyId = id;
    try {
      await deleteChat(id);
      toast.success('Chat deleted');
      onDeleted(id);
      refresh();
    } catch (e) {
      toast.error('Delete failed', { description: e instanceof Error ? e.message : undefined });
    } finally {
      busyId = null;
      confirmingId = null;
    }
  }

  function focusOnMount(node: HTMLInputElement) {
    node.focus();
    node.select();
  }
</script>

<div class="flex max-h-[min(70dvh,32rem)] min-h-0 flex-col">
  <div class="flex flex-col gap-2 border-b p-2">
    <div class="flex items-center gap-1.5">
      <InputGroup.Root class="h-8 flex-1">
        <InputGroup.Addon>
          <SearchIcon />
        </InputGroup.Addon>
        <InputGroup.Input
          bind:value={search}
          placeholder="Search chats"
          aria-label="Search chats"
          class="text-[13px]"
        />
        {#if search}
          <InputGroup.Addon align="inline-end">
            <InputGroup.Button
              size="icon-xs"
              aria-label="Clear search"
              onclick={() => (search = '')}
            >
              <XIcon />
            </InputGroup.Button>
          </InputGroup.Addon>
        {/if}
      </InputGroup.Root>
      <Button variant="outline" size="sm" class="h-8 gap-1.5" onclick={onNew}>
        <SquarePenIcon class="size-3.5" aria-hidden="true" /> New
      </Button>
    </div>
    {#if chats.data && total > 0}
      <p class="px-0.5 text-[11px] text-muted-foreground tabular-nums">
        {debounced
          ? `${total} match${total === 1 ? '' : 'es'}`
          : `${total} conversation${total === 1 ? '' : 's'}`}
      </p>
    {/if}
  </div>

  <nav aria-label="Chat history" class="min-h-0 flex-1 overflow-y-auto overscroll-contain p-1.5">
    {#if chats.isPending}
      <div class="flex flex-col gap-1.5 p-1">
        {#each Array.from({ length: 5 }, (_, i) => i) as i (i)}
          <Skeleton class="h-11 w-full rounded-lg" />
        {/each}
      </div>
    {:else if chats.isError}
      <div
        class="flex flex-col items-center gap-2 px-2 py-6 text-center text-xs text-muted-foreground"
      >
        Couldn't load your chats.
        <Button variant="outline" size="xs" onclick={() => void chats.refetch()}>Retry</Button>
      </div>
    {:else if items.length === 0}
      <p class="px-2 py-8 text-center text-xs text-muted-foreground">
        {debounced
          ? `No chats match “${debounced}”.`
          : 'No conversations yet — ask something below.'}
      </p>
    {:else}
      {#each groups as group (group.label)}
        <section class="mb-2 last:mb-0">
          <h3
            class="sticky top-0 z-10 bg-popover/95 px-2 py-1 text-[11px] font-medium text-muted-foreground backdrop-blur"
          >
            {group.label}
          </h3>
          <ul class="flex flex-col gap-0.5">
            {#each group.chats as chat (chat.id)}
              {@const active = chat.id === activeId}
              <li
                class={cn(
                  'group/chat relative flex items-center gap-1 rounded-lg transition-colors',
                  active ? 'bg-primary/10' : 'hover:bg-muted/70',
                )}
              >
                {#if renamingId === chat.id}
                  <form
                    class="flex w-full items-center gap-1 p-1"
                    onsubmit={(e) => {
                      e.preventDefault();
                      void submitRename(chat.id);
                    }}
                  >
                    <input
                      use:focusOnMount
                      bind:value={renameValue}
                      aria-label="Chat title"
                      maxlength={255}
                      class="h-7 min-w-0 flex-1 rounded-md border bg-background px-2 text-[13px] outline-none focus:border-ring focus:ring-2 focus:ring-ring/30"
                      onkeydown={(e) => {
                        if (e.key === 'Escape') {
                          e.stopPropagation();
                          renamingId = null;
                        }
                      }}
                      onblur={() => void submitRename(chat.id)}
                    />
                  </form>
                {:else}
                  <button
                    type="button"
                    onclick={() => onSelect(chat.id)}
                    aria-current={active ? 'true' : undefined}
                    class="flex min-w-0 flex-1 cursor-pointer items-start gap-2 rounded-lg py-1.5 pr-9 pl-2 text-left"
                  >
                    <MessageSquareTextIcon
                      class={cn(
                        'mt-0.5 size-3.5 shrink-0',
                        active ? 'text-primary' : 'text-muted-foreground',
                      )}
                      aria-hidden="true"
                    />
                    <span class="flex min-w-0 flex-1 flex-col">
                      <span class="flex items-baseline gap-2">
                        <span
                          class={cn('min-w-0 flex-1 truncate text-[13px]', active && 'font-medium')}
                        >
                          {chat.title || 'New chat'}
                        </span>
                        <span
                          class="shrink-0 text-[10px] text-muted-foreground tabular-nums group-hover/chat:invisible"
                        >
                          {relativeTime(chat.updated_at)}
                        </span>
                      </span>
                    </span>
                  </button>
                  <span
                    class={cn(
                      'absolute top-1 right-1 flex items-center gap-0.5 opacity-0 transition-opacity group-focus-within/chat:opacity-100 group-hover/chat:opacity-100 pointer-coarse:opacity-100',
                      (confirmingId === chat.id || busyId === chat.id || menuId === chat.id) &&
                        'opacity-100',
                    )}
                  >
                    {#if busyId === chat.id}
                      <LoaderCircleIcon class="m-1.5 size-3.5 animate-spin text-muted-foreground" />
                    {:else if confirmingId === chat.id}
                      <Button
                        variant="ghost"
                        size="icon-xs"
                        class="text-destructive hover:text-destructive"
                        aria-label={`Confirm delete ${chat.title}`}
                        title="Delete"
                        onclick={() => void remove(chat.id)}
                      >
                        <CheckIcon />
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon-xs"
                        aria-label="Cancel delete"
                        title="Cancel"
                        onclick={() => (confirmingId = null)}
                      >
                        <XIcon />
                      </Button>
                    {:else}
                      <DropdownMenu.Root
                        onOpenChange={(isOpen) => (menuId = isOpen ? chat.id : null)}
                      >
                        <DropdownMenu.Trigger>
                          {#snippet child({ props })}
                            <Button
                              {...props}
                              variant="ghost"
                              size="icon-xs"
                              aria-label={`Actions for ${chat.title}`}
                              title="More"
                            >
                              <EllipsisIcon />
                            </Button>
                          {/snippet}
                        </DropdownMenu.Trigger>
                        <DropdownMenu.Content align="end" class="w-44">
                          <DropdownMenu.Item onclick={() => startRename(chat)}>
                            <PencilIcon />
                            Rename
                          </DropdownMenu.Item>
                          <DropdownMenu.Item
                            disabled={chat.message_count < 2}
                            onclick={() => void regenerate(chat.id)}
                          >
                            <WandSparklesIcon />
                            Regenerate title
                          </DropdownMenu.Item>
                          <DropdownMenu.Separator />
                          <DropdownMenu.Item
                            variant="destructive"
                            onclick={() => {
                              renamingId = null;
                              confirmingId = chat.id;
                            }}
                          >
                            <Trash2Icon />
                            Delete
                          </DropdownMenu.Item>
                        </DropdownMenu.Content>
                      </DropdownMenu.Root>
                    {/if}
                  </span>
                {/if}
              </li>
            {/each}
          </ul>
        </section>
      {/each}
      <div bind:this={sentinel} class="flex justify-center py-1.5">
        {#if chats.isFetchingNextPage}
          <LoaderCircleIcon
            class="size-4 animate-spin text-muted-foreground"
            aria-label="Loading more"
          />
        {:else if chats.hasNextPage}
          <Button variant="ghost" size="xs" onclick={() => void chats.fetchNextPage()}
            >Load more</Button
          >
        {/if}
      </div>
    {/if}
  </nav>
</div>
