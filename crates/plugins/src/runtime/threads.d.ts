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
