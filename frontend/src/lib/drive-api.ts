/**
 * App-facing Koshadrive API: thin typed wrappers over the generated Hey API client.
 * All calls use the shared ky instance (Clerk JWT attached via hooks).
 */
import { getApiToken } from '$lib/api/auth-token.js';
import { client } from '$lib/api/index.js';
import type {
  DownloadResponse,
  ErrorBody,
  FileDto,
  FileStatusItem,
  FolderDto,
  PresignUploadResponse,
  RelatedSearchResponse,
  SearchHit,
  SearchResponse,
  UsageDto,
  UsageMeterDto,
} from '$lib/api/index.js';

export type {
  DownloadResponse,
  ErrorBody,
  FileDto,
  FileStatusItem,
  FolderDto,
  PresignUploadResponse,
  RelatedSearchResponse,
  SearchHit,
  SearchResponse,
  UsageDto,
  UsageMeterDto,
};

export interface FileStatusEvent {
  file_id: string;
  indexing_status: string;
  stage: string | null;
  indexing_error: string | null;
}

export type DriveChangedScope = 'files' | 'folders' | 'both';

export type SearchMode = 'hybrid' | 'fts' | 'vector';

const MAX_ATTEMPTS = 3;

export function apiErrorMessage(error: unknown, fallback: string): string {
  if (error && typeof error === 'object') {
    const body = (error as { error?: unknown }).error;
    if (body && typeof body === 'object') {
      const msg = (body as ErrorBody).error;
      if (typeof msg === 'string' && msg.length > 0) return msg;
    }
    if (error instanceof Error && error.message) return error.message;
  }
  return fallback;
}

/** A failed API call: the message to show, plus what the retry logic needs. */
class ApiError extends Error {
  readonly status: number | undefined;
  /** Seconds from `Retry-After`, when the server sent one. */
  readonly retryAfter: number | null;

  constructor(error: unknown, response: Response | undefined, fallback: string) {
    super(formatHttpError(error, response?.status, fallback));
    this.status = response?.status;
    this.retryAfter = Number(response?.headers.get('Retry-After')) || null;
  }
}

/**
 * Prefer API body, then HTTP status, then fallback — so the panel shows useful
 * errors. 4xx bodies are written for the user; a status code would only add noise.
 */
function formatHttpError(error: unknown, status: number | undefined, fallback: string): string {
  const fromBody = apiErrorMessage(error, '');
  if (fromBody) return status && status >= 500 ? `${fromBody} (HTTP ${status})` : fromBody;
  if (status) return `${fallback} (HTTP ${status})`;
  return fallback;
}

