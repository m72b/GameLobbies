// Which games can be blocked when they are removed. Matches `blocked::key` in src-tauri/src/blocked.rs:
// store entries that a scan or account sync can add again, never games from your own folders or
// launchers (they have the Ignored list) or links added by hand. Tested by blocked.test.mjs.
import type { Game, GameRoute } from './types'

export function isBlockableRoute(route: Pick<GameRoute, 'sourceId' | 'appId' | 'launchTarget'>): boolean {
  const source = (route.sourceId ?? '').toLowerCase()
  const id = route.appId || route.launchTarget || ''
  if (!source || !id) return false
  if (source === 'local' || source === 'rom' || source === 'custom') return false
  return !source.startsWith('launcher:') && !source.startsWith('custom:')
}

export const canBlock = (game: Pick<Game, 'routes'>): boolean => game.routes.some(isBlockableRoute)
