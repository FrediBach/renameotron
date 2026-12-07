import { useEffect, useEffectEvent } from 'react'
import { platform, type FolderRoot, type PlatformEvents } from '@/lib/platform'

/** Subscribes to menu, drop, and file-change events on platforms that have them. */
export function usePlatformEvents(events: PlatformEvents) {
  const folderOpened = useEffectEvent(events.folderOpened)
  const openFailed = useEffectEvent(events.openFailed)
  const folderChanged = useEffectEvent(events.folderChanged)
  const menu = useEffectEvent(events.menu)
  const dragHover = useEffectEvent(events.dragHover)
  useEffect(() => {
    const stop = platform.listen?.({
      folderOpened: root => folderOpened(root),
      openFailed: message => openFailed(message),
      folderChanged: () => folderChanged(),
      menu: action => menu(action),
      dragHover: active => dragHover(active),
    })
    return () => stop?.()
  }, [])
}

/** Watches the open folder for changes on disk, on platforms that can. */
export function useFolderWatch(root: FolderRoot | null, recursive: boolean) {
  useEffect(() => {
    // Rust keeps one watch at a time: watching a folder replaces the previous one.
    void platform.setWatchedFolder?.(root, recursive).catch(() => { /* Refresh manually when watching is unavailable. */ })
    return () => { void platform.setWatchedFolder?.(null, false).catch(() => {}) }
  }, [root, recursive])
}

/**
 * In the desktop app, web links open in the default browser, and links back to
 * the app itself do nothing instead of reloading it and losing its state.
 */
export function useExternalLinks() {
  useEffect(() => {
    const openExternal = platform.openExternal
    if (!openExternal) return
    const onClick = (event: MouseEvent) => {
      const link = event.target instanceof Element ? event.target.closest('a[href]') : null
      if (!(link instanceof HTMLAnchorElement) || event.defaultPrevented) return
      event.preventDefault()
      if (link.origin !== window.location.origin) void openExternal(link.href).catch(() => {})
    }
    document.addEventListener('click', onClick)
    return () => document.removeEventListener('click', onClick)
  }, [])
}
