// How Settings shows the watch state of a game folder.

import { t } from './i18n.ts'
import type { FolderWatchStatus, WatchStatus } from './types'

const labels: Record<FolderWatchStatus['state'], string> = {
  get watching() { return t('folders.watchWatching') },
  get copying() { return t('folders.watchCopying') },
  get game() { return t('folders.watchGame') },
  get off() { return t('folders.watchOff') }
}

export interface WatchLabel { label: string; tone: 'ok' | 'warn' | ''; reason?: string }

export function watchLabel(status: WatchStatus | null, rootId: string): WatchLabel | null {
  if (!status?.enabled) return null
  const folder = status.folders.find(item => item.rootId === rootId)
  if (!folder) return null
  const tone = folder.state === 'watching' ? 'ok' : folder.state === 'off' ? '' : 'warn'
  return { label: labels[folder.state] ?? labels.off, tone, reason: folder.reason }
}
