import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { RenameRow } from '../rename'

const ipc = vi.hoisted(() => ({
  invoke: vi.fn(),
  channels: [] as Array<{ onmessage?: (message: unknown) => void }>,
  listeners: new Map<string, (event: { payload: unknown }) => void>(),
  unlisten: vi.fn(),
}))

vi.mock('@tauri-apps/api/event', () => ({
  listen: async (name: string, handler: (event: { payload: unknown }) => void) => {
    ipc.listeners.set(name, handler)
    return ipc.unlisten
  },
}))

vi.mock('@tauri-apps/api/core', () => ({
  invoke: ipc.invoke,
  isTauri: () => false,
  Channel: class {
    onmessage?: (message: unknown) => void
    constructor() { ipc.channels.push(this) }
  },
}))

const { desktopPlatform } = await import('./desktop')

const folder = { id: 'folder-1', name: 'Photos' }
const scanned = (path: string) => ({
  path, name: path.split('/').at(-1)!, size: 42, type: 'image/jpeg', lastModified: 1_700_000_000_000, metadata: { width: 6240 }, identity: `16777232:${path.length}`,
})

beforeEach(() => {
  ipc.invoke.mockReset()
  ipc.unlisten.mockReset()
  ipc.channels.length = 0
  ipc.listeners.clear()
})

