// The play session history commands (Rust `sessions` module). Kept apart from `window.lobby`
// so the shared API file stays small; the renderer only sends ids, times and note text.
import { invoke } from '@tauri-apps/api/core'
import { translateMessage } from '../shared/messages'
import type { SessionCursor, SessionEntry, SessionPage, ShareFormat } from '../shared/sessions'

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args)
  } catch (error) {
    throw error instanceof Error ? error : new Error(translateMessage(String(error)))
  }
}

export const sessionsApi = {
  page: (gameId: string | null, cursor: SessionCursor | null, limit = 50) => call<SessionPage>('sessions_page', { gameId, cursor, limit }),
  update: (id: number, startedAt: number, endedAt: number) => call<SessionEntry>('sessions_update', { id, startedAt, endedAt }),
  remove: (id: number) => call<void>('sessions_delete', { id }),
  setJournal: (id: number, note: string, screenshotIds: string[]) => call<SessionEntry>('sessions_set_journal', { id, note, screenshotIds }),
  shareText: (id: number, utcOffsetMinutes: number, format: ShareFormat) => call<string>('sessions_share_text', { id, utcOffsetMinutes, format }),
  export: (id: number, utcOffsetMinutes: number, format: ShareFormat) => call<string | null>('sessions_export', { id, utcOffsetMinutes, format })
}
