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
/** Adds a note to the review on screen, when this plugin draws it. kagan's footer sends or discards it. */
export function addComment(comment: { path: string; side?: 'old' | 'new'; start: number; end: number; text: string }): Promise<void>;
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
