import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { directText, usedKeys } from './screen-text.mjs'

// Screens whose text has not moved yet, and files without text for the user.
const LATER = new Set([
  'App.tsx', 'about.ts', 'accounts.ts', 'accounts.tsx', 'achievement-parts.tsx', 'achievements-dashboard.tsx',
  'achievements.ts', 'achievements.tsx', 'api-keys.ts', 'api-keys.tsx', 'appearance-card.tsx', 'appearance.ts',
  'backlog.ts', 'backlog.tsx', 'backloggd.ts', 'backloggd.tsx', 'collections.ts', 'collections.tsx',
  'controller-info.tsx', 'cover-picker.tsx', 'customize-page.tsx', 'defaults.ts', 'density.ts', 'duplicates.ts',
  'duplicates.tsx', 'format.ts', 'game-notes.tsx', 'game-page.tsx', 'game-shortcuts.tsx', 'health-items.tsx',
  'i18n.ts', 'igdb-details.tsx', 'igdb-setup.tsx', 'image-wall.tsx', 'launcher-assign.tsx', 'launcher-settings.tsx',
  'launchers.ts', 'library-settings.tsx', 'link-review.tsx', 'main.tsx', 'memories.ts', 'recent-shelf.tsx',
  'retro-match.tsx', 'retro-setup.tsx', 'review-panel.tsx', 'rom-watch.ts', 'route-tools.tsx', 'routes.ts',
  'save-backup-notices.tsx', 'save-backups-settings.tsx', 'save-backups.ts', 'save-backups.tsx', 'save-list-licence.ts', 'save-search.tsx',
  'session-history.tsx', 'sessions.ts', 'settings-view.tsx', 'setup-view.tsx', 'sheet.tsx', 'stats-view.tsx',
  'stats.ts', 'steam-added.tsx', 'steam-owned-setup.tsx', 'storage-view.tsx', 'storage.ts', 'store-icons.tsx',
  'store-time.ts', 'theme-repository.tsx', 'unknown-game-notice.tsx', 'unknown-games.ts', 'unlock-notices.tsx', 'updates-section.tsx',
  'wiki-details.tsx', 'your-review.tsx'
])

const folders = ['../renderer/', './']
const files = folders.flatMap(folder => readdirSync(new URL(folder, import.meta.url)).filter(name => /\.tsx?$/.test(name) && !name.endsWith('.d.ts')).map(name => ({ name, source: readFileSync(new URL(folder + name, import.meta.url), 'utf8') })))

test('the finder sees direct text and leaves code alone', () => {
  assert.equal(directText('a.tsx', '<b title="Close it">Hello there</b>').length, 2)
  assert.equal(directText('a.tsx', "const a = 'Could not save'; const b = `Open ${x} now`").length, 2)
  assert.deepEqual(directText('a.tsx', "<b className=\"gp-row wide\" data-x={kind === 'Steam Deck'}>{t('common.save')}</b>"), [])
})

test('no screen has text written directly in it', () => {
  assert.deepEqual(files.filter(file => !LATER.has(file.name)).flatMap(file => directText(file.name, file.source)), [])
})

test('every message name that is used exists', () => {
  const texts = JSON.parse(readFileSync(new URL('./locales/en.json', import.meta.url), 'utf8'))
  assert.deepEqual([...new Set(files.flatMap(file => usedKeys(file.source)))].filter(key => !(key in texts)), [])
})
