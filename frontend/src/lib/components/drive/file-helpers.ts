/** File display helpers: icons, sizes, indexing-status metadata. */

export type StatusKind = 'uploading' | 'pending' | 'indexing' | 'ready' | 'failed' | 'stored';

export function statusKind(status: string): StatusKind {
  if (
    status === 'uploading' ||
    status === 'pending' ||
    status === 'indexing' ||
    status === 'ready' ||
    status === 'failed' ||
    status === 'stored'
  ) {
    return status;
  }
  return 'pending';
}

export function statusLabel(status: string): string {
  switch (statusKind(status)) {
    case 'uploading':
      return 'Uploading';
    case 'pending':
      return 'Queued';
    case 'indexing':
      return 'Indexing';
    case 'ready':
      return 'Ready';
    case 'failed':
      return 'Failed';
    case 'stored':
      return 'Stored';
  }
}

/**
 * `true` when the last indexing run found nothing searchable: no native
 * text layer (scanned / image-only) and OCR produced no chunks either
 * (OCR off, or blank pages).
 */
export function hasNoTextLayer(debugInfo: unknown): boolean {
  if (!debugInfo || typeof debugInfo !== 'object' || Array.isArray(debugInfo)) return false;
  const ex = (debugInfo as { extract_info?: { text_layer?: unknown; chunks?: unknown } | null })
    .extract_info;
  return !!ex && typeof ex === 'object' && ex.text_layer === 'none' && ex.chunks === 0;
}

export function isPdf(mime: string, name: string): boolean {
  return mime === 'application/pdf' || name.toLowerCase().endsWith('.pdf');
}

export function isDocx(mime: string, name: string): boolean {
  return (
    mime === 'application/vnd.openxmlformats-officedocument.wordprocessingml.document' ||
    name.toLowerCase().endsWith('.docx')
  );
}

export function isText(mime: string, name: string): boolean {
  const lower = name.toLowerCase();
  return mime.startsWith('text/') || lower.endsWith('.txt') || lower.endsWith('.md');
}

export function isImage(mime: string): boolean {
  return mime.startsWith('image/');
}

/**
 * Images the server OCRs into searchable text. Mirrors `ocr::image_mime`:
 * PNG, JPEG, WebP and GIF by MIME type, else by extension.
 */
export function isOcrImage(mime: string, name: string): boolean {
  const base = mime.split(';')[0].trim().toLowerCase();
  if (
    ['image/png', 'image/jpeg', 'image/jpg', 'image/pjpeg', 'image/webp', 'image/gif'].includes(
      base,
    )
  )
    return true;
  const ext = name.toLowerCase().split('.').pop() ?? '';
  return name.includes('.') && ['png', 'jpg', 'jpeg', 'jfif', 'webp', 'gif'].includes(ext);
}

/**
 * `true` when an indexed image yielded no searchable text: OCR found none
 * (a photo, a blank image) or OCR is off on the server, which records no
 * extraction at all.
 */
export function imageHasNoText(debugInfo: unknown): boolean {
  if (!debugInfo || typeof debugInfo !== 'object' || Array.isArray(debugInfo)) return true;
  const ex = (debugInfo as { extract_info?: { chunks?: unknown } | null }).extract_info;
  return !ex || typeof ex !== 'object' || ex.chunks === 0;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return '—';
  if (bytes < 1024) return `${bytes} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(value >= 100 ? 0 : 1)} ${units[unit]}`;
}

export function formatDate(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleDateString(undefined, {
    month: 'short',
    day: 'numeric',
    year: 'numeric',
  });
}

/** Guess a MIME type for upload when the browser reports none. */
export function guessMimeType(file: File): string {
  if (file.type) return file.type;
  const lower = file.name.toLowerCase();
  if (lower.endsWith('.pdf')) return 'application/pdf';
  if (lower.endsWith('.docx')) {
    return 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
  }
  if (lower.endsWith('.md')) return 'text/markdown';
  if (lower.endsWith('.txt')) return 'text/plain';
  return 'application/octet-stream';
}
