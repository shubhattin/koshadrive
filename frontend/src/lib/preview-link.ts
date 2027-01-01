/**
 * Cited files open in their own tab (`/view`), so the search results or the
 * chat stay exactly where the reader left them.
 */
export type PreviewTarget = {
  id: string;
  page?: number;
  /** Query whose terms are marked. */
  highlight?: string;
  /** Cited text to land on. Trimmed: enough to locate it, short enough for a URL. */
  passage?: string;
};

const PASSAGE_CHARS = 600;

export function previewHref(target: PreviewTarget): string {
  const params = new URLSearchParams({ file: target.id });
  if (target.page && target.page > 1) params.set('page', String(target.page));
  if (target.highlight?.trim()) params.set('q', target.highlight.trim());
  const passage = target.passage?.replace(/\s+/g, ' ').trim();
  if (passage) params.set('passage', passage.slice(0, PASSAGE_CHARS));
  return `/view?${params.toString()}`;
}

export function openPreviewTab(target: PreviewTarget) {
  window.open(previewHref(target), '_blank', 'noopener');
}
