// Pure helpers for save backups: which state a game is in, the wording, what blocks an action, restore
// gating, settings and folder validation, delete and notice text. Sizes are formatted by the caller
// (formatBytes in storage.ts) so this file has no runtime imports. Run the tests with `npm run test:web`.
import { t } from './i18n.ts'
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
  interrupted: { get label() { return t('saves.stateInterrupted') }, tone: 'error', get hint() { return t('saves.hintInterrupted') } },
  unavailable: { get label() { return t('saves.stateUnavailable') }, tone: 'error', get hint() { return t('saves.hintUnavailable') } },
  busy: { get label() { return t('saves.working') }, tone: 'busy', hint: '' },
  none: { get label() { return t('saves.stateNone') }, tone: 'off', get hint() { return t('saves.hintNone') } },
  disabled: { get label() { return t('saves.turnedOff') }, tone: 'off', get hint() { return t('saves.hintDisabled') } },
  missing: { get label() { return t('saves.folderNotFound') }, tone: 'warn', get hint() { return t('saves.hintMissing') } },
  failed: { get label() { return t('saves.stateFailed') }, tone: 'error', hint: '' },
  ready: { get label() { return t('saves.stateReady') }, tone: 'ok', hint: '' }
}
export const stateInfo = (state: SaveState) => stateText[state]

const reasons: Record<SaveBackupReason, string> = { get manual() { return t('saves.reasonManual') }, get gameClosed() { return t('saves.reasonGameClosed') }, get preRestore() { return t('saves.reasonPreRestore') }, get import() { return t('saves.reasonImport') } }
export const reasonText = (reason: SaveBackupReason) => reasons[reason] ?? t('saves.reasonOther')

const phases: Record<SaveBackupPhase, string> = { get checking() { return t('saves.phaseChecking') }, get copying() { return t('saves.phaseCopying') }, get verifying() { return t('saves.phaseVerifying') }, get applying() { return t('saves.phaseApplying') } }
export const phaseText = (phase: SaveBackupPhase) => phases[phase] ?? t('saves.working')

const operations: Record<SaveBackupOperation, string> = { get backup() { return t('saves.opBackup') }, get restore() { return t('saves.opRestore') }, get import() { return t('saves.opImport') }, get export() { return t('saves.opExport') }, get move() { return t('saves.opMove') } }
export const operationText = (operation: SaveBackupOperation) => operations[operation] ?? t('saves.working')

export function jobPercent(job: Pick<SaveJob, 'done' | 'total'>): number | null {
  if (!(job.total > 0)) return null
  return Math.max(0, Math.min(100, Math.round(job.done / job.total * 100)))
}

export function jobText(job: SaveJob): string {
  const parts = [operationText(job.operation), phaseText(job.phase)]
  const percent = jobPercent(job)
  if (job.phase === 'applying' && job.total > 0) parts.push(t('saves.jobOfFiles', { done: String(Math.min(job.done, job.total)), count: String(job.total) }))
  else if (percent !== null) parts.push(t('saves.percent', { percent: String(percent) }))
  return parts.join(' · ')
}

const nouns: Record<SaveBackupOperation, string> = { get backup() { return t('saves.nounBackup') }, get restore() { return t('saves.nounRestore') }, get import() { return t('saves.nounImport') }, get export() { return t('saves.nounExport') }, get move() { return t('saves.nounMove') } }
export function resultText(result: SaveJobResult): string {
  const noun = nouns[result.operation] ?? t('saves.nounBackup')
  const message = result.message?.trim()
  switch (result.state) {
    case 'done': return message || t('saves.resultDone', { noun })
    case 'unchanged': return message || t('saves.resultUnchanged', { noun })
    case 'failed': return message ? t('saves.resultFailedMessage', { noun, message }) : t('saves.resultFailed', { noun })
    case 'cancelled': return t('saves.resultCancelled', { noun })
    case 'interrupted': return message ? t('saves.resultInterruptedMessage', { noun, message }) : t('saves.resultInterrupted', { noun })
    case 'deferred': return message || t('saves.resultDeferred', { noun })
  }
  return message || noun
}

export function backupSummary(count: number, bytes: number, format: Bytes): string {
  return count <= 0 ? t('saves.noBackups') : t('saves.backups', { count: String(count) }) + ' · ' + format(bytes)
}

export const routeText = (item: { routeLabel?: string }) => item.routeLabel?.trim() || t('saves.anyVersion')
export const sourceText = (mapping: Pick<SaveMapping, 'source'>) => mapping.source === 'catalog' ? t('saves.sourceCatalog') : t('saves.sourceUser')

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
  if (found.checked === 0) return t('saves.searchEmpty')
  const already = found.setUp > 0 ? ' ' + t('saves.alreadySetUp', { count: String(found.setUp) }) : ''
  if (found.games.length === 0) return t(found.setUp > 0 ? 'saves.noOtherSavesFound' : 'saves.noSavesFound', { count: String(found.checked) }) + already + ' ' + t('saves.chooseYourself')
  return t('saves.foundSaves', { count: String(found.games.length), checked: String(found.checked) }) + already + ' ' + t('saves.checkFolders')
}

