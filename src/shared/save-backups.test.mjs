// Run with `npm run test:web` (Node strips the TypeScript types of save-backups.ts).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { pairsOf, pairsProblem, folderSample, LARGE_FOLDER, firstPicks, pickKey, pickedGames, searchDoneText, searchIntro,
  actionBlocks, addFolder, addNotice, automaticLine, backupSummary, budgetGbText, capRows, changedFiles, countText, deleteConfirm, draftDirty, draftFromMapping, draftProblems, draftToInput, emptyDraft,
  importNotice, jobPercent, jobText, keptLine, latestRestorable, moreText, newestFirst, noticeKicker, noticeLabel, noticeSticky, operationText, overviewSummary, parseBudgetGb, parseExclusions, parseKeep,
  phaseText, reasonText, removeBackupsPrompt, removeMappingText, removeNotice, restoreBlock, restoreConfirmation, restoreHeadline, resultText, routeText, saveBackupState, sourceText, stateInfo
} from './save-backups.ts'

const bytes = n => n + ' bytes'
const mapping = (extra = {}) => ({ id: 'm1', gameId: 'g', label: 'Saves', source: 'user', roots: [{ id: 'r1', path: 'C:\\Fake\\Saves', exists: true }], enabled: true, exclusions: [], snapshotCount: 2, missing: false, ...extra })
const view = (extra = {}) => ({ storeAvailable: true, mappings: [mapping()], snapshots: [], ...extra })
const snap = (id, createdAt, extra = {}) => ({ id, gameId: 'g', createdAt, reason: 'manual', pinned: false, bytes: 10, files: 1, missing: false, ...extra })

test('saveBackupState: each state', () => {
  assert.equal(saveBackupState(view()), 'ready')
  assert.equal(saveBackupState(view({ mappings: [] })), 'none')
  assert.equal(saveBackupState(view({ mappings: [mapping({ enabled: false })] })), 'disabled')
  assert.equal(saveBackupState(view({ mappings: [mapping({ missing: true })] })), 'missing')
  assert.equal(saveBackupState(view({ job: { id: 'j' } })), 'busy')
  assert.equal(saveBackupState(view({ storeAvailable: false })), 'unavailable')
  assert.equal(saveBackupState(view({ interrupted: { id: 'i' } })), 'interrupted')
  assert.equal(saveBackupState(view({ lastResult: { operation: 'backup', state: 'failed', finishedAt: 1 } })), 'failed')
  assert.equal(saveBackupState(view({ lastResult: { operation: 'backup', state: 'interrupted', finishedAt: 1 } })), 'failed')
  for (const state of ['done', 'unchanged', 'cancelled', 'deferred']) assert.equal(saveBackupState(view({ lastResult: { operation: 'backup', state, finishedAt: 1 } })), 'ready')
  assert.equal(saveBackupState(view({ lastResult: { operation: 'export', state: 'failed', finishedAt: 1 } })), 'ready')
})

test('saveBackupState: priority order and mapping rules', () => {
  const everything = view({ interrupted: { id: 'i' }, storeAvailable: false, job: { id: 'j' }, mappings: [], lastResult: { operation: 'backup', state: 'failed', finishedAt: 1 } })
  assert.equal(saveBackupState(everything), 'interrupted')
  assert.equal(saveBackupState({ ...everything, interrupted: undefined }), 'unavailable')
  assert.equal(saveBackupState({ ...everything, interrupted: undefined, storeAvailable: true }), 'busy')
  assert.equal(saveBackupState({ ...everything, interrupted: undefined, storeAvailable: true, job: undefined }), 'none')
  const off = view({ mappings: [mapping({ enabled: false, missing: true })], lastResult: { operation: 'backup', state: 'failed', finishedAt: 1 } })
  assert.equal(saveBackupState(off), 'disabled')
  assert.equal(saveBackupState({ ...off, mappings: [mapping({ missing: true })] }), 'missing')
  assert.equal(saveBackupState({ ...off, mappings: [mapping({ missing: true }), mapping({ id: 'm2' })] }), 'failed')
  assert.equal(saveBackupState(view({ mappings: [mapping({ missing: true }), mapping({ id: 'm2', enabled: false })] })), 'missing')
  assert.equal(saveBackupState(view({ mappings: [mapping({ missing: true }), mapping({ id: 'm2' })] })), 'ready')
})

