// Pure helpers for save backups: which state a game is in, the wording, what blocks an action, restore
// gating, settings and folder validation, delete and notice text. Sizes are formatted by the caller
// (formatBytes in storage.ts) so this file has no runtime imports. Run the tests with `npm run test:web`.
import type { ImportOutcome, PickedSaveFolder, RestorePlan, SaveBackupNotice, SaveBackupOperation, SaveBackupOverview, SaveBackupPhase, SaveBackupReason, SaveBackupsView, SaveFoundFolder, SaveJob, SaveJobResult, SaveMapping, SaveMappingInput, SaveSearch, SaveSearchGame, SaveSnapshot } from './types'

export type SaveState = 'interrupted' | 'unavailable' | 'busy' | 'none' | 'disabled' | 'missing' | 'failed' | 'ready'
export type SaveTone = 'ok' | 'busy' | 'warn' | 'error' | 'off'
type StateInput = Pick<SaveBackupsView, 'storeAvailable' | 'mappings' | 'job' | 'lastResult' | 'interrupted'>
type Bytes = (bytes: number) => string

export const countText = (count: number, one: string, many = one + 's') => count + ' ' + (count === 1 ? one : many)

export function saveBackupState(view: StateInput): SaveState {
  if (view.interrupted) return 'interrupted'
  if (!view.storeAvailable) return 'unavailable'
  if (view.job) return 'busy'
  if (view.mappings.length === 0) return 'none'
  const enabled = view.mappings.filter(mapping => mapping.enabled)
  if (enabled.length === 0) return 'disabled'
  if (enabled.every(mapping => mapping.missing)) return 'missing'
  if (view.lastResult?.operation === 'backup' && (view.lastResult.state === 'failed' || view.lastResult.state === 'interrupted')) return 'failed'
  return 'ready'
}

const stateText: Record<SaveState, { label: string; tone: SaveTone; hint: string }> = {
  interrupted: { label: 'Restore interrupted', tone: 'error', hint: 'A restore stopped part way. Decide what to do with the files before anything else.' },
  unavailable: { label: 'Backup location unavailable', tone: 'error', hint: "GameLobbies can't reach the place where backups are kept. Reconnect that drive, or choose a new location in Settings under Backup and sync." },
  busy: { label: 'Working', tone: 'busy', hint: '' },
  none: { label: 'Not set up', tone: 'off', hint: 'No save folder is set up for this game yet.' },
  disabled: { label: 'Turned off', tone: 'off', hint: 'Every save folder for this game is turned off. Turn one on in Configure folders.' },
  missing: { label: 'Folder not found', tone: 'warn', hint: "The save folder can't be found right now. It may have moved, or its drive may be disconnected." },
  failed: { label: 'Last backup failed', tone: 'error', hint: '' },
  ready: { label: 'Ready', tone: 'ok', hint: '' }
}
export const stateInfo = (state: SaveState) => stateText[state]

const reasons: Record<SaveBackupReason, string> = { manual: 'Manual', gameClosed: 'Game closed', preRestore: 'Before a restore', import: 'Imported' }
export const reasonText = (reason: SaveBackupReason) => reasons[reason] ?? 'Backup'

const phases: Record<SaveBackupPhase, string> = { checking: 'Checking files', copying: 'Copying files', verifying: 'Verifying the copy', applying: 'Applying files' }
export const phaseText = (phase: SaveBackupPhase) => phases[phase] ?? 'Working'

const operations: Record<SaveBackupOperation, string> = { backup: 'Backing up', restore: 'Restoring', import: 'Importing', export: 'Exporting', move: 'Moving backups' }
export const operationText = (operation: SaveBackupOperation) => operations[operation] ?? 'Working'

export function jobPercent(job: Pick<SaveJob, 'done' | 'total'>): number | null {
  if (!(job.total > 0)) return null
  return Math.max(0, Math.min(100, Math.round(job.done / job.total * 100)))
}

export function jobText(job: SaveJob): string {
  const parts = [operationText(job.operation), phaseText(job.phase)]
  const percent = jobPercent(job)
  if (job.phase === 'applying' && job.total > 0) parts.push(Math.min(job.done, job.total) + ' of ' + countText(job.total, 'file'))
  else if (percent !== null) parts.push(percent + '%')
  return parts.join(' · ')
}

