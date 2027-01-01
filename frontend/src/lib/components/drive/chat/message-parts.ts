/**
 * Turn an assistant UI message into what the transcript renders: runs of
 * "steps" (thinking + tool calls, shown as a compact trace) and the text
 * replies between them, in the order they happened.
 */
import type { ChatSourceDto } from '$lib/chat-api';
import type { DriveUIMessage } from '$lib/chat-session';
import { PYTHON_TOOL, type ToolBlock, type ToolImage, type ToolState } from '$lib/tool-views';

type Part = DriveUIMessage['parts'][number];

export type StepItem =
  | { kind: 'reasoning'; key: string; text: string; running: boolean }
  | { kind: 'tool'; key: string; tool: ToolBlock };

export type PartGroup =
  | { kind: 'steps'; key: string; items: StepItem[]; images: ToolImage[] }
  | { kind: 'text'; key: string; text: string; streaming: boolean };

type ToolLike = {
  toolCallId?: string;
  toolName?: string;
  state?: string;
  input?: unknown;
  output?: unknown;
  errorText?: string;
};

function isToolPart(part: Part): boolean {
  return part.type === 'dynamic-tool' || part.type.startsWith('tool-');
}

function asToolState(state: unknown): ToolState {
  if (
    state === 'input-streaming' ||
    state === 'input-available' ||
    state === 'output-available' ||
    state === 'output-error'
  ) {
    return state;
  }
  return 'input-available';
}

function outputText(output: unknown): string | null {
  if (output == null) return null;
  return typeof output === 'string' ? output : JSON.stringify(output, null, 2);
}

/** `python` output is `{ logs, images }`; other tools return plain text. */
function pythonOutput(output: unknown): { logs: string | null; images: ToolImage[] } | null {
  if (!output || typeof output !== 'object' || Array.isArray(output)) return null;
  const record = output as { logs?: unknown; images?: unknown };
  if (!('logs' in record) && !('images' in record)) return null;
  const images: ToolImage[] = [];
  if (Array.isArray(record.images)) {
    for (const raw of record.images) {
      const image = raw as { id?: unknown; url?: unknown; media_type?: unknown };
      if (typeof image?.url !== 'string' || !image.url) continue;
      images.push({
        id: typeof image.id === 'string' ? image.id : image.url.slice(-24),
        url: image.url,
        mediaType: typeof image.media_type === 'string' ? image.media_type : 'image/png',
      });
    }
  }
  return { logs: typeof record.logs === 'string' ? record.logs : null, images };
}

export function toolBlock(part: Part, key: string, durations?: Record<string, number>): ToolBlock {
  const tool = part as unknown as ToolLike;
  const state = asToolState(tool.state);
  const name = tool.toolName ?? part.type.replace(/^tool-/, '');
  const python = name === PYTHON_TOOL ? pythonOutput(tool.output) : null;
  const output = python ? python.logs : outputText(tool.output);
  const callId = tool.toolCallId ?? key;
  return {
    key: callId,
    name,
    state,
    input: tool.input ?? {},
    output: state === 'output-error' ? null : output,
    errorText: state === 'output-error' ? (tool.errorText ?? output ?? 'Tool failed') : null,
    durationMs: durations?.[callId] ?? null,
    images: python?.images ?? [],
  };
}

/** Consecutive steps share one trace; text stands on its own. */
export function groupParts(message: DriveUIMessage, streaming: boolean): PartGroup[] {
  const groups: PartGroup[] = [];
  const durations = message.metadata?.durations;
  const lastTextIndex = message.parts.findLastIndex((p) => p.type === 'text');
  message.parts.forEach((part, index) => {
    const key = `${message.id}-${index}`;
    let item: StepItem | null = null;
    if (part.type === 'reasoning') {
      const text = (part as { text?: string }).text ?? '';
      const running = streaming && (part as { state?: string }).state === 'streaming';
      if (text.trim() || running) item = { kind: 'reasoning', key, text, running };
    } else if (isToolPart(part)) {
      item = { kind: 'tool', key, tool: toolBlock(part, key, durations) };
    } else if (part.type === 'text') {
      const text = (part as { text?: string }).text ?? '';
      if (text.trim()) {
        groups.push({
          kind: 'text',
          key,
          text,
          streaming: streaming && index === lastTextIndex,
        });
      }
      return;
    }
    if (!item) return;
    const images = item.kind === 'tool' ? (item.tool.images ?? []) : [];
    const last = groups.at(-1);
    if (last?.kind === 'steps') {
      last.items.push(item);
      last.images.push(...images);
    } else {
      groups.push({ kind: 'steps', key: `steps-${key}`, items: [item], images: [...images] });
    }
  });
  return groups;
}

