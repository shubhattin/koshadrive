/** Public facts about this deployment, shown on the landing page. */

/** AGPL-3.0 asks hosts to offer their source: point this at your fork. */
export const SOURCE_URL = 'https://github.com/shubhattin/koshadrive';

/**
 * The free limits as advertised. Keep in step with the server's `LIMIT_*`
 * settings (defaults in `src/utils/limits.rs`); the signed-in "Usage and
 * limits" dialog always shows the real ones.
 */
export const ADVERTISED_LIMITS: { label: string; value: string; note?: string }[] = [
  { label: 'Storage', value: '1 GB', note: 'up to 50 MB per file' },
  { label: 'Pages made searchable', value: '300 a month', note: 'scans included' },
  { label: 'Chat messages', value: '20 a day' },
  { label: 'Replies that search the web', value: '5 a day' },
  { label: 'Replies that run Python', value: '5 a day' },
  { label: 'AI searches', value: '200 a day', note: 'keyword search has no daily limit' },
  { label: 'Voice clips', value: '20 a day' },
];
