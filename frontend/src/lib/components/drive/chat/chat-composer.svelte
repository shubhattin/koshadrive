<script lang="ts">
  /** Message field: Enter sends, Shift+Enter adds a line, Stop while the agent replies. */
  import * as InputGroup from '$lib/components/ui/input-group';
  import ArrowUpIcon from '@lucide/svelte/icons/arrow-up';
  import SquareIcon from '@lucide/svelte/icons/square';
  import type { Snippet } from 'svelte';

  import VoiceButton from './voice-button.svelte';

  let {
    onsend,
    onstop,
    busy,
    disabled = false,
    placeholder = 'Ask about your documents…',
    toolbar,
  }: {
    onsend: (text: string) => void;
    onstop?: () => void;
    busy: boolean;
    disabled?: boolean;
    placeholder?: string;
    /** Left side of the bottom bar. */
    toolbar?: Snippet;
  } = $props();

  let text = $state('');
  /** Mic is capturing: the waveform takes over the bottom bar. */
  let recording = $state(false);
  let textarea = $state<HTMLTextAreaElement | null>(null);
  const canSend = $derived(text.trim().length > 0 && !busy && !disabled);

  function submit() {
    const value = text.trim();
    if (!value || busy || disabled) return;
    onsend(value);
    text = '';
  }

  /** Put text in the field (e.g. a suggestion) and focus it. */
  export function setText(value: string) {
    text = value;
    textarea?.focus();
  }

  /** Append a voice transcript after whatever is already typed; send it when asked. */
  function addTranscript(value: string, send: boolean) {
    const current = text.trimEnd();
    text = current ? `${current} ${value}` : value;
    // Mid-reply the text waits in the field for the user to send.
    if (send && !busy && !disabled) submit();
    else textarea?.focus();
  }

  export function focus() {
    textarea?.focus();
  }
</script>

<form
  class="w-full"
  onsubmit={(event) => {
    event.preventDefault();
    submit();
  }}
>
  <!-- Ring on focus-within: :focus-visible only flips on at the first keypress. -->
  <InputGroup.Root
    class="rounded-2xl bg-card shadow-sm transition-[border-color,box-shadow] focus-within:border-ring focus-within:ring-3 focus-within:ring-ring/40 dark:bg-card"
  >
    <InputGroup.Textarea
      bind:ref={textarea}
      bind:value={text}
      {placeholder}
      aria-label="Message"
      rows={2}
      class="max-h-48 min-h-12 resize-none overflow-y-auto px-3.5 pt-3 text-[15px]"
      onkeydown={(event: KeyboardEvent) => {
        if (event.key === 'Enter' && !event.shiftKey && !event.isComposing) {
          event.preventDefault();
          submit();
        }
      }}
    />
    <InputGroup.Addon align="block-end" class="gap-1 px-2 pb-2">
      {#if !recording}
        {@render toolbar?.()}
      {/if}
      <div class={['ml-auto flex min-w-0 items-center gap-1', recording && 'flex-1']}>
        <VoiceButton ontranscript={addTranscript} {disabled} bind:recording />
        {#if busy && onstop}
          <InputGroup.Button
            variant="outline"
            size="icon-sm"
            class="rounded-full"
            aria-label="Stop"
            title="Stop the reply"
            onclick={onstop}
          >
            <SquareIcon class="size-3 fill-current" />
          </InputGroup.Button>
        {:else}
          <InputGroup.Button
            type="submit"
            variant="default"
            size="icon-sm"
            class="rounded-full transition-opacity disabled:opacity-50"
            disabled={!canSend}
            aria-label="Send"
            title="Send (Enter)"
          >
            <ArrowUpIcon />
          </InputGroup.Button>
        {/if}
      </div>
    </InputGroup.Addon>
  </InputGroup.Root>
</form>
