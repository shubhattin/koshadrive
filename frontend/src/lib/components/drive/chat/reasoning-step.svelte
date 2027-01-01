<script lang="ts">
  /** The model's reasoning summary: open while it thinks, then folds away. */
  import BrainIcon from '@lucide/svelte/icons/brain';

  import ChatMarkdown from './chat-markdown.svelte';
  import StepCollapsible from './step-collapsible.svelte';
  import StepLine from './step-line.svelte';

  let { text, running }: { text: string; running: boolean } = $props();

  /** Follows `running` until the user toggles it. */
  let userOpen = $state<boolean | undefined>(undefined);
  const firstLine = $derived(
    text
      .replace(/[*_`#>]/g, '')
      .split('\n')
      .find((line) => line.trim())
      ?.trim() ?? '',
  );
</script>

<StepCollapsible bind:open={() => userOpen ?? running, (value) => (userOpen = value)}>
  {#snippet line()}
    <StepLine
      icon={BrainIcon}
      title={running ? 'Thinking' : 'Thought'}
      description={running ? null : firstLine}
      status={running ? 'running' : undefined}
    />
  {/snippet}
  {#if text.trim()}
    <div class="max-h-72 overflow-y-auto border-l-2 border-border/60 pl-3">
      <ChatMarkdown {text} size="xs" muted streaming={running} />
    </div>
  {/if}
</StepCollapsible>
