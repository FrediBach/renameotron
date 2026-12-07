import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { RenameRow } from '../rename'

const ipc = vi.hoisted(() => ({
  invoke: vi.fn(),
  channels: [] as Array<{ onmessage?: (message: unknown) => void }>,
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
  ipc.channels.length = 0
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
})