/** All reply text, for copying. */
export function messageText(message: DriveUIMessage): string {
  return message.parts
    .map((part) => (part.type === 'text' ? part.text : ''))
    .filter((text) => text.trim())
    .join('\n\n')
    .trim();
}

/**
 * Between steps (a tool finished, the next model step has not streamed yet)
 * work still continues: show the working line.
 */
export function isWaitingForNextStep(message: DriveUIMessage | undefined): boolean {
  if (!message || message.role !== 'assistant') return true;
  const last = message.parts
    .filter((p) => p.type !== 'step-start' && !p.type.startsWith('source-'))
    .at(-1);
  if (!last) return true;
  if (last.type === 'reasoning') return (last as { state?: string }).state === 'done';
  if (isToolPart(last)) {
    const state = (last as unknown as ToolLike).state;
    return state === 'output-available' || state === 'output-error';
  }
  if (last.type === 'text') return (last as { state?: string }).state === 'done';
  return false;
}

/** Citation details the server attaches to streamed source parts. */
type DriveSourceMeta = {
  reference?: string;
  marker?: string | null;
  pages?: string | null;
  excerpt?: string | null;
};

type SourcePart = {
  url?: string;
  sourceId?: string;
  title?: string;
  providerMetadata?: { drive?: DriveSourceMeta };
};

/** Citations: saved metadata once the turn is stored, else live source parts. */
export function messageSources(message: DriveUIMessage): ChatSourceDto[] {
  const saved = message.metadata?.sources;
  if (saved && saved.length > 0) return saved;
  const live: ChatSourceDto[] = [];
  for (const part of message.parts) {
    if (part.type !== 'source-url' && part.type !== 'source-document') continue;
    const source = part as SourcePart;
    const meta = source.providerMetadata?.drive ?? {};
    const web = part.type === 'source-url';
    const reference = web ? source.url : (meta.reference ?? source.sourceId);
    if (!reference) continue;
    live.push({
      kind: web ? 'web' : 'doc',
      title: source.title || (web ? reference : 'Document'),
      reference,
      pages: meta.pages ?? null,
      excerpt: meta.excerpt ?? null,
      marker: meta.marker ?? null,
    });
  }
  return live;
}

/** Inline citation key (`S3`, `W5`) → its source. */
export function sourcesByMarker(sources: ChatSourceDto[]): Record<string, ChatSourceDto> {
  const map: Record<string, ChatSourceDto> = {};
  for (const source of sources) if (source.marker) map[source.marker] = source;
  return map;
}

/** One chip per document or page (a file can be cited for several passages). */
export function uniqueSources(sources: ChatSourceDto[]): ChatSourceDto[] {
  const seen = new Set<string>();
  return sources.filter((s) => {
    const key = `${s.kind}:${s.reference}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

export type TextSegment =
  | { kind: 'text'; text: string }
  | { kind: 'code'; code: string; language: string };

/** Split typed text into plain runs and ``` fenced code (an unclosed fence runs to the end). */
export function splitCodeFences(text: string): TextSegment[] {
  const segments: TextSegment[] = [];
  let plain: string[] = [];
  let code: string[] | null = null;
  let fence = '';
  let language = '';
  const flushPlain = () => {
    if (plain.length) segments.push({ kind: 'text', text: plain.join('\n') });
    plain = [];
  };
  for (const line of text.split('\n')) {
    if (code === null) {
      const open = line.match(/^\s*(`{3,})([^`]*)$/);
      if (open) {
        flushPlain();
        code = [];
        fence = open[1];
        language = open[2].trim();
      } else {
        plain.push(line);
      }
    } else if (line.trim().startsWith(fence) && /^`+$/.test(line.trim())) {
      segments.push({ kind: 'code', code: code.join('\n'), language });
      code = null;
    } else {
      code.push(line);
    }
  }
  if (code !== null) segments.push({ kind: 'code', code: code.join('\n'), language });
  flushPlain();
  return segments;
}
