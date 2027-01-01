// Builds src-tauri/src/save_community.jsonl.gz from the Ludusavi manifest (MIT, compiled from PCGamingWiki).
// A second list, BloodShed's extra manifest (MIT), adds Steam and GOG games the first one doesn't cover.
// SKIPPED holds the Steam numbers of its entries that were checked by hand and point at game files.
// Run by hand before a release: `node .github/scripts/save-list.mjs`. The app never downloads it.
// Kept: games with a Windows location tagged as saves. A game without a Steam or GOG number (only from the
// first list) has neither s nor g; the app finds it by its exact title and its paths are all in p. Every path is rewritten to
// one of BASES plus checked segments, where `*` is the only wildcard; anything else is dropped.
// A file or pattern stands for the folder that holds it. Where that folder also holds game files or other
// games' saves, the path ends in `/`: it then only counts when it is a folder itself (a clear file is dropped).
// A number listed as an extra of one game but as the main number of another belongs to the latter.
// Steam's `userdata/<account>/<app>/remote` is left out because the app finds that folder for every game.
// Output, one JSON object per line: t title, s Steam numbers, g GOG numbers, p paths, ps and pg paths that
// apply to one store only, r when saves are kept in the registry too, o when a game of the same series uses the folder as well,
// x when the entry comes from the second list. The first line holds the licence.

import { createHash } from 'node:crypto'
import { readFileSync, writeFileSync } from 'node:fs'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { gzipSync } from 'node:zlib'

const HOME = 'https://raw.githubusercontent.com/mtkennerly/ludusavi-manifest/refs/heads/'
const TARGET = fileURLToPath(new URL('../../src-tauri/src/save_community.jsonl.gz', import.meta.url))
const EXTRA = 'https://raw.githubusercontent.com/BloodShed-Oni/ludusavi-extra-manifests/main/'
const SKIPPED = new Set(['1150700', '358290', '2739590'])
const MAX_PATHS = 24

const unquote = raw => {
  const text = raw.trim()
  if (text.startsWith('"')) return JSON.parse(text)
  if (text.startsWith("'")) return text.slice(1, -1).replace(/''/g, "'")
  return text
}
const keyOf = line => unquote(line.trim().replace(/:( \{\})?$/, ''))

export function parseManifest(text) {
  const games = []
  let game, section, item, list, when
  for (const line of text.split(/\r?\n/)) {
    const t = line.trim()
    if (!t || t === '---' || t.startsWith('#')) continue
    const indent = line.length - line.trimStart().length
    if (indent === 0) {
      game = { title: keyOf(line), files: [], registry: [], steam: [], gog: [] }
      games.push(game); section = item = list = undefined
    } else if (indent === 2) {
      section = t.replace(/:.*$/, ''); item = list = undefined
    } else if (section === 'files' || section === 'registry') {
      if (indent === 4) { item = { path: keyOf(line), tags: [], when: [] }; game[section].push(item); list = undefined }
      else if (!item) throw new Error('Unexpected line: ' + line)
      else if (t === 'tags:' || t === 'when:') list = t.slice(0, -1)
      else if (list === 'tags' && t.startsWith('- ')) item.tags.push(unquote(t.slice(2)))
      else if (list === 'when') {
        if (t.startsWith('- ')) { when = {}; item.when.push(when) }
        const pair = t.replace(/^- /, '').match(/^(\w+): (.+)$/)
        if (pair) when[pair[1]] = unquote(pair[2])
      }
    } else if ((section === 'steam' || section === 'gog') && /^id: \d+$/.test(t)) { game[section].push(t.slice(4)); game[section + 'Main'] = t.slice(4) }
    else if (section === 'id') {
      const extra = t.match(/^(steam|gog)Extra:$/)
      if (extra) list = extra[1]
      else if (/^- \d+$/.test(t) && list) game[list].push(t.slice(2))
      else list = undefined
    }
  }
  return games
}

