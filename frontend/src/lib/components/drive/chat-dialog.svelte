<script lang="ts">
  /**
   * Ask your files: an agent over the user's files and the web.
   *
   * One `Chat` session per open conversation. History is the DB transcript;
   * the live session streams a turn, then adopts the saved transcript (which
   * adds sources, tool timings, and the generated title) without remounting.
   */
  import {
    postToolResult,
    createChat,
    getChat,
    setChatScope,
    stopReply,
    type ChatScope,
  } from '$lib/chat-api';
  import {
    readableError,
    chatTransport,
    mergeSaved,
    persistedToUIMessages,
    type DriveUIMessage,
  } from '$lib/chat-session';
  import AssistantMessage from '$lib/components/drive/chat/assistant-message.svelte';
  import ChatComposer from '$lib/components/drive/chat/chat-composer.svelte';
  import ChatHistory from '$lib/components/drive/chat/chat-history.svelte';
  import ChatWelcome from '$lib/components/drive/chat/chat-welcome.svelte';
  import ThinkingLine from '$lib/components/drive/chat/thinking-line.svelte';
  import UserMessage from '$lib/components/drive/chat/user-message.svelte';
  import ScopePicker, {
    type ScopeFile,
    type ScopeValue,
  } from '$lib/components/drive/scope-picker.svelte';
  import type { OpenFileRef } from '$lib/components/drive/tool-result.svelte';
  import { Button } from '$lib/components/ui/button';
  import { Dialog, DialogContent, DialogDescription, DialogTitle } from '$lib/components/ui/dialog';
  import * as Popover from '$lib/components/ui/popover';
  import { Skeleton } from '$lib/components/ui/skeleton';
  import { PythonSandbox } from '$lib/python-sandbox';
  import { queryClient } from '$lib/query-client';
  import { session as signedIn } from '$lib/session.svelte';
  import { PYTHON_TOOL, pythonCode } from '$lib/tool-views';
  import { Chat } from '@ai-sdk/svelte';
  import ArrowDownIcon from '@lucide/svelte/icons/arrow-down';
  import CircleAlertIcon from '@lucide/svelte/icons/circle-alert';
  import HistoryIcon from '@lucide/svelte/icons/history';
  import RotateCcwIcon from '@lucide/svelte/icons/rotate-ccw';
  import SparklesIcon from '@lucide/svelte/icons/sparkles';
  import SquarePenIcon from '@lucide/svelte/icons/square-pen';
  import { createQuery } from '@tanstack/svelte-query';
  import { untrack } from 'svelte';
  import { toast } from 'svelte-sonner';

  let {
    open = $bindable(false),
    seed = null,
    seedFiles = [],
    seedFolderName = null,
    currentFolder = null,
    onSeedApplied,
    onOpenFile,
  }: {
    open?: boolean;
    seed?: ScopeValue | null;
    seedFiles?: ScopeFile[];
    seedFolderName?: string | null;
    currentFolder?: { id: string; name: string } | null;
    onSeedApplied?: () => void;
    onOpenFile: (ref: OpenFileRef) => void;
  } = $props();

  const authReady = $derived(!!signedIn.user);

  let activeChatId = $state<string | null>(null);
  let historyOpen = $state(false);
  let scope = $state<ScopeValue>({ kind: 'all' });
  let scopeFiles = $state<ScopeFile[]>([]);
  let scopeFolderName = $state<string | null>(null);
  /** The chat whose saved scope has been applied to the picker. */
  let scopeChatId = $state<string | null | undefined>(undefined);
  let composer = $state<{ setText: (value: string) => void; focus: () => void } | null>(null);

  // ---------------------------------------------------------------- scope

  function scopeToApi(value: ScopeValue): ChatScope {
    if (value.kind === 'folder') return { kind: 'folder', folder_id: value.folder_id };
    if (value.kind === 'files' && value.file_ids.length > 0) {
      return { kind: 'files', file_ids: value.file_ids };
    }
    return { kind: 'all' };
  }

  function adoptServerScope(next: ChatScope) {
    if (next.kind === 'folder' && next.folder_id) {
      scope = { kind: 'folder', folder_id: next.folder_id };
      scopeFiles = [];
      scopeFolderName = next.folder_name ?? null;
    } else if (next.kind === 'files') {
      scope = { kind: 'files', file_ids: next.file_ids ?? [] };
      scopeFiles = (next.files ?? []).map((file) => ({ id: file.id, name: file.name }));
      scopeFolderName = null;
    } else {
      scope = { kind: 'all' };
      scopeFiles = [];
      scopeFolderName = null;
    }
  }

  // "Ask about this file/folder" opens a fresh chat limited to it.
  $effect(() => {
    if (!open || !seed) return;
    untrack(() => {
      startNewChat();
      scope = seed!;
      scopeFiles = seedFiles;
      scopeFolderName =
        seed!.kind === 'folder' ? (seedFolderName ?? currentFolder?.name ?? null) : null;
      onSeedApplied?.();
    });
  });

  async function changeScope(next: ScopeValue, files: ScopeFile[]) {
    scope = next;
    scopeFiles = files;
    if (next.kind === 'folder' && currentFolder?.id === next.folder_id) {
      scopeFolderName = currentFolder.name;
    } else if (next.kind !== 'folder') {
      scopeFolderName = null;
    }
    if (!activeChatId) return;
    scopeChatId = activeChatId;
    try {
      await setChatScope(activeChatId, scopeToApi(next));
      void queryClient.invalidateQueries({ queryKey: ['chat', 'transcript', activeChatId] });
    } catch (error) {
      toast.error('Could not update scope', {
        description: error instanceof Error ? error.message : undefined,
      });
    }
  }

  // ------------------------------------------------------------ transcript

  const transcriptQuery = createQuery(
    () => ({
      queryKey: ['chat', 'transcript', activeChatId],
      queryFn: () => getChat(activeChatId!),
      enabled: open && authReady && activeChatId !== null,
      staleTime: 0,
      // A reply still running on the server (e.g. after a reload): follow it.
      refetchInterval: (query: { state: { data?: { live_turn?: unknown } } }) =>
        query.state.data?.live_turn && !busy ? 1500 : false,
    }),
    () => queryClient,
  );
  const transcript = $derived(
    transcriptQuery.data && transcriptQuery.data.id === activeChatId ? transcriptQuery.data : null,
  );
  const title = $derived(activeChatId ? (transcript?.title ?? 'Loading…') : 'New chat');

  $effect(() => {
    const row = transcript;
    if (!row || scopeChatId === row.id) return;
    scopeChatId = row.id;
    adoptServerScope(row.scope);
  });

  // --------------------------------------------------------------- session

  /**
   * One live conversation. A class, so Svelte does not proxy it: the
   * transport reads `id` per request, and the first send sets it in place
   * once the chat exists.
   */
  class Session {
    id: string | null;
    /** This tab streamed a reply whose final save may still be landing. */
    streamedHere = $state(false);
    readonly chat: Chat<DriveUIMessage>;
    /** Python for this conversation; its variables live as long as the session. */
    readonly python = new PythonSandbox();
    constructor(id: string | null, messages: DriveUIMessage[]) {
      this.id = id;
      this.chat = new Chat<DriveUIMessage>({
        messages,
        transport: chatTransport(() => this.id),
        // Not awaited: the reply keeps streaming while the code runs.
        onToolCall: ({ toolCall }) => {
          if (toolCall.toolName === PYTHON_TOOL) {
            void this.runPython(toolCall.toolCallId, pythonCode(toolCall.input));
          }
        },
        onFinish: () => {
          this.streamedHere = true;
          refreshAfterTurn(this.id);
        },
        onError: (e) => {
          if (e?.name === 'AbortError') return;
          toast.error('No reply', {
            description: readableError(e),
          });
        },
      });
    }

    private async runPython(callId: string, code: string) {
      const result = await this.python.run(code);
      if (!this.id) return;
      try {
        await postToolResult(this.id, callId, result);
      } catch (error) {
        // The reply was stopped or ended meanwhile; the server moves on by itself.
        console.warn('Python result not delivered', error);
      }
    }
  }

  let session = $state<Session | null>(null);

  // Build a session per chat; adopt the saved transcript whenever idle.
  $effect(() => {
    if (!open) {
      untrack(() => session?.python.dispose());
      session = null;
      return;
    }
    const key = activeChatId;
    const row = transcript;
    untrack(() => {
      if (!session || session.id !== key) {
        if (key !== null && !row) {
          // Loading a saved chat: show the skeleton until it arrives.
          session = null;
          return;
        }
        session?.python.dispose();
        session = new Session(key, row ? persistedToUIMessages(row) : []);
        stickToBottom = true;
        return;
      }
      if (!row || session.chat.status === 'streaming' || session.chat.status === 'submitted') {
        return;
      }
      // Just streamed here: keep the full local reply until the saved one
      // replaces the server's live copy (which can lag by a second).
      if (row.live_turn && session.streamedHere) return;
      if (!row.live_turn) session.streamedHere = false;
      const merged = mergeSaved(session.chat.messages, persistedToUIMessages(row));
      if (merged) session.chat.messages = merged;
    });
  });

  /**
   * Stop on the server, wherever the reply runs. A reply streaming here ends
   * by itself once the server sees the stop (keeping the text so far); the
   * local abort is only a fallback.
   */
  function stop() {
    const current = session;
    const id = activeChatId;
    if (id) {
      void stopReply(id).catch((error) =>
        toast.error('Could not stop the reply', {
          description: error instanceof Error ? error.message : undefined,
        }),
      );
    }
    if (current && busy) {
      setTimeout(() => {
        const status = current.chat.status;
        if (status === 'streaming' || status === 'submitted') void current.chat.stop();
      }, 5_000);
    } else if (id) {
      void queryClient.invalidateQueries({ queryKey: ['chat', 'transcript', id] });
    }
  }

  let titleTimer: ReturnType<typeof setTimeout> | undefined;
  function refreshAfterTurn(id: string | null) {
    if (!id) return;
    const refresh = () => {
      void queryClient.invalidateQueries({ queryKey: ['chat', 'transcript', id] });
      void queryClient.invalidateQueries({ queryKey: ['chat', 'list'] });
    };
    // The assistant turn is saved as the stream closes, the title just after.
    setTimeout(refresh, 300);
    // The title is generated in the background after the answer is saved.
    clearTimeout(titleTimer);
    titleTimer = setTimeout(() => {
      refresh();
      titleTimer = setTimeout(refresh, 4_000);
    }, 2_500);
  }

  const busy = $derived(
    session !== null &&
      (session.chat.status === 'streaming' || session.chat.status === 'submitted'),
  );
  /** A reply is being written on the server and this tab is only following it. */
  const following = $derived(!busy && !!transcript?.live_turn && !session?.streamedHere);
  const messages = $derived(session?.chat.messages ?? []);
  const lastMessage = $derived(messages.at(-1));

  let creating = $state(false);

  async function send(text: string) {
    const value = text.trim();
    const current = session;
    if (!value || !current || busy || creating) return;
    stickToBottom = true;
    if (!current.id) {
      creating = true;
      try {
        const chat = await createChat(scopeToApi(scope));
        // Promote this session in place so the effect keeps it.
        current.id = chat.id;
        scopeChatId = chat.id;
        activeChatId = chat.id;
        void queryClient.invalidateQueries({ queryKey: ['chat', 'list'] });
      } catch (e) {
        toast.error('Could not start a chat', {
          description: e instanceof Error ? e.message : undefined,
        });
        return;
      } finally {
        creating = false;
      }
    }
    void current.chat.sendMessage({ text: value });
  }

  function retry() {
    const current = session;
    if (!current || busy) return;
    stickToBottom = true;
    void current.chat.regenerate();
  }

  function startNewChat() {
    session?.chat.stop();
    activeChatId = null;
    session = null;
    historyOpen = false;
    scopeChatId = null;
    queueMicrotask(() => composer?.focus());
  }

  function selectChat(id: string) {
    historyOpen = false;
    if (id === activeChatId) return;
    activeChatId = id;
  }

  function openFile(ref: OpenFileRef) {
    onOpenFile(ref);
  }

  // ------------------------------------------------------------- scrolling

  // Follow the reply while the reader is at the bottom; stop once they scroll up.
  let viewport = $state<HTMLDivElement | null>(null);
  let content = $state<HTMLDivElement | null>(null);
  let stickToBottom = $state(true);

  const scrollToBottom = (behavior: ScrollBehavior = 'auto') =>
    viewport?.scrollTo({ top: viewport.scrollHeight, behavior });

  $effect(() => {
    if (!content) return;
    const observer = new ResizeObserver(() => {
      if (stickToBottom) scrollToBottom();
    });
    observer.observe(content);
    return () => observer.disconnect();
  });

  // ------------------------------------------------------------ suggestions

  const suggestions = $derived.by(() => {
    if (scope.kind === 'files') {
      return [
        'Summarize this in five bullet points',
        'What are the key dates and deadlines?',
        'Pull out the numbers and chart them',
        'Draw a diagram of the main process it describes',
      ];
    }
    if (scope.kind === 'folder') {
      return [
        'What is in this folder?',
        'Compare the documents in this folder',
        'Tabulate the key figures across these files and plot them',
      ];
    }
    return [
      'What documents do I have, and what are they about?',
      'Find deadlines or due dates across my files',
      'Chart the numbers from a table in my documents',
      'Plot the EMI schedule for a 10 lakh loan at 9% over 5 years',
    ];
  });

  /** streamdown's table and diagram menus live on <body>, outside the dialog:
   *  a click in one must not count as a click outside the dialog. */
  function keepMarkdownMenus(e: Event) {
    const target = e.target;
    if (
      target instanceof Element &&
      target.closest('#table-download-popover, #mermaid-download-popover')
    ) {
      e.preventDefault();
    }
  }
