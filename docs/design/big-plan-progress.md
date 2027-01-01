# Big plan: progress

Work branch: `feature/big-plan`, pushed to GitHub without a pull request. Started 2027-01-01 from 2.4.0 (`f1bed8a`).

Finished parts were removed from `big-plan.md` on 2027-01-01. Their full text is in commit `338d10a`.

## Status

| Feature | Size | Version | State |
| --- | --- | --- | --- |
| LobbiesUI rename | Small | 2.4.1 | Done |
| Accent picker and background (Part 1) | Medium | 2.5.0 | Done |
| Statuses, Finished, completion history (Part 2a) | Medium | 2.6.0 | Done |
| Review section on this PC (Part 2, step 8) | Small | 2.6.1 | Done |
| ROM folder watching (Part 5) | Medium | 2.7.0 | Done |
| Languages, all screens (Part 3) | Medium (was large) | 2.8.0 | Done; backend messages are left |
| Fixes from your 2.8.0 review | Small | 2.8.1 | Done |
| Blocked games, PlayStation sync by hand | Medium | 2.9.0 | Done |
| Colors for the in-app logo | Medium | 2.10.0 | Done |
| HowLongToBeat times entered by hand | Medium | 2.11.0 | Done |
| Fixes from the review before pushing | Small | 2.11.1 | Done |
| Messages, dialogs and tray menu made in Rust, translated | Medium | 2.12.0 | Done |
| Backloggd: fewer visits, limits, Playing on both sides | Medium | 2.13.0 | Done |
| Console view, stage 1: controller input and test, button icons, full screen | Medium | 2.14.0 | Done, waits for the test with real controllers |
| Console view and controller (Part 4) | Large | 3.0.0 | Not started, see Skipped |
| Backloggd groundwork (Part 2b) | - | none | Not started, see Skipped |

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

- **Languages (2.8.0):** counted as medium instead of large, as your rule says for a part that is useful and complete in
  itself: every screen is translated, the messages made in Rust are not. The console view then becomes 3.0.0.
- **Arabic window buttons** move to the left, as Windows does in Arabic.
- **No text in Rust was changed,** so logs, dialogs, the tray menu and share text are the same as before.

- **Covers (2.8.1):** a cover that is gone or too large is asked for again after a month, also across restarts.
- **Blocked games (2.9.0):** known by the store and its own id, whichever of the store's lists they come from.
  PlayStation and Battle.net games are also recognized by name within that store, because their ids can differ.
- **Blocking a linked game** blocks each of its store entries, as the whole game is removed.
- **Logo (2.10.0):** the name and the GL mark share one choice. A picture gets a light layer, so the letters stay readable.
- **HowLongToBeat (2.11.0):** GameLobbies never contacts the site. For linked games the kept game's times count as a
  whole; the other game's times come back when you unlink.

- **Messages made in Rust (2.12.0):** the plan wanted a name for each message. Instead the English text itself is looked
  up, so almost no backend code changed, logs stay English and saved messages are translated when shown.
- **Backloggd (2.13.0):** at most 6 visits an hour and 24 a day, 3 minutes apart, and a session goes 15 minutes after the
  game closed. A refusal or a check stops all sending for hours. The goal is a light, honest client: nothing imitates a
  person or gets past a check.
- **Use Backloggd's status** isn't built: today's reading can't tell a finished status for certain. It waits for the form.
- **Console view:** started on its own branch, `feature/console-view`. Steps 2 and 3 are built, with a controller test in
  Settings → Appearance for step 1. The view itself (steps 4 to 7) waits for that test and becomes 3.0.0.

## Independent reviews
- **Backloggd limits (2.13.0):** one serious problem found and fixed: after the clock was moved back, sending waited until
  the clock caught up.
- **Messages made in Rust (2.12.0):** checked by the coordinator, not by a separate reviewer. One missing launcher name in
  a question and one language check that never ran were fixed.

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

- **Blocked games (2.9.0):** one serious problem found and fixed: a blocked GOG or Battle.net game could come back through
  the store's other list. A PlayStation game with a changed id could too.
- **Logo picture (2.10.0):** one timing gap found and fixed: a color changed during an import could undo the picture.
- **HowLongToBeat times (2.11.0):** no problem in the data; the comma of Arabic keyboards was not accepted and now is.

