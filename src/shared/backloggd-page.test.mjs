// Runs the Backloggd page script (src-tauri/src/backloggd/page.js) against a small fake page and
// proves that a control GameLobbies never clicks is refused, also when the page puts it where Save
// should be. Run with `npm run test:web`.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import vm from 'node:vm'

const source = readFileSync(new URL('../../src-tauri/src/backloggd/page.js', import.meta.url), 'utf8')

/** A fake element: `q` maps a selector to the one element `querySelector` finds, `qa` to all. */
function node(tag, options = {}, parent = null) {
  const el = {
    tagName: tag.toUpperCase(),
    id: options.id || '',
    className: options.className || '',
    textContent: options.text || '',
    attrs: options.attrs || {},
    parentElement: parent,
    isConnected: true,
    q: {},
    qa: {},
    getAttribute (name) { return name in this.attrs ? this.attrs[name] : null },
    querySelector (sel) { return this.q[sel] || null },
    querySelectorAll (sel) { return this.qa[sel] || (this.q[sel] ? [this.q[sel]] : []) },
    contains (other) { for (let n = other; n; n = n.parentElement) if (n === this) return true; return false },
    getClientRects () { for (let n = this; n; n = n.parentElement) if (n.hidden) return []; return [1] },
    getBoundingClientRect () { return { left: 100, top: 200, width: 80, height: 30 } },
    scrollIntoView () {}
  }
  return el
}

function page(build) {
  const body = node('body')
  const doc = { body, q: {}, qa: {}, hit: null }
  const document = {
    body,
    querySelector: sel => doc.q[sel] || null,
    querySelectorAll: sel => doc.qa[sel] || (doc.q[sel] ? [doc.q[sel]] : []),
    elementFromPoint: () => doc.hit,
    getElementById: id => doc.q['#' + id] || null
  }
  const context = vm.createContext({
    document,
    window: { innerWidth: 1280, innerHeight: 900 },
    location: { pathname: '/games/hades/' },
    getComputedStyle: el => ({ visibility: 'visible', display: el.hidden ? 'none' : 'block' })
  })
  build(doc, body)
  const run = vm.runInContext(source, context)
  return (op, arg) => JSON.parse(JSON.stringify(run(op, arg)))
}

/** The editor with Save, and a hook to make the page hostile. */
function editorPage(hostile = () => {}) {
  return page((doc, body) => {
    const modal = node('div', { id: 'journal-game-modal' }, body)
    const wrap = node('div', { id: 'btn-save-log' }, modal)
    const button = node('button', { className: 'btn save-log', text: 'Save' }, wrap)
    wrap.qa['button.save-log'] = [button]
    doc.q['#journal-game-modal'] = modal
    doc.q['#btn-save-log'] = wrap
    doc.hit = button
    hostile({ doc, body, modal, wrap, button })
  })
}

test('a genuine Save button is a target', () => {
  const at = editorPage()('rect', { name: 'save' })
  assert.equal(at.found, true)
  assert.equal(at.x, 140)
})

test('a delete control where Save should be is never a target', () => {
  const cases = {
    'the delete button itself': ({ button }) => { button.id = 'delete-playthrough-btn' },
    'every log is removed': ({ button }) => { button.id = 'btn-destroy-all-logs-v2' },
    'a new log': ({ button }) => { button.id = 'new-log-btn' },
    'the quick editor': ({ button }) => { button.id = 'switch-editor-to-quick' },
    'the library entry': ({ button }) => { button.id = 'library-entry-editor-remove' },
    'a delete method': ({ button }) => { button.attrs['data-method'] = 'delete' },
    'a confirmation': ({ button }) => { button.attrs['data-confirm'] = 'Are you sure?' },
    'a delete class': ({ button }) => { button.className = 'btn save-log btn-delete' },
    'inside the overflow menu': ({ wrap, modal }) => { const menu = node('div', { id: 'overflow-dropdown' }, modal); wrap.parentElement = menu },
    'inside a delete form': ({ wrap, modal }) => { const form = node('form', { attrs: { 'data-method': 'delete' } }, modal); wrap.parentElement = form },
    'holding a delete control': ({ button }) => { button.q['#delete-playthrough-btn'] = node('span', {}, button) },
    'a delete icon hit inside it': ({ doc, button }) => { doc.hit = node('i', { className: 'fa remove-icon' }, button) }
  }
  for (const [name, hostile] of Object.entries(cases)) {
    assert.deepEqual(editorPage(hostile)('rect', { name: 'save' }), { found: false, why: 'forbidden' }, name)
  }
})

