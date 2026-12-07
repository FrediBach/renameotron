export type Receipt = { source: string; destination: string; success: boolean; error?: string; createdFolders?: string[] }
export type SavedRun = { id: string; at: string; demo: boolean; results: Receipt[]; undo?: boolean }
