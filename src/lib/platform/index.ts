import { browserPlatform } from './browser'
import type { Platform } from './types'

export type { FolderRoot, Platform, RenameMethod, RenameResult } from './types'

/** The host the app runs in. Tests replace its methods with vi.spyOn. */
export const platform: Platform = browserPlatform
