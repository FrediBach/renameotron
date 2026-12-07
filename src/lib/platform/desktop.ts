import { Channel, invoke } from '@tauri-apps/api/core'
import type { FileEntry } from '../rename'
import { sortByPath } from './sort'
import type { FolderRoot, Platform, RenameResult } from './types'

/** A folder picked in the desktop app. Rust keeps its absolute path; the web view only sees the ID. */
interface DesktopFolder extends FolderRoot {
  id: string
}

interface ScannedFile {
  path: string
  name: string
  size: number
  type: string
  lastModified: number
  metadata: FileEntry['metadata']
  identity: string
}

interface Progress {
  done: number
  total: number
}

function progressChannel(onProgress?: (completed: number, total: number) => void) {
  const channel = new Channel<Progress>()
  channel.onmessage = ({ done, total }) => {
    try { onProgress?.(done, total) } catch { /* Progress observers cannot change disk-operation outcomes. */ }
  }
  return channel
}

const folderId = (root: FolderRoot) => (root as DesktopFolder).id

export const desktopPlatform: Platform = {
  kind: 'desktop',
  pickDirectory: () => invoke<DesktopFolder | null>('pick_folder'),
  async scanDirectory(root, recursive, onProgress) {
    const rootId = folderId(root)
    const files = await invoke<ScannedFile[]>('scan_directory', { rootId, recursive, onProgress: progressChannel(onProgress) })
    return sortByPath(files.map(({ identity, ...file }) => ({ ...file, id: `${rootId}:${file.path}`, source: identity })))
  },
  async applyRenamePlan(root, rows, method, onProgress) {
    const ready = rows.filter(row => row.status === 'ready')
    if (!ready.length) return { results: [] }
    const results = await invoke<RenameResult[]>('apply_rename_plan', {
      rootId: folderId(root),
      method,
      rows: ready.map(({ file, targetPath }) => ({
        source: file.path, target: targetPath, identity: file.source, size: file.size, lastModified: file.lastModified,
      })),
      onProgress: progressChannel(onProgress),
    })
    return { results }
  },
  saveTextFile: (name, contents) => invoke<boolean>('save_text_file', { name, contents }),
  copyText: text => invoke<void>('copy_text', { text }),
  // Links open the website, which anyone can use, not the app's internal page.
  shareBaseUrl: () => 'https://renameotron.com/',
}
