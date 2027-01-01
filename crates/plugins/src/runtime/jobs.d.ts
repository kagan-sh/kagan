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
