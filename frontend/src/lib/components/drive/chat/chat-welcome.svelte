<script lang="ts">
  /**
   * Empty state of the chat: what the agent can do (four tools, one card
   * each) and a few starter questions that fit the current scope.
   */
  import { Button } from '$lib/components/ui/button';
  import { cn } from '$lib/utils';
  import ChartLineIcon from '@lucide/svelte/icons/chart-line';
  import CodeXmlIcon from '@lucide/svelte/icons/code-xml';
  import FileSearchIcon from '@lucide/svelte/icons/file-search';
  import GlobeIcon from '@lucide/svelte/icons/globe';
  import SparklesIcon from '@lucide/svelte/icons/sparkles';
  import type { Component } from 'svelte';

  let { suggestions, onAsk }: { suggestions: string[]; onAsk: (question: string) => void } =
    $props();

  type Feature = {
    icon: Component<{ class?: string; 'aria-hidden'?: boolean | 'true' | 'false' }>;
    title: string;
    text: string;
    /** Icon tile colors (light + dark). */
    tone: string;
  };

  const FEATURES: Feature[] = [
    {
      icon: FileSearchIcon,
      title: 'Your documents',
      text: 'Finds and reads your files, citing the page.',
      tone: 'bg-sky-500/12 text-sky-600 dark:bg-sky-400/15 dark:text-sky-300',
    },
    {
      icon: GlobeIcon,
      title: 'The live web',
      text: 'Looks up current facts, with linked sources.',
      tone: 'bg-emerald-500/12 text-emerald-600 dark:bg-emerald-400/15 dark:text-emerald-300',
    },
    {
      icon: CodeXmlIcon,
      title: 'Python',
      text: 'Runs code for exact math and data crunching.',
      tone: 'bg-violet-500/12 text-violet-600 dark:bg-violet-400/15 dark:text-violet-300',
    },
    {
      icon: ChartLineIcon,
      title: 'Charts & diagrams',
      text: 'Plots graphs and draws diagrams right in the chat.',
      tone: 'bg-amber-500/15 text-amber-600 dark:bg-amber-400/15 dark:text-amber-300',
    },
  ];
</script>

<div class="h-full overflow-y-auto overscroll-contain">
  <div
    class="mx-auto flex min-h-full max-w-2xl flex-col items-center justify-center gap-6 px-5 py-8 text-center"
  >
    <span
      class="grid size-12 place-items-center rounded-2xl bg-gradient-to-br from-primary/15 to-amber-500/15 text-primary"
    >
      <SparklesIcon class="size-5" aria-hidden="true" />
    </span>
    <div class="flex flex-col gap-1">
      <p class="text-base font-semibold">Ask anything</p>
      <p class="text-sm text-muted-foreground">
        An agent over your drive and the web. Every claim is cited.
      </p>
    </div>

    <ul class="grid w-full grid-cols-1 gap-2 text-left sm:grid-cols-2">
      {#each FEATURES as feature (feature.title)}
        {@const Icon = feature.icon}
        <li
          class="flex items-start gap-3 rounded-xl border border-border/70 bg-card/60 px-3 py-2.5"
        >
          <span class={cn('grid size-8 shrink-0 place-items-center rounded-lg', feature.tone)}>
            <Icon class="size-4" aria-hidden="true" />
          </span>
          <span class="flex min-w-0 flex-col">
            <span class="text-[13px] font-medium text-foreground">{feature.title}</span>
            <span class="text-xs leading-snug text-muted-foreground">{feature.text}</span>
          </span>
        </li>
      {/each}
    </ul>

    <div class="flex flex-col items-center gap-2">
      <p class="text-[11px] font-medium tracking-wide text-muted-foreground uppercase">Try</p>
      <div class="flex flex-wrap justify-center gap-2">
        {#each suggestions as suggestion (suggestion)}
          <Button
            variant="outline"
            size="sm"
            class="h-auto rounded-full py-1.5 whitespace-normal"
            onclick={() => onAsk(suggestion)}
          >
            {suggestion}
          </Button>
        {/each}
      </div>
    </div>
  </div>
</div>
