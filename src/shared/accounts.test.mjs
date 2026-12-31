// Run with `npm run test:web` (Node strips the TypeScript types of accounts.ts).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { accountLine, canSync, choicesFor, defaultChoice, setupOptions, setupSteps, signInStores } from './accounts.ts'

const steam = { store: 'steam', name: 'Steam', available: true, mode: 'account', signedIn: true, keySet: true, signingIn: false, last: null, notice: null }

test('account lines follow sign-in, mode and the Steam key', () => {
  assert.equal(accountLine(steam).state, 'ok')
  assert.equal(accountLine({ ...steam, keySet: false }).pill, 'Key missing')
  assert.equal(accountLine({ ...steam, mode: 'installed' }).pill, 'Installed only')
  assert.equal(accountLine({ ...steam, signedIn: false, mode: 'installed' }).state, 'off')
  assert.equal(accountLine({ ...steam, signingIn: true }).pill, 'Signing in')
  assert.equal(accountLine({ ...steam, store: 'gog', name: 'GOG', available: false, signedIn: false }).state, 'installed')
})

test('sync needs a signed-in account, the account mode and (Steam) the key', () => {
  assert.equal(canSync(steam), true)
  assert.equal(canSync({ ...steam, keySet: false }), false)
  assert.equal(canSync({ ...steam, mode: 'installed' }), false)
  assert.equal(canSync({ ...steam, signedIn: false }), false)
  assert.equal(canSync({ ...steam, signingIn: true }), false)
  assert.equal(canSync({ ...steam, available: false }), false)
})

test('the sign-in step appears only when a sign-in was chosen', () => {
  assert.deepEqual(setupSteps({ steam: 'signin' }), ['welcome', 'stores', 'choices', 'signin', 'folders', 'keys', 'done'])
  assert.deepEqual(setupSteps({ steam: 'installed', gog: 'signin' }), ['welcome', 'stores', 'choices', 'signin', 'folders', 'keys', 'done'])
  assert.deepEqual(setupSteps({ steam: 'installed' }), ['welcome', 'stores', 'choices', 'folders', 'keys', 'done'])
  assert.deepEqual(setupSteps({}), ['welcome', 'stores', 'choices', 'folders', 'keys', 'done'])
})

test('choices cover every store and never ask for a sign-in that is not offered', () => {
  const stores = [
    { id: 'steam', name: 'Steam', signIn: true, note: '' },
    { id: 'gog', name: 'GOG', signIn: false, note: '' },
    { id: 'ea', name: 'EA app', signIn: false, note: '' }
  ]
  assert.equal(defaultChoice(stores[0]), 'signin')
  assert.equal(defaultChoice(stores[1]), 'installed')
  assert.deepEqual(choicesFor(stores, ['steam', 'gog'], { gog: 'signin' }), { steam: 'signin', gog: 'installed', ea: 'skip' })
  assert.deepEqual(choicesFor(stores, [], {}), { steam: 'skip', gog: 'skip', ea: 'skip' })
  assert.deepEqual(choicesFor(stores, ['steam'], { steam: 'installed' }), { steam: 'installed', gog: 'skip', ea: 'skip' })
})

test('a running Steam sign-in points to the browser', () => {
  assert.equal(accountLine({ ...steam, signingIn: true }).label, 'Continue signing in to Steam in your browser')
})

test('cookie stores: their own lines, sign in again, and the setup lists them', () => {
  const gog = { ...steam, store: 'gog', name: 'GOG' }
  assert.equal(accountLine(gog).label, 'Signed in · owned games and GOG playtime are synced')
  assert.equal(accountLine({ ...gog, store: 'battlenet', name: 'Battle.net' }).label, 'Signed in · owned games are synced')
  assert.equal(accountLine({ ...gog, last: { ok: false, message: 'x', checkedAt: 1, needsSignIn: true } }).pill, 'Sign in again')
  assert.equal(accountLine({ ...gog, signingIn: true }).label, 'Sign in to GOG in your browser, then paste the address it ends on')
  assert.equal(accountLine({ ...gog, store: 'battlenet', name: 'Battle.net', signingIn: true }).label, 'Finish signing in to Battle.net in its sign-in window')
  assert.equal(canSync({ ...gog, keySet: true }), true)
  const stores = [
    { id: 'steam', name: 'Steam', signIn: true, note: '' },
    { id: 'gog', name: 'GOG', signIn: true, note: '' },
    { id: 'epic', name: 'Epic Games', signIn: false, note: '' }
  ]
  assert.deepEqual(signInStores(stores, { steam: 'installed', gog: 'signin', epic: 'signin' }).map(s => s.id), ['gog'])
})

test('PlayStation lists console games and has no installed-files mode', () => {
  const ps = { ...steam, store: 'playstation', name: 'PlayStation' }
  assert.equal(accountLine(ps).label, 'Signed in · PS4 and PS5 games you bought or played are listed (console only)')
  assert.equal(accountLine({ ...ps, mode: 'installed' }).pill, 'Off')
  assert.equal(accountLine({ ...ps, signingIn: true }).label, 'Finish signing in to PlayStation in its sign-in window')
  assert.equal(accountLine({ ...ps, last: { ok: false, message: 'x', checkedAt: 1, needsSignIn: true } }).pill, 'Sign in again')
  assert.equal(canSync(ps), true)
  assert.deepEqual(setupOptions({ id: 'playstation', name: 'PlayStation', signIn: true, note: '' }), ['signin', 'skip'])
  assert.deepEqual(setupOptions({ id: 'gog', name: 'GOG', signIn: true, note: '' }), ['signin', 'installed', 'skip'])
  assert.deepEqual(setupOptions({ id: 'ea', name: 'EA app', signIn: false, note: '' }), ['installed', 'skip'])
})
