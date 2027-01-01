/**
 * Central Drive navigation store.
 * - `currentFolderId` is the open folder (null = root).
 * - Folder changes go through SvelteKit `pushState`, so the browser back and
 *   forward buttons (and Alt+Arrow) walk the folder trail. The URL stays
 *   `?dir=` and a refresh restores the folder. Load functions do not re-run.
 * - `trail` is the breadcrumb path (root → … → current), resolved lazily.
 */
import { pushState, replaceState } from '$app/navigation';
import { resolve } from '$app/paths';
import { getFolder, type FolderDto } from '$lib/drive-api';

class DriveNavigation {
  currentFolderId = $state<string | null>(null);
  trail = $state<FolderDto[]>([]);

  /**
   * Apply a folder the history entry already points at (back/forward, or the
   * first load). Does not write the URL.
   */
  adopt(id: string | null) {
    if (this.currentFolderId === id) return;
    this.currentFolderId = id;
  }

  /** Open a folder and push a history entry. */
  openFolder(id: string | null) {
    if (this.currentFolderId === id) return;
    this.currentFolderId = id;
    this.writeUrl('push');
  }

  goRoot() {
    this.openFolder(null);
  }

  /** Drop a stale `?dir=` without adding another history entry. */
  replaceFolder(id: string | null) {
    this.currentFolderId = id;
    this.writeUrl('replace');
  }

  /** Record the current folder on the existing history entry (first load). */
  seedHistory() {
    this.writeUrl('replace');
  }

  private writeUrl(mode: 'push' | 'replace', retry = true) {
    if (typeof window === 'undefined') return;
    // `page.url` stays stale across shallow pushState, so build from the
    // address bar. The visible `?dir=` is not what the file list reads.
    const url = new URL(window.location.href);
    if (this.currentFolderId) url.searchParams.set('dir', this.currentFolderId);
    else url.searchParams.delete('dir');
    const state = { driveDir: this.currentFolderId };
    const go = mode === 'push' ? pushState : replaceState;
    const href = url.search
      ? resolve(`/drive?${url.search.slice(1)}${url.hash}`)
      : url.hash
        ? resolve(`/drive#${url.hash.slice(1)}`)
        : resolve('/drive');
    try {
      go(href, state);
    } catch (error) {
      // The first effect can run before SvelteKit marks the router started.
      if (
        retry &&
        error instanceof Error &&
        error.message.includes('before router is initialized')
      ) {
        queueMicrotask(() => this.writeUrl(mode, false));
        return;
      }
      throw error;
    }
  }

  /** Resolve breadcrumb ancestors for the current folder. */
  async refreshTrail(): Promise<void> {
    const id = this.currentFolderId;
    if (!id) {
      this.trail = [];
      return;
    }
    const chain: FolderDto[] = [];
    let cursor: string | null = id;
    // Walk parents up (depth is small; guard against cycles).
    for (let i = 0; i < 25 && cursor; i++) {
      try {
        const folder = await getFolder(cursor);
        chain.unshift(folder);
        cursor = folder.parent_id ?? null;
      } catch {
        // Stale ?dir= (deleted folder): fall back to root.
        this.trail = [];
        this.replaceFolder(null);
        return;
      }
    }
    // Only apply if the user hasn't navigated elsewhere meanwhile.
    if (this.currentFolderId === id) this.trail = chain;
  }
}

export const driveNav = new DriveNavigation();