test('stateInfo: every state has a label and a tone, and never relies on colour', () => {
  for (const state of ['interrupted', 'unavailable', 'busy', 'none', 'disabled', 'missing', 'failed', 'ready']) {
    const info = stateInfo(state)
    assert.ok(info.label.length > 3)
    assert.ok(['ok', 'busy', 'warn', 'error', 'off'].includes(info.tone))
  }
  assert.equal(stateInfo('ready').tone, 'ok')
  assert.equal(stateInfo('unavailable').tone, 'error')
})

test('reason, phase and operation text', () => {
  assert.deepEqual(['manual', 'gameClosed', 'preRestore', 'import'].map(reasonText), ['Manual', 'Game closed', 'Before a restore', 'Imported'])
  assert.equal(reasonText('nope'), 'Backup')
  assert.deepEqual(['checking', 'copying', 'verifying', 'applying'].map(phaseText), ['Checking files', 'Copying files', 'Verifying the copy', 'Applying files'])
  assert.equal(phaseText('nope'), 'Working')
  assert.deepEqual(['backup', 'restore', 'import', 'export', 'move'].map(operationText), ['Backing up', 'Restoring', 'Importing', 'Exporting', 'Moving backups'])
})

test('folder pairs: shown with examples, each folder used once, and required before a restore', () => {
  const plan = { roots: [{ id: 'folder-1', folderId: 'folder-2' }, { id: 'folder-2', folderId: 'folder-1' }], files: ['a', 'b', 'c', 'd'].map(path => ({ rootId: 'folder-1', path })) }
  assert.deepEqual(pairsOf(plan), { 'folder-1': 'folder-2', 'folder-2': 'folder-1' })
  assert.equal(pairsProblem(pairsOf(plan)), '')
  assert.notEqual(pairsProblem({ 'folder-1': 'x', 'folder-2': 'x' }), '')
  assert.equal(folderSample(plan, 'folder-1'), 'a, b, c and 1 more')
  assert.match(restoreBlock({ snapshot: {}, add: 1, replace: 0, foldersUnsure: true, running: 'closed' }, { confirmedClosed: true, differentRoute: true }), /each folder/)
})

test('jobPercent and jobText', () => {
  assert.equal(jobPercent({ done: 0, total: 0 }), null)
  assert.equal(jobPercent({ done: 5, total: 10 }), 50)
  assert.equal(jobPercent({ done: 20, total: 10 }), 100)
  assert.equal(jobPercent({ done: -3, total: 10 }), 0)
  assert.equal(jobText({ operation: 'backup', phase: 'copying', done: 12, total: 40 }), 'Backing up · Copying files · 30%')
  assert.equal(jobText({ operation: 'restore', phase: 'checking', done: 0, total: 0 }), 'Restoring · Checking files')
  assert.equal(jobText({ operation: 'backup', phase: 'copying', done: 50, total: 40 }), 'Backing up · Copying files · 100%')
  assert.equal(jobText({ operation: 'restore', phase: 'applying', done: 2, total: 5 }), 'Restoring · Applying files · 2 of 5 files')
})

test('resultText: every state, with and without a message', () => {
  const r = (state, message, operation = 'backup') => resultText({ operation, state, message, finishedAt: 1 })
  assert.equal(r('done'), 'Backup finished')
  assert.equal(r('done', 'Saved 3 files'), 'Saved 3 files')
  assert.equal(r('unchanged'), 'Backup: nothing had changed')
  assert.equal(r('failed'), 'Backup failed')
  assert.equal(r('failed', 'Disk is full', 'restore'), 'Restore failed: Disk is full')
  assert.equal(r('cancelled'), 'Backup cancelled')
  assert.equal(r('interrupted', ' ', 'restore'), 'Restore was interrupted')
  assert.equal(r('deferred'), 'Backup is waiting')
  assert.equal(r('deferred', 'Waiting for the game to close'), 'Waiting for the game to close')
})

