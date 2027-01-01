<script lang="ts">
  /**
   * One tool call in the step trace. Collapsed it is a single quiet line
   * (icon, what ran, the query, result count, run time); expanded it shows the
   * call's arguments, the structured result, and the raw tool output.
   */
  import ToolResult, { type OpenFileRef } from '$lib/components/drive/tool-result.svelte';
  import {
    PYTHON_TOOL,
    formatDuration,
    isToolRunning,
    pythonCode,
    toolDetail,
    toolIcon,
    toolResultCount,
    toolTitle,
    toolView,
    type ToolBlock,
  } from '$lib/tool-views';
  import CodeIcon from '@lucide/svelte/icons/code-xml';
  import FileTextIcon from '@lucide/svelte/icons/file-text';
  import FolderIcon from '@lucide/svelte/icons/folder';
  import GlobeIcon from '@lucide/svelte/icons/globe';
  import ScanSearchIcon from '@lucide/svelte/icons/scan-search';
  import SparklesIcon from '@lucide/svelte/icons/sparkles';
  import TextSearchIcon from '@lucide/svelte/icons/text-search';
  import type { Component } from 'svelte';

  import CodeBlock from './code-block.svelte';
  import PythonResult from './python-result.svelte';
  import StepCollapsible from './step-collapsible.svelte';
  import StepLine from './step-line.svelte';

  let {
    tool,
    streaming,
    onOpenFile,
  }: { tool: ToolBlock; streaming: boolean; onOpenFile?: (ref: OpenFileRef) => void } = $props();

  const ICONS: Record<string, Component<{ class?: string }>> = {
    search: ScanSearchIcon,
    web: GlobeIcon,
    file: FileTextIcon,
    nearby: TextSearchIcon,
    folder: FolderIcon,
    sparkles: SparklesIcon,
    code: CodeIcon,
  };

  const icon = $derived(ICONS[toolIcon(tool.name)] ?? SparklesIcon);
  const running = $derived(isToolRunning(tool.state));
  /** A call left running after the stream ended was cut off. */
  const interrupted = $derived(running && !streaming);
  const failed = $derived(tool.state === 'output-error' || interrupted);
  const view = $derived(
    interrupted
      ? { kind: 'error' as const, text: 'Interrupted before the tool finished.' }
      : toolView(tool),
  );
  const isPython = $derived(tool.name === PYTHON_TOOL);
  const code = $derived(isPython ? pythonCode(tool.input) : '');
  /** Last lines of the code while it streams in. */
  const codeTail = $derived(code.replace(/\s+$/, '').split('\n').slice(-6).join('\n'));
  const figures = $derived(tool.images?.length ?? 0);
  const detail = $derived(toolDetail(tool.input, tool.name));
  const count = $derived.by(() => {
    if (running || failed) return null;
    if (isPython) return figures ? `${figures} ${figures === 1 ? 'figure' : 'figures'}` : null;
    return toolResultCount(view);
  });
  const description = $derived(
    [detail ? (/\s/.test(detail) || detail.length > 24 ? `“${detail}”` : detail) : null, count]
      .filter(Boolean)
      .join(' · '),
  );
  const title = $derived(toolTitle(tool.name, failed ? 'output-error' : tool.state));

  /** Arguments as label/value rows, skipping empties. */
  const args = $derived.by(() => {
    const input = tool.input;
    if (!input || typeof input !== 'object' || Array.isArray(input)) return [];
    return Object.entries(input as Record<string, unknown>)
      .filter(([, value]) => value !== null && value !== undefined && value !== '')
      .map(([key, value]) => ({
        key: key.replace(/_/g, ' '),
        value: typeof value === 'string' ? value : JSON.stringify(value),
      }));
  });

  let showRaw = $state(false);
  const raw = $derived(tool.errorText ?? tool.output ?? '');
</script>

{#if running && !interrupted}
  <div class="px-1 py-1">
    <StepLine
      {icon}
      {title}
      description={isPython ? null : detail ? `“${detail}”` : null}
      status="running"
    />
    {#if isPython && codeTail.trim()}
      <div class="mt-1 ml-6 max-h-32 overflow-hidden" aria-live="off">
        <CodeBlock code={codeTail} language="python" />
      </div>
    {/if}
  </div>
{:else if isPython}
  <StepCollapsible>
    {#snippet line()}
      <StepLine
        {icon}
        {title}
        {description}
        meta={formatDuration(tool.durationMs)}
        status={failed ? 'error' : undefined}
      />
    {/snippet}
    <PythonResult
      {code}
      logs={tool.output}
      error={view.kind === 'error' ? view.text : null}
      images={tool.images ?? []}
    />
  </StepCollapsible>
{:else}
  <StepCollapsible>
    {#snippet line()}
      <StepLine
        {icon}
        {title}
        {description}
        meta={formatDuration(tool.durationMs)}
        status={failed ? 'error' : undefined}
      />
    {/snippet}

    {#if args.length > 0}
      <dl
        class="grid grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-1 rounded-lg border border-border/60 bg-background/60 px-3 py-2 text-xs"
      >
        {#each args as arg (arg.key)}
          <dt class="text-muted-foreground capitalize">{arg.key}</dt>
          <dd class="min-w-0 font-mono text-[11px] break-words text-foreground">{arg.value}</dd>
        {/each}
      </dl>
    {/if}

    <ToolResult {view} onOpen={onOpenFile} />

    {#if raw && view.kind !== 'text' && view.kind !== 'error'}
      <div class="flex flex-col gap-1.5">
        <button
          type="button"
          class="self-start text-[11px] text-muted-foreground underline-offset-2 hover:text-foreground hover:underline"
          aria-expanded={showRaw}
          onclick={() => (showRaw = !showRaw)}
        >
          {showRaw ? 'Hide raw output' : 'Show raw output'}
        </button>
        {#if showRaw}
          <pre
            class="max-h-64 overflow-auto rounded-lg border border-border/60 bg-muted/30 px-3 py-2 font-mono text-[11px] leading-relaxed whitespace-pre-wrap text-muted-foreground">{raw}</pre>
        {/if}
      </div>
    {/if}
  </StepCollapsible>
{/if}
