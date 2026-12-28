import type { Same } from './follow';
import type { LockBody } from './lock';
import type {
  AgentReply,
  AgentsReply,
  ChangesReply,
  ChatReply,
  Command,
  CommitDetail,
  CommitsReply,
  DefineReply,
  Device,
  EvidenceReply,
  FileReply,
  FindReply,
  FreeChat,
  GrepReply,
  InfoReply,
  KeyName,
  LiveReply,
  LockReply,
  NoticesReply,
  PairReply,
  PatchReply,
  PermissionMode,
  PushBody,
  SaveReply,
  SentReply,
  SessionsReply,
  StartReply,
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
  /** What this phone got when it was unlocked, for the requests after it. */
  unlock?: () => string | null;
  /** Called on any 423: Hangar wants Face ID before anything else. */
  onLocked?: () => void;
}

const q = encodeURIComponent;

const READ_MS = 20_000;
/** A photo or a file goes up over mobile data. */
const SEND_MS = 120_000;

/** The widths Hangar makes smaller copies in: one in a list, and one filling the screen. */
export const IN_LIST = 480;
export const ON_SCREEN = 1600;

/** The address of a picture no wider than what it is drawn at. An older Hangar sends it whole. */
export const sized = (url: string, width: number) => `${url}&w=${width}`;