export function searchDoneText(done: number, automatic: boolean): string {
  if (done === 0) return t('saves.noBackupMade')
  return t('saves.gamesBackedUp', { count: String(done) }) + (automatic ? '' : ' ' + t('saves.backUpAgain'))
}

export function newestFirst(snapshots: readonly SaveSnapshot[]): SaveSnapshot[] {
  return [...snapshots].sort((a, b) => b.createdAt - a.createdAt || (a.id < b.id ? 1 : a.id > b.id ? -1 : 0))
}
export const latestRestorable = (snapshots: readonly SaveSnapshot[]) => newestFirst(snapshots).find(snapshot => !snapshot.missing)

export interface ActionBlocks { backup: string; restore: string; configure: string }
export function actionBlocks(view: StateInput & Pick<SaveBackupsView, 'snapshots'>): ActionBlocks {
  const state = saveBackupState(view)
  const shared = state === 'interrupted' ? t('saves.blockInterrupted') : state === 'unavailable' ? t('saves.blockUnavailable') : state === 'busy' ? t('saves.blockBusy') : ''
  const noFolder = state === 'none' ? t('saves.blockNone') : ''
  return {
    backup: shared || noFolder || (state === 'disabled' ? t('saves.blockDisabled') : state === 'missing' ? t('saves.blockMissing') : ''),
    restore: shared || noFolder || (latestRestorable(view.snapshots) ? '' : t('saves.blockNoBackups')),
    configure: state === 'interrupted' || state === 'busy' ? shared : ''
  }
}

export function automaticLine(view: Pick<SaveBackupsView, 'automatic' | 'override' | 'trackingOff'>): { text: string; note: string } {
  return {
    text: t(view.automatic ? (view.override === 'default' ? 'saves.autoOnGeneral' : 'saves.autoOn') : (view.override === 'default' ? 'saves.autoOffGeneral' : 'saves.autoOff')) + (view.automatic ? ' ' + t('saves.autoAfterClose') : ''),
    note: view.trackingOff ? t('saves.autoTrackingOff') : ''
  }
}
export const emulatedWarning = () => t('saves.emulatedWarning')

export interface RestoreChoice { confirmedClosed: boolean; differentRoute: boolean }

export function restoreBlock(plan: RestorePlan | null, choice: RestoreChoice, busy = false): string {
  if (!plan) return t('saves.restoreNoPreview')
  if (plan.snapshot.missing) return t('saves.restoreMissing')
  if (plan.foldersUnsure) return t('saves.restoreUnsure')
  if (plan.add + plan.replace === 0) return t('saves.restoreNothing')
  if (plan.running === 'running') return plan.runningDetail?.trim() || t('saves.restoreRunning')
  if (plan.running === 'unknown' && !choice.confirmedClosed) return t('saves.restoreConfirmClosed')
  if (plan.differentRoute && !choice.differentRoute) return t('saves.restoreConfirmRoute')
  if (busy) return t('saves.restoring')
  return ''
}

export function restoreConfirmation(plan: RestorePlan, choice: RestoreChoice) {
  return { planId: plan.planId, confirmedClosed: plan.running === 'unknown' && choice.confirmedClosed, differentRoute: plan.differentRoute && choice.differentRoute }
}

export type FolderPairs = Record<string, string>
export const pairsOf = (plan: Pick<RestorePlan, 'roots'>): FolderPairs => Object.fromEntries(plan.roots.map(root => [root.id, root.folderId]))
export const pairsProblem = (pairs: FolderPairs) => new Set(Object.values(pairs)).size < Object.keys(pairs).length ? t('saves.pairsProblem') : ''
export function folderSample(plan: Pick<RestorePlan, 'files'>, rootId: string, max = 3): string {
  const files = plan.files.filter(file => file.rootId === rootId)
  return files.slice(0, max).map(file => file.path).join(', ') + (files.length > max ? ' ' + moreText(files.length - max) : '')
}

export function restoreHeadline(plan: Pick<RestorePlan, 'add' | 'replace' | 'same'>): string {
  const added = plan.add > 0 ? t('saves.willBeAdded', { count: String(plan.add) }) : ''
  const replaced = plan.replace > 0 ? t('saves.willBeReplaced', { count: String(plan.replace) }) : ''
  if (!added && !replaced) return t('saves.headlineNothing')
  const same = plan.same > 0 ? ' ' + t('saves.alreadyMatch', { count: String(plan.same) }) : ''
  return (added && replaced ? t('saves.changeBoth', { added, replaced }) : t('saves.changeOne', { change: added || replaced })) + same
}
export const keptLine = (plan: Pick<RestorePlan, 'kept'>) => plan.kept > 0 ? t('saves.keptLine', { count: String(plan.kept) }) : ''

