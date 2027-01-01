import ReasoningContent from './reasoning-content.svelte';
import ReasoningTrigger from './reasoning-trigger.svelte';
import Reasoning from './reasoning.svelte';

export * from './reasoning-context.svelte.js';

export {
  Reasoning,
  ReasoningTrigger,
  ReasoningContent,
  //
  Reasoning as Root,
  ReasoningTrigger as Trigger,
  ReasoningContent as Content,
};
