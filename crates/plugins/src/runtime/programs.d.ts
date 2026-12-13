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