test('countText and backupSummary: plurals and sizes', () => {
  assert.equal(countText(1, 'file'), '1 file')
  assert.equal(countText(0, 'file'), '0 files')
  assert.equal(countText(2, 'save backup'), '2 save backups')
  assert.equal(countText(2, 'game', 'games'), '2 games')
  assert.equal(backupSummary(0, 0, bytes), 'No backups yet')
  assert.equal(backupSummary(1, 5, bytes), '1 backup · 5 bytes')
  assert.equal(backupSummary(12, 2048, bytes), '12 backups · 2048 bytes')
  assert.equal(overviewSummary({ snapshots: 0, totalBytes: 0, games: [] }, bytes), 'No backups yet')
  assert.equal(overviewSummary({ snapshots: 1, totalBytes: 9, games: [{}] }, bytes), '9 bytes in 1 backup of 1 game')
  assert.equal(overviewSummary({ snapshots: 34, totalBytes: 9, games: [{}, {}] }, bytes), '9 bytes in 34 backups of 2 games')
})

test('routeText and sourceText', () => {
  assert.equal(routeText({}), 'Any version')
  assert.equal(routeText({ routeLabel: ' ' }), 'Any version')
  assert.equal(routeText({ routeLabel: 'Steam' }), 'Steam')
  assert.equal(sourceText({ source: 'catalog' }), 'Found automatically')
  assert.equal(sourceText({ source: 'user' }), 'Chosen by you')
})

test('newestFirst and latestRestorable', () => {
  const list = [snap('a', 1), snap('c', 3, { missing: true }), snap('b', 2), snap('d', 3)]
  assert.deepEqual(newestFirst(list).map(s => s.id), ['d', 'c', 'b', 'a'])
  assert.equal(list[0].id, 'a')
  assert.equal(latestRestorable(list).id, 'd')
  assert.equal(latestRestorable([snap('x', 1, { missing: true })]), undefined)
  assert.equal(latestRestorable([]), undefined)
})