/** Every route of the phone API, typed. One client per paired server. */
export function createClient(options: ClientOptions) {
  const fetcher = options.fetch ?? fetch;

  async function call<T>(path: string, method = 'GET', body?: unknown, signal?: AbortSignal): Promise<T> {
    // Without a limit, a request the phone froze half way would never end, and nothing after it
    // would run. Who passes its own signal sets its own limit.
    const abort = new AbortController();
    const limit = signal ? undefined : setTimeout(() => abort.abort(), body === undefined ? READ_MS : SEND_MS);
    try {
      return await ask<T>(path, method, body, signal ?? abort.signal);
    } finally {
      clearTimeout(limit);
    }
  }

  async function ask<T>(path: string, method: string, body: unknown, signal: AbortSignal): Promise<T> {
    return (await (await send(path, method, body, signal)).json()) as T;
  }

  async function send(path: string, method: string, body: unknown, signal?: AbortSignal): Promise<Response> {
    const grant = options.unlock?.();
    const response = await fetcher(joinUrl(options.base, path), {
      method,
      signal,
      headers: {
        'X-Hangar-Token': options.token,
        ...(grant ? { 'X-Hangar-Unlock': grant } : {}),
        ...(body === undefined ? {} : { 'Content-Type': 'application/json' }),
      },
      body: body === undefined ? undefined : JSON.stringify(body),
      cache: 'no-store',
    });
    if (response.status === 401) {
      options.onUnauthorized?.();
      throw await readError(response);
    }
    if (response.status === 423) options.onLocked?.();
    if (!response.ok) throw await readError(response);
    return response;
  }

  const s = (id: string, action: string) => `/api/sessions/${q(id)}/${action}`;

  const routes = {
    base: options.base,
    info: () => call<InfoReply>('/api/info'),
    /** What a recording says, from the engine on the computer. `wav` is base64. */
    dictate: (wav: string) => call<{ text: string }>('/api/dictate', 'POST', { data: wav }),
    devices: () => call<Device[]>('/api/devices'),
    /** The key to subscribe with, and what one push address gets now. */
    pushState: (endpoint: string) =>
      call<{ key: string; on: boolean; all: boolean }>(`/api/push?endpoint=${q(endpoint)}`),
    push: (body: PushBody) => call<unknown>('/api/push', 'POST', body),
    revoke: (id: string) => call<unknown>(`/api/devices/${q(id)}`, 'DELETE'),

    sessions: () => call<SessionsReply>('/api/sessions'),
    /** The list when it is not `known` any more, held up to `wait` seconds for a change. */
    sessionsAfter: (known: string, wait: number, signal: AbortSignal) =>
      call<SessionsReply | Same>(`/api/sessions?known=${q(known)}&wait=${wait}`, 'GET', undefined, signal),
    /** The subagents at work and the last to end, of every session or of one. */
    agents: (session?: string) => call<AgentsReply>('/api/agents' + (session ? `?session=${q(session)}` : '')),
    chat: (id: string, turns: number, known: string, wait = 0, signal?: AbortSignal) =>
      call<ChatReply>(`${s(id, 'chat')}?n=${turns}&known=${q(known)}&wait=${wait}`, 'GET', undefined, signal),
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
    agent: (id: string) => call<AgentReply>(s(id, 'agent')),
    /** Hangar presses Shift+Tab until the terminal says `mode`, so this takes a moment. */
    mode: (id: string, mode: PermissionMode) => call<{ mode: PermissionMode }>(s(id, 'mode'), 'POST', { mode }),
    /** A session that goes on from a copy of this one's conversation. */
    fork: (id: string) => call<{ session: string }>(s(id, 'fork'), 'POST'),
    /** A new conversation in the same folder, on another account. */
    withAccount: (id: string, account: string) =>
      call<{ session: string }>(s(id, 'account'), 'POST', { account }),
    key: (id: string, key: KeyName) => call<{ sent: string }>(s(id, 'key'), 'POST', { key }),
    choose: (id: string, digit: number, label: string) =>
      call<{ sent: string }>(s(id, 'choose'), 'POST', { digit, label }),
    evidence: (id: string) => call<EvidenceReply>(s(id, 'evidence')),
    /** Like `pictureUrl`, for a file `evidence` listed; with its time, the phone's copy never needs asking. */
    mediaUrl: (id: string, path: string, atMs = 0) =>
      joinUrl(options.base, `${s(id, 'media')}?path=${q(path)}&t=${q(options.token)}${atMs ? `&v=${atMs}` : ''}`),
    /** A file `evidence` offers. It may be large, so it takes the time it takes. */
    download: async (id: string, path: string) =>
      (await send(`${s(id, 'download')}?path=${q(path)}`, 'GET', undefined)).blob(),
    /** The same, for what cannot send a header. */
    downloadUrl: (id: string, path: string) =>
      joinUrl(options.base, `${s(id, 'download')}?path=${q(path)}&t=${q(options.token)}`),
    /** "Mi computadora": its session, opened now when there is none, with a message for it. */
    computer: (prompt = '') => call<{ session: string; asked: boolean }>('/api/computer', 'POST', { prompt }),
    commands: (id: string) => call<{ commands: Command[] }>(s(id, 'commands')),
    find: (id: string, needle: string) => call<FindReply>(`${s(id, 'find')}?q=${q(needle)}`),
    /** The terminal with its colours; `known` and `wait` as in `sessions`. */
    live: (id: string, rows: number, known = '', wait = 0, signal?: AbortSignal) =>
      call<LiveReply | Same>(`${s(id, 'live')}?n=${rows}&known=${q(known)}&wait=${wait}`, 'GET', undefined, signal),
    /** Types `text` as it is. Only a phone with its lock on may. */
    type: (id: string, text: string) => call<{ typed: boolean }>(s(id, 'type'), 'POST', { text }),
    /** Gives an empty terminal the size of this screen. */
    fit: (id: string, cols: number, rows: number) =>
      call<{ fitted: boolean }>(s(id, 'fit'), 'POST', { cols, rows }),
    /** An empty terminal in the folder of `session`, or in the home folder. */
    newTerminal: (session?: string) => call<{ session: string }>('/api/terminals', 'POST', { session }),
    lockState: () => call<LockReply>('/api/lock'),
    lock: (body: LockBody) =>
      call<{ challenge?: string; device?: string; grant?: string }>('/api/lock', 'POST', body),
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
    /** `prompt` is the new session's first message, here and in the next two. */
    openWorktree: (path: string, prompt = '') =>
      call<StartReply>('/api/sessions', 'POST', { worktree: path, prompt }),
    newWorktree: (repoPath: string, branch: string, prompt = '') =>
      call<StartReply>('/api/worktrees', 'POST', { repo: repoPath, branch, prompt }),
    chats: () => call<{ chats: FreeChat[] }>('/api/chats'),
    newChat: (name: string, prompt = '') => call<StartReply>('/api/chats', 'POST', { name, prompt }),
    openChat: (path: string) => call<StartReply>('/api/chats/open', 'POST', { path }),
  };

  /** The addresses go in `<img>` and `<video>`, which send no header. */
  const granted = (url: string) => {
    const grant = options.unlock?.();
    return grant ? `${url}&u=${q(grant)}` : url;
  };
  return {
    ...routes,
    mediaUrl: (...of: Parameters<typeof routes.mediaUrl>) => granted(routes.mediaUrl(...of)),
    pictureUrl: (...of: Parameters<typeof routes.pictureUrl>) => granted(routes.pictureUrl(...of)),
    downloadUrl: (...of: Parameters<typeof routes.downloadUrl>) => granted(routes.downloadUrl(...of)),
  };
}

export type Client = ReturnType<typeof createClient>;
