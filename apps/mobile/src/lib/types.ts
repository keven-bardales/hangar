// Response shapes of Hangar's phone API, transcribed from `crates/hangar-core/src/phone.rs`
// (the `json!` bodies of each route). Field names are exactly what the server sends.

/** A `status::State` slug. */
export type SessionState = 'working' | 'needs-you' | 'done' | 'paused';

/** A `view::Waiting` slug: why a session waits for its owner. */
export type Waiting = 'asked' | 'finished' | 'unread' | 'stalled' | 'asleep';

export interface Link {
  label: string;
  url: string;
}

export interface Pr {
  number: number;
  /** `pr-open`, `pr-draft`, `pr-merged` or `pr-closed`. */
  state: string;
  /** The state's name in Spanish, as the window shows it. */
  label: string;
  url: string;
}

export interface Session {
  id: string;
  title: string;
  project: string;
  branch: string;
  state: SessionState;
  unread: boolean;
  asleep: boolean;
  idleMs: number;
  hasChat: boolean;
  cwd: string;
  screen: string;
  account: boolean;
  main: boolean;
  waiting: Waiting | null;
  waitingRank: number;
  inHand: boolean;
  quietMs: number | null;
  pr: Pr | null;
  links: Link[];
}

/** One saved view of the desktop sidebar, as a chip. */
export interface SavedView {
  name: string;
  states: SessionState[];
  unread: boolean;
  project: string | null;
  hideMain: boolean;
  hideDetached: boolean;
}

/** `GET /api/sessions` */
export interface SessionsReply {
  sessions: Session[];
  notices: number;
  views: SavedView[];
}

export interface ThinkingStep {
  kind: 'thinking';
  text: string;
}

export interface ToolStep {
  kind: 'tool';
  name: string;
  summary: string;
  input: string;
  result: string;
  failed: boolean;
}

export type Step = ThinkingStep | ToolStep;

export interface Turn {
  who: 'user' | 'agent';
  /** ISO 8601 in UTC, as the transcript wrote it. */
  at: string;
  text: string;
  steps: Step[];
}

/** `GET /api/sessions/:id/chat` when the conversation changed. */
export interface Chat {
  id: string;
  title: string;
  project: string;
  branch: string;
  state: SessionState;
  asleep: boolean;
  screen: string;
  account: boolean;
  links: Link[];
  pr: Pr | null;
  turns: Turn[];
  note: string;
  version: string;
}

/** `GET /api/sessions/:id/chat?known=<version>` when nothing changed. */
export interface ChatSame {
  same: true;
  version: string;
}

export type ChatReply = Chat | ChatSame;

/** `POST say`, `image`, `upload`. `path` only for image and upload. */
export interface SentReply {
  sent: boolean;
  waking: boolean;
  path?: string;
}

export interface Command {
  name: string;
  what: string;
  where: string;
}

export interface TreeEntry {
  name: string;
  dir: boolean;
  path: string;
  /** A git mark (`M`, `A`, `?`...) or empty. */
  change: string;
  secret: boolean;
}

export interface TreeReply {
  root: string;
  path: string;
  entries: TreeEntry[];
}

export interface FileReply {
  path?: string;
  name: string;
  lines?: number;
  stamp?: string;
  writable?: boolean;
  text: string;
  error?: string;
}

export interface SaveReply {
  saved: boolean;
  stamp: string;
}

export interface ScreenReply {
  session: string;
  rows: number;
  asleep: boolean;
  ready: boolean;
  text: string;
}

export interface Definition {
  path: string;
  line: number;
  kind: string;
  signature: string;
  doc: string;
}

export interface DefineReply {
  name: string;
  definitions: Definition[];
}

export interface GrepHit {
  path: string;
  line: number;
  text: string;
}

export interface GrepReply {
  hits: GrepHit[];
  truncated: boolean;
  error?: string;
}

export interface FindReply {
  files: { path: string }[];
}

export interface FileChange {
  path: string;
  status: string;
  untracked: boolean;
}

export interface ChangesReply {
  branch?: string;
  files: FileChange[];
  note?: string;
}

export interface Commit {
  sha: string;
  short: string;
  subject: string;
  author: string;
  when: string;
}

export interface CommitsReply {
  branch: string;
  commits: Commit[];
}

export interface CommitDetail {
  sha: string;
  subject: string;
  author: string;
  when: string;
  files: FileChange[];
}

export interface PatchReply {
  path?: string;
  patch: string;
  truncated?: boolean;
  note?: string;
}

export interface Notice {
  session: string;
  summary: string;
  project: string;
  state: SessionState;
  atMs: number;
  read: boolean;
}

export interface NoticesReply {
  notices: Notice[];
  unread: number;
}

export interface Worktree {
  repo: string;
  repoPath: string;
  dir: string;
  branch: string;
  path: string;
  main: boolean;
  taken: boolean;
}

export interface FreeChat {
  name: string;
  title: string;
  path: string;
  taken: boolean;
}

export interface InfoReply {
  version: string;
  api: number;
  host: string;
}

export interface Device {
  id: string;
  name: string;
  created: number | string;
  last_seen: number | string;
  current: boolean;
}

export interface PairReply {
  token: string;
  device: string;
}

/** The keys `POST key` accepts, the server's allow-list. */
export type KeyName =
  | 'enter'
  | 'esc'
  | 'up'
  | 'down'
  | 'left'
  | 'right'
  | 'tab'
  | 'shift-tab'
  | 'ctrl-c'
  | 'space';
