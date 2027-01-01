/** Query-term highlighting helpers (case-insensitive, regex-safe). */

export type Segment = { text: string; hit: boolean };

function escapeRegExp(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

/** Split `text` into hit/non-hit segments for the query's terms (≥2 chars). */
export function highlightSegments(text: string, query: string): Segment[] {
  const terms = query
    .split(/\s+/)
    .map((t) => t.trim())
    .filter((t) => t.length >= 2);
  if (terms.length === 0) return [{ text, hit: false }];
  const source = terms.map(escapeRegExp).join('|');
  const splitter = new RegExp(`(${source})`, 'gi');
  const tester = new RegExp(`^(?:${source})$`, 'i');
  return text
    .split(splitter)
    .filter((p) => p.length > 0)
    .map((p) => ({ text: p, hit: tester.test(p) }));
}

/** "p. 3" / "pp. 3–5" / "" citation label for a hit's page range. */
export function pageLabel(pageStart?: number | null, pageEnd?: number | null): string {
  if (pageStart == null) return '';
  if (pageEnd == null || pageEnd === pageStart) return `p. ${pageStart}`;
  return `pp. ${pageStart}–${pageEnd}`;
}

/** First page number to jump to (falls back to 1). */
export function firstPage(pageStart?: number | null): number {
  return pageStart ?? 1;
}
