const GROUPS = ['Today', 'Yesterday', 'Previous 7 days', 'Previous 30 days', 'Older'] as const;
export type ChatGroupLabel = (typeof GROUPS)[number];

const DAY_MS = 24 * 60 * 60 * 1000;
const startOfDay = (date: Date) =>
  new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();

function groupLabel(date: Date, now: Date): ChatGroupLabel {
  const days = Math.round((startOfDay(now) - startOfDay(date)) / DAY_MS);
  if (days <= 0) return 'Today';
  if (days === 1) return 'Yesterday';
  if (days < 7) return 'Previous 7 days';
  if (days < 30) return 'Previous 30 days';
  return 'Older';
}

/** History sections by last activity, newest first (input is already sorted). */
export function groupChatsByDate<T extends { updated_at: string }>(chats: T[], now = new Date()) {
  const grouped = new Map<ChatGroupLabel, T[]>();
  for (const chat of chats) {
    const label = groupLabel(new Date(chat.updated_at), now);
    grouped.set(label, [...(grouped.get(label) ?? []), chat]);
  }
  return GROUPS.filter((label) => grouped.has(label)).map((label) => ({
    label,
    chats: grouped.get(label)!,
  }));
}

const rtf = new Intl.RelativeTimeFormat(undefined, { numeric: 'auto', style: 'narrow' });

/** "5m ago", "yesterday", "Mar 4". */
export function relativeTime(iso: string, now = Date.now()): string {
  const then = new Date(iso).getTime();
  if (!Number.isFinite(then)) return '';
  const minutes = Math.round((then - now) / 60_000);
  if (Math.abs(minutes) < 1) return 'now';
  if (Math.abs(minutes) < 60) return rtf.format(minutes, 'minute');
  const hours = Math.round(minutes / 60);
  if (Math.abs(hours) < 24) return rtf.format(hours, 'hour');
  const days = Math.round(hours / 24);
  if (Math.abs(days) < 7) return rtf.format(days, 'day');
  return new Date(then).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
}
