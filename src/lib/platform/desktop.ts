import { Channel, invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import type { FileEntry } from '../rename'
import { sortByPath } from './sort'
import type { FolderRoot, Platform, RenameResult, UndoToken } from './types'

/** A folder opened in the desktop app. Rust keeps its absolute path; the web view only sees the ID. */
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

/** A rename request for Rust: the file must still match what the scan saw. */
interface MoveRow {
  source: string
  target: string
  identity: unknown
  size: number
  lastModified: number
}

interface DesktopUndo extends UndoToken {
  rootId: string
  rows: MoveRow[]
  folders: string[]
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
    const rootId = folderId(root)
    const moves: MoveRow[] = ready.map(({ file, targetPath }) => ({
      source: file.path, target: targetPath, identity: file.source, size: file.size, lastModified: file.lastModified,
    }))
    const results = await invoke<RenameResult[]>('apply_rename_plan', { rootId, method, rows: moves, onProgress: progressChannel(onProgress) })
    // A native rename keeps the file's identity, size, and date, so it can be reversed
    // with the same safety checks. Copies are new files and are not undoable.
    const done = results.flatMap((result, index) => result.success ? [{ ...moves[index], source: result.destination, target: result.source }] : [])
    if (method !== 'native' || !done.length) return { results }
    const undo: DesktopUndo = { count: done.length, rootId, rows: done.reverse(), folders: results.flatMap(result => result.createdFolders ?? []) }
    return { results, undo }
  },
  async undoRenames(root, token, onProgress) {
    const undo = token as DesktopUndo
    if (undo.rootId !== folderId(root)) throw new Error('This rename belongs to another folder.')
    const results = await invoke<RenameResult[]>('undo_renames', { rootId: undo.rootId, rows: undo.rows, folders: undo.folders, onProgress: progressChannel(onProgress) })
    return { results }
  },
  setWatchedFolder: (root, recursive) => invoke<void>('watch_folder', { rootId: root ? folderId(root) : null, recursive }),
  reveal: (root, path) => invoke<void>('reveal', { rootId: folderId(root), path: path ?? null }),
  openExternal: url => invoke<void>('open_external', { url }),
  listen(events) {
    const subscriptions: Array<Promise<UnlistenFn>> = [
      listen<DesktopFolder>('folder-opened', event => events.folderOpened(event.payload)),
      listen<string>('open-failed', event => events.openFailed(event.payload)),
      listen('folder-changed', () => events.folderChanged()),
      listen<string>('menu', event => events.menu(event.payload)),
      listen<boolean>('drag-hover', event => events.dragHover(event.payload)),
    ]
    return () => { for (const subscription of subscriptions) void subscription.then(unlisten => unlisten()) }
  },
  saveTextFile: (name, contents) => invoke<boolean>('save_text_file', { name, contents }),
  copyText: text => invoke<void>('copy_text', { text }),
  // Links open the website, which anyone can use, not the app's internal page.
  shareBaseUrl: () => 'https://renameotron.com/',
}
