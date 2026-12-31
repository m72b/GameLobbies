import type { UnknownGame } from './types'

/** "12 min", "1h 20m", "less than a minute". Same wording as the session lengths elsewhere. */
export function formatPlayed(seconds: number): string {
  const total = Math.max(0, Math.floor(Number.isFinite(seconds) ? seconds : 0))
  if (total < 60) return 'less than a minute'
  if (total < 3600) return Math.floor(total / 60) + ' min'
  return Math.floor(total / 3600) + 'h ' + Math.floor((total % 3600) / 60) + 'm'
}

/** Running games first, then the longest played, then the most recently started. Does not change the input. */
export function orderUnknownGames(list: readonly UnknownGame[]): UnknownGame[] {
  return [...list].sort((a, b) => Number(b.running) - Number(a.running) || b.seconds - a.seconds || b.startedAt - a.startedAt || a.id.localeCompare(b.id))
}

/** The entry to ask about now, and how many more are waiting. */
export function pickUnknownGame(list: readonly UnknownGame[]): { game: UnknownGame; more: number } | null {
  const ordered = orderUnknownGames(list)
  return ordered.length ? { game: ordered[0], more: ordered.length - 1 } : null
}

export interface UnknownGameText {
  heading: string
  detail: string
  /** The main button: adds the program, or scans the libraries for a store game. */
  action: 'add' | 'scan'
  actionLabel: string
}

/**
 * The words for one prompt. `scanMissed`: a library scan just ran and the entry is still listed,
 * which only matters for store games.
 */
export function unknownGameText(game: UnknownGame, scanMissed = false): UnknownGameText {
  if (game.kind === 'store') {
    return {
      heading: game.running ? 'Are you playing ' + game.title + '?' : 'You played ' + game.title + ' for ' + formatPlayed(game.seconds),
      detail: scanMissed
        ? "The scan didn't find it. GameLobbies will keep looking for it."
        : "This looks like a store game GameLobbies hasn't found yet. Scan your libraries to add it and keep the time.",
      action: 'scan',
      actionLabel: 'Scan libraries'
    }
  }
  if (game.running) {
    return {
      heading: 'Are you playing ' + game.title + '?',
      detail: game.seconds >= 60
        ? "It isn't in your library. Add it to track its playtime; the " + formatPlayed(game.seconds) + ' so far count too.'
        : "It isn't in your library. Add it to track its playtime.",
      action: 'add',
      actionLabel: 'Add to library'
    }
  }
  return {
    heading: 'You played ' + game.title + ' for ' + formatPlayed(game.seconds),
    detail: "It isn't in your library. Add it to keep this time.",
    action: 'add',
    actionLabel: 'Add to library'
  }
}

/** "1 more" / "3 more", or an empty string. */
export function moreText(more: number): string {
  return more > 0 ? more + ' more' : ''
}

/** Shown after "Not a game". */
export function neverAskNotice(title: string): string {
  return "GameLobbies won't ask about " + title + ' again. You can undo this in Settings.'
}
