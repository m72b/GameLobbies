// Games that are in the library more than once: turning the backend's pairs into groups, which copy to keep,
// where each copy comes from, and the wording. Run the tests with `npm run test:web`.
import { t } from './i18n.ts'
import { launcherOfRoute } from './launchers.ts'
import { defaultRoute, isConsoleRoute, routeLabel } from './routes.ts'
import type { CustomLauncher, Game, GameRoute, ReviewItem } from './types'

export interface DuplicateGroup { key: string; itemIds: string[]; games: Game[] }

const isInstalled = (game: Game) => game.routes.some(route => route.installed === true)
const isPlayable = (game: Game) => game.routes.some(route => !isConsoleRoute(route))

/** The copy to keep comes first: one that is installed, then one that can run on a PC, then the most played. */
export function keepOrder(games: readonly Game[], seconds: (game: Game) => number): Game[] {
  return [...games].sort((a, b) => Number(isInstalled(b)) - Number(isInstalled(a)) || Number(isPlayable(b)) - Number(isPlayable(a)) || seconds(b) - seconds(a) || a.id.localeCompare(b.id))
}

// A game joins a group only when it is an open pair with every game already in it, so two games the
// user said are different never end up in one group through a third.
export function duplicateGroups(items: readonly ReviewItem[], games: readonly Game[], seconds: (game: Game) => number): DuplicateGroup[] {
  const byId = new Map(games.map(game => [game.id, game]))
  const pairs = new Map<string, string>()
  const pairKey = (a: string, b: string) => a < b ? a + '\n' + b : b + '\n' + a
  const found: string[][] = []
  const open = items.flatMap(item => {
    if (item.kind !== 'health-duplicate' || item.status !== 'open') return []
    const ids = item.details.games.map(game => game.gameId)
    return ids.length === 2 && ids.every(id => byId.has(id) && !byId.get(id)!.hidden) ? [{ id: item.id, a: ids[0], b: ids[1] }] : []
  })
  for (const pair of open) pairs.set(pairKey(pair.a, pair.b), pair.id)
  for (const pair of open) {
    if (found.some(group => group.includes(pair.a) && group.includes(pair.b))) continue
    const group = found.find(list => [pair.a, pair.b].every(id => list.every(other => other === id || pairs.has(pairKey(id, other)))))
    if (group) { for (const id of [pair.a, pair.b]) if (!group.includes(id)) group.push(id) }
    else found.push([pair.a, pair.b])
  }
  return found.map(ids => {
    const itemIds = ids.flatMap((a, index) => ids.slice(index + 1).map(b => pairs.get(pairKey(a, b))!))
    return { key: [...ids].sort().join('\n'), itemIds, games: keepOrder(ids.map(id => byId.get(id)!), seconds) }
  }).sort((a, b) => a.games[0].title.localeCompare(b.games[0].title, undefined, { sensitivity: 'base' }))
}

/** Where a copy comes from: the custom launcher by name, the store, or a file on this PC. */
export function sourceName(route: GameRoute, launchers: readonly CustomLauncher[], allRoutes: GameRoute[] = [route]): string {
  const launcher = launcherOfRoute(route, launchers)
  if (launcher) return launcher.name
  if (route.sourceId === 'local' && route.store === 'Custom') return t('folders.fileOnThisPc')
  return routeLabel(route, allRoutes)
}

// Sony's title ids start with CUSA for PS4 games and PPSA for PS5 games; most entries only have a number.
export function sourceState(route: GameRoute): string {
  if (isConsoleRoute(route)) return /title-CUSA/.test(route.launchTarget) ? t('folders.ps4Game') : /title-PPSA/.test(route.launchTarget) ? t('folders.ps5Game') : t('folders.consoleGame')
  return route.installed ? t('folders.installed') : t('folders.notInstalled')
}

const unique = (values: string[]) => [...new Set(values)]
export function sourcesText(games: readonly Game[], launchers: readonly CustomLauncher[], both = false): string {
  const names = unique(games.map(game => sourceName(game.routes[defaultRoute(game.routes)] ?? { sourceId: '', store: game.store, launchTarget: '' }, launchers)))
  if (names.length < 2) return t(both ? 'folders.bothFrom' : 'folders.allFrom', { name: names[0] ?? '' })
  return t('folders.fromList', { list: names.slice(0, -1).join(', '), last: names[names.length - 1] })
}

export function bannerText(groups: readonly DuplicateGroup[], launchers: readonly CustomLauncher[]): { title: string; detail: string } {
  const first = groups[0]
  const from = sourcesText(first.games, launchers, first.games.length === 2)
  const title = first.games[0].title
  if (groups.length === 1) return { title: first.games.length === 2 ? t('folders.inLibraryTwice', { title }) : t('folders.inLibraryTimes', { title, count: first.games.length }), detail: t('folders.mergeIntoOne', { from: from[0].toUpperCase() + from.slice(1) }) }
  return { title: t('folders.gamesMoreThanOnce', { count: groups.length }), detail: t('folders.forExample', { title, from }) }
}

export function parseSeen(raw: string | null): string[] {
  try {
    const value: unknown = JSON.parse(raw ?? '[]')
    return Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string').slice(0, 5000) : []
  } catch { return [] }
}

/** The banner asks again only when something new was found since "Later". */
export const hasNew = (groups: readonly DuplicateGroup[], seen: readonly string[]): boolean => groups.some(group => group.itemIds.some(id => !seen.includes(id)))