const nouns: Record<SaveBackupOperation, string> = { backup: 'Backup', restore: 'Restore', import: 'Import', export: 'Export', move: 'Move' }
export function resultText(result: SaveJobResult): string {
  const noun = nouns[result.operation] ?? 'Backup'
  const message = result.message?.trim()
  switch (result.state) {
    case 'done': return message || noun + ' finished'
    case 'unchanged': return message || noun + ': nothing had changed'
    case 'failed': return noun + ' failed' + (message ? ': ' + message : '')
    case 'cancelled': return noun + ' cancelled'
    case 'interrupted': return noun + ' was interrupted' + (message ? ': ' + message : '')
    case 'deferred': return message || noun + ' is waiting'
  }
  return message || noun
}

export function backupSummary(count: number, bytes: number, format: Bytes): string {
  return count <= 0 ? 'No backups yet' : countText(count, 'backup') + ' · ' + format(bytes)
}

export const routeText = (item: { routeLabel?: string }) => item.routeLabel?.trim() || 'Any version'
export const sourceText = (mapping: Pick<SaveMapping, 'source'>) => mapping.source === 'catalog' ? 'Found automatically' : 'Chosen by you'

export const pickKey = (gameId: string, candidateId: string) => gameId + '|' + candidateId

export const LARGE_FOLDER = 300 * 1024 * 1024
export const isLargeFolder = (item: Pick<SaveFoundFolder, 'bytes' | 'tooLarge'>) => item.tooLarge || item.bytes > LARGE_FOLDER

export function firstPicks(games: readonly SaveSearchGame[]): Set<string> {
  const picks = new Set<string>()
  for (const game of games) {
    if (game.emulated) continue
    const sure = game.candidates.filter(item => item.confidence === 'exact')
    const likely = sure.length ? sure : game.candidates
    if (likely.length === 1 && !isLargeFolder(likely[0])) picks.add(pickKey(game.gameId, likely[0].id))
  }
  return picks
}

export function pickedGames(games: readonly SaveSearchGame[], picks: ReadonlySet<string>): Array<{ gameId: string; title: string; candidateIds: string[] }> {
  return games.map(game => ({ gameId: game.gameId, title: game.title, candidateIds: game.candidates.map(item => item.id).filter(id => picks.has(pickKey(game.gameId, id))) })).filter(game => game.candidateIds.length > 0)
}

export function searchIntro(found: SaveSearch): string {
  if (found.checked === 0) return 'Your library has no games yet.'
  const already = found.setUp > 0 ? ' ' + countText(found.setUp, 'game') + (found.setUp === 1 ? ' is' : ' are') + ' already set up.' : ''
  if (found.games.length === 0) return 'No ' + (found.setUp > 0 ? 'other ' : '') + 'saves were found for the ' + countText(found.checked, 'game') + ' in your library.' + already + ' You can still choose a save folder yourself on the page of a game.'
  return 'Found possible saves for ' + countText(found.games.length, 'game') + ' out of ' + found.checked + '.' + already + ' Check the folders, then back up the ones you want.'
}

export function searchDoneText(done: number, automatic: boolean): string {
  if (done === 0) return 'No backup was made.'
  return countText(done, 'game') + ' backed up.' + (automatic ? '' : ' To back up again whenever you finish playing, turn on Back up automatically below.')
}

export function newestFirst(snapshots: readonly SaveSnapshot[]): SaveSnapshot[] {
  return [...snapshots].sort((a, b) => b.createdAt - a.createdAt || (a.id < b.id ? 1 : a.id > b.id ? -1 : 0))
}
export const latestRestorable = (snapshots: readonly SaveSnapshot[]) => newestFirst(snapshots).find(snapshot => !snapshot.missing)

