/**
 * Bridge between persisted transcripts (`GET /api/chats/:id`) and the
 * `@ai-sdk/svelte` streaming `Chat`: history conversion + an authenticated
 * transport. The server stays the source of truth — after each turn the
 * dialog refetches the transcript and adopts it (sources, tool timings, and
 * possibly a new title).
 */
import { getApiToken } from '$lib/api/auth-token.js';
import type { ChatDto, ChatMessageDto, ChatSourceDto, ChatToolCallDto } from '$lib/chat-api';
import { DefaultChatTransport, type UIMessage } from 'ai';

/** Extra data a persisted message carries alongside its parts. */
export type DriveMessageMeta = {
  sources?: ChatSourceDto[];
  /** Tool run time by `toolCallId`. */
  durations?: Record<string, number>;
  createdAt?: string;
};

export type DriveUIMessage = UIMessage<DriveMessageMeta>;
type Part = DriveUIMessage['parts'][number];

/** The browser's IANA timezone (`Asia/Kolkata`), so the model knows local time. */
function browserTimezone(): string | undefined {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || undefined;
  } catch {
    return undefined;
  }
}

/**
 * The message to show for a failed reply. The transport puts the raw response
 * body in `message`, so unwrap the API's `{ "error": "…" }`.
 */
export function readableError(error: Error): string {
  try {
    const body: unknown = JSON.parse(error.message);
    if (body && typeof body === 'object' && 'error' in body && typeof body.error === 'string') {
      return body.error;
    }
  } catch {
    // Not JSON: already readable.
  }
  return error.message || 'The assistant did not reply. Try again.';
}

/**
 * Streaming transport. `chatId` is read per request, so a session created
 * before its chat exists (the first message creates it) keeps working.
 * Only the latest message is sent — history lives server-side.
 */
export function chatTransport(chatId: () => string | null): DefaultChatTransport<DriveUIMessage> {
  return new DefaultChatTransport<DriveUIMessage>({
    api: '/api/chats/pending/messages',
    headers: async (): Promise<Record<string, string>> => {
      const token = await getApiToken();
      return token ? { Authorization: `Bearer ${token}` } : {};
    },
    prepareSendMessagesRequest: ({ messages, body }) => {
      const id = chatId();
      if (!id) throw new Error('Chat is not ready yet');
      const last = messages.findLast((m) => m.role === 'user');
      return {
        api: `/api/chats/${encodeURIComponent(id)}/messages`,
        body: { ...body, messages: last ? [last] : [], timezone: browserTimezone() },
      };
    },
  });
}

function toolInput(tool: ChatToolCallDto): unknown {
  const args = tool.arguments;
  if (args && typeof args === 'object' && !Array.isArray(args) && Object.keys(args).length > 0) {
    return args;
  }
  return tool.input ? { summary: tool.input } : {};
}

function toolPart(tool: ChatToolCallDto, callId: string): Part {
  // Still running: only possible inside a reply in progress (`live_turn`).
  if (tool.status === 'running') {
    return {
      type: `tool-${tool.name}`,
      toolCallId: callId,
      toolName: tool.name,
      state: 'input-available',
      input: toolInput(tool),
    } as unknown as Part;
  }
  const failed = tool.status === 'error';
  // Figures ride in the same `{ logs, images }` shape the live stream sends.
  const output =
    tool.name === 'python'
      ? { logs: tool.output ?? '', images: tool.images ?? [] }
      : (tool.output ?? '');
  return {
    type: `tool-${tool.name}`,
    toolCallId: callId,
    toolName: tool.name,
    state: failed ? 'output-error' : 'output-available',
    input: toolInput(tool),
    output: failed ? undefined : output,
    errorText: failed ? (tool.output ?? 'Tool failed') : undefined,
  } as unknown as Part;
}

/** One stored assistant turn → ordered UI parts (+ legacy layout fallback). */
function assistantParts(dto: ChatDto, m: ChatMessageDto, i: number) {
  const parts: Part[] = [];
  const durations: Record<string, number> = {};
  const addTool = (tool: ChatToolCallDto, j: number) => {
    const callId = tool.call_id || `${dto.id}-tool-${i}-${j}`;
    if (tool.duration_ms != null) durations[callId] = tool.duration_ms;
    parts.push(toolPart(tool, callId));
  };

  if (m.parts && m.parts.length > 0) {
    m.parts.forEach((part, j) => {
      if (part.kind === 'tool' && part.tool) addTool(part.tool, j);
      else if (part.kind === 'reasoning' && part.text?.trim()) {
        parts.push({ type: 'reasoning', text: part.text, state: 'done' } as Part);
      } else if (part.kind === 'text' && part.text?.trim()) {
        parts.push({ type: 'text', text: part.text, state: 'done' } as Part);
      }
    });
    return { parts, durations };
  }

  // Turns saved before ordered parts: reasoning, then tools, then the answer.
  const reasoning = m.reasoning?.trim();
  if (reasoning) parts.push({ type: 'reasoning', text: reasoning, state: 'done' } as Part);
  (m.tool_calls ?? []).forEach(addTool);
  if (m.content) parts.push({ type: 'text', text: m.content, state: 'done' } as Part);
  return { parts, durations };
}

/**
 * Persisted transcript rows → UI messages, in the order the dialog renders.
 * A reply still being written (`live_turn`) comes last, its final text or
 * reasoning marked as streaming.
 */
export function persistedToUIMessages(dto: ChatDto): DriveUIMessage[] {
  const saved = savedToUIMessages(dto);
  const live = dto.live_turn;
  if (!live) return saved;
  const i = dto.messages.length;
  const { parts, durations } = assistantParts(dto, live, i);
  const last = parts.at(-1) as { type: string; state?: string } | undefined;
  if (last && (last.type === 'text' || last.type === 'reasoning')) last.state = 'streaming';
  saved.push({
    id: `${dto.id}-msg-${i}`,
    role: 'assistant',
    parts,
    metadata: { sources: live.sources ?? [], durations, createdAt: live.created_at },
  });
  return saved;
}

function savedToUIMessages(dto: ChatDto): DriveUIMessage[] {
  return dto.messages.map((m, i) => {
    const id = `${dto.id}-msg-${i}`;
    if (m.role !== 'assistant') {
      return {
        id,
        role: 'user' as const,
        parts: [{ type: 'text', text: m.content ?? '' }],
        metadata: { createdAt: m.created_at },
      };
    }
    const { parts, durations } = assistantParts(dto, m, i);
    if (parts.length === 0) parts.push({ type: 'text', text: m.content ?? '' } as Part);
    return {
      id,
      role: 'assistant' as const,
      parts,
      metadata: { sources: m.sources ?? [], durations, createdAt: m.created_at },
    };
  });
}

/**
 * Adopt the saved transcript over the live messages without remounting:
 * keep the live ids (so expanded steps and rendered diagrams survive) and
 * take the server's parts + metadata. `null` when the server is behind the
 * client (the assistant turn is saved just after the stream closes).
 */
export function mergeSaved(
  live: DriveUIMessage[],
  saved: DriveUIMessage[],
): DriveUIMessage[] | null {
  if (saved.length < live.length) return null;
  return saved.map((message, i) => {
    const current = live[i];
    return current && current.role === message.role ? { ...message, id: current.id } : message;
  });
}
