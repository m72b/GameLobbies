// Custom launcher constants and pure helpers shared by the renderer.

import { t } from './i18n.ts'
import type { AssignTarget, CustomLauncher, Game, GameRoute, LauncherStartMode, LauncherTargetKind, LibraryRoot, LocalScanSummary } from './types'


export const LAUNCHER_SOURCE_PREFIX = 'launcher:'
export const LAUNCHER_FILTER_PREFIX = 'launcher:'
export const TARGET_PLACEHOLDER = '{target}'
export const MAX_IDENTIFIER_CHARS = 200

export const LAUNCHER_ICONS = [
  'gamepad-2', 'joystick', 'rocket', 'swords', 'sword', 'shield', 'crown', 'castle',
  'ghost', 'skull', 'bot', 'puzzle', 'dices', 'trophy', 'star', 'heart',
  'flame', 'zap', 'car', 'terminal', 'code', 'wrench', 'package', 'folder'
] as const
export type LauncherIconName = typeof LAUNCHER_ICONS[number]

export const LAUNCHER_SWATCHES = ['#4f8cff', '#75d18a', '#f2b84b', '#ef6b6b', '#b07cff', '#3fc6c6', '#ff8ac2', '#9aa3ad']

export function isHexColor(value: string): boolean {
  return /^#[0-9a-fA-F]{6}$/.test(value)
}

export function launcherIdOf(route: Pick<GameRoute, 'sourceId'>): string | undefined {
  if (!route.sourceId.startsWith(LAUNCHER_SOURCE_PREFIX)) return undefined
  const id = route.sourceId.slice(LAUNCHER_SOURCE_PREFIX.length)
  return id || undefined
}

export function routeLauncherId(route: Pick<GameRoute, 'sourceId'> & { launcherId?: string }): string | undefined {
  return launcherIdOf(route) ?? (route.launcherId || undefined)
}

export function launcherFilter(id: string): string {
  return LAUNCHER_FILTER_PREFIX + id
}

export function filterLauncherId(filter: string): string | undefined {
  return filter.startsWith(LAUNCHER_FILTER_PREFIX) ? filter.slice(LAUNCHER_FILTER_PREFIX.length) || undefined : undefined
}

export function gameMatchesFilter(game: Pick<Game, 'store' | 'routes'>, filter: string): boolean {
  if (filter === 'All Games') return true
  const launcher = filterLauncherId(filter)
  if (launcher) return game.routes.some(route => routeLauncherId(route) === launcher)
  return game.store === filter
}

export function launcherOfRoute(route: Pick<GameRoute, 'sourceId'> & { launcherId?: string }, launchers: readonly CustomLauncher[]): CustomLauncher | undefined {
  const id = routeLauncherId(route)
  return id ? launchers.find(item => item.id === id) : undefined
}

export const TARGET_KIND_ORDER: readonly LauncherTargetKind[] = ['file', 'folder', 'identifier']

export function launcherKinds(launcher: Pick<CustomLauncher, 'targetKind'> & { targetKinds?: LauncherTargetKind[] }): LauncherTargetKind[] {
  const kinds = launcher.targetKinds?.length ? launcher.targetKinds : [launcher.targetKind]
  return TARGET_KIND_ORDER.filter(kind => kinds.includes(kind))
}

export function toggleKind(kinds: readonly LauncherTargetKind[], kind: LauncherTargetKind, locked: readonly LauncherTargetKind[] = []): LauncherTargetKind[] {
  const on = kinds.includes(kind)
  if (on && (kinds.length === 1 || locked.includes(kind))) return TARGET_KIND_ORDER.filter(item => kinds.includes(item))
  const next = on ? kinds.filter(item => item !== kind) : [...kinds, kind]
  return TARGET_KIND_ORDER.filter(item => next.includes(item))
}

export function isLabelOnly(launcher: Pick<CustomLauncher, 'executable'>): boolean {
  return !launcher.executable
}

export function startModeOf(launcher: Pick<CustomLauncher, 'executable'> & { startMode?: LauncherStartMode }): LauncherStartMode {
  return !isLabelOnly(launcher) && launcher.startMode === 'openFirst' ? 'openFirst' : 'through'
}

export function opensFirst(launcher: Pick<CustomLauncher, 'executable'> & { startMode?: LauncherStartMode }): boolean {
  return startModeOf(launcher) === 'openFirst'
}

export function kindsForMode(kinds: readonly LauncherTargetKind[], mode: LauncherStartMode): LauncherTargetKind[] {
  if (mode !== 'openFirst') return TARGET_KIND_ORDER.filter(kind => kinds.includes(kind))
  const next = TARGET_KIND_ORDER.filter(kind => kind !== 'identifier' && kinds.includes(kind))
  return next.length ? next : ['file']
}

export function canScanFolders(launcher: Pick<CustomLauncher, 'executable' | 'targetKind'> & { targetKinds?: LauncherTargetKind[] }): boolean {
  return isLabelOnly(launcher) || launcherKinds(launcher).some(kind => kind !== 'identifier')
}

export function launcherRoots(roots: readonly LibraryRoot[], launcherId: string): LibraryRoot[] {
  return roots.filter(root => root.launcherId === launcherId)
}

export function libraryRoots(roots: readonly LibraryRoot[]): LibraryRoot[] {
  return roots.filter(root => !root.launcherId)
}

