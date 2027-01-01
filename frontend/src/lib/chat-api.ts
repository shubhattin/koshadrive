/**
 * App-facing chat API: thin typed wrappers over the generated Hey API client.
 * Streaming turns (`POST /api/chats/:id/messages`) are intentionally NOT
 * here — they speak SSE and are driven by `@ai-sdk/svelte`'s Chat transport
 * (see `$lib/chat-session.ts`).
 */
import { client } from '$lib/api/index.js';
import type {
  ChatDto,
  ChatImageDto,
  ChatListItemDto,
  ChatListPageDto,
  ChatMessageDto,
  ChatPartDto,
  ChatScope,
  ChatSourceDto,
  ChatToolCallDto,
} from '$lib/api/index.js';
import { apiErrorMessage } from '$lib/drive-api';

export type {
  ChatDto,
  ChatImageDto,
  ChatListItemDto,
  ChatListPageDto,
  ChatMessageDto,
  ChatPartDto,
  ChatScope,
  ChatSourceDto,
  ChatToolCallDto,
};

async function unwrap<T>(
  promise: Promise<{ data?: T; error?: unknown; response?: Response }>,
  fallback: string,
): Promise<T> {
  const { data, error, response } = await promise;
  if (error || data === undefined) {
    const fromBody = apiErrorMessage(error, '');
    throw new Error(fromBody || `${fallback} (HTTP ${response?.status ?? '?'})`);
  }
  return data;
}

/** One page of history, newest activity first. `q` matches titles and message text. */
export function listChats(
  params: { q?: string; limit?: number; offset?: number } = {},
): Promise<ChatListPageDto> {
  const query = {
    ...(params.q?.trim() ? { q: params.q.trim() } : {}),
    limit: params.limit ?? 20,
    offset: params.offset ?? 0,
  };
  return unwrap(client.chat.listChats({ query }), 'Failed to load chats');
}

/** Hand the running reply the output of a `python` call this page ran. */
export async function postToolResult(
  chatId: string,
  callId: string,
  result: { ok: boolean; output: string; images: string[] },
): Promise<void> {
  const { error, response } = await client.chat.postToolResult({
    path: { id: chatId },
    body: { call_id: callId, ...result },
  });
  if (error) {
    const fromBody = apiErrorMessage(error, '');
    throw new Error(fromBody || `Failed to send the result (HTTP ${response?.status ?? '?'})`);
  }
}

export function createChat(scope?: ChatScope): Promise<ChatDto> {
  return unwrap(client.chat.createChat({ body: scope ? { scope } : {} }), 'Failed to create chat');
}

export function getChat(chatId: string): Promise<ChatDto> {
  return unwrap(client.chat.getChat({ path: { id: chatId } }), 'Failed to load chat');
}

export function renameChat(chatId: string, title: string): Promise<ChatDto> {
  return unwrap(
    client.chat.renameChat({ path: { id: chatId }, body: { title } }),
    'Failed to rename chat',
  );
}

export function setChatScope(chatId: string, scope: ChatScope): Promise<ChatDto> {
  return unwrap(
    client.chat.setChatScope({ path: { id: chatId }, body: { scope } }),
    'Failed to update chat scope',
  );
}

export async function deleteChat(chatId: string): Promise<void> {
  const { error, response } = await client.chat.deleteChat({ path: { id: chatId } });
  if (error) {
    const fromBody = apiErrorMessage(error, '');
    throw new Error(fromBody || `Failed to delete chat (HTTP ${response?.status ?? '?'})`);
  }
}

/** Ask the model for a fresh title from the conversation. */
export function regenerateChatTitle(chatId: string): Promise<ChatDto> {
  return unwrap(
    client.chat.regenerateTitle({ path: { id: chatId } }),
    'Failed to regenerate title',
  );
}

/** Stop the reply being written for this chat (also one running after a reload). */
export async function stopReply(chatId: string): Promise<void> {
  const { error, response } = await client.chat.stopReply({ path: { id: chatId } });
  if (error) {
    const fromBody = apiErrorMessage(error, '');
    throw new Error(fromBody || `Failed to stop the reply (HTTP ${response?.status ?? '?'})`);
  }
}
