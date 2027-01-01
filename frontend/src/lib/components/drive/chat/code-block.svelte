<script lang="ts" module>
  import type { SupportedLanguage } from '$lib/components/ai-elements/code/shiki';
  import type { HighlighterCore, ThemedToken } from 'shiki/core';

  /** Fence names we accept → highlighter language. Anything else stays plain. */
  const LANGUAGES: Record<string, SupportedLanguage> = {
    py: 'python',
    python: 'python',
    js: 'javascript',
    javascript: 'javascript',
    ts: 'typescript',
    typescript: 'typescript',
    jsx: 'jsx',
    tsx: 'tsx',
    json: 'json',
    css: 'css',
    svelte: 'svelte',
    diff: 'diff',
    sh: 'bash',
    bash: 'bash',
    shell: 'bash',
    zsh: 'bash',
  };

  export function resolveLanguage(name: string | null | undefined): SupportedLanguage | null {
    return LANGUAGES[(name ?? '').trim().toLowerCase()] ?? null;
  }

  // One shared highlighter, loaded on first use (Shiki + grammars are lazy chunks).
  let shared = $state<HighlighterCore | null>(null);
  let loading = false;
  function ensureHighlighter() {
    if (shared || loading) return;
    loading = true;
    void import('$lib/components/ai-elements/code/shiki')
      .then((m) => m.highlighter)
      .then((h) => (shared = h))
      .catch(() => {
        loading = false; // plain text stays; retry on the next block
      });
  }
</script>

<script lang="ts">
  /**
   * Small read-only code view with Shiki colors (light/dark follow the app
   * theme). Shows plain text until the highlighter loads, so it never blocks
   * and works for partial code while it streams in.
   */
  import { cn } from '$lib/utils';
  import CheckIcon from '@lucide/svelte/icons/check';
  import CopyIcon from '@lucide/svelte/icons/copy';
  import { mode } from 'mode-watcher';
  import { onMount } from 'svelte';

  let {
    code,
    language = null,
    copyable = false,
    copyText,
    class: className,
  }: {
    code: string;
    /** Fence name (`python`, `js`, …); unknown or missing → plain text. */
    language?: string | null;
    copyable?: boolean;
    /** What the copy button copies when `code` is only a preview. */
    copyText?: string;
    class?: string;
  } = $props();

  const lang = $derived(resolveLanguage(language));
  onMount(() => {
    if (lang) ensureHighlighter();
  });

  const lines = $derived.by((): ThemedToken[][] | null => {
    if (!shared || !lang || !code) return null;
    try {
      return shared.codeToTokensBase(code, {
        lang,
        theme: mode.current === 'dark' ? 'github-dark-default' : 'github-light-default',
      });
    } catch {
      return null;
    }
  });

  let copied = $state(false);
  let copyTimer: ReturnType<typeof setTimeout> | undefined;
  async function copy() {
    try {
      await navigator.clipboard.writeText(copyText ?? code);
      copied = true;
      clearTimeout(copyTimer);
      copyTimer = setTimeout(() => (copied = false), 1500);
    } catch {
      // Clipboard can be blocked; stay quiet.
    }
  }
</script>

<div class={cn('group/code relative min-w-0', className)}>
  <pre
    class="overflow-x-auto rounded-lg border border-border/60 bg-muted/30 px-3 py-2 font-mono text-[11.5px] leading-relaxed text-foreground/90"><code
      >{#if lines}{#each lines as line, i (i)}{#if i > 0}{'\n'}{/if}{#each line as token, j (j)}<span
              style:color={token.color}>{token.content}</span
            >{/each}{/each}{:else}{code}{/if}</code
    ></pre>
  {#if copyable}
    <button
      type="button"
      onclick={() => void copy()}
      aria-label={copied ? 'Copied' : 'Copy code'}
      title={copied ? 'Copied' : 'Copy code'}
      class="absolute top-1.5 right-1.5 inline-flex size-6 items-center justify-center rounded-md bg-background/80 text-muted-foreground opacity-0 transition-opacity group-hover/code:opacity-100 hover:text-foreground focus-visible:opacity-100 pointer-coarse:opacity-100"
    >
      {#if copied}
        <CheckIcon class="size-3.5" aria-hidden="true" />
      {:else}
        <CopyIcon class="size-3.5" aria-hidden="true" />
      {/if}
    </button>
  {/if}
</div>
