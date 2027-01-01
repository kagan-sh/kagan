declare module "kagan/jobs" {
export interface ScheduleJob { id: string; kind: "schedule"; name: string }
export interface ToolJob { id: string; kind: "tool"; name: string; input: unknown; threadId: string }
export interface InstructJob { id: string; kind: "instruct"; threadId: string; projectId: string }
export interface CommandJob { id: string; kind: "command"; command: string; threadId: string | null; projectId: string | null }
export interface CliJob { id: string; kind: "cli"; command: string; argv: string[]; cwd: string; threadId: string | null; projectId: string | null }
export interface PageJob { id: string; kind: "page"; panelId: string; message: unknown }
export interface MessageOrigin { kind: "plugin"; pluginId: string; userGesture: boolean }
export type Attachment =
  | { kind: "image"; name: string; mimeType: string; data?: string; uri?: string; size?: number }
  | { kind: "file"; name: string; uri: string; mimeType?: string; size: number }
  | { kind: "mention"; of: "folder" | "thread" | "project"; name: string; uri: string };
export interface ThreadOptionValue { value: string; name: string; description?: string }
export interface ThreadOption { id: string; name: string; category?: string; description?: string; value: string; values: ThreadOptionValue[] }
export interface ToolCall {
  id: string;
  name?: string;
  kind?: "read" | "edit" | "delete" | "move" | "search" | "execute" | "think" | "fetch" | "switch_mode" | "other";
  title?: string;
  status?: "pending" | "in_progress" | "completed" | "failed" | "interrupted";
  input?: unknown;
  output?: string;
  diff?: { path: string; old: string | null; new: string }[];
  locations?: { path: string; line: number | null }[];
  approval?: string;
}
export type EventJob =
  | { id: string; kind: "event"; type: "created"; threadId: string; projectId: string; data: null }
  | { id: string; kind: "event"; type: "started"; threadId: string; projectId: string; data: null }
  | { id: string; kind: "event"; type: "exited"; threadId: string; projectId: string; data: { code: number | null; signal: number | null } }
  | { id: string; kind: "event"; type: "stopped"; threadId: string; projectId: string; data: null }
  | { id: string; kind: "event"; type: "idle"; threadId: string; projectId: string; data: null }
  | { id: string; kind: "event"; type: "waiting"; threadId: string; projectId: string; data: null }
  | { id: string; kind: "event"; type: "failed"; threadId: string; projectId: string; data: { error: string | null } }
  | { id: string; kind: "event"; type: "archived"; threadId: string; projectId: string; data: null }
  | { id: string; kind: "event"; type: "unarchived"; threadId: string; projectId: string; data: null }
  | { id: string; kind: "event"; type: "deleted"; threadId: string; projectId: string; data: null }
  | { id: string; kind: "event"; type: "turn.started"; threadId: string; projectId: string; data: null }
  | { id: string; kind: "event"; type: "turn.ended"; threadId: string; projectId: string; data: { outcome: "completed" | "interrupted" | "failed"; error: string | null; lastAssistantMessage?: { text: string; seq: number } } }
  | { id: string; kind: "event"; type: "message"; threadId: string; projectId: string; data: { role: "user" | "agent"; text: string; attachments?: Attachment[]; messageId?: string; origin?: MessageOrigin } }
  | { id: string; kind: "event"; type: "thought"; threadId: string; projectId: string; data: { text: string; messageId?: string } }
  | { id: string; kind: "event"; type: "plan"; threadId: string; projectId: string; data: { entries: { text: string; status: "pending" | "in_progress" | "completed" }[] } }
  | { id: string; kind: "event"; type: "usage"; threadId: string; projectId: string; data: { used: number; size: number } }
  | { id: string; kind: "event"; type: "options"; threadId: string; projectId: string; data: { options: ThreadOption[] } }
  | { id: string; kind: "event"; type: "commands"; threadId: string; projectId: string; data: { commands: { name: string; description: string; hint?: string }[] } }
  | { id: string; kind: "event"; type: "tool"; threadId: string; projectId: string; data: ToolCall }
  | { id: string; kind: "event"; type: "tool.started"; threadId: string; projectId: string; data: { id: string; name: string } }
  | { id: string; kind: "event"; type: "tool.ended"; threadId: string; projectId: string; data: { id: string; status: "ok" | "error" } }
  | { id: string; kind: "event"; type: "notice"; threadId: string; projectId: string; data: { severity: "info" | "warning" | "error"; text: string } }
  | { id: string; kind: "event"; type: "rewound"; threadId: string; projectId: string; data: { beforeSeq: number } }
  | { id: string; kind: "event"; type: "answered"; threadId: string; projectId: string; data: { title: string; option: string; fields?: Record<string, unknown>; text?: string } }
  | { id: string; kind: "event"; type: "panel.closed"; threadId: null; projectId: null; data: { panelId: string } };
export type Job = ScheduleJob | ToolJob | InstructJob | EventJob | CommandJob | CliJob | PageJob;
export function next(): Promise<Job>;
export function reply(id: string, value: unknown): void;
export function fail(id: string, message: string): void;

}
declare module "kagan/panel" {
/** Sends one JSON value to this panel's page. At most 1 MiB. The page hears it as a `kagan` event. */
export function post(panelId: string, message: unknown): Promise<void>;
/** Shows an http or https address in this panel's page, or its own HTML for null. */
export function load(panelId: string, url: string | null): Promise<void>;
}
declare module "kagan/host" {
export function pluginId(): string;
export function log(level: "debug" | "info" | "warn" | "error", message: string): void;
/** Each declared setting by key. A `secret` setting is its text, or null until a person sets it. */
export function settings(): Record<string, unknown>;
export function context(): { threadId?: string; projectId?: string; focused: boolean; theme: 'light' | 'dark'; props?: unknown };
export function onContextChanged(): Promise<ReturnType<typeof context>>;
/** The Workbench color roles as `#rrggbb` strings. */
export interface WorkbenchColors { bg: string; sky: string; surface: string; sidebar: string; raised: string; hover: string; ink: string; muted: string; line: string; accent: string; action: string; actionInk: string; focus: string; needs: string; working: string; failed: string; idle: string; added: string; selection: string; input: string }
/** The live Workbench theme. `cssVars` maps every CSS custom property served at `/__kagan/theme.css` to its exact value. */
export interface WorkbenchTheme { id: string; mode: 'light' | 'dark'; colors: WorkbenchColors; cssVars: Record<string, string> }
/** The live Workbench theme. On a theme change the page's `/__kagan/theme.css` updates and `onContextChanged()` resolves, so re-read it then. */
export function theme(): WorkbenchTheme;
export function threadOnScreen(threadId: string): boolean;
export function openThread(threadId: string): Promise<void>;
/** Opens New Thread scoped to `projectId`, or the default project when omitted; rejects a project that does not exist. */
export function openNewThread(options?: { projectId?: string }): Promise<void>;
/** Shows a panel this plugin declares, placed left, center or right. Resolves when it is on screen. */
export function openPanel(panelId: string, props?: unknown): Promise<void>;
/** Opens a URL in the system browser. Needs `powers.openUrl`. */
export function openUrl(url: string): Promise<void>;
export function toast(message: string, action?: { label: string; command: string }): Promise<void>;
/** Pastes one line of text into a shown thread's program terminal, without pressing Enter. At most 1 MiB. Needs the `threads` area. */
export function pasteIntoThread(threadId: string, text: string): Promise<void>;
/** Writes a PNG to the clipboard. `pngBase64` is standard base64, at most 8 MiB decoded. Needs `powers.clipboard.write`. On Linux it fails: png clipboard is not available on this platform. */
export function writeClipboardPng(pngBase64: string): void;
/**
 * Sets this plugin's one line in the activity strip, or hides it with null.
 * Plain text, one line, at most 120 characters. `tone` is quiet, busy, needs or failed.
 * `tooltip` is plain text shown when the line is hovered. Needs `ui.status` in kagan.json;
 * clicking the line runs the command that `ui.status.command` names.
 */
export function setStatus(
  text: string | null,
  options?: {
    tone?: "quiet" | "busy" | "needs" | "failed";
    tooltip?: string;
  },
): void;
/**
 * Sets whether one of this plugin's `"kind": "toggle"` commands is on for a thread,
 * or for every thread when `threadId` is omitted. Omitted state defaults to off.
 */
export function setCommandState(
  commandId: string,
  options: { on: boolean; threadId?: string },
): void;
/**
 * Sets one of this plugin's command labels for a thread, or for every thread when
 * `threadId` is omitted. Plain text, one line, at most 40 characters.
 */
export function setCommandTitle(
  commandId: string,
  text: string,
  options?: { threadId?: string },
): void;

}
declare module "fs/promises" {
export function readFile(path: string, encoding?: string | { encoding: string }): Promise<string | Uint8Array>;
export function writeFile(path: string, data: string | Uint8Array): Promise<void>;
export function mkdir(path: string, options?: { recursive?: boolean }): Promise<void>;
export function readdir(path: string, options?: { withFileTypes?: boolean }): Promise<string[] | { name: string; isFile(): boolean; isDirectory(): boolean; isSymbolicLink(): boolean }[]>;
export function stat(path: string): Promise<{ isFile(): boolean; isDirectory(): boolean; isSymbolicLink(): boolean; size: number; mtimeMs: number }>;
export function unlink(path: string): Promise<void>;
export function rename(from: string, to: string): Promise<void>;
export function exists(path: string): Promise<boolean>;
}
declare module "kagan/process" {
export function run(program: string, args: string[], options?: { cwd?: string; stdin?: string; timeoutMs?: number; env?: Record<string, string> }): Promise<{ exitCode: number | null; stdout: string; stderr: string }>;
}
declare module "kagan/downloads" {
export function download(url: string, dest: string, options: { sha256: string; maxBytes?: number }): Promise<{ bytes: number; sha256: string; url: string }>;
}
declare module "kagan/sidecar" {
export type SidecarState = "starting" | "running" | "restarting" | "stopped" | "failed";
export type SidecarReason = "crashed" | "port-busy" | "invalid";
export type SidecarStatus = { seq: number; program: string; state: SidecarState; port: number; pid: number | null; restarts: number; exitCode: number | null; reason: SidecarReason | null; tail: string };
export function start(program: string, args: string[], options: { port: number; env?: Record<string, string> }): Promise<SidecarStatus>;
export function stop(): Promise<void>;
export function status(): SidecarStatus | null;
export function changed(afterSeq: number): Promise<SidecarStatus>;

}
declare module "kagan/threads" {
export type Status = "pending" | "idle" | "starting" | "active" | "stopping" | "error";
export interface Thread {
  id: string; projectId: string; environmentId: string | null; title: string;
  /** The command name of a known agent kagan bundles a mark for, such as "claude" or "grok", else null. Never the program line. */
  agent: string | null;
  /** Path of the agent's bundled mark; a page draws its own terminal icon when it is null. */
  agentMark: string | null;
  status: Status; visibility: "visible" | "hidden";
  parentThreadId: string | null; lifecycleOwnerThreadId: string | null;
  sectionId: string | null; pinned: boolean; lastReadAt: number | null;
  latestAttentionAt: number; archivedAt: number | null; createdAt: number; updatedAt: number;
}
export type Indicator = "needs" | "failed" | "working" | "ended" | "unread" | "idle";
export interface SidebarThread extends Thread {
  /** Host-resolved from the same precedence as the built-in sidebar: needs > failed > working > ended > unread > idle. */
  indicator: Indicator;
  /** The host's accessible label for `indicator`: "needs you", "failed", "busy", "ended", "done", or "idle". */
  indicatorLabel: string;
}
export interface Project { id: string; kind: "standard" | "personal"; name: string; path: string; gitRemoteUrl: string | null; sort: number }
export interface Environment { id: string; projectId: string; path: string; status: "creating" | "provisioning" | "ready" | "error" | "destroyed"; provider: "project" | "worktree" | "personal"; branch: string | null; baseBranch: string | null; retireAt: number | null; error?: string }
export interface Sidebar { projects: Project[]; sections: { id: string; name: string }[]; threads: SidebarThread[] }
export type EnvironmentSpec = { kind: "project-default" } | { kind: "reuse"; environmentId: string } | { kind: "worktree"; baseBranch?: string; branch?: string } | { kind: "personal" };
export interface Spawn { projectId: string; program: string; link?: "terminal" | "acp"; title?: string; environment: EnvironmentSpec; visibility?: "visible" | "hidden"; parentThreadId?: string; lifecycleOwnerThreadId?: string; quiet?: boolean; options?: Record<string, string>; prompt?: string; metadata?: unknown }
export type DiffScope = "uncommitted" | "branch" | "commit";
export interface DiffFile { path: string; oldPath: string | null; added: number; removed: number; binary: boolean; status: "added" | "modified" | "deleted" | "renamed" }
export interface Changes { files: DiffFile[]; added: number; removed: number; base: string | null; repository: boolean }
export interface DiffLine { kind: "context" | "add" | "remove"; old: number | null; new: number | null; text: string }
export interface Diff { path: string; revision: string; binary: boolean; truncated: boolean; tooLarge: boolean; hunks: { oldStart: number; newStart: number; lines: DiffLine[] }[]; file: string | null; added: number; removed: number }
export interface Event { threadId: string; seq: number; type: string; at: number; data?: unknown }
export interface PendingInteractionOption { id: string; label: string; description?: string; role?: "primary" | "safe" | "destructive" }
export interface PendingInteraction { id: string; title: string; options: PendingInteractionOption[] }
export function get(id: string): Promise<Thread>;
export function list(options?: { projectId?: string; archived?: boolean; limit?: number; before?: number }): Promise<Thread[]>;
export function spawn(options: Spawn): Promise<Thread>;
export function stop(id: string): Promise<void>;
/** Run a stopped thread's program again in its folder, like `kg thread start-again`. */
export function startAgain(id: string): Promise<Thread>;
/** Types `text` into the running program and presses Enter. At most 1 MiB. */
export function send(id: string, text: string): Promise<void>;
/** Sends only while idle; a busy ACP thread may queue when `queueIfBusy` is true. */
export function sendIfIdle(id: string, text: string, options?: { queueIfBusy?: boolean }): Promise<{ sent: boolean; queued: boolean; reason?: string }>;
export interface QueuedMessage { id: number; text: string; attachments?: import("kagan/jobs").Attachment[] }
/** Waiting chat messages, oldest first. A terminal thread is refused. */
export function queue(id: string): Promise<QueuedMessage[]>;
/** Removes the waiting message `messageId` from the chat queue, so it is never sent. */
export function unqueue(id: string, messageId: string): Promise<void>;
/** The program's kept scrollback as plain text, at most 256 KiB. */
export function output(id: string): Promise<{ output: string }>;
export function archive(id: string): Promise<void>;
export function unarchive(id: string): Promise<void>;
export function remove(id: string): Promise<void>;
export function setPinned(id: string, pinned: boolean): Promise<void>;
/** Sets one of a running chat agent's safe options; a dangerous permission mode is refused. */
export function setOption(id: string, option: string, value: string): Promise<void>;
/** Stores the trimmed title once and returns the thread. A thread spawned with a title, or renamed already, keeps it and the call fails. */
export function rename(id: string, title: string): Promise<Thread>;
/** Moves the thread under `parentId`, or detaches it when null. */
export function reparent(childId: string, parentId: string | null): Promise<Thread>;
export function markRead(id: string): Promise<void>;
/** Pending questions and approvals on this thread, read-only. */
export function pendingInteractions(id: string): Promise<PendingInteraction[]>;
export function metadata(id: string): Promise<unknown>;
export function setMetadata(id: string, value: unknown): Promise<void>;
export function events(id: string, options: { afterSeq?: number; limit?: number; order?: "asc" | "desc" }): Promise<Event[]>;
export function waitEvent(id: string, options: { type: string; afterSeq?: number; timeoutMs: number }): Promise<Event | null>;
export function wait(id: string, options: { timeoutMs: number }): Promise<"waiting" | "exited" | "failed" | "not-busy" | "timeout">;
export type AskField =
  | { type: "string"; id: string; label: string; placeholder?: string; default?: string }
  | { type: "boolean"; id: string; label: string; default?: boolean }
  | { type: "number"; id: string; label: string; default?: number }
  | { type: "select"; id: string; label: string; choices: { id: string; label: string }[]; default?: string; required?: boolean };
/** Ask the person and wait for their answer. Each option takes an optional one-line description; `other` adds a free-text row. A dismissed question answers `cancel`. */
export function ask(id: string, title: string, options: { id: string; label: string; description?: string }[], fields?: AskField[], other?: boolean): Promise<AskAnswer>;
export type AskAnswer = { option: string; text: string };
export function sidebar(): Sidebar;
/** Changed files of a thread in this window's thread list. */
export function changes(id: string, scope: DiffScope): Promise<Changes>;
/** One changed file's patch, and its new side when that fits. */
export function diff(id: string, scope: DiffScope, path: string): Promise<Diff>;
export function projects(): Promise<Project[]>;
export function project(id: string): Promise<Project>;
export function environment(id: string): Promise<Environment>;
export function restoreEnvironment(threadId: string): Promise<Environment>;

}
declare module "kagan/database" {
export type Parameter = null | boolean | number | string | number[];
export interface Statement { sql: string; params?: Parameter[] }
export function migrate(statements: string[]): Promise<void>;
export function query(sql: string, params: Parameter[]): Promise<Record<string, unknown>[]>;
export function run(sql: string, params: Parameter[]): Promise<{ changes: number; lastId: number }>;
export function transaction(statements: Statement[]): Promise<void>;
}
declare module "kagan/browser" {
export interface View {
  threadId: string;
  thread: string;
  url: string;
  title: string;
  shown: boolean;
}
export interface Control {
  ref: number;
  role: string;
  name: string;
  context?: string;
  value?: string;
  focused: boolean;
  disabled: boolean;
  checked?: boolean;
}
export interface Snapshot {
  url: string;
  title: string;
  controls: Control[];
  text: string;
  truncated: boolean;
}
/** Gives this thread the Browser tab and loads `url`. */
export function open(threadId: string, url: string): Promise<View>;
export function status(threadId: string): Promise<View>;
export function snapshot(threadId: string): Promise<Snapshot>;
export function goto(threadId: string, url: string): Promise<void>;
export function back(threadId: string): Promise<void>;
export function forward(threadId: string): Promise<void>;
export function reload(threadId: string): Promise<void>;
/** `ref` is a whole number from the latest snapshot. */
export function click(threadId: string, ref: number): Promise<void>;
/** Writes `text` into the control. There is no file argument. */
export function fill(threadId: string, ref: number, text: string): Promise<void>;
export function type(threadId: string, text: string): Promise<void>;
export function press(threadId: string, key: string): Promise<void>;
export function select(threadId: string, ref: number, option: string): Promise<void>;
export function scroll(threadId: string, dy: number): Promise<void>;
export function close(threadId: string): Promise<void>;

}
declare module "kagan/programs" {
export interface SavedProgramInput {
  name: string;
  line: string;
  acp?: boolean;
  /** Relative path to a cached .svg file inside process.dataDir (at most 64 KiB). */
  icon?: string;
}

export interface ProgramEntry {
  command: string;
  label: string;
  source: "known" | "shell" | "saved";
  installed: boolean;
  pinned: boolean;
  acp: boolean;
}

export function list(): Promise<ProgramEntry[]>;
export function save(input: SavedProgramInput): Promise<void>;
export function remove(name: string): Promise<void>;

}
declare module "os" {
  export function platform(): string;
  export function arch(): string;
  export function homedir(): string;
  export function tmpdir(): string;
  export const EOL: string;
  const os: { platform: typeof platform; arch: typeof arch; homedir: typeof homedir; tmpdir: typeof tmpdir; EOL: string };
  export default os;
}
declare module "process" {
  export const env: Record<string, string | undefined>;
  export const platform: string;
  export const arch: string;
  export const dataDir: string;
  const process: { env: Record<string, string | undefined>; platform: string; arch: string; dataDir: string };
  export default process;
}
declare const process: { env: Record<string, string | undefined>; platform: string; arch: string; dataDir: string };
declare module "crypto" {
  export function randomBytes(size: number): Uint8Array;
  export function randomUUID(): string;
  export function getRandomValues<T extends ArrayBufferView>(array: T): T;
  export function createHash(algorithm: "sha256"): { update(data: string | Uint8Array, encoding?: string): { digest(encoding?: string): string | Uint8Array }; digest(encoding?: string): string | Uint8Array };
  const crypto: { randomBytes: typeof randomBytes; randomUUID: typeof randomUUID; getRandomValues: typeof getRandomValues; createHash: typeof createHash };
  export default crypto;
}
declare module "console" {
  const console: Console;
  export default console;
}
declare function setTimeout(callback: (...args: unknown[]) => void, delay?: number, ...args: unknown[]): number;
declare function clearTimeout(id: number): void;
declare function setInterval(callback: (...args: unknown[]) => void, delay?: number, ...args: unknown[]): number;
declare function clearInterval(id: number): void;
declare function queueMicrotask(callback: () => void): void;
declare class TextEncoder {
  readonly encoding: string;
  encode(input?: string): Uint8Array;
  encodeInto(source: string, destination: Uint8Array): { read: number; written: number };
}
declare class TextDecoder {
  constructor(label?: string, options?: { fatal?: boolean; ignoreBOM?: boolean });
  readonly encoding: string;
  readonly fatal: boolean;
  readonly ignoreBOM: boolean;
  decode(input?: ArrayBuffer | ArrayBufferView): string;
}
declare interface Response {
  readonly status: number;
  readonly ok: boolean;
  readonly url: string;
  readonly headers: { get(name: string): string | null; has(name: string): boolean };
  text(): Promise<string>;
  json(): Promise<unknown>;
  arrayBuffer(): Promise<ArrayBuffer>;
  bytes(): Promise<Uint8Array>;
}
declare function fetch(input: string, init?: { method?: string; headers?: Record<string, string>; body?: string | Uint8Array }): Promise<Response>;
declare const localStorage: {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
  clear(): void;
};
declare const crypto: {
  randomBytes(size: number): Uint8Array;
  randomUUID(): string;
  getRandomValues<T extends ArrayBufferView>(array: T): T;
  createHash(algorithm: "sha256"): { update(data: string | Uint8Array, encoding?: string): { digest(encoding?: string): string | Uint8Array }; digest(encoding?: string): string | Uint8Array };
};
declare const console: Console;
