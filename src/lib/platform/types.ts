import type { FileEntry, RenameRow } from '../rename'

export interface RenameResult {
  source: string
  destination: string
  success: boolean
  error?: string
}

export type RenameMethod = 'native' | 'copy'

/** An opened folder. Each platform keeps its own private details behind this. */
export interface FolderRoot {
  readonly name: string
}

/**
 * Everything the UI needs from the host: the web build uses browser APIs, the
 * desktop build uses native commands. Paths in FileEntry and RenameRow are
 * always relative to the opened folder and use forward slashes.
 */
export interface Platform {
  readonly kind: 'web' | 'desktop'
  /** Resolves to null when the user cancels. Call directly from a click handler. */
  pickDirectory(): Promise<FolderRoot | null>
  /** A complete snapshot, never a silently truncated listing. No files are modified. */
  scanDirectory(root: FolderRoot, recursive: boolean, onProgress?: (completed: number, total: number) => void): Promise<FileEntry[]>
  /** Preflights the whole plan, then stops at the first failure. */
  applyRenamePlan(
    root: FolderRoot,
    rows: RenameRow[],
    method: RenameMethod,
    onProgress?: (completed: number, total: number) => void,
  ): Promise<{ results: RenameResult[] }>
  /** Resolves to false when the user cancels. */
  saveTextFile(name: string, contents: string, type: string): Promise<boolean>
  /** Rejects when clipboard access is unavailable or denied. */
  copyText(text: string): Promise<void>
  /** The page URL that share links are built on. */
  shareBaseUrl(): string
}
