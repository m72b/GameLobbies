// Helpers for a game's launch routes: labels, titles and lookups. The launch-options check mirrors
// the backend's `links::args_host`; keep them in step.

import type { CustomLauncher, Game, GameRoute, RouteRef } from './types'

export function isEmulatorRoute(route: Pick<GameRoute, 'sourceId' | 'store' | 'system'>): boolean {
  if (route.sourceId === 'local' || route.system === 'pc') return false
  return route.sourceId === 'rom' || route.store === 'Emulator'
}

function emulatorSuffix(route: GameRoute, withFolder: boolean): string {
  const parts = (route.launchTarget ?? '').split(/[\\/]+/).filter(Boolean)
  const file = parts[parts.length - 1]
  if (!file) return ''
  const folder = parts.length > 1 ? parts[parts.length - 2] : ''
  return withFolder && folder ? folder + '/' + file : file
}

export function routeLabel(route: GameRoute, allRoutes: GameRoute[] = [route]): string {
  if (route.name) return withRouteName(route.store, route)
  if (!isEmulatorRoute(route)) return route.store
  const plain = emulatorSuffix(route, false)
  if (!plain) return route.store
  const clash = allRoutes.some(other => other !== route && isEmulatorRoute(other) && emulatorSuffix(other, false) === plain)
  return route.store + ' · ' + emulatorSuffix(route, clash)
}

export function routeTitle(route: GameRoute, allRoutes: GameRoute[] = [route], systemName?: string): string {
  const label = routeLabel(route, allRoutes)
  return isEmulatorRoute(route) && systemName ? label + ' (' + systemName + ')' : label
}

export const isConsoleRoute = (route: Pick<GameRoute, 'launchTarget'>): boolean => route.launchTarget.startsWith('owned-only:playstation:')

/** The route Play uses when none was chosen: an installed one, else one that can run on a PC. */
export function defaultRoute(routes: readonly Pick<GameRoute, 'installed' | 'launchTarget'>[]): number {
  const installed = routes.findIndex(route => route.installed)
  return Math.max(0, installed >= 0 ? installed : routes.findIndex(route => !isConsoleRoute(route)))
}

export function isSteamGame(game: Pick<Game, 'routes'>): boolean {
  return game.routes.some(route => route.sourceId === 'steam' && /^\d{1,12}$/.test(route.appId ?? ''))
}

export function withRouteName(base: string, route: Pick<GameRoute, 'name'>): string {
  const name = route.name?.trim()
  return name ? base + ' · ' + name : base
}

export function routeRef(route: Pick<GameRoute, 'sourceId' | 'launchTarget'>, index: number): RouteRef {
  return { index, sourceId: route.sourceId, launchTarget: route.launchTarget }
}

export type ArgsSupport = { ok: true; launcher?: string } | { ok: false; reason: string }

export const LAUNCH_OPTIONS_HELP = 'https://github.com/m72b/GameLobbies/blob/main/docs/USER-GUIDE.md#launch-options'

export function argsSupport(route: Pick<GameRoute, 'sourceId' | 'store' | 'launchTarget' | 'emulatorId'>, launchers: readonly (Pick<CustomLauncher, 'id' | 'name' | 'executable'> & { startMode?: CustomLauncher['startMode'] })[] = []): ArgsSupport {
  if (route.sourceId.startsWith('launcher:')) {
    const launcher = launchers.find(item => 'launcher:' + item.id === route.sourceId)
    if (!launcher) return { ok: false, reason: 'This game’s launcher was deleted. Add the game again to another launcher.' }
    if (!launcher.executable) return { ok: false, reason: `${launcher.name} has no program, so this route can’t have launch options. Its games run directly: set options on the game’s own .exe route instead.` }
    if (launcher.startMode !== 'openFirst') return { ok: true, launcher: launcher.name }
    const own = route.launchTarget.trim()
    if (!/^[a-z]:[\\/]/i.test(own) ||!/\.exe$/i.test(own)) return { ok: false, reason: `${launcher.name} is opened first, and then the game starts from its own file. Only a game started from its own .exe can have launch options here (not a shortcut, folder or ROM).` }
    return { ok: true }
  }
  if (route.sourceId === 'rom' || route.emulatorId) return { ok: false, reason: 'ROMs start with their emulator’s arguments. Change them under Settings → Emulators.' }
  if (route.sourceId !== 'local') return { ok: false, reason: `${route.store} starts this game itself, so GameLobbies can’t pass launch options to it. Set them in ${route.store} instead.` }
  const target = route.launchTarget.trim()
  if (!/^[a-z]:[\\/]/i.test(target) || !/\.exe$/i.test(target)) return { ok: false, reason: 'Only a game started from its own .exe can have launch options here (not a shortcut, folder or link).' }
  return { ok: true }
}

export function argsText(launchArgs: string | undefined): string {
  if (!launchArgs) return ''
  let argv: unknown
  try { argv = JSON.parse(launchArgs) } catch { return launchArgs }
  if (!Array.isArray(argv)) return launchArgs
  return argv.map(arg => {
    const text = String(arg)
    if (text && !/[\s"']/.test(text)) return text
    return text.includes('"') ? "'" + text + "'" : '"' + text + '"'
  }).join(' ')
}