</script>

<Dialog bind:open>
  <DialogContent
    class="flex h-[90dvh] max-h-[56rem] w-[calc(100%-1.5rem)] max-w-3xl flex-col gap-0 overflow-hidden p-0 sm:max-w-3xl lg:max-w-4xl"
    onInteractOutside={keepMarkdownMenus}
    onFocusOutside={keepMarkdownMenus}
  >
    <!-- Header. pr-14 clears the dialog's own close button. -->
    <header class="flex shrink-0 items-center gap-2.5 border-b px-4 py-3 pr-14">
      <span
        class="grid size-9 shrink-0 place-items-center rounded-xl bg-gradient-to-br from-primary to-amber-500 text-primary-foreground shadow-sm"
      >
        <SparklesIcon class="size-4" aria-hidden="true" />
      </span>
      <div class="min-w-0 flex-1">
        <DialogTitle class="text-left text-[15px] leading-tight">Ask your files</DialogTitle>
        <DialogDescription class="truncate text-left text-xs">
          {title}
        </DialogDescription>
      </div>
      <Popover.Root bind:open={historyOpen}>
        <Popover.Trigger>
          {#snippet child({ props })}
            <Button {...props} variant="outline" size="sm" class="gap-1.5">
              <HistoryIcon class="size-3.5" aria-hidden="true" />
              <span class="hidden sm:inline">History</span>
            </Button>
          {/snippet}
        </Popover.Trigger>
        <Popover.Content align="end" class="w-[min(24rem,calc(100vw-2rem))] p-0">
          <ChatHistory
            enabled={open && authReady && historyOpen}
            activeId={activeChatId}
            onSelect={selectChat}
            onNew={startNewChat}
            onDeleted={(id) => {
              if (id === activeChatId) startNewChat();
            }}
            onRenamed={(id) => {
              if (id === activeChatId) {
                void queryClient.invalidateQueries({ queryKey: ['chat', 'transcript', id] });
              }
            }}
          />
        </Popover.Content>
      </Popover.Root>
      <Button
        variant="ghost"
        size="icon-sm"
        aria-label="New chat"
        title="New chat"
        disabled={!activeChatId && messages.length === 0}
        onclick={startNewChat}
      >
        <SquarePenIcon aria-hidden="true" />
      </Button>
    </header>

    <!-- Scope -->
    <div class="shrink-0 border-b bg-muted/20 px-4 py-2">
      <ScopePicker
        {scope}
        selected={scopeFiles}
        folder={currentFolder}
        onChange={(next, files) => void changeScope(next, files)}
      />
      {#if scope.kind === 'folder'}
        <p class="pt-1 text-[11px] text-muted-foreground">
          Answers stay in {scopeFolderName ?? 'this folder'} and its subfolders.
        </p>
      {:else if scope.kind === 'files'}
        <p class="pt-1 text-[11px] text-muted-foreground">Answers stay in the selected files.</p>
      {/if}
    </div>

    <!-- Transcript -->
    <div class="relative min-h-0 flex-1">
      {#if !session}
        <div class="mx-auto flex w-full max-w-3xl flex-col gap-5 px-5 py-6" aria-busy="true">
          <Skeleton class="ml-auto h-9 w-2/5 rounded-2xl" />
          <Skeleton class="h-4 w-1/3" />
          <Skeleton class="h-20 w-full" />
          <Skeleton class="ml-auto h-9 w-1/3 rounded-2xl" />
          <Skeleton class="h-16 w-4/5" />
        </div>
      {:else if messages.length === 0 && !busy}
        <ChatWelcome {suggestions} onAsk={(question) => void send(question)} />
      {:else}
        <div
          bind:this={viewport}
          class="h-full overflow-y-auto overscroll-contain"
          onscroll={() => {
            if (!viewport) return;
            const gap = viewport.scrollHeight - viewport.scrollTop - viewport.clientHeight;
            stickToBottom = gap < 80;
          }}
        >
          <div
            bind:this={content}
            aria-busy={busy}
            aria-live="polite"
            class="mx-auto flex w-full max-w-3xl flex-col gap-6 px-4 py-5 sm:px-6"
          >
            {#each messages as message (message.id)}
              {#if message.role === 'user'}
                <UserMessage
                  text={message.parts.map((p) => (p.type === 'text' ? p.text : '')).join('')}
                />
              {:else}
                <AssistantMessage
                  {message}
                  streaming={(busy || following) && message === lastMessage}
                  onOpenFile={openFile}
                />
              {/if}
            {/each}
            {#if busy && lastMessage?.role === 'user'}
              <ThinkingLine />
            {/if}
            {#if session.chat.error && !busy}
              <div
                class="flex items-start gap-2 rounded-xl border border-destructive/30 bg-destructive/5 p-3 text-sm text-destructive"
                role="alert"
              >
                <CircleAlertIcon class="mt-0.5 size-4 shrink-0" aria-hidden="true" />
                <div class="flex min-w-0 flex-1 flex-col gap-2">
                  <p class="break-words">
                    {readableError(session.chat.error)}
                  </p>
                  <Button size="xs" variant="outline" class="self-start" onclick={retry}>
                    <RotateCcwIcon aria-hidden="true" />
                    Retry
                  </Button>
                </div>
              </div>
            {/if}
          </div>
        </div>
        {#if !stickToBottom}
          <Button
            variant="outline"
            size="icon-sm"
            aria-label="Scroll to bottom"
            class="absolute bottom-3 left-1/2 -translate-x-1/2 rounded-full bg-background shadow-md"
            onclick={() => {
              stickToBottom = true;
              scrollToBottom('smooth');
            }}
          >
            <ArrowDownIcon aria-hidden="true" />
          </Button>
        {/if}
      {/if}
    </div>

    <!-- Composer -->
    <div class="shrink-0 px-4 pt-2 pb-3 sm:px-6">
      <div class="mx-auto w-full max-w-3xl">
        <ChatComposer
          bind:this={composer}
          busy={busy || following}
          disabled={!session || creating}
          onsend={(text) => void send(text)}
          onstop={stop}
          placeholder={activeChatId ? 'Ask a follow-up…' : 'Ask about your documents…'}
        >
          {#snippet toolbar()}
            <span class="px-1.5 text-[11px] text-muted-foreground">
              {busy ? 'Working — Stop to interrupt' : 'Enter to send · Shift+Enter for a new line'}
            </span>
          {/snippet}
        </ChatComposer>
      </div>
    </div>
  </DialogContent>
</Dialog>
