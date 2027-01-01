<script lang="ts">
  import { cn } from '$lib/utils';
  import githubDarkDefault from '@shikijs/themes/github-dark-default';
  import githubLightDefault from '@shikijs/themes/github-light-default';
  import { mode } from 'mode-watcher';
  import { Streamdown, type StreamdownProps } from 'streamdown-svelte';

  import {
    markdownControls,
    markdownPlugins,
    markdownTheme,
    mermaidConfig,
    prepareMath,
  } from '../../markdown-math';
  type Props = StreamdownProps;

  let { content, class: className, ...rest }: Props = $props();
  let currentTheme = $derived(
    mode.current === 'dark' ? 'github-dark-default' : 'github-light-default',
  );
  let prepared = $derived(prepareMath(content));
</script>

<div
  class={cn(
    'size-full [&_.katex-display]:my-3 [&_.katex-display]:overflow-x-auto [&_.katex-display]:overflow-y-hidden [&_.katex-display]:py-1 [&_[data-mermaid-svg]]:overflow-x-auto [&_[data-mermaid-svg]_svg]:mx-auto [&_[data-mermaid-svg]_svg]:max-w-none [&>*:first-child]:mt-0 [&>*:last-child]:mb-0',
    className,
  )}
>
  <Streamdown
    content={prepared}
    baseTheme="shadcn"
    theme={markdownTheme}
    plugins={markdownPlugins}
    controls={markdownControls}
    mermaidConfig={mermaidConfig(mode.current === 'dark')}
    shikiTheme={currentTheme}
    shikiThemes={{
      'github-light-default': githubLightDefault,
      'github-dark-default': githubDarkDefault,
    }}
    {...rest}
  />
</div>
