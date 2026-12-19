export type SidecarState = "starting" | "running" | "restarting" | "stopped" | "failed";
export type SidecarReason = "crashed" | "port-busy" | "invalid";
export type SidecarStatus = { seq: number; program: string; state: SidecarState; port: number; pid: number | null; restarts: number; exitCode: number | null; reason: SidecarReason | null; tail: string };
export function start(program: string, args: string[], options: { port: number; env?: Record<string, string> }): Promise<SidecarStatus>;
export function stop(): Promise<void>;
export function status(): SidecarStatus | null;
export function changed(afterSeq: number): Promise<SidecarStatus>;
