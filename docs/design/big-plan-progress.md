# Big plan: progress

Work branch: `feature/big-plan` (local only). Started 2027-01-01 from 2.4.0 (`f1bed8a`).

## Status

| Feature | Size | Version | State |
| --- | --- | --- | --- |
| LobbiesUI rename | Small | 2.4.1 | Done |
| Accent picker and background (Part 1) | Medium | 2.5.0 | Done |
| Statuses, Finished, completion history (Part 2a) | Medium | 2.6.0 | Done |
| Review section on this PC (Part 2, step 8) | Small | 2.6.1 | Done |
| ROM folder watching (Part 5) | Medium | 2.7.0 | Done |
| Languages (Part 3) | Large | 3.0.0 | In progress |
| Console view and controller (Part 4) | Large | 4.0.0 | Not started |
| Backloggd groundwork (Part 2b) | - | none | Not started |

## Decisions

- **Pull request:** you asked for no push and no pull request, and also for all changes grouped in one
  pull request with the version in every commit name. Opening one needs a push, so the safer rule won:
  the branch is ready for one pull request and every commit names its version.
- The changelog sentence about Semantic Versioning was replaced with the small, medium and large rule in 2.4.1.

- **Wallpaper:** always saved again as a fresh copy (JPEG, or PNG when see-through) so hidden photo details
  are left out. The game page keeps a plain background, because its banner fades into it.
- **Wallpaper in backups:** a restored backup keeps the wallpaper of the PC it is restored on. It never
  points to another PC's picture and leaves no unused file behind.
- **Backups from 2.5.0 on** can't be read by older versions, because those refuse settings they don't know.
  That was already the case for earlier versions that added settings.

- **Hours choice (2a):** the plan words it as "which hours to send". Without sending, the same choice decides
  the hours saved in the finish history. It is remembered on this PC (not in the library), per game and for all games.
- **Finish history** is the name on screen for the completion history, because it also holds shelved and
  abandoned games.
- **Several Steam entries in one game** count as on the game page: the highest figure, not the sum.
- **Backups** restore history entries without the link to their session, because sessions get new numbers.
  Entries that exist already are not added twice, and newer ones stay.
- **Left for 2b:** "GameLobbies then shows Playing too" after Backloggd logs a new game, and **Use
  Backloggd's status**. Both belong to the Backloggd part.

- **Review section:** it is always shown, not only with Backloggd connected, because it now works on its own. It is
  called **Your review** and saves as you type, like Notes. The table `game_reviews` holds only the text; the
  columns for what is on Backloggd (and the spoiler mark) can be added with 2b.

- **ROM watching (2.7.0):** uses Windows' own `ReadDirectoryChangesW` instead of the `notify` crate, so lost
  changes and a removed folder are both reported. No dependency was added. It is on by default, because tests
  prove that unfinished copies are not added and games are not wrongly marked missing.
- **Rescan during a watch scan** waits for it instead of saying "already running".
- **Saving settings** restarts the scan timer only when the scan interval itself changed.

## Independent reviews

- **Wallpaper import (2.5.0):** three problems found and fixed: a slow import could be undone by a color
  clicked meanwhile, restoring a backup could leave an unused picture on disk, and some light-on-dark
  themes got another text color in the side menu. If the app crashes at the exact moment between saving
  the picture and saving the setting, one unused picture can stay in the covers folder.

- **Statuses and history (2.6.0):** three problems found and fixed: a library repair could drop entries whose
  session was damaged, restoring a backup could list an edited or moved entry twice, and a failed status
  change could have cost playtime. Left as is: restoring a backup puts back the statuses in it, like notes do.

- **Your review (2.6.1):** three problems found and fixed: **Copy from my notes** could reach the wrong game after
  switching, and two older weaknesses of Notes (a failed save was not tried again, and two quick saves could finish
  in the wrong order).

- **ROM watching (2.7.0):** six points found and fixed: during a copy longer than 3 minutes, one finished track of a
  disc game could be added as its own game; save files were opened on every scan and could cause new scans; a watch
  scan replaced the result of your last **Rescan**; an imported scan interval was not used until restart; a noisy
  folder could cause scans again and again; and a sleeping USB disk could be woken. Tested with real files for
  `.cue` games only; `.m3u`, `.gdi` and `.ccd` sets use the same rule but have no real-file test.
  Known small gap: if Windows reports a moved file very late, a game with no data of your own can leave the library
  for about a minute and then come back.

## Differences between the plan and the code

- **Part 5:** the plan says a deleted game is "marked missing". The code removes a missing game completely when it
  has none of your own data, and marks it only otherwise. That rule is older than the plan and was kept.

## Skipped

## Check by hand

- **2.5.0:** "Colors and background" in docs/MANUAL-CHECKS.md.
- **2.6.0:** "Status and finish history" in the same file.
- **2.6.1:** "Your review" in the same file.
- **2.7.0:** "Watching game folders" in the same file. Most important: ejecting a USB drive, and that a sleeping
  disk is not woken.