/** The editor's status button, a control only filling in fields clicks, made hostile by `hostile`. */
function statusPage(hostile) {
  return page((doc, body) => {
    const modal = node('div', { id: 'journal-game-modal' }, body)
    const button = node('button', { id: 'game-status-selector', className: 'btn-link' }, modal)
    doc.q['#journal-game-modal'] = modal
    doc.qa['#game-status-selector'] = [button]
    doc.hit = button
    hostile({ doc, button })
  })
}

test('a control only filling in fields clicks is also refused for its words or what it holds', () => {
  assert.equal(statusPage(() => {})('rect', { name: 'statusSelector' }).found, true)
  const cases = {
    'holding a confirmation': ({ button }) => { button.q['[data-method], [data-confirm]'] = node('span', {}, button) },
    'labelled delete': ({ button }) => { button.textContent = 'Delete log' },
    'labelled new log': ({ button }) => { button.textContent = 'New log' },
    'labelled quick': ({ button }) => { button.textContent = 'Quick editor' },
    'a delete class': ({ button }) => { button.className = 'btn-link btn-delete' }
  }
  for (const [name, hostile] of Object.entries(cases)) {
    assert.deepEqual(statusPage(hostile)('rect', { name: 'statusSelector' }), { found: false, why: 'forbidden' }, name)
  }
})

test('the controls automatic logging clicked before are not refused for their words', () => {
  const quick = page((doc, body) => {
    const side = node('div', { className: 'side-section' }, body)
    const button = node('button', { className: 'btn log-editor-btn', text: 'Quick log' }, side)
    button.q['[data-method], [data-confirm]'] = node('span', {}, button)
    doc.q['.side-section .d-none.d-md-flex .log-editor-btn'] = button
    doc.hit = button
  })
  assert.equal(quick('rect', { name: 'logButton' }).found, true)
  const labelled = editorPage(({ button }) => { button.textContent = 'Save and remove draft' })
  assert.equal(labelled('rect', { name: 'save' }).found, true)
  const wrapped = editorPage(({ wrap }) => { wrap.qa['button.save-log'] = [] })('rect', { name: 'save' })
  assert.equal(wrapped.found, true, 'a Save without an inner button is the wrapper, as before')
})

test('a covered Save is not clicked, and with two save buttons the wrapper is, as before', () => {
  const covered = editorPage(({ doc, body }) => { doc.hit = node('div', { className: 'modal-backdrop' }, body) })('rect', { name: 'save' })
  assert.equal(covered.why, 'covered')
  let wrapper
  const two = editorPage(({ wrap, button }) => { wrapper = wrap; wrap.qa['button.save-log'] = [button, node('button', { className: 'save-log' }, wrap)] })('rect', { name: 'save' })
  assert.equal(two.found, true, String(wrapper && wrapper.id))
})

test('names that are not targets find nothing', () => {
  const run = editorPage()
  for (const name of ['delete', 'deletePlaythrough', 'newLog', 'overflow', '#delete-playthrough-btn', 'constructor', '__proto__']) {
    assert.deepEqual(run('rect', { name }), { found: false, why: 'missing' }, name)
  }
  assert.deepEqual(run('rect', { name: 'playType', word: 'delete-playthrough-btn' }), { found: false, why: 'missing' })
  assert.deepEqual(run('rect', { name: 'toggle', word: 'delete' }), { found: false, why: 'missing' })
  assert.deepEqual(run('nothing'), { error: 'op' })
})