export interface ActionBlocks { backup: string; restore: string; configure: string }
export function actionBlocks(view: StateInput & Pick<SaveBackupsView, 'snapshots'>): ActionBlocks {
  const state = saveBackupState(view)
  const shared = state === 'interrupted' ? 'Finish recovering the interrupted restore first.' : state === 'unavailable' ? "The backup location isn't available." : state === 'busy' ? 'Another backup or restore is running.' : ''
  const noFolder = state === 'none' ? 'Set up a save folder first.' : ''
  return {
    backup: shared || noFolder || (state === 'disabled' ? 'Every save folder is turned off.' : state === 'missing' ? "The save folder can't be found." : ''),
    restore: shared || noFolder || (latestRestorable(view.snapshots) ? '' : 'There are no backups to restore yet.'),
    configure: state === 'interrupted' || state === 'busy' ? shared : ''
  }
}

export function automaticLine(view: Pick<SaveBackupsView, 'automatic' | 'override' | 'trackingOff'>): { text: string; note: string } {
  return {
    text: 'Automatic backups are ' + (view.automatic ? 'on' : 'off') + ' for this game' + (view.override === 'default' ? ' (following the general setting).' : '.') + (view.automatic ? ' One is made after the game closes.' : ''),
    note: view.trackingOff ? 'Automatic backups need playtime tracking, and it is off. Turn it on in Settings under Playtime and stats.' : ''
  }
}
export const EMULATED_WARNING = "This game runs in an emulator. Memory cards and save states can be shared between games, so restoring a backup can also change the saves of other games."

export interface RestoreChoice { confirmedClosed: boolean; differentRoute: boolean }

export function restoreBlock(plan: RestorePlan | null, choice: RestoreChoice, busy = false): string {
  if (!plan) return 'The preview is not ready yet.'
  if (plan.snapshot.missing) return "This backup's files are missing."
  if (plan.foldersUnsure) return 'Choose where each folder of the backup goes.'
  if (plan.add + plan.replace === 0) return 'Nothing to restore. The folder already matches this backup.'
  if (plan.running === 'running') return plan.runningDetail?.trim() || 'The game is running. Close it, then check again.'
  if (plan.running === 'unknown' && !choice.confirmedClosed) return "Confirm that you've closed the game."
  if (plan.differentRoute && !choice.differentRoute) return 'Confirm that you want to restore into a different version of the game.'
  if (busy) return 'Restoring…'
  return ''
}

export function restoreConfirmation(plan: RestorePlan, choice: RestoreChoice) {
  return { planId: plan.planId, confirmedClosed: plan.running === 'unknown' && choice.confirmedClosed, differentRoute: plan.differentRoute && choice.differentRoute }
}

export type FolderPairs = Record<string, string>
export const pairsOf = (plan: Pick<RestorePlan, 'roots'>): FolderPairs => Object.fromEntries(plan.roots.map(root => [root.id, root.folderId]))
export const pairsProblem = (pairs: FolderPairs) => new Set(Object.values(pairs)).size < Object.keys(pairs).length ? 'Choose a different folder for each part of the backup.' : ''
export function folderSample(plan: Pick<RestorePlan, 'files'>, rootId: string, max = 3): string {
  const files = plan.files.filter(file => file.rootId === rootId)
  return files.slice(0, max).map(file => file.path).join(', ') + (files.length > max ? ' ' + moreText(files.length - max) : '')
}

export function restoreHeadline(plan: Pick<RestorePlan, 'add' | 'replace' | 'same'>): string {
  const change = [plan.add > 0 && countText(plan.add, 'file') + ' will be added', plan.replace > 0 && countText(plan.replace, 'file') + ' will be replaced'].filter(Boolean) as string[]
  if (change.length === 0) return 'Nothing to restore: every file already matches this backup.'
  const same = plan.same > 0 ? ' ' + countText(plan.same, 'file') + (plan.same === 1 ? ' already matches' : ' already match') + ' and will not change.' : ''
  return change.join(' and ') + '.' + same
}
export const keptLine = (plan: Pick<RestorePlan, 'kept'>) => plan.kept > 0 ? countText(plan.kept, 'other file') + " in the folder " + (plan.kept === 1 ? "isn't" : "aren't") + ' part of this backup and will be left alone.' : ''

