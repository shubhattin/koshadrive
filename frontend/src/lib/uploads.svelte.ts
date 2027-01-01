/**
 * Upload queue store: single source of truth for the floating upload panel
 * and the upload dialog. Stage wording is user-facing ("Making
 * searchable…", never "indexing"). TanStack Query owns server state (file
 * rows); this store owns transfer state (bytes in flight) only.
 */

export type UploadStage = 'preparing' | 'uploading' | 'confirming' | 'done' | 'error';

export type UploadItem = {
  id: string;
  name: string;
  size: number;
  stage: UploadStage;
  note: string;
  /** 0–100 while bytes are moving, null otherwise. */
  progress: number | null;
  /** Backend file id once `complete` succeeds; used to mirror row status. */
  fileId: string | null;
  /** Destination folder (null = root) at pick time. */
  folderId: string | null;
  /** Original bytes for re-running a failed upload. */
  source: File | null;
  /** `upload` re-PUTs bytes; `reindex` re-queues server-side preparation. */
  retryKind: 'upload' | 'reindex';
};

class UploadStore {
  items = $state<UploadItem[]>([]);
  collapsed = $state(false);
  private timers = new Map<string, ReturnType<typeof setTimeout>>();

  get activeCount(): number {
    return this.items.filter((i) => i.stage !== 'done' && i.stage !== 'error').length;
  }

  get finishedCount(): number {
    return this.items.filter((i) => i.stage === 'done' || i.stage === 'error').length;
  }

  get hasItems(): boolean {
    return this.items.length > 0;
  }

  /** Weighted overall progress across active uploads (0–100) for headers. */
  get overallProgress(): number | null {
    const active = this.items.filter((i) => i.stage === 'uploading' && i.progress !== null);
    if (active.length === 0) return null;
    const total = active.reduce((n, i) => n + i.size, 0);
    if (total <= 0) return null;
    const done = active.reduce((n, i) => n + i.size * ((i.progress ?? 0) / 100), 0);
    return Math.round((done / total) * 100);
  }

  add(name: string, size: number, source: File | null, folderId: string | null = null): UploadItem {
    const item: UploadItem = {
      id: `${Date.now()}-${Math.random().toString(36).slice(2)}`,
      name,
      size,
      stage: 'preparing',
      note: 'Getting ready…',
      progress: null,
      fileId: null,
      folderId,
      source,
      retryKind: 'upload',
    };
    this.items = [item, ...this.items];
    this.collapsed = false;
    return item;
  }

  setStage(item: UploadItem, stage: UploadStage, note: string) {
    // Cancel auto-dismiss whenever we leave a calm "done" state — including
    // when indexing fails and the row flips to error (otherwise the timer
    // from a prior success can wipe the error before the user sees it).
    if (stage !== 'done') this.cancelDismiss(item.id);
    item.stage = stage;
    item.note = note;
    if (stage !== 'uploading') item.progress = null;
  }

  setProgress(item: UploadItem, pct: number) {
    item.progress = Math.min(Math.max(Math.round(pct), 0), 100);
  }

  setFile(item: UploadItem, fileId: string) {
    item.fileId = fileId;
  }

  dismiss(id: string) {
    this.cancelDismiss(id);
    this.items = this.items.filter((i) => i.id !== id);
  }

  clearFinished() {
    for (const item of this.items) {
      if (item.stage === 'done' || item.stage === 'error') this.cancelDismiss(item.id);
    }
    this.items = this.items.filter((i) => i.stage !== 'done' && i.stage !== 'error');
  }

  scheduleDismiss(item: UploadItem, ms = 2500) {
    if (this.timers.has(item.id)) return;
    this.timers.set(
      item.id,
      setTimeout(() => this.dismiss(item.id), ms),
    );
  }

  private cancelDismiss(id: string) {
    const timer = this.timers.get(id);
    if (timer) clearTimeout(timer);
    this.timers.delete(id);
  }
}

export const uploads = new UploadStore();
