import type { FileEntry } from '../rename'

/** The order files appear in after a scan, the same on every platform. */
export function sortByPath(files: FileEntry[]): FileEntry[] {
  return files.sort((a, b) => a.path.localeCompare(b.path, 'en', { numeric: true }))
}
