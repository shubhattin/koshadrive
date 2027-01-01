<script lang="ts">
  /** Shown while the agent works between visible steps. */
  import BotIcon from '@lucide/svelte/icons/bot';

  import StepLine from './step-line.svelte';

  let { label = 'Working' }: { label?: string } = $props();
</script>

<div class="px-1 py-1" role="status" aria-live="polite">
  <StepLine icon={BotIcon} title={label} status="running" />
</div>