const PREFIXES = [
  [/^(c:\/users\/(<osusername>|<storeuserid>|%username%)|\$user)(?=\/)/i, '<home>'],
  [/^<winLocalAppData>low(?=\/)/i, '<localLow>'],
  [/^<winLocalAppDataLow>(?=\/)/, '<localLow>'],
  [/^<home>\/AppData\/LocalLow(?=\/)/i, '<localLow>'],
  [/^(<home>\/AppData\/Local|<winLocalAppData>)(?=\/)/i, '<localAppData>'],
  [/^(<home>\/AppData\/Roaming|<winAppData>)(?=\/)/i, '<roamingAppData>'],
  [/^(<home>\/(My )?Documents|<winDocuments>)(?=\/)/i, '<documents>'],
  [/^<home>\/Saved Games(?=\/)/i, '<savedGames>'],
  [/^<home>(?=\/)/, '<profile>'],
  [/^<winPublic>(?=\/)/, '<public>'],
  [/^<winProgramData>(?=\/)/, '<programData>'],
  [/^<root>\/userdata(?=\/)/, '<steamUserdata>'],
  [/^<base>(?=\/)/, '<install>']
]
export const BASES = ['<localLow>', '<localAppData>', '<roamingAppData>', '<documents>', '<savedGames>', '<profile>', '<public>', '<programData>', '<steamUserdata>', '<install>']
const SHARED = new Set(['my games', 'packages', 'documents', 'public documents', 'appdata', 'saved games'])

