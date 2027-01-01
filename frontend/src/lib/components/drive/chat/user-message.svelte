<script lang="ts">
  /** The user's bubble: typed text as-is, ``` fenced code highlighted. */
  import CodeBlock from './code-block.svelte';
  import { splitCodeFences } from './message-parts';

  let { text }: { text: string } = $props();

  const segments = $derived(splitCodeFences(text));
</script>

<div class="flex justify-end">
  <div
    class="flex max-w-[85%] min-w-0 flex-col gap-2 rounded-2xl rounded-br-md bg-muted px-3.5 py-2 text-[14.5px] text-foreground"
  >
    {#each segments as segment, i (i)}
      {#if segment.kind === 'code'}
        <CodeBlock code={segment.code} language={segment.language} copyable />
      {:else if segment.text.trim()}
        <p class="whitespace-pre-wrap">{segment.text}</p>
      {/if}
    {/each}
  </div>
</div>