async function unwrap<T>(
  promise: Promise<{ data?: T; error?: unknown; response?: Response }>,
  fallback: string,
): Promise<T> {
  const { data, error, response } = await promise;
  if (error || data === undefined) {
    throw new ApiError(error, response, fallback);
  }
  return data;
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/** Transient network / overload failures worth a short automatic retry. */
function isRetryable(error: unknown): boolean {
  if (!(error instanceof Error)) return false;
  if (error instanceof ApiError && error.status) {
    return error.status === 408 || error.status === 429 || error.status >= 500;
  }
  const msg = error.message.toLowerCase();
  if (msg.includes('failed to fetch') || msg.includes('network') || msg.includes('interrupted')) {
    return true;
  }
  const statusMatch = msg.match(/http\s+(\d{3})/i);
  if (!statusMatch) return true; // unknown / connection-style failures
  const status = Number(statusMatch[1]);
  return status === 408 || status === 429 || status >= 500;
}

/**
 * Bounded retry with short backoff (no long artificial timeouts).
 * Callers still get a clear final error after `maxAttempts`.
 */
async function withRetry<T>(
  fn: () => Promise<T>,
  fallback: string,
  maxAttempts = MAX_ATTEMPTS,
): Promise<T> {
  let last: unknown;
  let attempt = 1;
  for (; attempt <= maxAttempts; attempt++) {
    try {
      return await fn();
    } catch (error) {
      last = error;
      if (attempt >= maxAttempts || !isRetryable(error)) break;
      // Rate limited (e.g. a large batch of files): wait for the next window.
      const wait = error instanceof ApiError && error.status === 429 ? error.retryAfter : null;
      await sleep(wait ? Math.min(wait, 60) * 1000 : 300 * attempt);
    }
  }
  if (last instanceof Error) {
    if (attempt <= 1) throw last;
    throw new Error(`${last.message} (tried ${attempt} times)`);
  }
  throw new Error(fallback);
}

/** What the signed-in user has used, and their limits. */
export function getUsage(): Promise<UsageDto> {
  return unwrap(client.usage.get(), 'Failed to load usage');
}

/** Files in a folder (folder omitted → root). */
export function listFiles(folderId?: string | null, limit = 100, offset = 0): Promise<FileDto[]> {
  return unwrap(
    client.drive.listFiles({
      query: { folder_id: folderId ?? undefined, limit, offset },
    }),
    'Failed to load files',
  );
}

/** Name search across the whole library (case-insensitive). */
export function findFilesByName(query: string, limit = 20): Promise<FileDto[]> {
  return unwrap(
    client.drive.listFiles({
      query: { q: query, limit },
    }),
    'Failed to find files',
  );
}

/** Root folder files (folder omitted → root). Kept for compatibility. */
export function listRootFiles(limit = 50, offset = 0): Promise<FileDto[]> {
  return listFiles(null, limit, offset);
}

export function listFolders(parentId?: string | null, limit = 100, offset = 0) {
  return unwrap(
    client.drive.listFolders({
      query: { parent_id: parentId ?? undefined, limit, offset },
    }),
    'Failed to load folders',
  );
}

export function getFolder(folderId: string) {
  return unwrap(client.drive.getFolder({ path: { id: folderId } }), 'Folder not found');
}

export function createFolder(name: string, parentId?: string | null) {
  return unwrap(
    client.drive.createFolder({
      body: { name, parent_id: parentId ?? undefined },
    }),
    'Failed to create folder',
  );
}

/**
 * Rename a file (display name only; storage, chunks and citations stay put).
 * The server refuses an extension change that would change how the file is
 * read on reindex, with a message saying which extension to keep.
 */
export function renameFile(fileId: string, name: string): Promise<FileDto> {
  return unwrap(
    client.drive.renameFile({ path: { id: fileId }, body: { name } }),
    'Failed to rename file',
  );
}

export function renameFolder(folderId: string, name: string) {
  return unwrap(
    client.drive.renameFolder({ path: { id: folderId }, body: { name } }),
    'Failed to rename folder',
  );
}

/** Move a file into `folderId`, or to the drive root when it is null. */
export function moveFile(fileId: string, folderId?: string | null) {
  return unwrap(
    client.drive.moveFile({
      path: { id: fileId },
      body: { folder_id: folderId ?? null },
    }),
    'Failed to move file',
  );
}

/** Move a folder under `parentId`, or to the drive root when it is null. */
export function moveFolder(folderId: string, parentId?: string | null) {
  return unwrap(
    client.drive.moveFolder({
      path: { id: folderId },
      body: { parent_id: parentId ?? null },
    }),
    'Failed to move folder',
  );
}

export async function deleteFolder(folderId: string): Promise<void> {
  const { error, response } = await client.drive.deleteFolder({
    path: { id: folderId },
  });
  if (error) throw new ApiError(error, response, 'Failed to delete folder');
}

export function presignUpload(input: {
  name: string;
  mime_type: string;
  size: number;
  folder_id?: string | null;
}): Promise<PresignUploadResponse> {
  return withRetry(
    () => unwrap(client.drive.presignFile({ body: input }), 'Failed to start upload'),
    'Failed to start upload',
  );
}

export function completeUpload(fileId: string): Promise<FileDto> {
  return withRetry(
    () => unwrap(client.drive.completeFile({ path: { id: fileId } }), 'Failed to confirm upload'),
    'Failed to confirm upload',
  );
}

/**
 * Direct browser → storage PUT with real byte progress (fetch has no upload
 * progress events, XHR does — this is what makes the panel truthful).
 */
export function putFile(
  url: string,
  mimeType: string,
  file: File,
  onProgress?: (pct: number) => void,
): Promise<void> {
  return withRetry(() => putFileOnce(url, mimeType, file, onProgress), 'Upload was interrupted');
}

function putFileOnce(
  url: string,
  mimeType: string,
  file: File,
  onProgress?: (pct: number) => void,
): Promise<void> {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open('PUT', url);
    xhr.setRequestHeader('Content-Type', mimeType);
    xhr.upload.onprogress = (e) => {
      if (e.lengthComputable && onProgress) onProgress((e.loaded / e.total) * 100);
    };
    xhr.onload = () => {
      if (xhr.status >= 200 && xhr.status < 300) resolve();
      else reject(new Error(`Upload was interrupted (HTTP ${xhr.status})`));
    };
    xhr.onerror = () => reject(new Error('Upload was interrupted — check your connection'));
    xhr.onabort = () => reject(new Error('Upload cancelled'));
    xhr.send(file);
  });
}