export function template(path) {
  let text = path.replace(/\\/g, '/').replace(/\/+/g, '/').replace(/\/$/, '')
  for (const [from, to] of PREFIXES) text = text.replace(from, to)
  const [base, ...rest] = text.split('/')
  if (!BASES.includes(base) || rest.length === 0) return null
  const deep = rest.indexOf('**')
  const parts = (deep >= 0 ? rest.slice(0, deep) : rest).map(part => part
    .replace(/<storeUserId>|<osUserName>|\[[^\]]*\]|\{[^}]*\}|\?/g, '*').replace(/\*+/g, '*'))
  if (parts.length === 0 || parts.length > 16) return null
  // eslint-disable-next-line no-control-regex
  if (parts.some(part => !part || part.length > 120 || /[<>:"|%\u0000-\u001f]/.test(part) || /[. ]$/.test(part))) return null
  if (base === '<steamUserdata>') {
    if (parts[0] !== '*' || !/^\d+$/.test(parts[1] ?? '') || (parts[2] ?? '').toLowerCase() === 'remote') return null
  } else if (base === '<install>') {
    if (parts.length === 1 && /\.\w+$/.test(parts[0]) || !parts.some(part => /[\p{L}\p{N}]{2}/u.test(part))) return null
  } else {
    const own = parts.findIndex(part => !SHARED.has(part.toLowerCase()))
    if (own < 0 || parts[own].includes('*') && !/[\p{L}\p{N}]{3}/u.test(parts[own])) return null
  }
  return [base, ...parts].join('/')
}

const onWindows = item => item.when.length === 0 || item.when.some(w => !w.os || w.os === 'windows')
const isSave = item => item.tags.includes('save')
const forStore = (item, store) => {
  const windows = item.when.filter(w => !w.os || w.os === 'windows')
  return windows.length === 0 || windows.some(w => !w.store || w.store === store)
}
const unique = list => {
  const seen = new Set()
  return list.filter(value => { const key = value.toLowerCase(); if (seen.has(key)) return false; seen.add(key); return true }).sort((a, b) => a < b ? -1 : a > b ? 1 : 0)
}

export function entryOf(game) {
  const s = unique(game.steam), g = unique(game.gog)
  const saves = game.files.filter(item => isSave(item) && onWindows(item))
  const paths = store => unique(saves.filter(item => forStore(item, store)).map(item => template(item.path)).filter(Boolean)).slice(0, MAX_PATHS)
  const steam = s.length ? paths('steam') : [], gog = (g.length ? paths('gog') : []).filter(path => !path.startsWith('<steamUserdata>'))
  const registry = game.registry.some(isSave) && { r: true }, name = game.title.replace(/\s+/g, ' ').trim().slice(0, 200)
  if (!s.length && !g.length) {
    const p = unique(saves.map(item => template(item.path)).filter(path => path && !path.startsWith('<steamUserdata>'))).slice(0, MAX_PATHS)
    return p.length ? { t: name, p, ...registry } : null
  }
  if (!steam.length && !gog.length) return null
  const both = s.length && g.length ? steam.filter(path => gog.includes(path)) : [...steam, ...gog]
  const ps = steam.filter(path => !both.includes(path)), pg = gog.filter(path => !both.includes(path))
  return { t: name, ...(s.length && { s }), ...(g.length && { g }), ...(both.length && { p: both }), ...(ps.length && { ps }), ...(pg.length && { pg }), ...registry }
}

const ASSETS = /^(.*[_ ]?data|bin|bin32|bin64|binary|binaries|win32|win64|x86|x64|exe|system|system32|game|gamedata|www|content|contents|assets|streamingassets|resources?|res|engine|base|main|media|music|audio|sounds?|maps?|levels|scripts?|mods|plugins|textures|graphics|config|update|patch|dlc)$/i
const OWN = /^(save[sd]?|savegames?|gamesaves?|profiles?|players?|users?|slot)\d*[_ ]?data$/i
const ENGINES = /\/(MMFApplications|RenPy|app_userdata|IsolatedStorage|#SharedObjects|Flash Player|localhost|ScummVM|ScummVM\/Saved games)$/i
const EDITION = new Set('a an the edition game of year goty definitive enhanced remastered remaster redux complete deluxe gold ultimate special anniversary collector collectors director directors s cut hd demo prologue playtest beta final extended classic legacy digital premium standard history steam gog version'.split(' '))
const words = title => title.toLowerCase().replace(/\([^)]*\)/g, ' ').split(/[^\p{L}\p{N}]+/u).filter(Boolean)
const stem = title => words(title).filter(word => !EDITION.has(word)).join(' ') || words(title).join(' ')

export function relation(a, b) {
  if (a === b) return 'same'
  const [short, long] = a.length <= b.length ? [a, b] : [b, a]
  const plain = text => text.replace(/ /g, '')
  if (plain(a) === plain(b)) return 'same'
  return (long.startsWith(short + ' ') && short.length > 3) || (short.length > 7 && short.slice(0, 8) === long.slice(0, 8)) ? 'series' : 'other'
}
export function ownNumbers(games) {
  for (const store of ['steam', 'gog']) {
    const main = new Map()
    for (const game of games) if (game[store + 'Main']) main.set(game[store + 'Main'], game)
    for (const game of games) game[store] = game[store].filter(id => !main.has(id) || main.get(id) === game || game[store + 'Main'] === id)
  }
  return games
}

export function guardShared(entries, games) {
  const inside = new Map(), near = new Map()
  for (const game of games) {
    const name = stem(game.title)
    for (const item of game.files) {
      const parts = isSave(item) && onWindows(item) ? template(item.path)?.toLowerCase().split('/') : null
      if (!parts || parts[0] === '<install>' || parts[0] === '<steamuserdata>') continue
      for (let n = 2; n <= parts.length; n++) {
        const key = parts.slice(0, n).join('/')
        if (!inside.has(key)) {
          inside.set(key, new Set())
          const group = parts[0] + '/' + n
          if (!near.has(group)) near.set(group, [])
          near.get(group).push(key)
        }
        inside.get(key).add(name)
      }
    }
  }
  const matches = folder => {
    if (!folder.includes('*')) return [folder]
    const parts = folder.split('/')
    const pattern = new RegExp('^' + folder.split('*').map(text => text.replace(/[.+?^${}()|[\]\\]/g, '\\$&')).join('[^/]*') + '$')
    return (near.get(parts[0] + '/' + parts.length) ?? []).filter(key => key === folder || pattern.test(key))
  }
  const users = (folder, name) => {
    const kinds = new Set(matches(folder.toLowerCase()).flatMap(key => [...inside.get(key) ?? []]).map(other => relation(other, name)))
    return kinds.has('other') ? 'other' : kinds.has('series') ? 'series' : 'same'
  }
  const check = (path, name) => {
    const cut = path.lastIndexOf('/'), parent = path.slice(0, cut), last = path.slice(cut + 1)
    const isFile = /\.[\w*]+$/.test(last), target = isFile ? parent : path
    if (ENGINES.test(target)) return null
    if (path.startsWith('<install>')) {
      const assets = folder => { const own = folder.slice(folder.lastIndexOf('/') + 1).replace(/\*/g, ''); return !folder.includes('/') || ASSETS.test(own) && !OWN.test(own) }
      if (assets(target)) return null
      if (!assets(parent)) return { path }
      return last === '*' ? null : { path: path + '/' }
    }
    const use = users(target, name)
    if (use === 'other') return null
    const above = isFile ? 'same' : ENGINES.test(parent) ? 'other' : users(parent, name)
    if (last === '*' && above === 'series') return { path, series: true }
    const loose = above !== 'same'
    if (loose && last === '*') return null
    return { path: loose ? path + '/' : path, series: use === 'series' }
  }
  return entries.map(entry => {
    const next = { ...entry }
    let series = false
    for (const field of ['p', 'ps', 'pg']) if (next[field]) {
      const kept = next[field].map(path => path.startsWith('<steamUserdata>') ? { path } : check(path, stem(entry.t))).filter(Boolean)
      series ||= kept.some(item => item.series)
      next[field] = kept.map(item => item.path)
      if (!next[field].length) delete next[field]
    }
    return series ? { ...next, o: true } : next
  }).filter(entry => entry.p || entry.ps || entry.pg)
}
const numbers = entry => [...(entry.s ?? []).map(id => 's' + id), ...(entry.g ?? []).map(id => 'g' + id)]

export function build(manifest, licence, extra = '', extraLicence = '') {
  const main = ownNumbers(parseManifest(manifest)), more = ownNumbers(parseManifest(extra)), games = [...main, ...more]
  const first = guardShared(main.map(entryOf).filter(Boolean), games)
  const taken = new Set(first.flatMap(numbers))
  const second = guardShared(more.map(entryOf).filter(Boolean), games)
    .filter(entry => numbers(entry).length && !numbers(entry).some(id => taken.has(id)) && !entry.s?.some(id => SKIPPED.has(id))).map(entry => ({ ...entry, x: true }))
  const entries = [...first, ...second]
  const head = { source: 'https://github.com/mtkennerly/ludusavi-manifest', data: 'https://www.pcgamingwiki.com/', sha256: createHash('sha256').update(manifest).digest('hex'), licence, extra: 'https://github.com/BloodShed-Oni/ludusavi-extra-manifests', extraLicence }
  return { entries, text: [head, ...entries].map(line => JSON.stringify(line)).join('\n') + '\n' }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const get = async (path, home = HOME) => {
    const answer = await fetch(home + path)
    if (!answer.ok) throw new Error(path + ': HTTP ' + answer.status)
    return answer.text()
  }
  const files = process.argv.slice(2, 6)
  if (files.length && files.length !== 4) throw new Error('Give all four files (manifest, licence, extra manifest, extra licence) or none.')
  const [manifest, licence, extra, extraLicence] = files.length ? files.map(file => readFileSync(file, 'utf8')) : await Promise.all([get('data/data/manifest.yaml'), get('master/LICENSE'), get('BS_ex-manifest.yaml', EXTRA), get('LICENSE', EXTRA)])
  if (![licence, extraLicence].every(text => text.startsWith('MIT License'))) throw new Error('The licence changed. Check it before updating the list.')
  const { entries, text } = build(manifest, licence, extra, extraLicence)
  if (entries.length < 9000) throw new Error('Only ' + entries.length + ' games were found, so the format may have changed. Nothing was written.')
  const packed = gzipSync(text, { level: 9 })
  writeFileSync(TARGET, packed)
  console.log(entries.length + ' games (' + entries.filter(entry => entry.x).length + ' from the second list), ' + text.length + ' bytes, ' + packed.length + ' packed')
}
