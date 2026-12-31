# Manual checks

Checks that need a real desktop session and are not covered by `cargo test`.

## Single instance

Run these with a build you made yourself (never with the installed copy of your own library
while testing a debug build).

1. Start a release build (`npm run build` output, or `cargo tauri build` and run the unpacked
   exe). The main window opens.
2. Minimize the window, then start the same exe again.
   - The second process exits within a moment (Task Manager shows one `GameLobbies.exe`).
   - The first window is restored, shown and focused.
3. Close the main window if the app keeps running in the background, start the exe again: a
   main window must open.
4. Open `<data folder>\logs\game-lobby.log`: the second start leaves one line, "A second copy
   of GameLobbies was started; showing the running one.", and no second "starting" block.
5. Start two copies at the same moment (for example `start GameLobbies.exe` twice in one
   command): exactly one stays running.

Behaviour to know:

- The single-instance plugin keys on the app identifier (`app.gamelobby.desktop`), not on
  the data folder. All release builds therefore share one instance.
- A debug build started with `GAME_LOBBY_DATA_DIR` set skips the check on purpose, so a
  throwaway-library dev build can run next to an installed copy. Two dev builds on the same
  `GAME_LOBBY_DATA_DIR` are not guarded (SQLite's own locking still applies).
- The second copy exits while the app is being built, before `setup` opens the log and the
  library, so it never touches `library.sqlite`. `lib.rs` has a test that pins this order.

## Diagnostics

1. Settings > About and updates > Support > Copy diagnostics shows "Copied"; paste into a text
   editor: versions, counts, yes/no key flags, last log lines, `%USERPROFILE%` instead of the
   user folder, no keys.
2. Open logs folder opens `<data folder>\logs` in Explorer.

## Custom launcher setup scripts

1. Create an **Open it first** custom launcher and choose a local `.cmd` file that opens a harmless test app or settings menu. The native confirmation identifies the script, explains that it can run commands, and displays its SHA-256 fingerprint.
2. Add a local game's `.exe` to the launcher and press **Play**. The script opens in its working folder and GameLobbies waits for **Continue**; press it and confirm the game starts and its session is tracked.
3. Edit the `.cmd` file, press **Play** again and confirm GameLobbies refuses to run the changed script. Open the launcher settings and save to review and confirm the new fingerprint; **Play** should work again.
4. Try a `.cmd` in **Start games through it** mode and a script larger than 1 MB; both must be refused.

## Games that aren't in the library

1. Start a PC game that isn't in the library and play for two minutes. The question appears, clear of other notices, also in a narrow window.
2. Choose **Add to library**. The Windows dialog shows the right program. The game shows as playing, and its session starts when the game did, not when it was added.
3. Repeat with another game, but quit it before answering, then add it at once. The whole session is in its play history, once.
4. Repeat with a game that has its own launcher program. The time is not counted twice.
5. Choose **Not a game** for a program; it is not asked about again after a restart. **Ask again** in **Settings → Playtime and stats** brings the question back.
6. Watch a full-screen video in a browser and in a media player for four minutes. No question appears.

## Games opened inside an emulator

Check each emulator you use, at least one disc-based and one cartridge-based system, and RetroArch.

1. Open the emulator yourself and load a ROM from the library. Its game shows as playing within about 15 seconds.
2. Switch to another library ROM inside the emulator. Tracking moves to the new game.
3. Close the game but leave the emulator open. Tracking ends within about a minute.
4. Start a ROM from GameLobbies, then switch games inside the emulator. Both games get their own session.
5. Browse the emulator's game list without starting anything. No game shows as playing.

## Backloggd logging

Use an account you can afford to test with, and a game you haven't logged. Stop at the first wrong result; the log lines start with `Backloggd`.

1. Connect under **Settings → Accounts**. The window's title shows `backloggd.com`; after signing in it closes and the card shows your username.
2. Play the game for three minutes and close it. Within a few minutes the entry shows **Logged** and **First session**. On Backloggd the day has three minutes, is marked as started, and the game is set to Playing.
3. Play it again the same day. The time is added to the day's total; the start date and status stay.
4. Set another game to Completed on Backloggd and play it. The time is added and it stays Completed.
5. Play a hidden game and a game set to **Don't log**. Neither appears in the list or on Backloggd.
6. Close GameLobbies while an entry shows **Saving**. After a restart the time is on Backloggd exactly once.
7. Turn off the network, play, turn it back on. The entry is logged later, for the day it was played.
8. On a game's page choose **Add past sessions…**, pick two days from different months, one of them with two sessions. Each day gets one entry with its whole time, everything else on the game's page stays, and the days then show **On Backloggd** in the list.

## Save backups

The tests cover the copying, restoring, clean-up and import with temporary folders. These need a real desktop. Use a build with `GAME_LOBBY_DATA_DIR` set to a throwaway folder and a **made-up save folder** first; use real saves only after copying them somewhere safe yourself.

1. Choose a folder with two or three files, **Back up now**, change one file, delete one, add one, then **Restore…**: the preview says 1 added, 1 replaced, 1 left alone, and the files match afterwards. A **Before a restore** backup is in the history.
2. Open one of the files in a program that locks it (for example a `.xlsx` in Excel) and restore: it fails with that file's name and every file is as it was before.
3. Start the game and open **Restore…**: it says the game is running and the restore button is off. Close the game, **Check again**.
4. Turn on automatic backups, play a game with a save folder set up for at least a minute, save, and close it: within about a minute (GameLobbies first makes sure the game has really closed) a backup with the reason **Game closed** appears. Play again without saving: no new backup.
5. End GameLobbies in Task Manager during a restore of a large folder, then start it again: the game's page offers **Undo the restore**, and undoing brings the earlier files back.
6. Put the backup location on a USB drive, unplug it, open the game's page and Settings: both say the location isn't available and nothing is created elsewhere. Plug it in again: the history is back.
7. **Export** a backup, import it on another PC (or a second throwaway data folder), choose that PC's save folder and restore.
8. Windows dialogs: close each one without choosing (**Choose folder…**, **Export**, **Import**, **Change location…**). Nothing changes, no error appears and the buttons work again. Choose `C:\` and your Documents folder as a save folder: both are refused with a reason.
9. Cancel a backup and a location change of a folder of a few GB while they run. The history has no half-finished backup, the old location is still in use and the app still responds. A restore can be cancelled only until it starts replacing files.
10. Change the location, then **Delete the old copy**: the history still opens and an old backup still restores.
11. For a few games you own, compare the folder offered under **Set up** with where the game really saves. Games in `src-tauri/src/save_catalog.json` can be set up automatically; all others come from the community list, which `node .github/scripts/save-list.mjs` rebuilds before a release.