export function getFile(fileId: string): Promise<FileDto> {
  return unwrap(client.drive.getFile({ path: { id: fileId } }), 'Failed to load file');
}

/** Lightweight status check for in-flight files (skips debug_info and chunk counts). */
export function getFileStatuses(ids: string[]): Promise<FileStatusItem[]> {
  if (ids.length === 0) return Promise.resolve([]);
  return unwrap(
    client.drive.getFileStatuses({ query: { ids: ids.join(',') } }),
    'Failed to check file status',
  );
}

/**
 * Subscribe to live file-indexing SSE updates (`GET /api/files/events`) on
 * single-instance hosts (VPS / Docker / local). Uses `fetch` rather than
 * `EventSource` so the Clerk Bearer token can be attached.
 */
export async function subscribeFileEvents(
  handlers: {
    onOpen?: () => void;
    onEvent: (event: FileStatusEvent) => void;
    onDriveChanged?: (scope: DriveChangedScope) => void;
    onResync?: () => void;
  },
  signal: AbortSignal,
): Promise<void> {
  const token = await getApiToken();
  if (signal.aborted) return;
  const headers: Record<string, string> = { Accept: 'text/event-stream' };
  if (token) headers.Authorization = `Bearer ${token}`;

  const res = await fetch('/api/files/events', { headers, signal });
  if (!res.ok || !res.body) {
    throw new Error(`SSE unavailable (HTTP ${res.status})`);
  }
  handlers.onOpen?.();

  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let buffer = '';
  let eventName = 'message';
  let dataLines: string[] = [];

  const flush = () => {
    if (dataLines.length === 0) {
      eventName = 'message';
      return;
    }
    const raw = dataLines.join('\n');
    const name = eventName;
    eventName = 'message';
    dataLines = [];
    if (name === 'resync') {
      handlers.onResync?.();
      return;
    }
    if (name === 'drive-changed') {
      try {
        const parsed = JSON.parse(raw) as { scope?: DriveChangedScope };
        handlers.onDriveChanged?.(parsed.scope ?? 'both');
      } catch {
        handlers.onDriveChanged?.('both');
      }
      return;
    }
    if (name === 'file-status') {
      try {
        handlers.onEvent(JSON.parse(raw) as FileStatusEvent);
      } catch {
        // Ignore malformed SSE payloads.
      }
    }
  };

  try {
    while (!signal.aborted) {
      const { value, done } = await reader.read();
      if (done) break;
      buffer += decoder.decode(value, { stream: true });
      let idx: number;
      while ((idx = buffer.indexOf('\n')) !== -1) {
        const line = buffer.slice(0, idx).replace(/\r$/, '');
        buffer = buffer.slice(idx + 1);
        if (line === '') {
          flush();
        } else if (line.startsWith(':')) {
          // Keep-alive comment.
        } else if (line.startsWith('event:')) {
          eventName = line.slice(6).trim();
        } else if (line.startsWith('data:')) {
          dataLines.push(line.slice(5).trimStart());
        }
      }
    }
  } finally {
    reader.releaseLock();
  }
}

/**
 * Start a browser download from a presigned URL without opening a tab. The
 * URL carries `Content-Disposition: attachment`, so following it saves the
 * file and the current page stays put.
 */
export function saveFromUrl(url: string): void {
  const a = document.createElement('a');
  a.href = url;
  a.rel = 'noopener';
  a.style.display = 'none';
  document.body.appendChild(a);
  a.click();
  a.remove();
}

