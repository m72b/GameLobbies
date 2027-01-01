// The review a user writes for a game. Tested by reviews.test.mjs.

export const MAX_REVIEW_CHARS = 20000

export interface GameReview { text: string; updatedAt: number | null }

/** Adds the notes below what is already written; text that is there already isn't added twice. */
export function withNotes(review: string, notes: string): string {
  const extra = notes.trim()
  if (!extra || review.includes(extra)) return review
  return review.trim() ? review.trimEnd() + '\n\n' + extra : extra
}
