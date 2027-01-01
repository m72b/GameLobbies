import test from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { MAX_TEXT, messageText, setMessages, translateMessage, valuesOf } from './messages.ts'
import { translateFields } from './message-fields.ts'

const real = id => JSON.parse(readFileSync(new URL('./locales/messages/' + id + '.json', import.meta.url), 'utf8'))
const small = {
  'Cancelled.': 'Cancelado.',
  'Could not reach {1}: {2}': 'No se pudo conectar con {1}: {2}',
  'Could not reach IGDB: {1}': 'No se pudo conectar con IGDB: {1}',
  'Signed in to {1} as {2}.': 'Sesión iniciada en {1} como {2}.',
  'Stopped after {1} failed requests in a row. {2}': 'Se detuvo tras {1} solicitudes fallidas seguidas. {2}',
  '{1} is running.': '{1} se está ejecutando.',
  'Close the game first. {1}': 'Cierra primero el juego. {1}',
  'It is still running.': 'Sigue ejecutándose.',
  '{1}: {2}': 'no debe usarse',
  'Order: {1} then {2} done': 'Hecho {2} después de {1}'
}
const use = (language = 'es', table = small) => setMessages(language, table)
const english = () => setMessages('en', null)

test('English and unknown text stay as they are', () => {
  english()
  assert.equal(translateMessage('Cancelled.'), 'Cancelled.')
  use()
  assert.equal(translateMessage('Something nobody translated.'), 'Something nobody translated.')
  assert.equal(translateMessage(''), '')
})

test('an exact text and a text with values are translated', () => {
  use()
  assert.equal(translateMessage('Cancelled.'), 'Cancelado.')
  assert.equal(translateMessage('Could not reach Steam: timed out'), 'No se pudo conectar con Steam: timed out')
})

test('the template with the most own text wins, and values can come in another order', () => {
  use()
  assert.equal(translateMessage('Could not reach IGDB: boom'), 'No se pudo conectar con IGDB: boom')
  assert.equal(translateMessage('Order: a then b done'), 'Hecho b después de a')
})

test('a template of mostly values never swallows other text', () => {
  use()
  assert.equal(translateMessage('Anything: at all'), 'Anything: at all')
})

test('a value that is a known message is translated too, and the depth is limited', () => {
  use()
  assert.equal(translateMessage('Stopped after 3 failed requests in a row. Cancelled.'), 'Se detuvo tras 3 solicitudes fallidas seguidas. Cancelado.')
  let nested = 'Cancelled.'
  for (let i = 0; i < 10; i++) nested = 'Close the game first. ' + nested
  assert.equal(typeof translateMessage(nested), 'string')
})

test('joined messages are translated piece by piece', () => {
  use()
  assert.equal(translateMessage('Cancelled.\nIt is still running.'), 'Cancelado.\nSigue ejecutándose.')
  assert.equal(translateMessage('Cancelled. It is still running.'), 'Cancelado. Sigue ejecutándose.')
  assert.equal(translateMessage('Cancelled.\nSomething else.'), 'Cancelado.\nSomething else.')
})

test('values with regex characters, braces, Arabic and line breaks are kept as they are', () => {
  use()
  const value = 'C:\\Games\\(x86)\\a.b*+?[^]$|{1}{2}'
  assert.equal(translateMessage('Could not reach Steam: ' + value), 'No se pudo conectar con Steam: ' + value)
  assert.equal(translateMessage('Could not reach Steam: لعبة {x}'), 'No se pudo conectar con Steam: لعبة {x}')
  assert.equal(translateMessage('Could not reach Steam: a\nb'), 'No se pudo conectar con Steam: a\nb')
  assert.equal(translateMessage('C:\\x\\y is running.'), 'C:\\x\\y se está ejecutando.')
})

test('Arabic values are wrapped so they do not break the sentence', () => {
  use('ar', { 'Could not reach {1}: {2}': 'تعذّر الوصول إلى {1}: {2}' })
  assert.equal(translateMessage('Could not reach Steam: x'), 'تعذّر الوصول إلى \u2068Steam\u2069: \u2068x\u2069')
})