export function downloadFile(fileId: string): Promise<DownloadResponse> {
  return unwrap(client.drive.downloadFile({ path: { id: fileId } }), 'Failed to get download link');
}

export async function deleteFile(fileId: string): Promise<void> {
  const { error, response } = await client.drive.deleteFile({
    path: { id: fileId },
  });
  if (error) throw new ApiError(error, response, 'Failed to delete file');
}

export function retryIndexing(fileId: string): Promise<FileDto> {
  return withRetry(
    () => unwrap(client.drive.retryFile({ path: { id: fileId } }), 'Failed to retry indexing'),
    'Failed to retry indexing',
  );
}

/**
 * Discard every chunk + embedding and re-run the pipeline from the stored
 * object. This is how vectors get refreshed after an embedding-model change —
 * no delete/re-upload needed.
 */
export function reindexFile(fileId: string): Promise<FileDto> {
  return unwrap(client.drive.reindexFile({ path: { id: fileId } }), 'Failed to start reindexing');
}

export function searchDocuments(
  query: string,
  limit = 10,
  offset = 0,
  mode: SearchMode = 'hybrid',
  threshold = 0.5,
  scope?: { folder_id?: string | null; file_ids?: string[] | null },
): Promise<SearchResponse> {
  return unwrap(
    client.search.query({
      body: {
        query,
        limit,
        offset,
        mode,
        threshold,
        folder_id: scope?.folder_id,
        file_ids: scope?.file_ids,
      },
    }),
    'Search failed',
  );
}

/**
 * Whether a query is short enough for related-term expansion. Mirrors
 * `query_expansion::should_expand` on the server (1–3 words, ≤40 chars), so
 * the UI only waits for related results when the server will produce them.
 */
export function isExpandableQuery(query: string): boolean {
  const q = query.trim();
  const words = q.split(/\s+/).filter(Boolean).length;
  return words >= 1 && words <= 3 && q.length <= 40;
}

/**
 * Keyword hits for LLM-suggested related terms ("japan" → "Tokyo", …).
 * Runs alongside {@link searchDocuments}; hits that already contain the
 * query's own words are left to the main search.
 */
export function searchRelated(
  query: string,
  scope?: { folder_id?: string | null; file_ids?: string[] | null },
  limit = 5,
): Promise<RelatedSearchResponse> {
  return unwrap(
    client.search.related({
      body: {
        query,
        limit,
        folder_id: scope?.folder_id,
        file_ids: scope?.file_ids,
      },
    }),
    'Related search failed',
  );
}

/**
 * Original file bytes for the in-app viewers, fetched same-origin with the
 * Clerk token (no R2 CORS configuration needed).
 */
export async function fetchFileBytes(fileId: string): Promise<Blob> {
  const token = await getApiToken();
  const res = await fetch(`/api/files/${encodeURIComponent(fileId)}/bytes`, {
    headers: token ? { Authorization: `Bearer ${token}` } : {},
  });
  if (!res.ok) {
    throw new Error(
      res.status === 404 ? 'File not found' : `Could not load preview (HTTP ${res.status})`,
    );
  }
  return await res.blob();
}

/** Audio container name the transcribe endpoint expects, from a Blob MIME type. */
function audioFormat(mimeType: string): string {
  const base = mimeType.split(';')[0].trim().toLowerCase();
  if (base === 'audio/mp4' || base === 'audio/x-m4a') return 'm4a';
  if (base === 'audio/mpeg') return 'mp3';
  return base.split('/')[1] || 'webm';
}

/** Base64 of a Blob without the `data:` prefix (FileReader avoids a manual byte loop). */
function blobToBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const url = String(reader.result);
      resolve(url.slice(url.indexOf(',') + 1));
    };
    reader.onerror = () => reject(reader.error ?? new Error('Could not read the recording'));
    reader.readAsDataURL(blob);
  });
}

/** Speech-to-text for the chat box. `language` (ISO-639-1) omitted → auto-detect. */
export async function transcribeVoice(audio: Blob, language?: string): Promise<string> {
  const body = {
    audio: await blobToBase64(audio),
    format: audioFormat(audio.type),
    language: language ?? null,
  };
  const res = await unwrap(client.voice.transcribe({ body }), 'Could not transcribe the recording');
  return res.text;
}
