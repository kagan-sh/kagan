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
