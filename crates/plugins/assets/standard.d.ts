declare module "path" {
  export function join(...parts: string[]): string;
  export function resolve(...parts: string[]): string;
  export function normalize(path: string): string;
  export function isAbsolute(path: string): boolean;
  export function dirname(path: string): string;
  export function basename(path: string, suffix?: string): string;
  export function extname(path: string): string;
  export function relative(from: string, to: string): string;
  export function parse(path: string): { root: string; dir: string; base: string; ext: string; name: string };
  export function format(path: { root?: string; dir?: string; base?: string; ext?: string; name?: string }): string;
  export const sep: string;
  export const delimiter: string;
  const path: { join: typeof join; resolve: typeof resolve; normalize: typeof normalize; isAbsolute: typeof isAbsolute; dirname: typeof dirname; basename: typeof basename; extname: typeof extname; relative: typeof relative; parse: typeof parse; format: typeof format; sep: string; delimiter: string };
  export default path;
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
  decode(input?: ArrayBuffer | ArrayBufferView, options?: { stream?: boolean }): string;
}
declare class URLSearchParams {
  constructor(init?: string | URLSearchParams | Record<string, string> | [string, string][]);
  readonly size: number;
  append(name: string, value: string): void;
  delete(name: string): void;
  get(name: string): string | null;
  getAll(name: string): string[];
  has(name: string): boolean;
  set(name: string, value: string): void;
  sort(): void;
  toString(): string;
  entries(): IterableIterator<[string, string]>;
  keys(): IterableIterator<string>;
  values(): IterableIterator<string>;
  forEach(callback: (value: string, key: string, parent: URLSearchParams) => void, thisArg?: unknown): void;
  [Symbol.iterator](): IterableIterator<[string, string]>;
}
declare class URL {
  constructor(input: string, base?: string);
  href: string;
  readonly origin: string;
  protocol: string;
  username: string;
  password: string;
  host: string;
  hostname: string;
  port: string;
  pathname: string;
  search: string;
  readonly searchParams: URLSearchParams;
  hash: string;
  toString(): string;
  toJSON(): string;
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
declare function fetch(input: string | URL, init?: { method?: string; headers?: Record<string, string>; body?: string | Uint8Array }): Promise<Response>;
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
