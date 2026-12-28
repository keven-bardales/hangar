// Response shapes of Hangar's phone API, transcribed from `crates/hangar-core/src/phone.rs`
// (the `json!` bodies of each route). Field names are exactly what the server sends.

import type { Line } from './terminal';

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
  /** From here on, missing on an older Hangar. */
  title?: string;
  review?: 'approved' | 'changes-requested' | 'review-required' | null;
  checks?: { passing: number; failing: number; running: number; failed: string[] };
}

/** The numbered question an agent has on its terminal. */
export interface Question {
  text: string;
  options: { digit: number; label: string }[];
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
  /** An empty terminal, with no agent. Missing on an older Hangar. */
  shell?: boolean;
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
  /** From here on, missing on an older Hangar. */
  question?: Question | null;
  /** What the agent's last message asks him for. */
  need?: string | null;
  /** The agent's own line on how far it got. */
  line?: string | null;
  model?: string | null;
  /** How full the context window is, 0 to 100. */
  context?: number | null;
  /** Its subagents at work, null when none is. */
  agents?: AgentsAtWork | null;
}

export interface AgentsAtWork {
  running: number;
  /** When the one that works the longest started, by the computer's clock. */
  sinceMs: number;
  /** How many wrote nothing for a while. */
  quiet: number;
}

/** A subagent of a session. */
export interface Subagent {
  session: string;
  id: string;
  name: string;
  kind: string | null;
  state: 'running' | 'finished' | 'failed' | 'stopped';
  doing: string | null;
  tools: number;
  startedMs: number;
  lastMs: number;
  /** The subagent that started it. */
  parent: string | null;
  /** It waits for a subagent of its own. */
  waiting: boolean;
  /** It wrote nothing for a while: a long command, or stuck. */
  quiet: boolean;
}

/** `GET /api/agents` */
export interface AgentsReply {
  /** The computer's clock, which the ages are counted from. */
  nowMs: number;
  agents: Subagent[];
}

/** One saved view of the desktop sidebar, as a chip. */
export interface SavedView {
  name: string;
  states: SessionState[];
  unread: boolean;
  project: string | null;
  hideMain: boolean;
  hideDetached: boolean;
  /** The view as the desktop draws it. A Hangar from before it was sent leaves it out. */
  groups?: ViewGroup[];
}

/** A run of sessions under one heading, already filtered and in order. */
export interface ViewGroup {
  title: string | null;
  ids: string[];
}

/** `GET /api/sessions` */
export interface SessionsReply {
  sessions: Session[];
  notices: number;
  views: SavedView[];
  /** The desktop's sidebar as it is now. Missing on an older Hangar, like `version`. */
  desktop?: ViewGroup[];
  /** The session of "Mi computadora"; null while there is none, missing on an older Hangar. */
  computer?: string | null;
  version?: string;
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
  /** The background task whose end this answers. Only on the first turn after it. */
  notice?: { title: string; failed: boolean };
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
  question?: Question | null;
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

/** `GET /api/sessions/:id/live`: the terminal as it is drawn. */
export interface LiveReply {
  version: string;
  asleep: boolean;
  /** An empty terminal, with no agent. */
  shell: boolean;
  cols?: number;
  lines: Line[];
  /** The cursor's row in `lines` and its column; null while a program hides it. */
  cursor?: [number, number] | null;
  fg?: string;
  bg?: string;
}

/** `GET /api/lock` */
export interface LockReply {
  on: boolean;
  unlocked: boolean;
  credential: string | null;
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
  /** Lines, missing for a binary file and on an older Hangar. */
  added?: number;
  removed?: number;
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
  /** The computer can turn a recording into text. Missing on an older Hangar. */
  dictation?: boolean;
}

export interface Device {
  id: string;
  name: string;
  created: number | string;
  last_seen: number | string;
  current: boolean;
}

/** `POST /api/push`: a browser's subscription on, off, or one notice to try it. */
export type PushBody =
  | { do: 'on'; endpoint: string; p256dh: string; auth: string; origin: string; all: boolean }
  | { do: 'off' | 'test'; endpoint: string };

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

/** A screenshot, video or PDF the session produced. */
export interface EvidenceFile {
  path: string;
  name: string;
  kind: 'image' | 'video' | 'pdf';
  atMs: number;
}

/** Claude Code's permission modes, by their names in its settings. */
export type PermissionMode = 'default' | 'acceptEdits' | 'plan' | 'auto' | 'dontAsk' | 'bypassPermissions';

/** `GET /api/sessions/:id/agent` */
export interface AgentReply {
  asleep: boolean;
  model: string | null;
  /** Null while a question or a menu covers the line that says it. */
  mode: PermissionMode | null;
  /** The ones to offer. Which of them this agent has is known by trying. */
  modes: PermissionMode[];
  /** The other accounts of `~/.claude-accounts.json`, empty with only one. */
  accounts: string[];
  /** It has a conversation to copy. */
  fork: boolean;
}

/** A file the agent's messages name by its whole path, for him to take. */
export interface DownloadFile {
  path: string;
  name: string;
  bytes: number;
  atMs: number;
}

export interface EvidenceReply {
  files: EvidenceFile[];
  /** Missing on an older Hangar. */
  downloads?: DownloadFile[];
  artifacts: Link[];
}

/** What starting a session answers. `asked` says Hangar will send the first message itself. */
export interface StartReply {
  asked?: boolean;
}
