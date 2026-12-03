import type {
  ChangesReply,
  ChatReply,
  Command,
  CommitDetail,
  CommitsReply,
  DefineReply,
  Device,
  FileReply,
  FindReply,
  FreeChat,
  GrepReply,
  InfoReply,
  KeyName,
  NoticesReply,
  PairReply,
  PatchReply,
  SaveReply,
  ScreenReply,
  SentReply,
  SessionsReply,
  TreeReply,
  Worktree,
} from './types';

export type FetchLike = (input: string, init?: RequestInit) => Promise<Response>;

/** A reply that was not 2xx. `message` is the server's own `error` text when it sent one. */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
    readonly body: unknown = null,
  ) {
    super(message);
    this.name = 'ApiError';
  }
}

/** Joins a base URL and an API path without doubling or losing the slash. */
export function joinUrl(base: string, path: string): string {
  return base.replace(/\/+$/, '') + (path.startsWith('/') ? path : '/' + path);
}

async function readError(response: Response): Promise<ApiError> {
  const text = await response.text().catch(() => '');
  let body: unknown = text;
  let message = text || `HTTP ${response.status}`;
  try {
    body = JSON.parse(text);
    const said = (body as { error?: unknown }).error;
    if (typeof said === 'string' && said) message = said;
  } catch {
    // Plain text replies, such as the router's "no existe", stay as they are.
  }
  return new ApiError(response.status, message, body);
}

/** `POST /api/pair`, the only route that goes without a token. */
export async function pair(
  base: string,
  code: string,
  name: string,
  fetcher: FetchLike = fetch,
): Promise<PairReply> {
  const response = await fetcher(joinUrl(base, '/api/pair'), {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ code: code.trim(), name }),
  });
  if (!response.ok) throw await readError(response);
  return (await response.json()) as PairReply;
}

export interface ClientOptions {
  base: string;
  token: string;
  fetch?: FetchLike;
  /** Called on any 401: the device was revoked or the token is wrong. */
  onUnauthorized?: () => void;
}

const q = encodeURIComponent;

/** Every route of the phone API, typed. One client per paired server. */
export function createClient(options: ClientOptions) {
  const fetcher = options.fetch ?? fetch;

  async function call<T>(path: string, method = 'GET', body?: unknown): Promise<T> {
    const response = await fetcher(joinUrl(options.base, path), {
      method,
      headers: {
        'X-Hangar-Token': options.token,
        ...(body === undefined ? {} : { 'Content-Type': 'application/json' }),
      },
      body: body === undefined ? undefined : JSON.stringify(body),
      cache: 'no-store',
    });
    if (response.status === 401) {
      options.onUnauthorized?.();
      throw await readError(response);
    }
    if (!response.ok) throw await readError(response);
    return (await response.json()) as T;
  }

  const s = (id: string, action: string) => `/api/sessions/${q(id)}/${action}`;

  return {
    base: options.base,
    info: () => call<InfoReply>('/api/info'),
    devices: () => call<Device[]>('/api/devices'),
    revoke: (id: string) => call<unknown>(`/api/devices/${q(id)}`, 'DELETE'),

    sessions: () => call<SessionsReply>('/api/sessions'),
    chat: (id: string, turns: number, known: string) =>
      call<ChatReply>(`${s(id, 'chat')}?n=${turns}&known=${q(known)}`),
    say: (id: string, text: string) => call<SentReply>(s(id, 'say'), 'POST', { text }),
    image: (id: string, data: string, name: string, text: string) =>
      call<SentReply>(s(id, 'image'), 'POST', { data, name, text }),
    upload: (id: string, data: string, name: string, text: string) =>
      call<SentReply>(s(id, 'upload'), 'POST', { data, name, text }),
    wake: (id: string) => call<{ waking: boolean }>(s(id, 'wake'), 'POST'),
    unread: (id: string, unread: boolean) =>
      call<{ unread: boolean }>(s(id, 'unread'), 'POST', { unread }),
    pause: (id: string, paused: boolean) =>
      call<{ paused: boolean }>(s(id, 'pause'), 'POST', { paused }),
    rename: (id: string, name: string) => call<{ name: string }>(s(id, 'rename'), 'POST', { name }),
    close: (id: string) => call<{ closed: boolean }>(s(id, 'close'), 'POST'),
    key: (id: string, key: KeyName) => call<{ sent: string }>(s(id, 'key'), 'POST', { key }),
    commands: (id: string) => call<{ commands: Command[] }>(s(id, 'commands')),
    find: (id: string, needle: string) => call<FindReply>(`${s(id, 'find')}?q=${q(needle)}`),
    screen: (id: string, rows: number) => call<ScreenReply>(`${s(id, 'screen')}?n=${rows}`),
    tree: (id: string, path: string) => call<TreeReply>(`${s(id, 'tree')}?path=${q(path)}`),
    file: (id: string, path: string) => call<FileReply>(`${s(id, 'file')}?path=${q(path)}`),
    save: (id: string, path: string, text: string, stamp: string) =>
      call<SaveReply>(s(id, 'save'), 'POST', { path, text, stamp }),
    grep: (id: string, needle: string) => call<GrepReply>(`${s(id, 'grep')}?q=${q(needle)}`),
    define: (id: string, name: string) => call<DefineReply>(`${s(id, 'define')}?name=${q(name)}`),
    changes: (id: string) => call<ChangesReply>(s(id, 'changes')),
    commits: (id: string) => call<CommitsReply>(s(id, 'commits')),
    commit: (id: string, sha: string) => call<CommitDetail>(`${s(id, 'commits')}?sha=${q(sha)}`),
    patch: (id: string, path: string, sha?: string, untracked?: boolean) =>
      call<PatchReply>(
        `${s(id, 'patch')}?path=${q(path)}` +
          (sha ? `&sha=${q(sha)}` : '') +
          (untracked ? '&new=1' : ''),
      ),
    /** An `<Image>` cannot send a header, so this route takes the token as `?t=`. */
    pictureUrl: (id: string, path: string) =>
      joinUrl(options.base, `${s(id, 'picture')}?path=${q(path)}&t=${q(options.token)}`),

    notices: () => call<NoticesReply>('/api/notices'),
    noticesDo: (what: 'read' | 'clear') => call<unknown>('/api/notices', 'POST', { do: what }),
    worktrees: () => call<{ worktrees: Worktree[] }>('/api/worktrees'),
    openWorktree: (path: string) =>
      call<{ opening: string }>('/api/sessions', 'POST', { worktree: path }),
    newWorktree: (repoPath: string, branch: string) =>
      call<{ creating: string; repo: string }>('/api/worktrees', 'POST', {
        repo: repoPath,
        branch,
      }),
    chats: () => call<{ chats: FreeChat[] }>('/api/chats'),
    newChat: (name: string) => call<{ creating: string }>('/api/chats', 'POST', { name }),
    openChat: (path: string) => call<{ opening: string }>('/api/chats/open', 'POST', { path }),
  };
}

export type Client = ReturnType<typeof createClient>;