test('the script never reads page text it has no use for', () => {
  assert.ok(!source.includes('innerText') && !/password|cookie|localStorage/i.test(source))
  assert.ok(!/\.click\(\)|submit\(|MouseEvent|PointerEvent|'click'/.test(source), 'clicks come only from GameLobbies, at a checked position')
})

/**
 * The log editor as brief-backloggd.md maps it: hidden radios and checkboxes behind labels, the
 * status label and its window, `#status`, a bootstrap-select platform menu over a hidden select, and
 * hours hidden until time tracking is expanded. `change` edits it before the read.
 */
function formPage (change = () => {}) {
  return page((doc, body) => {
    const add = (tag, options, parent, selectors = []) => {
      const el = node(tag, options, parent)
      Object.assign(el, options.props || {})
      if (el.id) selectors = ['#' + el.id, ...selectors]
      for (const sel of selectors) (doc.qa[sel] = doc.qa[sel] || []).push(el)
      if (el.id) doc.q['#' + el.id] = el
      return el
    }
    const modal = add('div', { id: 'journal-game-modal' }, body)
    const inModal = sel => { modal.qa[sel] = doc.qa[sel]; modal.q[sel] = doc.qa[sel][0] }
    const main = add('div', { id: 'log-editor-full' }, modal)
    const hiddenBox = (id, checked, text) => {
      const input = add('input', { id, props: { type: 'checkbox', checked, hidden: true, labels: [] } }, main)
      const label = add('label', { text, attrs: { for: id } }, main, [`label[for='${id}']`])
      input.labels.push(label)
      return input
    }
    add('input', { id: 'status', props: { type: 'hidden', value: 'playing', hidden: true } }, main)
    add('input', { id: 'current_playthrough', props: { type: 'hidden', value: '1234567', hidden: true } }, main)
    const logs = add('div', { id: 'playthrough-container' }, main)
    logs.qa['button[playthrough_id]'] = [add('button', { attrs: { playthrough_id: '1234567' } }, logs)]
    hiddenBox('play_toggle_checkbox', false, 'Completed')
    hiddenBox('playing_toggle_checkbox', true, 'Playing')
    hiddenBox('backlog_toggle_checkbox', false, 'Backlog')
    hiddenBox('wishlist_toggle_checkbox', false, 'Wishlist')
    for (const id of ['play_toggle_checkbox', 'playing_toggle_checkbox', 'backlog_toggle_checkbox', 'wishlist_toggle_checkbox']) inModal('#' + id)
    // The status button and its label share their classes; only the label's id is read.
    add('button', { id: 'game-status-selector', className: 'btn-link play-type-bkg completed' }, main)
    add('label', { id: 'play-toggle-label', className: 'play-type-bkg w-100 completed', text: 'Completed' }, main)
    const window = add('div', { id: 'play-type-modal', props: { hidden: true } }, body)
    for (const word of ['played', 'completed', 'retired', 'shelved', 'abandoned']) {
      const item = add('div', { id: word, className: 'play-type-bkg' }, window)
      window.qa['#' + word] = [item]
    }
    for (let n = 0; n <= 10; n++) {
      const id = 'rating_modal_' + n
      add('input', { id, props: { type: 'radio', checked: n === 7, hidden: true } }, main)
      if (n) add('label', { attrs: { for: id } }, main, [`label[for='${id}']`])
    }
    add('input', { id: 'started-on-datepicker', attrs: { placeholder: 'dd/mm/yyyy' }, props: { value: '04/07/2026' } }, main)
    add('input', { id: 'finished-on-datepicker', props: { value: '' } }, main)
    const options = [['', 'None'], ['6', 'PC (Microsoft Windows)'], ['48', 'PlayStation 4']]
      .map(([value, text], i) => ({ value, textContent: text, selected: i === 1 }))
    add('select', { id: 'playthrough_platform', props: { options, multiple: false, hidden: true } }, main)
    const menu = add('div', { id: 'bs-select-1', props: { hidden: true } }, main)
    options.forEach((o, i) => add('li', { id: 'bs-select-1-' + i, text: o.textContent, attrs: { role: 'option' } }, menu))
    hiddenBox('playthrough-mastered', true, 'Mastered')
    add('input', { id: 'time-tracking-checkbox', props: { type: 'checkbox', checked: true, labels: [] } }, main)
    const open = add('div', { id: 'time-tracking-expanded', props: { hidden: true } }, main)
    for (const [id, value] of [['played-hours', '12'], ['played-minutes', '30'], ['finished-hours', ''], ['finished-minutes', '']]) {
      add('input', { id: 'playthrough-time-' + id, props: { value, hidden: true } }, open)
    }
    add('textarea', { id: 'review', props: { value: 'Brilliant \u{1F600}' } }, main)
    hiddenBox('log_spoilers_checkbox', false, 'Contains spoilers')
    change({ doc, add, main, modal, window, menu })
  })
}

test('the log editor is read as its real parts show it', () => {
  const read = formPage()('fields')
  assert.deepEqual(read.status, { played: false, playing: true, backlog: false, wishlist: false, word: 'completed', input: 'playing', selector: true })
  assert.equal(read.statusMenu, false, 'the status window is closed')
  assert.deepEqual(read.logs, { count: 1, ids: ['1234567'], current: '1234567' })
  assert.deepEqual(read.rating, { value: 7, locked: false }, 'hidden radios still read')
  assert.equal(read.dateHint, 'dd/mm/yyyy')
  assert.deepEqual(read.startedOn, { value: '04/07/2026', locked: false })
  assert.deepEqual(read.platform, { options: [6, 48], selected: [6], other: false, multiple: false, locked: false, menu: false })
  assert.deepEqual(read.mastered, { on: true, locked: false }, 'a hidden checkbox still reads')
  assert.deepEqual(read.tracking, { open: false })
  assert.deepEqual(read.playedHours, { value: '12', locked: false }, 'hours read while hidden')
  assert.deepEqual(read.review, { value: 'Brilliant \u{1F600}', locked: false })
  assert.deepEqual(read.spoilers, { on: false, locked: false })
})

test('what the editor clicks is a shown label, never the hidden input behind it', () => {
  let parts
  const run = formPage(p => { parts = p })
  const at = (name, arg, el) => { parts.doc.hit = el; return run('rect', { name, ...arg }) }
  const label = id => parts.doc.qa[`label[for='${id}']`][0]
  assert.equal(at('rating', { n: 7 }, label('rating_modal_7')).found, true)
  assert.equal(at('toggle', { word: 'backlog' }, label('backlog_toggle_checkbox')).found, true)
  assert.equal(at('mastered', {}, label('playthrough-mastered')).found, true)
  assert.equal(at('playType', { word: 'completed' }, parts.doc.q['#completed']).why, 'missing', 'the window is closed')
  assert.equal(at('platformOption', { id: 48 }, parts.doc.q['#bs-select-1-2']).why, 'hidden', 'the menu is closed')
})

test('the editor is read the same once the window and menu are open, and duplicates read as nothing', () => {
  const read = formPage(({ window, menu }) => { window.hidden = false; menu.hidden = false })('fields')
  assert.equal(read.statusMenu, true)
  assert.equal(read.platform.menu, true)
  const twice = formPage(({ add, main }) => { add('textarea', { id: 'review', props: { value: 'other' } }, main) })('fields')
  assert.equal(twice.review, null, 'two reviews are no review')
  const statuses = formPage(({ add, main }) => { add('input', { id: 'status', props: { type: 'hidden', value: 'completed' } }, main) })('fields')
  assert.equal(statuses.status.input, '', 'two status fields hold nothing')
})

test('a review longer than it reads is marked cut, counted in characters', () => {
  const long = '\u{1F600}'.repeat(20000)
  const whole = formPage(({ doc }) => { doc.q['#review'].value = long })('fields')
  assert.equal(whole.review.cut, undefined, '20000 wide characters are whole')
  assert.equal(Array.from(whole.review.value).length, 20000)
  const cut = formPage(({ doc }) => { doc.q['#review'].value = long + 'x' })('fields')
  assert.equal(cut.review.cut, true)
})