export function scanSummaryLines(summary: LocalScanSummary): Array<[string, string]> {
  const g = summary.games
  const errors = summary.roots.filter(root => !root.ok).length + g.failed
  return [
    [t('folders.sumGamesAdded'), String(g.added)],
    [t('folders.sumRoutesAdded'), String(g.routesAdded ?? 0)],
    [t('folders.sumEmulators'), summary.emulators.updated ? t('folders.sumEmulatorsUpdated', { added: String(summary.emulators.added), updated: String(summary.emulators.updated) }) : String(summary.emulators.added)],
    [t('folders.sumRoms'), String(g.romsMatched ?? 0)],
    [t('folders.sumNeedsReview'), summary.review === 0 ? t('folders.nothing') : t('folders.items', { count: summary.review })],
    [t('folders.sumSkipped'), t('folders.items', { count: g.skipped })],
    [t('folders.sumErrors'), errors === 0 ? t('common.none') : t('folders.errors', { count: errors })]
  ]
}

export function gameLauncher(game: Pick<Game, 'routes'>, launchers: readonly CustomLauncher[]): CustomLauncher | undefined {
  for (const route of game.routes) {
    const launcher = launcherOfRoute(route, launchers)
    if (launcher) return launcher
  }
  return undefined
}

export function displayStore(game: Pick<Game, 'store' | 'routes'>, launchers: readonly CustomLauncher[]): string {
  if (game.store !== 'Custom') return game.store
  return gameLauncher(game, launchers)?.name ?? game.store
}

export function identifierProblem(raw: string): string {
  if (/[\u0000-\u001f\u007f-\u009f]/.test(raw)) return t('folders.idNoControl')
  const id = raw.replace(/^ +| +$/g, '')
  if (!id) return t('folders.idEnter')
  if ([...id].length > MAX_IDENTIFIER_CHARS) return t('folders.idTooLong', { max: String(MAX_IDENTIFIER_CHARS) })
  if (id.includes('\\') || id.includes('/')) return t('folders.idNoSlash')
  const bad = [...id].find(c => !/^[A-Za-z0-9 ._:@#()'+,!-]$/.test(c))
  if (bad) return t('folders.idBadChar', { char: bad })
  if (id.startsWith('-')) return t('folders.idNoDash')
  if (id.startsWith('@')) return t('folders.idNoAt')
  if (/^[A-Za-z]:/.test(id)) return t('folders.idNoDrive')
  if (id.includes('..')) return t('folders.idNoDots')
  return ''
}

export function tokenizeTemplate(template: string): string[] | null {
  const tokens: string[] = []
  let current = ''
  let inToken = false
  let quote: string | null = null
  for (const c of template) {
    if (quote) {
      if (c === quote) quote = null
      else current += c
    } else if (c === '"' || c === "'") {
      quote = c
      inToken = true
    } else if (/\s/.test(c)) {
      if (inToken) { tokens.push(current); current = ''; inToken = false }
    } else {
      current += c
      inToken = true
    }
  }
  if (quote) return null
  if (inToken) tokens.push(current)
  return tokens
}

export function previewArgv(template: string, target: string): string[] | null {
  const tokens = tokenizeTemplate(template)
  if (!tokens) return null
  let used = false
  const argv: string[] = []
  for (const token of tokens) {
    if (token === TARGET_PLACEHOLDER) { argv.push(target); used = true }
    else if (token.includes('{') || token.includes('}')) return null
    else argv.push(token)
  }
  if (!used) argv.push(target)
  return argv
}

export function formatArgv(argv: readonly string[]): string {
  return argv.map(arg => arg === '' || /[\s"]/.test(arg) ? '"' + arg.replace(/"/g, '\\"') + '"' : arg).join(' ')
}

export function kindLabel(kind: LauncherTargetKind): string {
  return kind === 'file' ? t('folders.kindFile') : kind === 'folder' ? t('folders.kindFolder') : t('folders.kindIdentifier')
}

export function sampleTarget(kind: CustomLauncher['targetKind']): string {
  return kind === 'identifier' ? 'game-id' : kind === 'folder' ? 'D:\\Games\\My Game' : 'D:\\Games\\My Game\\game.file'
}

export function isAssignedRoute(route: Pick<GameRoute, 'assigned'>): boolean {
  return route.assigned === true
}

export function assignedLauncherIds(game: Pick<Game, 'routes'>): string[] {
  const ids: string[] = []
  for (const route of game.routes) {
    const id = isAssignedRoute(route) ? routeLauncherId(route) : undefined
    if (id && !ids.includes(id)) ids.push(id)
  }
  return ids
}

export function assignTargetLabel(target: AssignTarget, routes: readonly Pick<GameRoute, 'store'>[]): string {
  const base = target.target.split(/[\\/]/).filter(Boolean).pop() ?? target.target
  const store = routes[target.routeIndex]?.store
  if (target.kind === 'identifier') return store ? t('folders.storeIdStore', { target: target.target, store }) : t('folders.storeId', { target: target.target })
  return t(target.kind === 'file' ? 'folders.fileTarget' : 'folders.folderTarget', { name: base })
}

export function linkedMessage(launcher: Pick<CustomLauncher, 'name' | 'executable'> & { startMode?: LauncherStartMode }): string {
  const name = launcher.name.length > 64 ? launcher.name.slice(0, 63) + '…' : launcher.name
  return isLabelOnly(launcher)
    ? t('folders.linkedListed', { name })
    : opensFirst(launcher)
      ? t('folders.linkedOpenFirst', { name })
      : t('folders.linkedThrough', { name })
}

export function playsWithText(launcher: Pick<CustomLauncher, 'name' | 'executable'> & { startMode?: LauncherStartMode }): string {
  return t(opensFirst(launcher) ? 'folders.opensFirst' : 'folders.playsThrough', { name: launcher.name })
}

export function playLauncher(route: Pick<GameRoute, 'sourceId'> | undefined, launchers: readonly CustomLauncher[]): CustomLauncher | undefined {
  const id = route ? launcherIdOf(route) : undefined
  const launcher = id ? launchers.find(item => item.id === id) : undefined
  return launcher && !isLabelOnly(launcher) ? launcher : undefined
}
