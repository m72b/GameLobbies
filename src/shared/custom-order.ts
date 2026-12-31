// Pure helpers for arranging the library by hand.
// Tested by custom-order.test.mjs (`npm run test:web`; Node strips the TypeScript types).

interface Sortable { id: string; title: string }

export function parseOrder(value: string | null): string[] {
  if (!value) return []
  try {
    const ids: unknown = JSON.parse(value)
    return Array.isArray(ids) ? [...new Set(ids.filter((id): id is string => typeof id === 'string'))] : []
  } catch { return [] }
}

/** Games that were never arranged come last, by title. */
export function sortByOrder<T extends Sortable>(games: readonly T[], order: readonly string[]): T[] {
  const place = new Map(order.map((id, index) => [id, index]))
  return [...games].sort((a, b) => {
    const first = place.get(a.id) ?? order.length
    const second = place.get(b.id) ?? order.length
    return first - second || a.title.localeCompare(b.title)
  })
}

export function moveItem<T>(items: readonly T[], from: number, to: number): T[] {
  const next = [...items]
  next.splice(to, 0, ...next.splice(from, 1))
  return next
}

/**
 * Moves a game inside a filtered list and returns the new order of the whole library.
 * Games the filter hides keep their places relative to the others.
 */
export function placeInOrder(all: readonly string[], shown: readonly string[], from: number, to: number): string[] {
  const id = shown[from]
  if (id === undefined || from === to || shown[to] === undefined) return [...all]
  const moved = moveItem(shown, from, to)
  const rest = all.filter(item => item !== id)
  const at = to > 0 ? rest.indexOf(moved[to - 1]) + 1 : rest.indexOf(moved[1])
  rest.splice(Math.max(0, at), 0, id)
  return rest
}

/** Where the card at `index` sits while the card at `from` is held over `to`. */
export function slotDuringDrag(index: number, from: number, to: number): number {
  if (index === from) return to
  if (from < to && index > from && index <= to) return index - 1
  if (to < from && index >= to && index < from) return index + 1
  return index
}
