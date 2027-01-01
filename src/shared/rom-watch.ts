// How Settings shows the watch state of a game folder.

import type { FolderWatchStatus, WatchStatus } from './types'

const labels: Record<FolderWatchStatus['state'], string> = {
  watching: 'Watching',
  copying: 'Waiting for a copy to finish',
  game: 'Waiting until your game ends',
  off: 'Not watched'
}

export interface WatchLabel { label: string; tone: 'ok' | 'warn' | ''; reason?: string }

export function watchLabel(status: WatchStatus | null, rootId: string): WatchLabel | null {
  if (!status?.enabled) return null
  const folder = status.folders.find(item => item.rootId === rootId)
  if (!folder) return null
  const tone = folder.state === 'watching' ? 'ok' : folder.state === 'off' ? '' : 'warn'
  return { label: labels[folder.state] ?? labels.off, tone, reason: folder.reason }
}