describe('desktop platform', () => {
  it('opens folders by ID and treats a cancelled picker as no selection', async () => {
    ipc.invoke.mockResolvedValueOnce(folder).mockResolvedValueOnce(null)
    await expect(desktopPlatform.pickDirectory()).resolves.toEqual(folder)
    await expect(desktopPlatform.pickDirectory()).resolves.toBeNull()
    expect(ipc.invoke).toHaveBeenCalledWith('pick_folder')
  })

  it('maps scanned files to stable entries in natural path order and reports progress', async () => {
    const progress = vi.fn()
    ipc.invoke.mockImplementationOnce(async () => {
      ipc.channels[0].onmessage?.({ done: 2, total: 3 })
      return [scanned('IMG_10.jpg'), scanned('nested/IMG_1.jpg'), scanned('IMG_9.jpg')]
    })
    const files = await desktopPlatform.scanDirectory(folder, true, progress)
    expect(ipc.invoke).toHaveBeenCalledWith('scan_directory', { rootId: 'folder-1', recursive: true, onProgress: ipc.channels[0] })
    expect(files.map(file => file.path)).toEqual(['IMG_9.jpg', 'IMG_10.jpg', 'nested/IMG_1.jpg'])
    expect(files[0]).toEqual({
      id: 'folder-1:IMG_9.jpg', path: 'IMG_9.jpg', name: 'IMG_9.jpg', size: 42, type: 'image/jpeg', lastModified: 1_700_000_000_000, metadata: { width: 6240 }, source: '16777232:9',
    })
    expect(progress).toHaveBeenCalledWith(2, 3)
  })

  it('sends only ready rows, with the scanned identity, to the native rename', async () => {
    ipc.invoke.mockResolvedValueOnce([scanned('a.jpg'), scanned('b.jpg')])
    const [a, b] = await desktopPlatform.scanDirectory(folder, false)
    const rows: RenameRow[] = [
      { file: a, targetPath: 'archive/a.jpg', status: 'ready' },
      { file: b, targetPath: 'b.jpg', status: 'unchanged' },
    ]
    const results = [{ source: 'a.jpg', destination: 'archive/a.jpg', success: true }]
    ipc.invoke.mockResolvedValueOnce(results)
    await expect(desktopPlatform.applyRenamePlan(folder, rows, 'copy')).resolves.toEqual({ results })
    expect(ipc.invoke).toHaveBeenLastCalledWith('apply_rename_plan', {
      rootId: 'folder-1',
      method: 'copy',
      rows: [{ source: 'a.jpg', target: 'archive/a.jpg', identity: '16777232:5', size: 42, lastModified: 1_700_000_000_000 }],
      onProgress: ipc.channels.at(-1),
    })
  })

  it('does not call the native rename for an empty plan', async () => {
    await expect(desktopPlatform.applyRenamePlan(folder, [], 'native')).resolves.toEqual({ results: [] })
    expect(ipc.invoke).not.toHaveBeenCalled()
  })

  it('ignores failing progress observers', async () => {
    ipc.invoke.mockImplementationOnce(async () => {
      ipc.channels[0].onmessage?.({ done: 1, total: 1 })
      return []
    })
    await expect(desktopPlatform.scanDirectory(folder, false, () => { throw new Error('observer failed') })).resolves.toEqual([])
  })

  it('shares links to the website and routes clipboard and saving through native commands', async () => {
    expect(desktopPlatform.shareBaseUrl()).toBe('https://renameotron.com/')
    ipc.invoke.mockResolvedValueOnce(undefined).mockResolvedValueOnce(false)
    await desktopPlatform.copyText('https://renameotron.com/#rule')
    await expect(desktopPlatform.saveTextFile('receipt.json', '[]', 'application/json')).resolves.toBe(false)
    expect(ipc.invoke).toHaveBeenNthCalledWith(1, 'copy_text', { text: 'https://renameotron.com/#rule' })
    expect(ipc.invoke).toHaveBeenNthCalledWith(2, 'save_text_file', { name: 'receipt.json', contents: '[]' })
  })

  it('offers to undo the successful part of a native rename, newest first', async () => {
    ipc.invoke.mockResolvedValueOnce([scanned('a.jpg'), scanned('b.jpg'), scanned('c.jpg')])
    const files = await desktopPlatform.scanDirectory(folder, false)
    const rows: RenameRow[] = files.map((file, index) => ({ file, targetPath: `new/${index}.jpg`, status: 'ready' }))
    ipc.invoke.mockResolvedValueOnce([
      { source: 'a.jpg', destination: 'new/0.jpg', success: true, createdFolders: ['new'] },
      { source: 'b.jpg', destination: 'new/1.jpg', success: true },
      { source: 'c.jpg', destination: 'new/2.jpg', success: false, error: 'Disk full' },
    ])
    const { undo } = await desktopPlatform.applyRenamePlan(folder, rows, 'native')
    expect(undo?.count).toBe(2)
    ipc.invoke.mockResolvedValueOnce([])
    await desktopPlatform.undoRenames!(folder, undo!)
    expect(ipc.invoke).toHaveBeenLastCalledWith('undo_renames', {
      rootId: 'folder-1',
      rows: [
        { source: 'new/1.jpg', target: 'b.jpg', identity: '16777232:5', size: 42, lastModified: 1_700_000_000_000 },
        { source: 'new/0.jpg', target: 'a.jpg', identity: '16777232:5', size: 42, lastModified: 1_700_000_000_000 },
      ],
      folders: ['new'],
      onProgress: ipc.channels.at(-1),
    })
    await expect(desktopPlatform.undoRenames!({ id: 'folder-2', name: 'Other' } as typeof folder, undo!)).rejects.toThrow('another folder')
  })

  it('does not offer undo for copies or batches without successes', async () => {
    ipc.invoke.mockResolvedValueOnce([scanned('a.jpg')])
    const [file] = await desktopPlatform.scanDirectory(folder, false)
    const rows: RenameRow[] = [{ file, targetPath: 'b.jpg', status: 'ready' }]
    ipc.invoke.mockResolvedValueOnce([{ source: 'a.jpg', destination: 'b.jpg', success: true }])
    expect((await desktopPlatform.applyRenamePlan(folder, rows, 'copy')).undo).toBeUndefined()
    ipc.invoke.mockResolvedValueOnce([{ source: 'a.jpg', destination: 'b.jpg', success: false, error: 'Exists' }])
    expect((await desktopPlatform.applyRenamePlan(folder, rows, 'native')).undo).toBeUndefined()
  })

  it('watches, reveals, and opens links through native commands', async () => {
    ipc.invoke.mockResolvedValue(undefined)
    await desktopPlatform.setWatchedFolder!(folder, true)
    await desktopPlatform.setWatchedFolder!(null, false)
    await desktopPlatform.reveal!(folder, 'nested/a.jpg')
    await desktopPlatform.reveal!(folder)
    await desktopPlatform.openExternal!('https://fredibach.com/')
    expect(ipc.invoke.mock.calls).toEqual([
      ['watch_folder', { rootId: 'folder-1', recursive: true }],
      ['watch_folder', { rootId: null, recursive: false }],
      ['reveal', { rootId: 'folder-1', path: 'nested/a.jpg' }],
      ['reveal', { rootId: 'folder-1', path: null }],
      ['open_external', { url: 'https://fredibach.com/' }],
    ])
  })

  it('forwards native events and stops listening', async () => {
    const events = { folderOpened: vi.fn(), openFailed: vi.fn(), folderChanged: vi.fn(), menu: vi.fn(), dragHover: vi.fn() }
    const stop = desktopPlatform.listen!(events)
    await vi.waitFor(() => expect(ipc.listeners.size).toBe(5))
    ipc.listeners.get('folder-opened')!({ payload: folder })
    ipc.listeners.get('open-failed')!({ payload: 'Gone' })
    ipc.listeners.get('folder-changed')!({ payload: null })
    ipc.listeners.get('menu')!({ payload: 'refresh' })
    ipc.listeners.get('drag-hover')!({ payload: true })
    expect(events.folderOpened).toHaveBeenCalledWith(folder)
    expect(events.openFailed).toHaveBeenCalledWith('Gone')
    expect(events.folderChanged).toHaveBeenCalled()
    expect(events.menu).toHaveBeenCalledWith('refresh')
    expect(events.dragHover).toHaveBeenCalledWith(true)
    stop()
    await vi.waitFor(() => expect(ipc.unlisten).toHaveBeenCalledTimes(5))
  })
})
