// Marks and text for playtime added from Steam.

import { StoreIcon } from './store-icons'
import { formatDate, formatTime } from './format'
import { addedLabel, sourceName } from '../shared/store-time'
import { t } from '../shared/i18n'
import type { StoreAddition } from '../shared/sessions'

export const SteamTag = ({ source }: { source?: StoreAddition['source'] }) => <span className="gp-tag gp-tag-steam"><StoreIcon store={sourceName(source)} size={11} /> {sourceName(source)}</span>

export function SteamAddedText({ entry, showGame }: { entry: StoreAddition; showGame?: boolean }) {
  return <div>
    {showGame && <b className="sh-game">{entry.gameTitle}</b>}
    <b>{addedLabel(entry.seconds, entry.source)}</b>
    <small>{t('app.syncedOn', { source: sourceName(entry.source), date: formatDate(entry.syncedAt), time: formatTime(entry.syncedAt) })}</small>
  </div>
}