## Differences between the plan and the code

- **Part 2, step 1:** the plan names the review table `backloggd_reviews`. It is `game_reviews`, because the review is
  useful without Backloggd.
- **Part 5:** the plan says a deleted game is "marked missing". The code removes a missing game completely when it
  has none of your own data, and marks it only otherwise. That rule is older than the plan and was kept.

## Your review of 2.8.0 (2027-01-01)

- **Works:** colors and background, status and finish history, your review.
- **Languages:** Arabic reads well enough; Spanish and French are not checked by a fluent speaker. All stay Beta.
- **Folder watching:** not really tested yet, because few games are installed. It still needs a real check.
- **New points:** built in 2.8.1 to 2.11.0.

## Versions and commits

To release a version, use its last commit:

| Version | Commit |
| --- | --- |
| 2.4.1 | `2e141b0` |
| 2.5.0 | `72bfe53` |
| 2.6.0 | `0be5d9e` |
| 2.6.1 | `3aacdc9` |
| 2.7.0 | `6c615d8` |
| 2.8.0 | the commit named "chore(release): 2.8.0, complete the version bump", **not** `ea03ac2` |
| 2.8.1 | `419037f` |
| 2.9.0 | `a94a09e` |
| 2.10.0 | `5b84023` |
| 2.11.0 | `70d695e` |
| 2.11.1 | `cbf1934` |
| 2.12.0 | `18c1d14` |
| 2.13.0 | `bee3d31` |
| 2.14.0 | the commit named "chore(release): 2.14.0" |

`ea03ac2` changed only `package.json`, because my script stopped halfway. You asked for no rewritten history, so the
rest of the bump is in the commit after it.

## Skipped

- **Part 3, step 3 (messages made in Rust, about 700):** they need a message name each and touch nearly every backend
  file. Left out to keep this version safe. Until then these messages are shown in English.
- **Part 4 (console view):** not started. The usage limit was nearly reached, and this is the largest part. A half-built
  view would have had to be taken out again. Nothing of it is in the code.
- **Part 2b (Backloggd):** nothing was built. What was allowed tonight is mostly there from 2a (the hours choice and its
  calculation in `src/shared/backlog.ts`). The field list is missing, and has nothing to show until the real form is
  checked. Automatic logging works as before; only its on-screen text moved into the language files.

## What I need from you for Backloggd (2b)

Use a game you don't mind changing, on your own account, in a normal browser. Don't send passwords or cookies.

1. Sign in on backloggd.com, open the game's page and open its log editor (the same one you use to log a day).
2. Take a picture of every tab of the editor, before changing anything.
3. For each of these fields write down its exact name and what it accepts: status (and the list of choices), rating,
   started on, finished on, time to finish, time to master, total time played, platform (and its choices), review,
   the spoiler mark.
4. Write down the total time played. Add a journal day of 1 hour and save. Open the editor again: did the total go up
   by 1 hour, or stay the same? This decides whether hours could be counted twice.
5. Set the total time yourself, save, and check whether the journal days changed.
6. Set the status to Completed with a finish date and save. Then see whether the editor offers a second log or replay
   for the same game, and take a picture of it.
7. Right-click each field, choose **Inspect**, right-click the marked line and choose **Copy → Copy outerHTML**. Put
   them in a text file, one per field, and remove your user name if it appears.
8. Undo your changes on Backloggd. Give the next session the pictures, the answers and the text file.

## Check by hand

- **2.5.0:** "Colors and background" in docs/MANUAL-CHECKS.md.
- **2.6.0:** "Status and finish history" in the same file.
- **2.6.1:** "Your review" in the same file.
- **2.7.0:** "Watching game folders" in the same file. Most important: ejecting a USB drive, and that a sleeping
  disk is not woken.
- **2.9.0:** remove and block YouTube, press **Sync now** for PlayStation, and check that it stays away.
- **2.10.0:** choose a picture for the logo, restart, and remove it again.
- **2.11.0:** enter times for a game, link it with another game and unlink them.
- **2.8.0:** "Languages" in the same file. The translations need a reader for each language.
