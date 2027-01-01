// Asks before a game is removed. A store game can also be blocked, so syncs and scans don't add it again.

import { X } from 'lucide-react'
import { canBlock } from '../shared/blocked'
import { t } from '../shared/i18n'
import type { Game } from '../shared/types'

export type RemoveChoice = 'remove' | 'block'

export function RemoveDialog({ game, onChoose, onClose }: { game: Game; onChoose(choice: RemoveChoice): void; onClose(): void }) {
  const blockable = canBlock(game)
  return <div className="modal-scrim" onMouseDown={event => { if (event.target === event.currentTarget) onClose() }}>
    <div className="modal" role="alertdialog" aria-modal="true" aria-labelledby="remove-dialog-title" aria-describedby={blockable ? 'remove-dialog-help' : undefined} onKeyDown={event => { if (event.key === 'Escape') { event.stopPropagation(); onClose() } }}>
      <div className="modal-head"><h2 id="remove-dialog-title">{t('app.removeConfirm', { title: game.title })}</h2><button type="button" aria-label={t('common.close')} onClick={onClose}><X size={16} /></button></div>
      {blockable && <p id="remove-dialog-help" className="muted-text">{t('app.removeBlockHelp')}</p>}
      <div className="modal-actions">
        <button type="button" className="secondary-button" autoFocus onClick={onClose}>{t('common.cancel')}</button>
        <button type="button" className={blockable ? 'secondary-button' : 'primary-button'} onClick={() => onChoose('remove')}>{t('common.remove')}</button>
        {blockable && <button type="button" className="primary-button" onClick={() => onChoose('block')}>{t('app.removeAndBlock')}</button>}
      </div>
    </div>
  </div>
}