export const MAX_ROWS = 500
export function capRows<T>(rows: readonly T[], max = MAX_ROWS, total = rows.length): { shown: T[]; hidden: number } {
  const shown = rows.slice(0, max)
  return { shown, hidden: Math.max(0, total - shown.length) }
}
export const moreText = (hidden: number) => 'and ' + hidden + ' more'
export const changedFiles = (plan: Pick<RestorePlan, 'files'>) => plan.files.filter(file => file.action !== 'same')

export function deleteConfirm(snapshots: readonly SaveSnapshot[]) {
  const count = snapshots.length
  const pinned = snapshots.filter(snapshot => snapshot.pinned).length
  return {
    title: 'Delete ' + countText(count, 'backup') + '?',
    message: (count === 1 ? 'This backup' : 'These backups') + " will be deleted permanently. This can't be undone.",
    pinned,
    pinnedMessage: pinned === 0 ? '' : pinned === count ? (count === 1 ? 'It is pinned.' : 'All of them are pinned.') : pinned === 1 ? '1 of them is pinned.' : pinned + ' of them are pinned.',
    confirm: count === 1 ? 'Delete backup' : 'Delete ' + count + ' backups'
  }
}

export function removeMappingText(mapping: Pick<SaveMapping, 'label' | 'snapshotCount'>) {
  const kept = mapping.snapshotCount === 0 ? 'It has no backups.' : (mapping.snapshotCount === 1 ? 'Its 1 backup is kept.' : 'Its ' + mapping.snapshotCount + ' backups are kept.')
  return { title: 'Stop backing up "' + mapping.label + '"?', message: "GameLobbies stops backing up this folder. Your save files aren't touched. " + kept + ' You can set the folder up again later.' }
}

export function removeBackupsPrompt(title: string, count: number, bytesText: string) {
  return '"' + title + '" has ' + countText(count, 'save backup') + ' (' + bytesText + ').\n\nAlso delete them? OK deletes the backups and this can\'t be undone. Cancel keeps them: you can still open them from Settings under Backup and sync.'
}

export function importNotice(outcome: Pick<ImportOutcome, 'originTitle' | 'sameGame'>, gameTitle: string) {
  return {
    text: 'Imported a backup from "' + outcome.originTitle + '". It has not been applied: use Restore to preview it first.',
    warning: outcome.sameGame ? '' : 'This backup was made for "' + outcome.originTitle + '", not for "' + gameTitle + '". Restoring it could put another game\'s saves here.'
  }
}

export const KEEP_MIN = 1
export const KEEP_MAX = 200
export const BUDGET_MAX_GB = 100000
type Parsed<T> = { ok: true; value: T } | { ok: false; error: string }

export function parseKeep(text: string): Parsed<number> {
  const value = text.trim()
  if (!/^\d+$/.test(value)) return { ok: false, error: 'Enter a whole number from ' + KEEP_MIN + ' to ' + KEEP_MAX + '.' }
  const number = Number(value)
  if (number < KEEP_MIN || number > KEEP_MAX) return { ok: false, error: 'Keep between ' + KEEP_MIN + ' and ' + KEEP_MAX + ' backups per game.' }
  return { ok: true, value: number }
}

export function parseBudgetGb(text: string): Parsed<number> {
  const value = text.trim().replace(',', '.')
  if (!/^\d+(\.\d{1,2})?$/.test(value)) return { ok: false, error: 'Enter a size in GB, like 5 or 2.5, or 0 for no limit.' }
  const gb = Number(value)
  if (gb > BUDGET_MAX_GB) return { ok: false, error: 'Enter a size of at most ' + BUDGET_MAX_GB + ' GB.' }
  return { ok: true, value: Math.round(gb * 1024) }
}
export const budgetGbText = (budgetMb: number) => budgetMb > 0 ? String(Number((budgetMb / 1024).toFixed(2))) : '0'

export function overviewSummary(overview: Pick<SaveBackupOverview, 'snapshots' | 'totalBytes' | 'games'>, format: Bytes): string {
  if (overview.snapshots <= 0) return 'No backups yet'
  return format(overview.totalBytes) + ' in ' + countText(overview.snapshots, 'backup') + ' of ' + countText(overview.games.length, 'game')
}

