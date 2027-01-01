<script lang="ts">
  import { page } from '$app/state';
  import BreadcrumbNav from '$lib/components/drive/breadcrumb-nav.svelte';
  import ChatDialog from '$lib/components/drive/chat-dialog.svelte';
  import FileGrid from '$lib/components/drive/file-grid.svelte';
  import { guessMimeType } from '$lib/components/drive/file-helpers';
  import FolderGrid from '$lib/components/drive/folder-grid.svelte';
  import MoveDialog from '$lib/components/drive/move-dialog.svelte';
  import NewFolderDialog from '$lib/components/drive/new-folder-dialog.svelte';
  import PreviewDialog, { type PreviewFile } from '$lib/components/drive/preview-dialog.svelte';
  import type { ScopeFile, ScopeValue } from '$lib/components/drive/scope-picker.svelte';
  import SearchDialog from '$lib/components/drive/search-dialog.svelte';
  import UploadDialog from '$lib/components/drive/upload-dialog.svelte';
  import UploadPanel from '$lib/components/drive/upload-panel.svelte';
  import { Button } from '$lib/components/ui/button';
  import {
    completeUpload,
    createFolder,
    deleteFile,
    deleteFolder,
    downloadFile,
    getFileStatuses,
    saveFromUrl,
    getFolder,
    listFiles,
    listFolders,
    moveFile,
    moveFolder,
    presignUpload,
    putFile,
    reindexFile,
    renameFile,
    renameFolder,
    retryIndexing,
    isExpandableQuery,
    searchDocuments,
    searchRelated,
    subscribeFileEvents,
    type FileDto,
    type FolderDto,
    type SearchHit,
    type SearchMode,
  } from '$lib/drive-api';
  import { driveNav } from '$lib/drive-navigation.svelte';
  import { openPreviewTab } from '$lib/preview-link';
  import { queryClient } from '$lib/query-client';
  import { DEFAULT_THRESHOLD } from '$lib/search-thresholds';
  import { uploads, type UploadItem } from '$lib/uploads.svelte';
  import { cn } from '$lib/utils';
  import BotIcon from '@lucide/svelte/icons/bot';
  import FolderOpenIcon from '@lucide/svelte/icons/folder-open';
  import FolderPlusIcon from '@lucide/svelte/icons/folder-plus';
  import LoaderCircleIcon from '@lucide/svelte/icons/loader-circle';
  import SearchIcon from '@lucide/svelte/icons/search';
  import UploadIcon from '@lucide/svelte/icons/upload';
  import { createMutation, createQuery } from '@tanstack/svelte-query';
  import { useClerkContext } from 'svelte-clerk/client';
  import { toast } from 'svelte-sonner';

  const PAGE_SIZE = 8;
  const POLL_MAX_MS = 5 * 60_000;
  // Set via `vercel.json` (`VITE_VERCEL=true`) / Vite config on Vercel builds.
  const isVercel = import.meta.env.VITE_VERCEL === 'true';

  const clerk = useClerkContext();
  const userId = $derived(clerk.auth.userId);
  const authReady = $derived(userId !== undefined && userId !== null);

  // Dialog state
  let uploadOpen = $state(false);
  let searchOpen = $state(false);
  let chatOpen = $state(false);
  let folderOpen = $state(false);
  let moveOpen = $state(false);
  /** What the move dialog is acting on. */
  let moveTarget = $state<
    { kind: 'file'; item: FileDto } | { kind: 'folder'; item: FolderDto } | null
  >(null);

  // Search state (lives here so results survive dialog close)
  let searchInput = $state('');
  let searchMode = $state<SearchMode>('hybrid');
  let searchThreshold = $state(DEFAULT_THRESHOLD);
  let submitted = $state('');
  let effectiveMode = $state<string | null>(null);
  /** Mode the shown results actually ran in (`hybrid`, `fts`, `vector`). */
  let resultMode = $state<string | null>(null);
  let hits = $state<SearchHit[]>([]);
  let searchPage = $state(1);
  let hasNext = $state(false);
  let searched = $state(false);
  /**
   * "Related matches": keyword hits for LLM-suggested related terms, fetched
   * in parallel with the main search for short hybrid queries (page 1 only).
   */
  let relatedHits = $state<SearchHit[]>([]);
  let relatedTerms = $state<string[]>([]);
  let relatedLoading = $state(false);
  /** Bumped per search so a slow related reply for an old query is ignored. */
  let relatedToken = 0;
  let searchScope = $state<ScopeValue>({ kind: 'all' });
  let searchScopeFiles = $state<ScopeFile[]>([]);
  let chatSeed = $state<ScopeValue | null>(null);
  let chatSeedFiles = $state<ScopeFile[]>([]);
  let chatSeedFolderName = $state<string | null>(null);

  // File list filter: all at once, or focused slices.
  let filter = $state<'all' | 'indexed' | 'attention'>('all');

  let previewFile = $state<PreviewFile | null>(null);
  let previewPage = $state(1);
  let previewOpen = $state(false);
  /** Query terms to mark, and the cited passage to scroll to, for this preview. */
  let previewHighlight = $state('');
  let previewPassage = $state('');
  let liveStages = $state<Record<string, string>>({});
  let sseConnected = $state(false);
  let tabVisible = $state(
    typeof document === 'undefined' ? true : document.visibilityState === 'visible',
  );

  // Pause the persistent VPS SSE connection while the tab is hidden; on return,
  // reconnect and catch up any cross-device changes made while away.
  $effect(() => {
    if (isVercel || typeof document === 'undefined') return;
    const onVisibility = () => {
      const visible = document.visibilityState === 'visible';
      tabVisible = visible;
      if (visible && authReady) {
        invalidateDrive();
        void driveNav.refreshTrail();
      }
    };
    document.addEventListener('visibilitychange', onVisibility);
    return () => document.removeEventListener('visibilitychange', onVisibility);
  });

  const folderId = $derived(driveNav.currentFolderId);
  const folderName = $derived(
    driveNav.trail.length > 0 ? driveNav.trail[driveNav.trail.length - 1].name : 'My Drive',
  );

  // The open folder is `driveNav.currentFolderId`. Shallow `pushState` updates
  // the address bar and `page.state`, but not `page.url`, so reading `?dir`
  // from `page.url` after a click snaps the list back to the previous folder.
  // First load uses the real URL. `seedHistory` is deferred: this effect can
  // run before the client router sets `started`, and `replaceState` throws
  // until then.
  let navReady = false;
  $effect(() => {
    const fromHistory = Object.prototype.hasOwnProperty.call(page.state, 'driveDir');
    const historyDir = page.state.driveDir ?? null;
    if (!navReady) {
      navReady = true;
      const fromUrl = page.url.searchParams.get('dir');
      driveNav.adopt(fromUrl && fromUrl.trim() ? fromUrl.trim() : null);
      queueMicrotask(() => driveNav.seedHistory());
      return;
    }
    if (fromHistory) driveNav.adopt(historyDir);
  });

  $effect(() => {
    const id = driveNav.currentFolderId;
    if (authReady) void driveNav.refreshTrail();
    void id;
  });

  function invalidateDrive() {
    void queryClient.invalidateQueries({ queryKey: ['drive', 'files'] });
    void queryClient.invalidateQueries({ queryKey: ['drive', 'folders'] });
  }

  function isIngesting(status: string): boolean {
    return status === 'pending' || status === 'indexing';
  }

  const foldersQuery = createQuery(
    () => ({
      queryKey: ['drive', 'folders', folderId ?? 'root'],
      queryFn: () => listFolders(folderId),
      enabled: authReady,
      staleTime: 5_000,
    }),
    () => queryClient,
  );

  const filesQuery = createQuery(
    () => ({
      queryKey: ['drive', 'files', folderId ?? 'root'],
      queryFn: () => listFiles(folderId),
      enabled: authReady,
      staleTime: 5_000,
    }),
    () => queryClient,
  );

  const folders = $derived(foldersQuery.data ?? []);
  const allFiles = $derived(filesQuery.data ?? []);
  const ingestingKey = $derived(
    allFiles
      .filter((f) => isIngesting(f.indexing_status))
      .map((f) => f.id)
      .sort()
      .join(','),
  );

  function adaptivePollDelay(elapsedMs: number): number {
    if (elapsedMs < 10_000) return 1_000;
    if (elapsedMs < 60_000) return 3_000;
    return 5_000;
  }

  // On VPS / Docker (`!isVercel`), keep a single SSE stream open while the tab
  // is visible for both live indexing stages and cross-device sync (uploads,
  // renames, moves, deletes, folder changes) with zero polling while connected.
  $effect(() => {
    if (isVercel || !authReady || !tabVisible) {
      sseConnected = false;
      return;
    }
    const controller = new AbortController();
    let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
    let attempt = 0;

    const connect = async () => {
      try {
        await subscribeFileEvents(
          {
            onOpen: () => {
              attempt = 0;
              sseConnected = true;
            },
            onEvent: (ev) => {
              const currentFolderKey = folderId ?? 'root';
              if (ev.stage && isIngesting(ev.indexing_status)) {
                liveStages = { ...liveStages, [ev.file_id]: ev.stage };
              } else if (ev.file_id in liveStages) {
                const next = { ...liveStages };
                delete next[ev.file_id];
                liveStages = next;
              }
              queryClient.setQueryData<FileDto[]>(['drive', 'files', currentFolderKey], (prev) =>
                prev?.map((f) =>
                  f.id === ev.file_id
                    ? {
                        ...f,
                        indexing_status: ev.indexing_status,
                        indexing_error: ev.indexing_error,
                      }
                    : f,
                ),
              );
              if (!isIngesting(ev.indexing_status)) {
                void queryClient.invalidateQueries({
                  queryKey: ['drive', 'files'],
                });
              }
            },
            onDriveChanged: (scope) => {
              if (scope === 'files' || scope === 'both') {
                void queryClient.invalidateQueries({ queryKey: ['drive', 'files'] });
              }
              if (scope === 'folders' || scope === 'both') {
                void queryClient.invalidateQueries({ queryKey: ['drive', 'folders'] });
                void driveNav.refreshTrail();
              }
            },
            onResync: () => {
              invalidateDrive();
              void driveNav.refreshTrail();
            },
          },
          controller.signal,
        );
      } catch {
        // Falls back to smarter polling below while disconnected.
      }
      sseConnected = false;
      if (!controller.signal.aborted) {
        const delay = Math.min(1_000 * 2 ** attempt, 10_000);
        attempt += 1;
        reconnectTimer = setTimeout(() => void connect(), delay);
      }
    };

    void connect();

    return () => {
      controller.abort();
      if (reconnectTimer) clearTimeout(reconnectTimer);
      sseConnected = false;
    };
  });

  // On Vercel (or as a fallback whenever SSE is not connected), poll the
  // lightweight `/api/files/status` endpoint with an adaptive cadence
  // (1s for 10s → 3s → 5s) and only refetch the full list on status changes.
  $effect(() => {
    if (!authReady || !ingestingKey || (!isVercel && sseConnected)) return;
    const ids = ingestingKey.split(',');
    const currentFolderKey = folderId ?? 'root';
    const startedAt = Date.now();
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | null = null;

    const tick = async () => {
      if (cancelled || Date.now() - startedAt >= POLL_MAX_MS) return;
      try {
        const statuses = await getFileStatuses(ids);
        if (cancelled) return;
        const current =
          queryClient.getQueryData<FileDto[]>(['drive', 'files', currentFolderKey]) ?? [];
        const byId = new Map(current.map((f) => [f.id, f]));
        const changed = statuses.some((s) => {
          const prev = byId.get(s.id);
          return !prev || prev.indexing_status !== s.indexing_status;
        });
        if (changed) {
          void queryClient.invalidateQueries({
            queryKey: ['drive', 'files', currentFolderKey],
          });
        }
      } catch {
        // Keep backing off silently on transient poll errors.
      }
      if (!cancelled && Date.now() - startedAt < POLL_MAX_MS) {
        timer = setTimeout(() => void tick(), adaptivePollDelay(Date.now() - startedAt));
      }
    };

    timer = setTimeout(() => void tick(), adaptivePollDelay(0));
    return () => {
      cancelled = true;
      if (timer) clearTimeout(timer);
    };
  });
  const files = $derived(
    filter === 'indexed'
      ? allFiles.filter((f) => f.indexing_status === 'ready')
      : filter === 'attention'
        ? allFiles.filter((f) => f.indexing_status === 'failed')
        : allFiles,
  );

  // Upload pipeline: presign (folder-scoped) → direct PUT → confirm.
  // Transfer state lives in `uploads` (central store); server rows live in
  // TanStack. Panel tracks bytes only; grid badges track search readiness.
  async function runUpload(file: File, folder: string | null, existing?: UploadItem) {
    const item = existing ?? uploads.add(file.name, file.size, file, folder);
    item.source = file;
    item.folderId = folder;
    item.retryKind = 'upload';
    item.fileId = null;
    uploads.setStage(item, 'preparing', 'Getting ready…');
    try {
      const mimeType = guessMimeType(file);
      const presigned = await presignUpload({
        name: file.name,
        mime_type: mimeType,
        size: file.size,
        folder_id: folder,
      });
      uploads.setStage(item, 'uploading', 'Uploading…');
      uploads.setProgress(item, 0);
      await putFile(presigned.upload_url, mimeType, file, (p) => uploads.setProgress(item, p));
      uploads.setStage(item, 'confirming', 'Almost there…');
      const done = await completeUpload(presigned.file.id);
      uploads.setFile(item, done.id);
      uploads.setStage(item, 'done', 'Uploaded');
      uploads.scheduleDismiss(item);
      invalidateDrive();
    } catch (e) {
      uploads.setStage(item, 'error', e instanceof Error ? e.message : 'Upload failed');
      throw e;
    }
  }

  const uploadMutation = createMutation(
    () => ({
      mutationFn: (input: { file: File; folder: string | null }) =>
        runUpload(input.file, input.folder),
      onSettled: invalidateDrive,
    }),
    () => queryClient,
  );

  // Keep panel honest: once the row is visible, the transfer is done.
  // Indexing failure still promotes to an error row while on screen.
  $effect(() => {
    const rows = filesQuery.data;
    if (!rows) return;
    for (const item of uploads.items) {
      if (!item.fileId) continue;
      // Only reconcile items for the currently open folder view; other
      // folders reconcile when visited (their rows aren't loaded here).
      const row = rows.find((f) => f.id === item.fileId);
      if (!row && item.folderId !== folderId) continue;
      if (!row) continue;
      if (row.indexing_status === 'failed') {
        if (item.stage !== 'error') {
          item.retryKind = 'reindex';
          uploads.setStage(item, 'error', 'Could not be prepared for search');
        }
        continue;
      }
      if (item.stage === 'confirming' || item.stage === 'done') {
        if (item.stage !== 'done') uploads.setStage(item, 'done', 'Uploaded');
        uploads.scheduleDismiss(item);
      }
    }
  });

  async function handleItemRetry(item: UploadItem) {
    if (item.retryKind === 'reindex' && item.fileId) {
      uploads.setStage(item, 'confirming', 'Trying again…');
      try {
        await retryMutation.mutateAsync({ id: item.fileId, name: item.name });
        uploads.setStage(item, 'done', 'Queued again');
        uploads.scheduleDismiss(item);
      } catch (e) {
        uploads.setStage(
          item,
          'error',
          e instanceof Error ? e.message : 'Still stuck — try again later',
        );
      }
      return;
    }
    if (item.source) {
      try {
        await runUpload(item.source, item.folderId, item);
        invalidateDrive();
      } catch {
        // Stage + message already set on the item.
      }
    }
  }

  async function handlePick(picked: File[]) {
    const valid = picked.filter((f) => f.size > 0);
    if (valid.length === 0) {
      toast.warning('Nothing to upload', { description: 'Empty files are skipped.' });
      return;
    }
    if (picked.length !== valid.length) toast.warning('Some empty files were skipped');
    const target = folderId;
    const results = await Promise.allSettled(
      valid.map((f) => uploadMutation.mutateAsync({ file: f, folder: target })),
    );
    const ok = results.filter((r) => r.status === 'fulfilled').length;
    if (ok === valid.length) {
      toast.success(valid.length === 1 ? 'Uploaded' : `${ok} files uploaded`);
    } else if (ok > 0) {
      toast.warning(`${ok} of ${valid.length} uploaded — see the panel for details`);
    }
  }

  const createFolderMutation = createMutation(
    () => ({
      mutationFn: (name: string) => createFolder(name, folderId),
      onSuccess: (folder: FolderDto) => {
        toast.success(`Folder “${folder.name}” created`);
        folderOpen = false;
        invalidateDrive();
      },
      onError: (e: Error) => toast.error('Could not create folder', { description: e.message }),
    }),
    () => queryClient,
  );

  const renameFileMutation = createMutation(
    () => ({
      mutationFn: (input: { file: FileDto; name: string }) => renameFile(input.file.id, input.name),
      onSuccess: () => {
        toast.success('File renamed');
        invalidateDrive();
      },
      onError: (e: Error) => toast.error('Rename failed', { description: e.message }),
    }),
    () => queryClient,
  );

  const renameFolderMutation = createMutation(
    () => ({
      mutationFn: (input: { folder: FolderDto; name: string }) =>
        renameFolder(input.folder.id, input.name),
      onSuccess: () => {
        toast.success('Folder renamed');
        invalidateDrive();
        void driveNav.refreshTrail();
      },
      onError: (e: Error) => toast.error('Rename failed', { description: e.message }),
    }),
    () => queryClient,
  );

  const deleteFolderMutation = createMutation(
    () => ({
      mutationFn: (folder: FolderDto) => deleteFolder(folder.id),
      onSuccess: (_: void, folder: FolderDto) => {
        toast.success(`Deleted “${folder.name}”`);
        invalidateDrive();
      },
      onError: (e: Error) => toast.error('Delete failed', { description: e.message }),
    }),
    () => queryClient,
  );

  const moveFileMutation = createMutation(
    () => ({
      mutationFn: (input: { file: FileDto; folderId: string | null }) =>
        moveFile(input.file.id, input.folderId),
      onSuccess: (_, input) => {
        moveOpen = false;
        moveTarget = null;
        toast.success(`Moved “${input.file.name}”`);
        invalidateDrive();
      },
      onError: (e: Error) => toast.error('Move failed', { description: e.message }),
    }),
    () => queryClient,
  );

  const moveFolderMutation = createMutation(
    () => ({
      mutationFn: (input: { folder: FolderDto; parentId: string | null }) =>
        moveFolder(input.folder.id, input.parentId),
      onSuccess: (_, input) => {
        moveOpen = false;
        moveTarget = null;
        toast.success(`Moved “${input.folder.name}”`);
        invalidateDrive();
        // The breadcrumb can show this folder, so its ancestors may change.
        void driveNav.refreshTrail();
      },
      onError: (e: Error) => toast.error('Move failed', { description: e.message }),
    }),
    () => queryClient,
  );

  const moveBusy = $derived(moveFileMutation.isPending || moveFolderMutation.isPending);
  /** Where the item lives now: a file's `folderId`, a folder's `parentId`. */
  const moveCurrentFolderId = $derived(
    moveTarget?.kind === 'file'
      ? moveTarget.item.folder_id
      : moveTarget?.kind === 'folder'
        ? moveTarget.item.parent_id
        : null,
  );

  function submitMove(folderId: string | null) {
    if (moveTarget?.kind === 'file') {
      moveFileMutation.mutate({ file: moveTarget.item, folderId });
    } else if (moveTarget?.kind === 'folder') {
      moveFolderMutation.mutate({ folder: moveTarget.item, parentId: folderId });
    }
  }

  const deleteMutation = createMutation(
    () => ({
      mutationFn: (file: FileDto) => deleteFile(file.id),
      onSuccess: (_, file) => {
        toast.success(`Deleted “${file.name}”`);
        invalidateDrive();
      },
      onError: (e: Error) => toast.error('Delete failed', { description: e.message }),
    }),
    () => queryClient,
  );

  const retryMutation = createMutation(
    () => ({
      mutationFn: (target: { id: string; name: string }) => retryIndexing(target.id),
      onSuccess: (_, target) => {
        toast.success(`Preparing “${target.name}” for search again`);
        invalidateDrive();
      },
      onError: (e: Error) => toast.error('Could not retry', { description: e.message }),
    }),
    () => queryClient,
  );

  const reindexMutation = createMutation(
    () => ({
      mutationFn: (file: FileDto) => reindexFile(file.id),
      onSuccess: (_, file) => {
        toast.success(`Reindexing “${file.name}”`, {
          description: 'Chunks and embeddings are being rebuilt.',
        });
        invalidateDrive();
      },
      onError: (e: Error) => toast.error('Reindex failed', { description: e.message }),
    }),
    () => queryClient,
  );

  const downloadMutation = createMutation(
    () => ({
      mutationFn: async (file: FileDto) => (await downloadFile(file.id)).download_url,
      onSuccess: (url) => saveFromUrl(url),
      onError: (e: Error) => toast.error('Download failed', { description: e.message }),
    }),
    () => queryClient,
  );

  const busyId = $derived(
    deleteMutation.variables?.id ??
      retryMutation.variables?.id ??
      downloadMutation.variables?.id ??
      renameFolderMutation.variables?.folder.id ??
      renameFileMutation.variables?.file.id ??
      deleteFolderMutation.variables?.id ??
      moveFileMutation.variables?.file.id ??
      moveFolderMutation.variables?.folder.id ??
      reindexMutation.variables?.id ??
      null,
  );

  // Search (in dialog): one extra hit tells us a next page exists.
  const searchMutation = createMutation(
    () => ({
      mutationFn: (vars: {
        query: string;
        mode: SearchMode;
        threshold: number;
        page: number;
        scope: ScopeValue;
      }) =>
        searchDocuments(
          vars.query,
          PAGE_SIZE + 1,
          (vars.page - 1) * PAGE_SIZE,
          vars.mode,
          vars.threshold,
          scopeBody(vars.scope),
        ),
      onSuccess: (res, vars) => {
        submitted = res.query;
        resultMode = res.mode;
        effectiveMode =
          res.mode === 'vector'
            ? 'Semantic search'
            : res.mode === 'fts'
              ? res.embedding_model
                ? 'Keyword results (Semantic unavailable)'
                : vars.mode === 'hybrid'
                  ? 'Keyword results (AI search is used up or unavailable right now)'
                  : 'Keyword results'
              : 'Hybrid results';
        hasNext = res.results.length > PAGE_SIZE;
        hits = res.results.slice(0, PAGE_SIZE);
        searchPage = vars.page;
        searched = true;
      },
      onError: (e: Error) => toast.error('Search failed', { description: e.message }),
    }),
    () => queryClient,
  );

  const searching = $derived(searchMutation.isPending);

  function activeSearchScope(): ScopeValue {
    if (searchScope.kind === 'folder') {
      return folderId ? { kind: 'folder', folder_id: folderId } : { kind: 'all' };
    }
    if (searchScope.kind === 'files' && searchScope.file_ids.length === 0) {
      return { kind: 'all' };
    }
    return searchScope;
  }

  function scopeBody(scope: ScopeValue): { folder_id?: string; file_ids?: string[] } {
    return scope.kind === 'folder'
      ? { folder_id: scope.folder_id }
      : scope.kind === 'files'
        ? { file_ids: scope.file_ids }
        : {};
  }

  /** Second wave: related-term hits, shown below the main results when ready. */
  function runRelated(q: string, scope: ScopeValue) {
    const token = ++relatedToken;
    relatedHits = [];
    relatedTerms = [];
    relatedLoading = searchMode === 'hybrid' && isExpandableQuery(q);
    if (!relatedLoading) return;
    searchRelated(q, scopeBody(scope))
      .then((res) => {
        if (token !== relatedToken) return;
        relatedHits = res.results;
        relatedTerms = res.terms;
      })
      .catch(() => {
        // Related matches are a bonus; the main search already answered.
      })
      .finally(() => {
        if (token === relatedToken) relatedLoading = false;
      });
  }

  function runSearch() {
    const q = searchInput.trim();
    if (!q || searching) return;
    const scope = activeSearchScope();
    runRelated(q, scope);
    searchMutation.mutate({
      query: q,
      mode: searchMode,
      threshold: searchThreshold,
      page: 1,
      scope,
    });
  }

  function goToPage(page: number) {
    if (!submitted || searching) return;
    searchMutation.mutate({
      query: submitted,
      mode: searchMode,
      threshold: searchThreshold,
      page,
      scope: activeSearchScope(),
    });
  }

  function clearSearch() {
    relatedToken++;
    relatedHits = [];
    relatedTerms = [];
    relatedLoading = false;
    searchInput = '';
    submitted = '';
    effectiveMode = null;
    resultMode = null;
    hits = [];
    searchPage = 1;
    hasNext = false;
    searched = false;
  }

  function askAboutFile(file: { id: string; name: string }) {
    chatSeed = { kind: 'files', file_ids: [file.id] };
    chatSeedFiles = [{ id: file.id, name: file.name }];
    chatSeedFolderName = null;
    chatOpen = true;
  }

  function askAboutFolder(folder: { id: string; name: string }) {
    chatSeed = { kind: 'folder', folder_id: folder.id };
    chatSeedFiles = [];
    chatSeedFolderName = folder.name;
    chatOpen = true;
  }

  function openPreview(
    file: Pick<FileDto, 'id' | 'name' | 'mime_type'>,
    page = 1,
    focus: { highlight?: string; passage?: string } = {},
  ) {
    previewFile = { id: file.id, name: file.name, mime_type: file.mime_type };
    previewPage = page;
    previewHighlight = focus.highlight ?? '';
    previewPassage = focus.passage ?? '';
    previewOpen = true;
  }

  /** Chat citations open in their own tab, at the cited page and passage. */
  function openCitedFile(ref: { id: string; name: string; page?: number; passage?: string }) {
    openPreviewTab({ id: ref.id, page: ref.page, passage: ref.passage });
  }

  async function openFolder(folder: FolderDto) {
    // Validate before navigating so a stale row never blanks the view.
    try {
      await getFolder(folder.id);
    } catch {
      toast.error('Folder not found');
      invalidateDrive();
      return;
    }
    driveNav.openFolder(folder.id);
    filter = 'all';
  }