test('hostile and very long input stays fast and is returned unchanged', () => {
  use('es', real('es'))
  const long = 'a'.repeat(MAX_TEXT + 1)
  assert.equal(translateMessage(long), long)
  const started = Date.now()
  const tricky = '{1}'.repeat(2000) + ' '.repeat(3000) + 'x'
  assert.equal(translateMessage(tricky), tricky)
  const sentences = 'A. '.repeat(2000)
  assert.equal(typeof translateMessage(sentences), 'string')
  assert.ok(Date.now() - started < 2000)
  assert.equal(translateMessage(null), null)
  assert.equal(translateMessage(undefined), undefined)
})

test('a table with bad entries does not break anything', () => {
  use('es', { 'Good one.': 'Bueno.', 'Bad {1}': 5, '{1}{2}': 'x', '{1} a {2}': 'y' })
  assert.equal(translateMessage('Good one.'), 'Bueno.')
  assert.equal(translateMessage('Bad x'), 'Bad x')
})

test('the values of a message are found in English and in the language', () => {
  use()
  assert.deepEqual(valuesOf('Signed in to GOG as Ana.', 'Signed in to {1} as {2}.'), ['GOG', 'Ana'])
  assert.deepEqual(valuesOf('Sesión iniciada en GOG como Ana.', 'Signed in to {1} as {2}.'), ['GOG', 'Ana'])
  assert.equal(valuesOf('Something else.', 'Signed in to {1} as {2}.'), null)
  use('ar', { 'Signed in to {1} as {2}.': 'تم تسجيل الدخول إلى {1} باسم {2}.' })
  const shown = translateMessage('Signed in to GOG as Ana.')
  assert.deepEqual(valuesOf(shown, 'Signed in to {1} as {2}.'), ['GOG', 'Ana'])
})

test('messageText fills a template in the language and falls back to English', () => {
  use()
  assert.equal(messageText('{1} is running.', ['Doom']), 'Doom se está ejecutando.')
  assert.equal(messageText('Not translated {1}.', [4]), 'Not translated 4.')
  english()
  assert.equal(messageText('{1} is running.', ['Doom']), 'Doom is running.')
})

test('only message fields of an answer are translated', () => {
  use()
  const answer = {
    ok: false,
    message: 'Cancelled.',
    notice: { ok: true, message: 'Cancelled.', at: 1 },
    errors: ['Cancelled.', 'Unknown.'],
    last: { message: 'Cancelled.' },
    games: [{ title: 'Cancelled.', note: 'Cancelled.', status: 'Cancelled.', summary: 'Cancelled.' }],
    candidates: [{ routeKey: 'a', note: 'Cancelled.' }]
  }
  translateFields(answer)
  assert.equal(answer.message, 'Cancelado.')
  assert.equal(answer.notice.message, 'Cancelado.')
  assert.deepEqual(answer.errors, ['Cancelado.', 'Unknown.'])
  assert.equal(answer.last.message, 'Cancelado.')
  assert.deepEqual(answer.games[0], { title: 'Cancelled.', note: 'Cancelled.', status: 'Cancelled.', summary: 'Cancelled.' })
  assert.equal(answer.candidates[0].note, 'Cancelado.')
  english()
  const same = { message: 'Cancelled.' }
  assert.equal(translateFields(same).message, 'Cancelled.')
  const loop = { message: 'Cancelled.' }
  loop.self = loop
  use()
  assert.doesNotThrow(() => translateFields(loop))
})

test('the real tables translate real messages', () => {
  for (const id of ['es', 'fr', 'ar']) {
    use(id, real(id))
    assert.notEqual(translateMessage('Cancelled.'), 'Cancelled.')
    assert.notEqual(translateMessage('Could not reach Steam: timed out'), 'Could not reach Steam: timed out')
    assert.ok(translateMessage('Could not reach Steam: timed out').includes('timed out'))
  }
  english()
})