export interface DraftFolder { path: string; exists?: boolean; files?: number; bytes?: number; tooLarge?: boolean; warning?: string }
export interface MappingDraft { id?: string; label: string; routeKey: string; folders: DraftFolder[]; exclusions: string; enabled: boolean }
export const MAX_LABEL = 80

export const emptyDraft = (): MappingDraft => ({ label: '', routeKey: '', folders: [], exclusions: '', enabled: true })
export const draftFromMapping = (mapping: SaveMapping): MappingDraft => ({ id: mapping.id, label: mapping.label, routeKey: mapping.routeKey ?? '', folders: mapping.roots.map(root => ({ path: root.path, exists: root.exists })), exclusions: mapping.exclusions.join('\n'), enabled: mapping.enabled })
export const folderFromPicked = (picked: PickedSaveFolder): DraftFolder => ({ path: picked.path, exists: true, files: picked.files, bytes: picked.bytes, tooLarge: picked.tooLarge, warning: picked.warning })

export function parseExclusions(text: string): string[] {
  const seen = new Set<string>()
  const list: string[] = []
  for (const line of text.split(/\r?\n/)) {
    const item = line.trim()
    if (item && !seen.has(item)) { seen.add(item); list.push(item) }
  }
  return list
}

const samePath = (a: string, b: string) => a.replace(/[\\/]+$/, '').toLowerCase() === b.replace(/[\\/]+$/, '').toLowerCase()
export function addFolder(draft: MappingDraft, picked: PickedSaveFolder): { draft: MappingDraft; added: boolean } {
  if (draft.folders.some(folder => samePath(folder.path, picked.path))) return { draft, added: false }
  return { draft: { ...draft, folders: [...draft.folders, folderFromPicked(picked)] }, added: true }
}

export const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path

export function draftProblems(draft: MappingDraft): string[] {
  const problems: string[] = []
  const label = draft.label.trim()
  if (!label) problems.push('Enter a name for this save location.')
  else if (label.length > MAX_LABEL) problems.push('Keep the name under ' + (MAX_LABEL + 1) + ' characters.')
  if (draft.folders.length === 0) problems.push('Add at least one folder.')
  for (const folder of draft.folders) if (folder.tooLarge) problems.push('"' + folderName(folder.path) + '" is too large to back up. Choose a smaller folder.')
  return problems
}

export function draftToInput(draft: MappingDraft): SaveMappingInput {
  return { ...(draft.id ? { id: draft.id } : {}), ...(draft.routeKey ? { routeKey: draft.routeKey } : {}), label: draft.label.trim(), paths: draft.folders.map(folder => folder.path), enabled: draft.enabled, exclusions: parseExclusions(draft.exclusions) }
}

export function draftDirty(a: MappingDraft, b: MappingDraft): boolean {
  const key = (draft: MappingDraft) => JSON.stringify([draft.label.trim(), draft.routeKey, draft.folders.map(folder => folder.path), parseExclusions(draft.exclusions), draft.enabled])
  return key(a) !== key(b)
}

export interface NoticeCard extends SaveBackupNotice { key: string }
export const SAVED_NOTICE_MS = 7000
export const MAX_NOTICES = 5
export const noticeSticky = (kind: SaveBackupNotice['kind']) => kind !== 'saved'
export const noticeKicker = (kind: SaveBackupNotice['kind']) => kind === 'saved' ? 'Save backed up' : kind === 'failed' ? 'Save backup failed' : 'Save backup waiting'
export const noticeLabel = (card: SaveBackupNotice) => noticeKicker(card.kind) + ': ' + card.title + '. ' + card.message

export function addNotice(list: readonly NoticeCard[], notice: SaveBackupNotice, key: string): NoticeCard[] {
  let next = list.filter(card => !(card.gameId === notice.gameId && (card.kind === notice.kind || notice.kind === 'saved')))
  next = [...next, { ...notice, key }]
  while (next.length > MAX_NOTICES) {
    const drop = next.findIndex(card => !noticeSticky(card.kind))
    next.splice(drop >= 0 ? drop : 0, 1)
  }
  return next
}
export const removeNotice = (list: readonly NoticeCard[], key: string) => list.filter(card => card.key !== key)