test('actionBlocks: reasons by state', () => {
  const shots = [snap('a', 1)]
  assert.deepEqual(actionBlocks(view({ snapshots: shots })), { backup: '', restore: '', configure: '' })
  assert.match(actionBlocks(view({ snapshots: [] })).restore, /no backups/i)
  assert.equal(actionBlocks(view({ snapshots: [snap('a', 1, { missing: true })] })).restore, 'There are no backups to restore yet.')
  const none = actionBlocks(view({ mappings: [], snapshots: shots }))
  assert.match(none.backup, /set up/i)
  assert.match(none.restore, /set up/i)
  assert.equal(none.configure, '')
  assert.match(actionBlocks(view({ mappings: [mapping({ enabled: false })], snapshots: shots })).backup, /turned off/)
  assert.equal(actionBlocks(view({ mappings: [mapping({ enabled: false })], snapshots: shots })).restore, '')
  assert.match(actionBlocks(view({ mappings: [mapping({ missing: true })], snapshots: shots })).backup, /can't be found/)
  const busy = actionBlocks(view({ job: { id: 'j' }, snapshots: shots }))
  assert.match(busy.backup, /running/)
  assert.match(busy.restore, /running/)
  assert.match(busy.configure, /running/)
  const down = actionBlocks(view({ storeAvailable: false, snapshots: shots }))
  assert.match(down.backup, /isn't available/)
  assert.equal(down.configure, '')
  const interrupted = actionBlocks(view({ interrupted: { id: 'i' }, snapshots: shots }))
  assert.match(interrupted.backup, /interrupted restore/)
  assert.match(interrupted.configure, /interrupted restore/)
})

test('automaticLine: effective state, source and the tracking note', () => {
  assert.equal(automaticLine({ automatic: true, override: 'default', trackingOff: false }).text, 'Automatic backups are on for this game (following the general setting). One is made after the game closes.')
  assert.equal(automaticLine({ automatic: false, override: 'off', trackingOff: false }).text, 'Automatic backups are off for this game.')
  assert.equal(automaticLine({ automatic: true, override: 'on', trackingOff: false }).note, '')
  assert.match(automaticLine({ automatic: false, override: 'on', trackingOff: true }).note, /playtime tracking/)
})

const plan = (extra = {}) => ({ planId: 'p1', snapshot: snap('s', 1), mappingId: 'm1', roots: [], files: [], add: 2, replace: 1, same: 3, kept: 4, bytes: 9, differentRoute: false, running: 'closed', ...extra })
const none = { confirmedClosed: false, differentRoute: false }

test('restoreBlock: gating order', () => {
  assert.match(restoreBlock(null, none), /not ready/)
  assert.equal(restoreBlock(plan(), none), '')
  assert.match(restoreBlock(plan({ snapshot: snap('s', 1, { missing: true }) }), none), /missing/)
  assert.match(restoreBlock(plan({ add: 0, replace: 0 }), none), /Nothing to restore/)
  assert.match(restoreBlock(plan({ add: 0, replace: 0, running: 'running' }), none), /Nothing to restore/)
  assert.equal(restoreBlock(plan({ running: 'running', runningDetail: 'Game.exe is running' }), { confirmedClosed: true, differentRoute: true }), 'Game.exe is running')
  assert.match(restoreBlock(plan({ running: 'running' }), none), /running/)
  assert.match(restoreBlock(plan({ running: 'unknown' }), none), /closed the game/)
  assert.equal(restoreBlock(plan({ running: 'unknown' }), { ...none, confirmedClosed: true }), '')
  assert.match(restoreBlock(plan({ differentRoute: true }), none), /different version/)
  assert.equal(restoreBlock(plan({ differentRoute: true }), { ...none, differentRoute: true }), '')
  assert.equal(restoreBlock(plan({ running: 'unknown', differentRoute: true }), { ...none, differentRoute: true }), "Confirm that you've closed the game.")
  assert.equal(restoreBlock(plan(), none, true), 'Restoring…')
  assert.equal(restoreBlock(plan({ add: 0, replace: 2 }), none), '')
})

test('restoreConfirmation only passes confirmations that were required', () => {
  const both = { confirmedClosed: true, differentRoute: true }
  assert.deepEqual(restoreConfirmation(plan(), both), { planId: 'p1', confirmedClosed: false, differentRoute: false })
  assert.deepEqual(restoreConfirmation(plan({ running: 'unknown', differentRoute: true }), both), { planId: 'p1', confirmedClosed: true, differentRoute: true })
  assert.deepEqual(restoreConfirmation(plan({ running: 'unknown' }), none), { planId: 'p1', confirmedClosed: false, differentRoute: false })
})

test('restoreHeadline and keptLine', () => {
  assert.equal(restoreHeadline(plan()), '2 files will be added and 1 file will be replaced. 3 files already match and will not change.')
  assert.equal(restoreHeadline(plan({ add: 0, replace: 1, same: 1 })), '1 file will be replaced. 1 file already matches and will not change.')
  assert.equal(restoreHeadline(plan({ add: 1, replace: 0, same: 0 })), '1 file will be added.')
  assert.equal(restoreHeadline(plan({ add: 0, replace: 0 })), 'Nothing to restore: every file already matches this backup.')
  assert.equal(keptLine({ kept: 0 }), '')
  assert.equal(keptLine({ kept: 1 }), "1 other file in the folder isn't part of this backup and will be left alone.")
  assert.match(keptLine({ kept: 4 }), /^4 other files in the folder aren't part of this backup/)
})

test('capRows and changedFiles', () => {
  const rows = Array.from({ length: 700 }, (_, i) => i)
  const capped = capRows(rows)
  assert.equal(capped.shown.length, 500)
  assert.equal(capped.hidden, 200)
  assert.equal(moreText(capped.hidden), 'and 200 more')
  assert.deepEqual(capRows([1, 2], 500), { shown: [1, 2], hidden: 0 })
  assert.deepEqual(capRows([1, 2, 3], 2, 10), { shown: [1, 2], hidden: 8 })
  const files = [{ action: 'add' }, { action: 'same' }, { action: 'replace' }]
  assert.deepEqual(changedFiles({ files }).map(f => f.action), ['add', 'replace'])
})

test('deleteConfirm: counts, pinned and the undo warning', () => {
  const one = deleteConfirm([snap('a', 1)])
  assert.equal(one.title, 'Delete 1 backup?')
  assert.equal(one.confirm, 'Delete backup')
  assert.equal(one.pinned, 0)
  assert.equal(one.pinnedMessage, '')
  assert.match(one.message, /can't be undone/)
  const some = deleteConfirm([snap('a', 1, { pinned: true }), snap('b', 2), snap('c', 3, { pinned: true })])
  assert.equal(some.title, 'Delete 3 backups?')
  assert.equal(some.confirm, 'Delete 3 backups')
  assert.equal(some.pinned, 2)
  assert.equal(some.pinnedMessage, '2 of them are pinned.')
  assert.equal(deleteConfirm([snap('a', 1, { pinned: true }), snap('b', 2)]).pinnedMessage, '1 of them is pinned.')
  assert.equal(deleteConfirm([snap('a', 1, { pinned: true })]).pinnedMessage, 'It is pinned.')
  assert.equal(deleteConfirm([snap('a', 1, { pinned: true }), snap('b', 2, { pinned: true })]).pinnedMessage, 'All of them are pinned.')
})

test('removeMappingText and removeBackupsPrompt say backups are kept or can be kept', () => {
  assert.match(removeMappingText({ label: 'Saves', snapshotCount: 3 }).message, /Its 3 backups are kept/)
  assert.match(removeMappingText({ label: 'Saves', snapshotCount: 1 }).message, /Its 1 backup is kept/)
  assert.match(removeMappingText({ label: 'Saves', snapshotCount: 0 }).message, /no backups/)
  assert.equal(removeMappingText({ label: 'Saves', snapshotCount: 0 }).title, 'Stop backing up "Saves"?')
  const prompt = removeBackupsPrompt('Fake Game', 2, '5 MB')
  assert.match(prompt, /"Fake Game" has 2 save backups \(5 MB\)/)
  assert.match(prompt, /Cancel keeps them/)
  assert.match(prompt, /can't be undone/)
})

test('importNotice warns only when the backup is from another game', () => {
  const same = importNotice({ originTitle: 'Fake Game', sameGame: true }, 'Fake Game')
  assert.match(same.text, /not been applied/)
  assert.equal(same.warning, '')
  const other = importNotice({ originTitle: 'Other', sameGame: false }, 'Fake Game')
  assert.match(other.warning, /made for "Other", not for "Fake Game"/)
})

test('parseKeep: whole numbers from 1 to 200', () => {
  assert.deepEqual(parseKeep(' 10 '), { ok: true, value: 10 })
  assert.deepEqual(parseKeep('1'), { ok: true, value: 1 })
  assert.deepEqual(parseKeep('200'), { ok: true, value: 200 })
  for (const bad of ['', 'abc', '0', '201', '-1', '2.5', '1e2', '10 backups']) assert.equal(parseKeep(bad).ok, false, bad)
  assert.match(parseKeep('0').error, /between 1 and 200/)
  assert.match(parseKeep('x').error, /whole number/)
})

test('parseBudgetGb and budgetGbText: GB in the UI, MB in the API', () => {
  assert.deepEqual(parseBudgetGb('0'), { ok: true, value: 0 })
  assert.deepEqual(parseBudgetGb('5'), { ok: true, value: 5120 })
  assert.deepEqual(parseBudgetGb(' 2.5 '), { ok: true, value: 2560 })
  assert.deepEqual(parseBudgetGb('2,5'), { ok: true, value: 2560 })
  assert.deepEqual(parseBudgetGb('0.01'), { ok: true, value: 10 })
  for (const bad of ['', 'x', '-1', '1.234', '1e3', '100001', '5 GB']) assert.equal(parseBudgetGb(bad).ok, false, bad)
  assert.equal(budgetGbText(0), '0')
  assert.equal(budgetGbText(-5), '0')
  assert.equal(budgetGbText(5120), '5')
  assert.equal(budgetGbText(2560), '2.5')
  assert.equal(budgetGbText(1), '0')
  assert.equal(budgetGbText(10), '0.01')
  assert.deepEqual(parseBudgetGb(budgetGbText(7680)), { ok: true, value: 7680 })
})

test('parseExclusions: one per line, trimmed, no blanks or duplicates', () => {
  assert.deepEqual(parseExclusions(' a \r\n\r\nb\na\n  '), ['a', 'b'])
  assert.deepEqual(parseExclusions(''), [])
})

test('drafts: from a mapping, to the API input, and dirty checks', () => {
  const draft = draftFromMapping(mapping({ routeKey: 'steam', exclusions: ['*.log', 'cache'] }))
  assert.deepEqual(draft, { id: 'm1', label: 'Saves', routeKey: 'steam', folders: [{ path: 'C:\\Fake\\Saves', exists: true }], exclusions: '*.log\ncache', enabled: true })
  assert.deepEqual(draftToInput({ ...draft, label: '  Saves ', exclusions: '*.log\n\ncache\n' }), { id: 'm1', routeKey: 'steam', label: 'Saves', paths: ['C:\\Fake\\Saves'], enabled: true, exclusions: ['*.log', 'cache'] })
  const anyVersion = draftToInput({ ...draft, routeKey: '', id: undefined })
  assert.equal('routeKey' in anyVersion, false)
  assert.equal('id' in anyVersion, false)
  assert.equal(draftDirty(draft, draft), false)
  assert.equal(draftDirty(draft, { ...draft, label: 'Saves ' }), false)
  assert.equal(draftDirty(draft, { ...draft, exclusions: '*.log\n\ncache\n' }), false)
  assert.equal(draftDirty(draft, { ...draft, enabled: false }), true)
  assert.equal(draftDirty(draft, { ...draft, routeKey: '' }), true)
  assert.equal(draftDirty(draft, { ...draft, folders: [] }), true)
  assert.equal(draftDirty(emptyDraft(), emptyDraft()), false)
})

test('addFolder: skips a folder that is already in the list', () => {
  const picked = { path: 'C:\\Fake\\Saves', files: 3, bytes: 30, tooLarge: false }
  const first = addFolder(emptyDraft(), picked)
  assert.equal(first.added, true)
  assert.deepEqual(first.draft.folders, [{ path: 'C:\\Fake\\Saves', exists: true, files: 3, bytes: 30, tooLarge: false, warning: undefined }])
  const again = addFolder(first.draft, { ...picked, path: 'c:\\fake\\saves\\' })
  assert.equal(again.added, false)
  assert.equal(again.draft, first.draft)
  assert.equal(addFolder(first.draft, { ...picked, path: 'C:\\Fake\\Other' }).draft.folders.length, 2)
})

test('draftProblems: name, a folder, and too-large folders', () => {
  const ok = { ...emptyDraft(), label: 'Saves', folders: [{ path: 'C:\\Fake\\Saves' }] }
  assert.deepEqual(draftProblems(ok), [])
  assert.deepEqual(draftProblems(emptyDraft()), ['Enter a name for this save location.', 'Add at least one folder.'])
  assert.deepEqual(draftProblems({ ...ok, label: '   ' }), ['Enter a name for this save location.'])
  assert.equal(draftProblems({ ...ok, label: 'x'.repeat(81) }).length, 1)
  assert.equal(draftProblems({ ...ok, label: 'x'.repeat(80) }).length, 0)
  assert.deepEqual(draftProblems({ ...ok, folders: [{ path: 'C:\\Fake\\Big\\', tooLarge: true }] }), ['"Big" is too large to back up. Choose a smaller folder.'])
})

test('notices: kinds, stickiness, replacement and the cap', () => {
  assert.equal(noticeSticky('saved'), false)
  assert.equal(noticeSticky('failed'), true)
  assert.equal(noticeSticky('deferred'), true)
  assert.deepEqual(['saved', 'failed', 'deferred'].map(noticeKicker), ['Save backed up', 'Save backup failed', 'Save backup waiting'])
  assert.equal(noticeLabel({ kind: 'failed', title: 'Fake Game', message: 'Disk full' }), 'Save backup failed: Fake Game. Disk full')
  const n = (gameId, kind, message = 'm') => ({ gameId, title: gameId, kind, message })
  let list = addNotice([], n('a', 'failed'), 'k1')
  list = addNotice(list, n('a', 'failed', 'again'), 'k2')
  assert.deepEqual(list.map(c => c.key), ['k2'])
  list = addNotice(list, n('a', 'deferred'), 'k3')
  assert.deepEqual(list.map(c => c.key), ['k2', 'k3'])
  list = addNotice(list, n('a', 'saved'), 'k4')
  assert.deepEqual(list.map(c => c.key), ['k4'])
  list = addNotice(list, n('b', 'failed'), 'k5')
  assert.deepEqual(removeNotice(list, 'k4').map(c => c.key), ['k5'])
  let many = []
  for (let i = 0; i < 4; i++) many = addNotice(many, n('f' + i, 'failed'), 'f' + i)
  many = addNotice(many, n('s', 'saved'), 's')
  many = addNotice(many, n('f9', 'failed'), 'f9')
  assert.equal(many.length, 5)
  assert.equal(many.some(c => c.key === 's'), false)
  many = addNotice(many, n('f10', 'failed'), 'f10')
  assert.deepEqual(many.map(c => c.key), ['f1', 'f2', 'f3', 'f9', 'f10'])
})

test('the library search ticks only games with one likely folder', () => {
  const item = (id, confidence = 'choose', extra = {}) => ({ files: 1, bytes: 10, tooLarge: false, ...extra, id, confidence, routeKey: '', routeLabel: '', label: id, roots: [{ id: 'r', path: 'C:\\Fake\\' + id }], exclusions: [] })
  const game = (gameId, candidates, emulated = false) => ({ gameId, title: gameId.toUpperCase(), emulated, candidates })
  const games = [game('one', [item('a')]), game('sure', [item('b', 'exact'), item('c')]), game('many', [item('d'), item('e')]), game('rom', [item('f')], true), game('big', [item('g', 'choose', { bytes: LARGE_FOLDER + 1 })]), game('huge', [item('h', 'exact', { tooLarge: true })])]
  const picks = firstPicks(games)
  assert.deepEqual([...picks], [pickKey('one', 'a'), pickKey('sure', 'b')])
  assert.deepEqual(pickedGames(games, new Set([...picks, pickKey('many', 'd'), pickKey('many', 'e'), pickKey('gone', 'x')])).map(entry => [entry.title, entry.candidateIds]), [['ONE', ['a']], ['SURE', ['b']], ['MANY', ['d', 'e']]])
  assert.deepEqual(pickedGames(games, new Set()), [])
})

test('the library search says what it found', () => {
  assert.equal(searchIntro({ checked: 0, setUp: 0, games: [] }), 'Your library has no games yet.')
  assert.match(searchIntro({ checked: 147, setUp: 1, games: [{}, {}] }), /saves for 2 games out of 147\. 1 game is already set up\./)
  assert.match(searchIntro({ checked: 3, setUp: 0, games: [] }), /^No saves were found for the 3 games/)
  assert.match(searchIntro({ checked: 3, setUp: 2, games: [] }), /^No other saves .* 2 games are already set up/)
  assert.equal(searchDoneText(0, false), 'No backup was made.')
  assert.equal(searchDoneText(2, true), '2 games backed up.')
  assert.match(searchDoneText(1, false), /turn on Back up automatically/)
})
