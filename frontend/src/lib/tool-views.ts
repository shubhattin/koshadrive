/**
 * Structured views over the plain-text tool output the Rust agent returns.
 *
 * The model has to read text, so `src/routes/chat.rs` emits a compact,
 * line-oriented format for every tool (`[S1] file "x" file_id=… (match 87%):`,
 * `[chunk 4 chunk_id=9 p. 2]`, `- "x" file_id=… chunks=12`, …). Dumping that
 * text as markdown is what made the expanded rows ugly, so each tool gets a
 * parser here and the UI renders chips, hit cards, and chunk blocks instead.
 *
 * Every parser degrades to `{ kind: 'text' }` rather than throwing: the format
 * is ours, but an unexpected line must never blank out the transcript.
 */

export type ToolState = 'input-streaming' | 'input-available' | 'output-available' | 'output-error';

export interface ToolBlock {
  key: string;
  name: string;
  state: ToolState;
  input: unknown;
  output: string | null;
  errorText: string | null;
  /** Server-measured run time, once the turn is saved. */
  durationMs?: number | null;
  /** Figures a `python` call rendered. */
  images?: ToolImage[];
}

/** A figure from a Python run (presigned R2 link or `data:` URL). */
export interface ToolImage {
  id: string;
  url: string;
  mediaType: string;
}

/** The step that runs Python in this browser. */
export const PYTHON_TOOL = 'python';

export type ToolIcon = 'search' | 'web' | 'file' | 'nearby' | 'folder' | 'sparkles' | 'code';

const LABELS: Record<string, string> = {
  search_documents: 'Searched documents',
  web_search: 'Searched the web',
  find_files: 'Found files',
  read_document: 'Read document',
  read_around: 'Read nearby text',
  list_folder: 'Listed folder',
  python: 'Ran Python',
};

const ICONS: Record<string, ToolIcon> = {
  search_documents: 'search',
  web_search: 'web',
  find_files: 'file',
  read_document: 'file',
  read_around: 'nearby',
  list_folder: 'folder',
  python: 'code',
};

const RUNNING: Record<string, string> = {
  search_documents: 'Searching documents',
  web_search: 'Searching the web',
  find_files: 'Finding files',
  read_document: 'Reading document',
  read_around: 'Reading nearby text',
  list_folder: 'Listing folder',
  python: 'Running Python',
};

const FAILED: Record<string, string> = {
  search_documents: 'Document search failed',
  web_search: 'Web search failed',
  find_files: 'File lookup failed',
  read_document: 'Could not read document',
  read_around: 'Could not read nearby text',
  list_folder: 'Could not list folder',
  python: 'Python run failed',
};

/** Past-tense step label, e.g. `search_documents` → `Searched documents`. */
export function toolLabel(name: string): string {
  return LABELS[name] ?? name.replace(/_/g, ' ');
}

/** Step title for the current state: running, done, or failed. */
export function toolTitle(name: string, state: ToolState): string {
  if (state === 'output-error') return FAILED[name] ?? `${toolLabel(name)} failed`;
  if (isToolRunning(state)) return RUNNING[name] ?? toolLabel(name);
  return toolLabel(name);
}

/** "1.2 s" / "340 ms". */
export function formatDuration(ms: number | null | undefined): string | null {
  if (ms == null || !Number.isFinite(ms)) return null;
  return ms < 1000 ? `${Math.round(ms)} ms` : `${(ms / 1000).toFixed(ms < 10_000 ? 1 : 0)} s`;
}

/** Result count for the collapsed row, e.g. "5 passages" / "3 sources". */
export function toolResultCount(view: ToolView): string | null {
  const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
  switch (view.kind) {
    case 'hits':
      return view.empty ? 'no matches' : plural(view.hits.length, 'passage');
    case 'web':
      return view.sources.length ? plural(view.sources.length, 'source') : null;
    case 'chunks':
      return view.blocks.length ? plural(view.blocks.length, 'chunk') : 'no text';
    case 'entries':
      return plural(view.entries.length, 'item');
    default:
      return null;
  }
}

export function toolIcon(name: string): ToolIcon {
  return ICONS[name] ?? 'sparkles';
}

/** ChainOfThoughtStep status. */
export type StepStatus = 'complete' | 'active' | 'pending';

export function toolStatus(state: ToolState): StepStatus {
  if (state === 'output-available') return 'complete';
  if (state === 'output-error') return 'complete';
  if (state === 'input-available') return 'active';
  return 'pending';
}

/** True while the tool is still executing (drives the spinner + open state). */
export function isToolRunning(state: ToolState): boolean {
  return state === 'input-available' || state === 'input-streaming';
}

function record(input: unknown): Record<string, unknown> {
  return input && typeof input === 'object' && !Array.isArray(input)
    ? (input as Record<string, unknown>)
    : {};
}