export const MAX_ROWS = 500
export function capRows<T>(rows: readonly T[], max = MAX_ROWS, total = rows.length): { shown: T[]; hidden: number } {
  const shown = rows.slice(0, max)
  return { shown, hidden: Math.max(0, total - shown.length) }
}
export const moreText = (hidden: number) => t('saves.andMore', { count: String(hidden) })
export const changedFiles = (plan: Pick<RestorePlan, 'files'>) => plan.files.filter(file => file.action !== 'same')

export function deleteConfirm(snapshots: readonly SaveSnapshot[]) {
  const count = snapshots.length
  const pinned = snapshots.filter(snapshot => snapshot.pinned).length
  return {
    title: t('saves.deleteTitle', { count: String(count) }),
    message: t('saves.deleteMessage', { count: String(count) }),
    pinned,
    pinnedMessage: pinned === 0 ? '' : pinned === count ? (count === 1 ? t('saves.itIsPinned') : t('saves.allPinned')) : t('saves.somePinned', { count: String(pinned) }),
    confirm: t('saves.deleteConfirm', { count: String(count) })
  }
}

export function removeMappingText(mapping: Pick<SaveMapping, 'label' | 'snapshotCount'>) {
  const kept = mapping.snapshotCount === 0 ? t('saves.noBackupsKept') : t('saves.backupsKept', { count: String(mapping.snapshotCount) })
  return { title: t('saves.removeTitle', { label: mapping.label }), message: t('saves.removeMessage', { kept }) }
}

export function removeBackupsPrompt(title: string, count: number, bytesText: string) {
  return t('saves.removeBackupsPrompt', { title, count: String(count), bytes: bytesText })
}

export function importNotice(outcome: Pick<ImportOutcome, 'originTitle' | 'sameGame'>, gameTitle: string) {
  return {
    text: t('saves.importedText', { title: outcome.originTitle }),
    warning: outcome.sameGame ? '' : t('saves.importedWarning', { title: outcome.originTitle, game: gameTitle })
  }
}

export const KEEP_MIN = 1
export const KEEP_MAX = 200
export const BUDGET_MAX_GB = 100000
type Parsed<T> = { ok: true; value: T } | { ok: false; error: string }

export function parseKeep(text: string): Parsed<number> {
  const value = text.trim()
  if (!/^\d+$/.test(value)) return { ok: false, error: t('saves.keepEnter', { min: String(KEEP_MIN), max: String(KEEP_MAX) }) }
  const number = Number(value)
  if (number < KEEP_MIN || number > KEEP_MAX) return { ok: false, error: t('saves.keepBetween', { min: String(KEEP_MIN), max: String(KEEP_MAX) }) }
  return { ok: true, value: number }
}

export function parseBudgetGb(text: string): Parsed<number> {
  const value = text.trim().replace(',', '.')
  if (!/^\d+(\.\d{1,2})?$/.test(value)) return { ok: false, error: t('saves.budgetEnter') }
  const gb = Number(value)
  if (gb > BUDGET_MAX_GB) return { ok: false, error: t('saves.budgetMax', { max: String(BUDGET_MAX_GB) }) }
  return { ok: true, value: Math.round(gb * 1024) }
}
export const budgetGbText = (budgetMb: number) => budgetMb > 0 ? String(Number((budgetMb / 1024).toFixed(2))) : '0'

export function overviewSummary(overview: Pick<SaveBackupOverview, 'snapshots' | 'totalBytes' | 'games'>, format: Bytes): string {
  if (overview.snapshots <= 0) return t('saves.noBackups')
  return t('saves.overviewSummary', { size: format(overview.totalBytes), backups: t('saves.backups', { count: String(overview.snapshots) }), games: t('common.games', { count: String(overview.games.length) }) })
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
  if (!label) problems.push(t('saves.problemName'))
  else if (label.length > MAX_LABEL) problems.push(t('saves.problemNameLength', { count: String(MAX_LABEL + 1) }))
  if (draft.folders.length === 0) problems.push(t('saves.problemFolder'))
  for (const folder of draft.folders) if (folder.tooLarge) problems.push(t('saves.problemTooLarge', { name: folderName(folder.path) }))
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
export const noticeKicker = (kind: SaveBackupNotice['kind']) => kind === 'saved' ? t('saves.noticeSaved') : kind === 'failed' ? t('saves.noticeFailed') : t('saves.noticeWaiting')
export const noticeLabel = (card: SaveBackupNotice) => t('saves.noticeLabel', { kicker: noticeKicker(card.kind), title: card.title, message: card.message })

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