</script>

<svelte:head><title>My Drive – Koshadrive</title></svelte:head>

{#if !authReady}
  <div class="flex min-h-[60dvh] items-center justify-center" role="status">
    <span class="grid size-14 place-items-center rounded-2xl bg-muted text-muted-foreground">
      <LoaderCircleIcon class="size-7 animate-spin motion-reduce:animate-none" aria-hidden="true" />
    </span>
    <span class="sr-only">Loading</span>
  </div>
{:else}
  <div class="flex flex-col gap-5">
    <!-- Top bar: breadcrumb navigator + primary actions -->
    <div class="flex flex-col gap-3 sm:flex-row sm:items-center sm:gap-2">
      <div class="min-w-0 sm:flex-1">
        <BreadcrumbNav pending={foldersQuery.isPending || filesQuery.isPending} />
      </div>
      <!-- 2x2 grid on phones so the four actions never push the page wider than the screen. -->
      <div class="grid grid-cols-2 gap-2 sm:flex sm:shrink-0 sm:items-center sm:gap-1.5">
        <Button
          variant="default"
          size="sm"
          class="h-9 gap-1.5 sm:h-7"
          onclick={() => (chatOpen = true)}
          aria-label="Ask your files"
        >
          <BotIcon class="size-4" aria-hidden="true" /> Ask your files
        </Button>
        <Button
          variant="outline"
          size="sm"
          class="h-9 gap-1.5 sm:h-7"
          onclick={() => (searchOpen = true)}
          aria-label="Search documents"
        >
          <SearchIcon class="size-4" aria-hidden="true" /> Search
        </Button>
        <Button
          variant="ghost"
          size="sm"
          class="h-9 gap-1.5 sm:h-7"
          onclick={() => (folderOpen = true)}
          aria-label="New folder"
        >
          <FolderPlusIcon class="size-4" aria-hidden="true" /> New folder
        </Button>
        <Button
          size="sm"
          class="h-9 gap-1.5 sm:h-7"
          onclick={() => (uploadOpen = true)}
          aria-label="Upload files"
        >
          <UploadIcon class="size-4" aria-hidden="true" /> Upload
        </Button>
      </div>
    </div>

    <!-- Folders -->
    {#if folders.length > 0 || foldersQuery.isPending}
      <section aria-label="Folders" class="flex flex-col gap-2">
        <h2 class="text-xs font-semibold tracking-wide text-muted-foreground uppercase">
          Folders{#if folders.length}
            · {folders.length}{/if}
        </h2>
        <FolderGrid
          {folders}
          loading={foldersQuery.isPending}
          {busyId}
          onOpen={(f) => void openFolder(f)}
          onRename={(f, name) => renameFolderMutation.mutate({ folder: f, name })}
          onDelete={(f) => deleteFolderMutation.mutate(f)}
          onAsk={askAboutFolder}
          onMove={(f) => {
            moveTarget = { kind: 'folder', item: f };
            moveOpen = true;
          }}
        />
      </section>
    {/if}

    <!-- Files -->
    <section aria-label="Files" class="flex flex-col gap-2">
      <div class="flex flex-wrap items-center gap-2">
        <h2 class="text-xs font-semibold tracking-wide text-muted-foreground uppercase">
          Files{#if allFiles.length}
            · {allFiles.length}{/if}
        </h2>
        {#if allFiles.length > 0}
          <div
            role="group"
            aria-label="File filter"
            class="ml-auto flex items-center gap-1 rounded-xl border bg-muted/30 p-1"
          >
            {#each [{ v: 'all', label: 'All' }, { v: 'indexed', label: 'Indexed' }, { v: 'attention', label: 'Needs attention' }] as opt (opt.v)}
              <button
                type="button"
                aria-pressed={filter === opt.v}
                onclick={() => (filter = opt.v as typeof filter)}
                class={cn(
                  'cursor-pointer rounded-lg px-2 py-1 text-xs font-medium transition-all duration-150',
                  filter === opt.v
                    ? 'bg-background text-foreground shadow-sm'
                    : 'text-muted-foreground hover:text-foreground',
                )}
              >
                {opt.label}
              </button>
            {/each}
          </div>
        {/if}
      </div>

      {#if filesQuery.isPending && allFiles.length === 0 && !foldersQuery.isPending && folders.length === 0}
        <FileGrid
          files={[]}
          loading={true}
          {busyId}
          onPreview={(f) => openPreview(f)}
          onDownload={(f) => downloadMutation.mutate(f)}
          onRetry={(f) => retryMutation.mutate({ id: f.id, name: f.name })}
          onDelete={(f) => deleteMutation.mutate(f)}
          onAsk={askAboutFile}
          onMove={(f) => {
            moveTarget = { kind: 'file', item: f };
            moveOpen = true;
          }}
          onReindex={(f) => reindexMutation.mutate(f)}
        />
      {:else if allFiles.length === 0 && folders.length === 0 && !foldersQuery.isPending}
        <div
          class="flex flex-col items-center gap-2 rounded-2xl border border-dashed px-6 py-12 text-center"
        >
          <span class="grid size-12 place-items-center rounded-2xl bg-primary/10 text-primary">
            <FolderOpenIcon class="size-6" aria-hidden="true" />
          </span>
          <p class="font-semibold">This folder is empty</p>
          <p class="max-w-sm text-sm text-muted-foreground">
            Upload files or create a subfolder — documents become searchable automatically.
          </p>
          <div class="mt-1 flex gap-2">
            <Button size="sm" class="gap-1.5" onclick={() => (uploadOpen = true)}>
              <UploadIcon class="size-4" aria-hidden="true" /> Upload files
            </Button>
            <Button size="sm" variant="outline" onclick={() => (folderOpen = true)}>
              New folder
            </Button>
          </div>
        </div>
      {:else}
        <FileGrid
          {files}
          loading={filesQuery.isPending}
          {busyId}
          {liveStages}
          onPreview={(f) => openPreview(f)}
          onDownload={(f) => downloadMutation.mutate(f)}
          onRetry={(f) => retryMutation.mutate({ id: f.id, name: f.name })}
          onDelete={(f) => deleteMutation.mutate(f)}
          onAsk={askAboutFile}
          onMove={(f) => {
            moveTarget = { kind: 'file', item: f };
            moveOpen = true;
          }}
          onReindex={(f) => reindexMutation.mutate(f)}
          onRename={(f, name) => renameFileMutation.mutate({ file: f, name })}
        />
        {#if filter !== 'all' && files.length === 0}
          <p class="text-sm text-muted-foreground">
            Nothing in this view — <button
              type="button"
              class="cursor-pointer font-medium text-primary underline-offset-4 hover:underline"
              onclick={() => (filter = 'all')}>show everything</button
            >.
          </p>
        {/if}
      {/if}
      {#if filesQuery.isError}
        <div class="flex flex-wrap items-center gap-2 text-sm" role="alert">
          <p class="text-destructive">Couldn't load your files.</p>
          <button
            type="button"
            class="cursor-pointer rounded-lg border px-3 py-1.5 text-xs font-semibold transition-colors hover:bg-muted"
            onclick={() => void filesQuery.refetch()}
          >
            Try again
          </button>
        </div>
      {/if}
    </section>
  </div>
{/if}

<UploadDialog bind:open={uploadOpen} {folderName} onPick={(picked) => void handlePick(picked)} />

<SearchDialog
  bind:open={searchOpen}
  bind:query={searchInput}
  bind:mode={searchMode}
  bind:threshold={searchThreshold}
  {hits}
  {relatedHits}
  {relatedTerms}
  {relatedLoading}
  {searching}
  {searched}
  {submitted}
  page={searchPage}
  pageSize={PAGE_SIZE}
  {hasNext}
  {effectiveMode}
  {resultMode}
  scope={searchScope}
  scopeFiles={searchScopeFiles}
  currentFolder={folderId ? { id: folderId, name: folderName } : null}
  onScope={(next, files) => {
    searchScope = next;
    searchScopeFiles = files;
  }}
  onSearch={runSearch}
  onPage={goToPage}
  onOpen={(file, page, passage, highlight) => {
    // A new tab keeps the results right where they are. Related hits
    // highlight the term that matched ("Tokyo"), not the query ("japan").
    openPreviewTab({ id: file.id, page, highlight: highlight ?? submitted, passage });
  }}
  onClear={clearSearch}
/>

<ChatDialog
  bind:open={chatOpen}
  seed={chatSeed}
  seedFiles={chatSeedFiles}
  seedFolderName={chatSeedFolderName}
  currentFolder={folderId ? { id: folderId, name: folderName } : null}
  onSeedApplied={() => {
    chatSeed = null;
    chatSeedFiles = [];
    chatSeedFolderName = null;
  }}
  onOpenFile={openCitedFile}
/>

<NewFolderDialog
  bind:open={folderOpen}
  busy={createFolderMutation.isPending}
  onCreate={(name) => createFolderMutation.mutate(name)}
/>

<MoveDialog
  bind:open={moveOpen}
  busy={moveBusy}
  target={moveTarget}
  currentFolderId={moveCurrentFolderId}
  onMove={(destination) => submitMove(destination)}
/>

<UploadPanel onRetry={(item) => void handleItemRetry(item)} />

<PreviewDialog
  file={previewFile}
  page={previewPage}
  highlight={previewHighlight}
  passage={previewPassage}
  bind:open={previewOpen}
/>