/** Code a `python` step ran (may be partial while it streams). */
export function pythonCode(input: unknown): string {
  const code = record(input).code;
  return typeof code === 'string' ? code : '';
}

/**
 * First line that says what the code does: a leading comment, else the
 * first statement that is not an import.
 */
function pythonSummary(code: string): string {
  const lines = code
    .split('\n')
    .map((l) => l.trim())
    .filter(Boolean);
  const comment = lines.find((l) => l.startsWith('#'));
  if (comment && lines.indexOf(comment) < 3) return comment.replace(/^#+\s*/, '');
  return lines.find((l) => !/^(import|from)\s/.test(l)) ?? lines[0] ?? '';
}

/** One-line hint beside the step label: the query, or the target + position. */
export function toolDetail(input: unknown, name?: string): string {
  const r = record(input);
  if (name === PYTHON_TOOL) return pythonSummary(pythonCode(input));
  const query = r.query ?? r.summary;
  if (typeof query === 'string' && query.trim()) return query.trim();

  const bits: string[] = [];
  const text = (key: string): string | null =>
    typeof r[key] === 'string' && (r[key] as string) !== '' ? (r[key] as string) : null;
  const num = (key: string): string | null =>
    typeof r[key] === 'number' || (typeof r[key] === 'string' && r[key] !== '')
      ? String(r[key])
      : null;

  const file = text('file_id');
  if (file) bits.push(file);
  const page = num('page');
  if (page) bits.push(`p. ${page}`);
  const chunk = num('chunk_id');
  if (chunk) bits.push(`chunk ${chunk}`);
  const radius = num('radius');
  if (radius) bits.push(`±${radius}`);
  const offset = num('offset');
  if (offset) bits.push(`offset ${offset}`);
  const folder = text('folder_id');
  if (folder) bits.push(folder);
  return bits.join(' · ');
}

export interface SearchHit {
  marker: string;
  title: string;
  fileId: string;
  chunkId: string;
  pages: string | null;
  score: string | null;
  snippet: string;
}

export interface WebSource {
  marker: string;
  title: string;
  url: string;
  host: string;
}

export interface ChunkBlock {
  label: string;
  meta: string | null;
  text: string;
}

export interface FileEntry {
  name: string;
  fileId: string;
  /** A file (openable), not a folder. */
  isFile: boolean;
  folder: string | null;
  status: string | null;
  chunks: number | null;
}

export type ToolView =
  | { kind: 'error'; text: string }
  | { kind: 'pending' }
  | { kind: 'hits'; hits: SearchHit[]; empty: boolean }
  | { kind: 'web'; answer: string; sources: WebSource[] }
  | {
      kind: 'chunks';
      title: string;
      fileId: string;
      meta: string | null;
      blocks: ChunkBlock[];
      more: string | null;
    }
  | { kind: 'entries'; heading: string; entries: FileEntry[] }
  | { kind: 'text'; text: string };

/** `[S1] file "Quarterly.pdf" file_id=abc chunk_id=4 p. 2 (match 87%):` */
const HIT_RE =
  /^\[(S\d+)\]\s+file\s+"(.*)"\s+file_id=(\S+)\s+chunk_id=(\d+)(?:\s+(pp?\.\s.*?))?(?:\s+\(match\s+([^)]*)\))?:$/;

function parseHits(text: string): ToolView | null {
  const lines = text.split('\n');
  const hits: SearchHit[] = [];
  let current: SearchHit | null = null;
  for (const line of lines) {
    const match = HIT_RE.exec(line.trim());
    if (match) {
      current = {
        marker: match[1],
        title: match[2],
        fileId: match[3],
        chunkId: match[4],
        pages: match[5]?.trim() ?? null,
        score: match[6]?.trim() ?? null,
        snippet: '',
      };
      hits.push(current);
      continue;
    }
    const body = line.trim();
    if (!body || !current) continue;
    current.snippet = current.snippet ? `${current.snippet} ${body}` : body;
  }
  if (hits.length === 0) return null;
  return { kind: 'hits', hits, empty: false };
}

/** `answer…\n\nSources:\n[W1] Title — https://example.com/x` */
function parseWeb(text: string): ToolView {
  const marker = '\n\nSources:\n';
  const at = text.indexOf(marker);
  const answer = (at === -1 ? text : text.slice(0, at)).trim();
  const sources: WebSource[] = [];
  if (at !== -1) {
    for (const line of text.slice(at + marker.length).split('\n')) {
      const match = /^\[(W\d+)\]\s+(.*?)\s+—\s+(https?:\/\/\S+)$/.exec(line.trim());
      if (!match) continue;
      sources.push({
        marker: match[1],
        title: match[2] || match[3],
        url: match[3],
        host: hostOf(match[3]),
      });
    }
  }
  return { kind: 'web', answer, sources };
}

function hostOf(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./, '');
  } catch {
    return url;
  }
}

