// Finds the texts made in Rust inside an answer or an event and translates them (see messages.ts).
// Only fields that hold a message are touched. Names, notes, statuses and anything the code compares stay as they are.

import { hasMessages, translateMessage } from './messages.ts'

const TEXT_FIELDS = new Set(['message', 'error', 'errors', 'warning', 'warnings', 'notice', 'problem', 'reason', 'runningDetail'])
/** `note` is also a field the user types, so it is only translated in the few shapes where Rust writes it. */
const RUST_NOTE_SHAPES = ['routeKey', 'executables', 'signIn']
const MAX_NODES = 100_000
const MAX_DEPTH = 8

/** Translates the messages inside a value, in place, and returns it. Never throws. */
export function translateFields<T>(value: T): T {
  if (!hasMessages()) return value
  try {
    walk(value, 0, { nodes: 0 })
  } catch {
    // the text stays English
  }
  return value
}

function walk(value: unknown, depth: number, budget: { nodes: number }) {
  if (!value || typeof value !== 'object' || depth > MAX_DEPTH || ++budget.nodes > MAX_NODES) return
  if (Array.isArray(value)) {
    for (const item of value) walk(item, depth + 1, budget)
    return
  }
  const record = value as Record<string, unknown>
  const keys = Object.keys(record)
  for (const key of keys) {
    const item = record[key]
    if (TEXT_FIELDS.has(key)) record[key] = translateText(item, depth + 1, budget)
    else if (key === 'note' && typeof item === 'string' && RUST_NOTE_SHAPES.some(marker => marker in record)) record[key] = translateMessage(item)
    else walk(item, depth + 1, budget)
  }
}

function translateText(item: unknown, depth: number, budget: { nodes: number }): unknown {
  if (typeof item === 'string') return translateMessage(item)
  if (Array.isArray(item)) return item.map(entry => typeof entry === 'string' ? translateMessage(entry) : (walk(entry, depth + 1, budget), entry))
  walk(item, depth, budget)
  return item
}
