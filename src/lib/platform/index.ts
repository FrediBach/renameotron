import { isTauri } from '@tauri-apps/api/core'
import { browserPlatform } from './browser'
import { desktopPlatform } from './desktop'
import type { Platform } from './types'

export type { FolderRoot, Platform, PlatformEvents, RenameMethod, RenameOutcome, RenameResult, UndoToken } from './types'

/** The host the app runs in. Tests replace its methods with vi.spyOn. */
export const platform: Platform = isTauri() ? desktopPlatform : browserPlatform