/** `file "x.pdf" file_id=abc status=ready\n\n[chunk 4 chunk_id=9 p. 2]\ntext` */
const CHUNK_RE = /^\[chunk\s+(\d+)(?:\s+chunk_id=(\d+))?(?:\s+([^\]]+))?\]$/;
const MORE_RE = /^(More (?:may )?remains?\..*)$/;

function parseChunks(text: string): ToolView | null {
  const lines = text.split('\n');
  const first = lines[0]?.trim() ?? '';
  const header = /^file\s+"(.*)"\s+file_id=(\S+)\s+status=(\S+)$/.exec(first);
  if (!header) return null;

  const blocks: ChunkBlock[] = [];
  let current: ChunkBlock | null = null;
  let more: string | null = null;
  for (const raw of lines.slice(1)) {
    const line = raw.trim();
    if (!line) continue;
    const moreMatch = MORE_RE.exec(line);
    if (moreMatch) {
      more = moreMatch[1];
      continue;
    }
    const chunkMatch = CHUNK_RE.exec(line);
    if (chunkMatch) {
      current = {
        label: `Chunk ${chunkMatch[1]}`,
        meta: chunkMatch[3]?.trim() ?? null,
        text: '',
      };
      blocks.push(current);
      continue;
    }
    if (!current) continue;
    current.text = current.text ? `${current.text}\n${raw}` : raw;
  }
  return {
    kind: 'chunks',
    title: header[1],
    fileId: header[2],
    meta: header[3],
    blocks,
    more,
  };
}

/** `Files matching "q":` + `- "x.pdf" file_id=abc folder="Docs" status=ready chunks=12` */
function parseEntries(text: string): ToolView | null {
  const lines = text.split('\n');
  const heading = lines[0]?.trim() ?? '';
  const rows = lines.slice(1).filter((line) => line.trim().startsWith('- '));
  const empty = lines.slice(1).join('\n').trim() === 'Empty.';
  if (!heading || (rows.length === 0 && !empty)) return null;
  if (rows.length === 0) return { kind: 'entries', heading, entries: [] };

  const entries: FileEntry[] = [];
  for (const raw of rows) {
    const line = raw.trim().slice(2).trim();
    const quoted = /^"([^"]*)"\s*([\s\S]*)$/.exec(line);
    const name = quoted ? quoted[1] : line;
    // Explicit key=value scan: a regex per key would match `folder_id` as
    // `folder`, so read the pairs once instead.
    const fields = new Map<string, string>();
    for (const pair of (quoted?.[2] ?? '').matchAll(/(\w+)=("[^"]*"|\S+)/g)) {
      fields.set(pair[1], pair[2].replace(/^"|"$/g, ''));
    }
    const chunks = fields.get('chunks');
    entries.push({
      name,
      fileId: fields.get('file_id') ?? fields.get('folder_id') ?? '',
      isFile: fields.has('file_id'),
      folder: fields.get('folder') ?? null,
      status: fields.get('status') ?? null,
      chunks: chunks === undefined || Number.isNaN(Number(chunks)) ? null : Number(chunks),
    });
  }
  if (entries.length === 0) return null;
  return { kind: 'entries', heading, entries };
}

/** Text the tool returned, as a structured view for its known shapes. */
export function toolOutputView(name: string, output: string | null): ToolView {
  const text = (output ?? '').trim();
  if (!text) return { kind: 'text', text: '' };

  switch (name) {
    case 'search_documents': {
      const empty = /^No relevant passages/i.test(text);
      if (empty) return { kind: 'hits', hits: [], empty: true };
      return parseHits(text) ?? { kind: 'text', text };
    }
    case 'web_search':
      return parseWeb(text);
    case 'read_document':
    case 'read_around':
      return parseChunks(text) ?? { kind: 'text', text };
    case 'find_files':
    case 'list_folder':
      return parseEntries(text) ?? { kind: 'text', text };
    default:
      return { kind: 'text', text };
  }
}

/** The view a step renders: errors win, then pending, then parsed output. */
export function toolView(block: ToolBlock): ToolView {
  if (block.errorText) return { kind: 'error', text: block.errorText };
  if (isToolRunning(block.state)) return { kind: 'pending' };
  return toolOutputView(block.name, block.output);
}

/** Short meta line for a parsed entry (status + chunk count). */
export function entryMeta(entry: FileEntry): string {
  const bits: string[] = [];
  if (entry.chunks !== null) bits.push(`${entry.chunks} chunks`);
  if (entry.status) bits.push(entry.status);
  if (entry.folder) bits.push(entry.folder);
  return bits.join(' · ');
}

/** First page number in a label like "p. 3" / "pp. 3–5". */
export function pageFromLabel(label: string | null | undefined): number | undefined {
  const match = /(\d+)/.exec(label ?? '');
  return match ? Number(match[1]) : undefined;
}
