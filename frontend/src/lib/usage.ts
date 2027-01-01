/** Usage and limits: the shared query, and how each meter reads in the UI. */
import { getUsage, type UsageMeterDto } from '$lib/drive-api';

/** Always refetched when a view opens: the numbers move with every action. */
export const usageQueryOptions = {
  queryKey: ['usage'],
  queryFn: getUsage,
  staleTime: 0,
};

const LABELS: Record<string, string> = {
  chat_messages: 'Chat messages',
  chat_tokens: 'AI tokens',
  web_searches: 'Replies with web search',
  python_runs: 'Replies with Python',
  index_pages: 'Pages made searchable',
  searches: 'AI searches',
  voice_clips: 'Voice clips',
};

export function meterLabel(metric: string): string {
  return LABELS[metric] ?? metric.replaceAll('_', ' ');
}

const compact = new Intl.NumberFormat('en', { notation: 'compact', maximumFractionDigits: 1 });
const plain = new Intl.NumberFormat('en');

/** `7`, `1,200`, `48.5K`: exact while it stays short. */
export function formatCount(n: number): string {
  return n >= 10_000 ? compact.format(n) : plain.format(n);
}

/** How full a meter is, 0–100. Unlimited reads as empty; a 0 limit as full. */
export function percentUsed(used: number, limit: number | null | undefined): number {
  if (limit == null) return 0;
  if (limit <= 0) return 100;
  return Math.min(100, (used / limit) * 100);
}

/** The meters of one window, and the local time they start over. */
export function metersByWindow(meters: UsageMeterDto[], window: 'day' | 'month') {
  const own = meters.filter((m) => m.window === window);
  return { meters: own, resetsAt: own[0] ? new Date(own[0].resets_at) : null };
}
