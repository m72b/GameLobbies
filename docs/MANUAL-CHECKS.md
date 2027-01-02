# Manual checks

Checks that need a real desktop session and are not covered by `cargo test`.

## Languages

1. In **Settings → Appearance → Language** choose each language: every screen changes at once, without a restart. Restart GameLobbies: it starts in that language.
2. With Spanish and French at 800 x 600 and at full size, look at the library, a game page, Statistics, Achievements, Storage and every Settings page: no button or label is cut off.
3. In Arabic the side menu is on the right and the window buttons are on the left. The window can be dragged, resized and closed. Arrow keys and dragging a card (Sort: Custom) go the way you expect. Opening and closing a game page still grows out of its card.
4. In Arabic, folder paths, launch options and version numbers still read from left to right.
5. Add a collection and a note in one language and switch: both are unchanged. Export a library backup and import it in another language.
6. Ask a fluent speaker to read each language. The texts are in `src/shared/locales/`.

## Watching game folders

Use a game folder that has been scanned once with **Rescan**.

1. In **Settings → Library folders** the switch **Watch game folders for changes** is on and the game folder shows **Watching**.
2. Copy a large ROM (several GB) into a system folder. While it copies the folder shows **Waiting for a copy to finish** and the game is not in the library. About 10 seconds after the copy ends the game appears, with a cover if one can be found.
3. Download a ROM with a browser straight into the folder: it is added only after the download finishes.
4. Copy 200 ROMs at once: they all appear, and the log (`<data folder>\logs\game-lobby.log`) shows only a few "Folder watch scanned" lines.
5. Delete one ROM: it leaves the library about a minute later. Rename a system folder: nothing is marked missing before the rename shows up as the new folder.
6. Start a game, copy a ROM, wait two minutes: nothing is added and the folder shows **Waiting until your game ends**. Close the game: the ROM appears within a minute.
7. Put a game folder on a USB stick: it shows **Not watched** with the USB reason, and the stick can be ejected with **Safely Remove**. Unplug it: no games are marked missing. Add a ROM on another PC, plug the stick back in: the ROM appears within about 20 seconds.
8. Press **Rescan** while a copy is being watched: the scan runs and does not say "already running".
9. Turn the switch off: the states disappear, and copying a ROM adds nothing until the next **Rescan**. Turn it on again: folders show **Watching**.
10. With nothing changing for 10 minutes, Task Manager shows GameLobbies at 0% CPU and a sleeping USB or second hard disk is not woken.

## Colors and background

1. In **Settings → Appearance → Colors and background**, try each ready-made accent, then a very dark, a very light and a red custom one. Look at the library, a game page, Statistics, Achievements and Settings: links, buttons and the selected side menu row stay readable, and "OK" marks stay green.
2. Choose each background type, restart GameLobbies, then apply another theme. Your choice is still there both times.
3. Choose a phone photo as wallpaper: it is the right way up. Cancel the file window: nothing changes. Choose a text file renamed to `.png`: it is refused and the old wallpaper stays.
4. Press **Reset**: the app looks the same as before this feature.

## Logo colors

1. With the normal green accent and **Match accent**, the name in the side menu and the **GL** mark look exactly like 2.9.0. Choose a violet accent: both turn violet together. Choose **Original green**: both are green again.
2. Try **Solid** and **Gradient** with a very dark, a very light and a red color, in the dark theme and in a light theme: both stay readable and the card says when a color was changed. Change the direction of a gradient.
3. Collapse the side menu, and open the first-time setup (fresh library): the **GL** mark matches the name each time.
4. Choose **Picture** with a photo, a picture with see-through parts and a very bright one: the letters stay readable. Cancel the file window: nothing changes. Choose a text file renamed to `.png`: it is refused and the old picture stays. Choose another picture: only the old logo picture is removed.
5. Choose a wallpaper and a logo picture: **Remove picture** keeps the wallpaper, **Remove wallpaper** keeps the logo picture.
6. Delete the logo picture from the covers folder while the app is closed and start it: **Match accent** shows and the card says the picture is missing.
7. Restore a library backup made before this version: the logo is on **Match accent**. Press **Reset**: the logo is on **Match accent** too. Check the app icon, tray icon and installer are still green.
8. Tab through the **Logo** row with the keyboard and with a screen reader: every button and the preview have a name.

## Statistics page (2.16.0)

Use an installer build on your own library. Nothing here changes any data.

1. Open **Statistics**: the figures at the top appear at once, the rest within a second or two. Every link in the row under the title jumps to its section and moves the focus to its heading.
2. Compare a few numbers with the game pages: the ratings per bar, a genre's number of games, a studio's games, a decade's covers. Linked games count once.
3. Click a rating bar, a day and a month in the play calendar: each lists the right games. Open a game from the list, press **Back**: Statistics is at the same place with the same list open.
4. Turn on **Include hidden games**: every section changes, not only the Library tiles.
5. Move through the month bars, the rating bars and the calendar with Tab and the arrow keys: each says its value to a screen reader. Turn on reduced motion: nothing slides.
6. At 800 x 600 and in Arabic, Spanish and French: nothing is cut off or runs off the side, the rating bars still go from ½ star to 5 stars left to right, and the calendar is readable.
7. On a fresh library with no sessions, ratings or details, the page shows short lines instead of empty charts.

## Statistics: series and world map (Unreleased)

Use an installer build on your own library with an IGDB key. Nothing here changes any data except the fetched details.

1. Open **Statistics**: **Series** and **Where your games come from** are in the row of links. With details from 2.16.0 or earlier, both say how many games still need newer details. Press **Fetch details**: progress shows, **Cancel** stops it, and at the end the figures reload without leaving the page. Old details (genres, studios) stay visible the whole time.
2. Compare a series and a country with a few game pages on IGDB: the games, their count and the developers' country (not the publisher's).
3. Hover a country on the map and move through the list with Tab: each shows the name and number of games; the map itself is not a Tab stop. Choose a country on the map and in the list: its games are listed; open one and press **Back**: same place, same list open.
4. In **Settings → Appearance**, pick a red accent, then a light custom theme: the busiest country is full red, others fade toward the land color, one-game countries are still clearly shaded, plain land stays readable.
5. In Arabic: the text, list and legend read right to left, the map does not mirror. At 800 x 600 nothing runs off the side and the map is above the list.
6. Remove the IGDB key: both sections show one line with **Manage in API keys**, no empty boxes.

## Status and finish history

1. Set a game to **Backlog**: the side menu shows **Backlog** with a count of 1. Play the game for a few minutes: it becomes **Playing**.
2. Tick **Finished**, then press **Cancel**: nothing changed. Tick it again, pick an older session and save: the hours leave out what you played later.
3. Edit the entry, add a second one after **Start a replay**, then delete one. Restart GameLobbies: everything is as you left it.
4. Play a game for a long time without ticking anything: no question ever appears.
5. Link two games with different statuses: the review step asks which to keep. Unlink them: each has its own status and history again.
6. Export a library backup, import it twice on another PC (or a throwaway data folder): nothing is listed twice.

## Your review

1. Write a review, close the game page at once and open it again: the text is there. Restart GameLobbies and check again.
2. Press **Copy from my notes** twice: the notes are added once.
3. Clear the text: the section says **None**.

## Time to beat entered by hand

1. On a game without an IGDB match, **Time to beat** still shows after **About** (or the hint) with **Search on HowLongToBeat** and **Enter times**.
2. Press **Enter times**: focus is in **Main story**. Type `46h 30m`, press **Enter**: the tile shows `46½ h`, the line says **HowLongToBeat, entered by you** and focus is on **Edit**.
3. Type `abc` in a field and save: the message shows beside that field and nothing is saved. **Escape** closes the form and leaves the game page open.
4. **Remove**: IGDB's times (or the short line) come back without a question.
5. In Arabic, type `٤٦`: it is saved as 46 hours and the time reads left to right.
6. Watch the network (for example with a proxy): nothing goes to howlongtobeat.com until you press the search link.
7. Give one game times, notes, a score and a review, and another game none. Link them from the empty game's page, keeping that game: its open page shows all four at once. Unlink them: the page is empty again. Type in the form while a scan finishes: the text and the cursor stay.

## Blocked games

1. Right-click a PlayStation app such as YouTube and choose **Remove**: the window offers **Remove**, **Remove and block** and **Cancel**, focus starts on **Cancel** and Escape closes it. Choose **Remove and block**.
2. **Settings → Accounts → Blocked games** lists it with PlayStation and today's date. Press **Sync now** on the PlayStation row and **Rescan**, then restart GameLobbies: it stays away, and the sync message doesn't count it as added.
3. Remove a game from your own game folder: only **Remove** and **Cancel** are offered. A game with save backups still asks about them afterwards.
4. Export a library backup, press **Allow again**, then **Sync now**: the game is back and the list is empty. Import the backup: the list stays empty because the game is in the library.
5. Press **Rescan** while watching the log: there is no "PlayStation account" line. The PlayStation row says it syncs only with **Sync now**.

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

## Backloggd limits (2.13.0)

Same test account. Watch the log lines that start with `Backloggd`.

1. Play a game for two minutes, close it, start it again at once for two more minutes and close it. Nothing is sent until 15 minutes after the second close; then one visit logs both sessions as one day.
2. In **Add past sessions…** pick 30 days: the dialog says roughly how long sending takes. Add them. The first 20 go in one visit, the rest at least 3 minutes later.
3. Add past days for 8 games. After 6 visits in an hour the card shows **Waiting until …** at the time of the next allowed visit. Close and start GameLobbies: the same time is shown, and the days go by themselves afterwards.
4. With **Settings → Playtime and stats → Move backlog games to Playing** on, play a game that has no status in GameLobbies and is new on Backloggd. After it is logged, GameLobbies shows it as **Playing**. A game set to Shelved here stays Shelved.
5. If Backloggd ever shows a check: the card says sending waits, the hidden window is closed and is not opened again by itself.

## Backloggd fields (backend)

Same test account, a test game with one log. Watch the log lines that start with `Backloggd`; none may hold review text or a user name.

1. Choose **Log to Backloggd** on the game page: one visit, the values match Backloggd's editor, and Backloggd's dates are read (or named as unclear).
2. Send a rating and a finished date. Backloggd shows exactly those; every other field is unchanged, and the entry shows both as sent.
3. Change the rating on Backloggd, then send a new one from the window that is still open: the rating is skipped and named.
4. Turn on journal time on Backloggd: time played is grey with "Backloggd counts your journal days."
5. A game with two logs: nothing is filled in.
6. Send Completed on a Playing game: Playing is off, Completed is on. Watch whether Backloggd switches Playing off and fills in a finished date by itself; a finished date it fills in is listed as changed by Backloggd, and the send is still saved.
7. Close GameLobbies while the entry shows **Sending**: after a restart it needs a look if anything on the form may have changed, and it is failed only if nothing was. It is never sent twice.
8. Click a rating on Backloggd's own editor and close it without saving, then reload: note whether the rating stayed, and how many seconds it took to show. Do the same for a typed date, the platform, the hours and the review, and note which are kept without Save.
9. Send a rating, then at once open **Log to Backloggd** again: it waits about a minute before it reads.
10. With the log editor open, type `document.querySelector('#status').value` in the window's console for a game set to each status. Completed shows `completed` and Playing shows `playing` (both seen). Note what Played, Retired, Shelved and Abandoned show (the plain word is expected but not yet seen), and what Backlog, Wishlist and no status show (not known; GameLobbies reads those from the toggles alone).

## Log to Backloggd and the finish panel (screens)

Same test account and game. Use the log to count visits.

1. The button is next to **Add past sessions…**. It is off for a game without a Backloggd page and gone for a hidden game, a game set to **Don't log** and when disconnected.
2. Open it and close it while it loads, then open it again at once: one visit, and nothing is sent.
3. Empty fields are ticked, different ones and the review aren't. **Tick all** leaves the review. At zero ticks **Add** is off. The number on the button matches the ticks.
4. Change the hours: time played and time to finish follow. Change the rating: **Your score** stays as it was.
5. Untick the platform, send, then open it for another game: the platform starts unticked there too.
6. Tick **Finished**: no visit. Cancel, and tick it again: still none. Tick **Add to Backloggd**: one visit, then the list with the status ticked. Save: Backloggd gets exactly the ticked fields.
7. Tick **Add to Backloggd** and press **Save** while the list loads: the game is Completed in GameLobbies at once. Close the panel: nothing is sent. Repeat without a network.
8. After 6 visits in an hour, open it: **Waiting until …**, all values unknown, nothing ticked. Add a field: the entry waits and **Cancel** removes it.
9. Each result lists the fields that were sent next to those that weren't. An entry with an unconfirmed field is never just **Sent**.
10. **Your review**: write, **Save and send**; it then says the same as on Backloggd. Change it on the site, **Refresh**: both texts are shown. Try both choices. Opening the section or typing causes no visit.
11. Set the game to Completed on Backloggd and open **Log to Backloggd**: the game page offers **Use Backloggd's status**. Nothing changes until you choose it.
12. Repeat 3, 6 and 10 in Arabic at 800 x 600, with the keyboard only. Esc closes the list of past sessions first, then the window.

## PlayStation account

Use your own PlayStation account and an installer build. Stop at the first wrong result; the log lines start with PlayStation.

1. **Settings → Accounts → Sign in to PlayStation**. A small window opens, titled Sign in to PlayStation – my.account.sony.com (or ca.account.sony.com). The log lists each page as host and path; if it says a page outside the sign-in hosts was blocked, note the host.
2. Sign in with e-mail and password and Sony's two-step check if you use it. When playstation.com appears, the window closes by itself within a few seconds, GameLobbies comes forward and the row says **Signed in**. If the window stays on playstation.com, check the log for "could not be checked yet" lines and note the error.
3. Within a minute the row shows <n> owned games on PlayStation · <n> added. Compare with the **Purchased** tab of library.playstation.com: PS4 and PS5 games are there once each (a game you own on both is one entry), PS Plus monthly games only when you played them, no pre-orders.
4. Choose **PlayStation** in the side menu: the games are there, with the PlayStation icon, marked not installed. Press **Play** on one: the message says it is a PlayStation console game. Nothing starts, no browser opens.
5. If you own the same game on Steam, it stays a separate entry, and **Settings → Health** does not suggest combining the two.
6. **Sync now** gives the same count. **Use → Off** asks first and removes the PlayStation games; **Account** brings them back.
7. Wait a few days (or sign out of all devices on Sony's site): the row says **Sign in again**, no game was removed. Signing in again restores syncing.
8. **Sign out** removes the games it added; one you favourited stays. **Copy diagnostics** and the log contain no cookie, account name or address with a query.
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
## Messages in the chosen language

The tests cover the tables, the matching and that every message of the Rust code has a translation. These need a real desktop, with a throwaway `GAME_LOBBY_DATA_DIR`. Repeat each step in Arabic, Spanish and French.

1. In **Settings → Appearance → Language**, choose the language. Start a scan of a folder that doesn't exist, try to sign in to a store with a wrong key and open a game that is missing: each error shows in the language (a path in it stays as it is). The log stays in English.
2. Turn on **Minimize to tray**, then change the language: the tray menu (right-click the icon) changes at once. Choose **Quit** from it.
3. Add an emulator or a custom launcher in Settings and save it: the Windows question is in the language, with the same full program path and arguments as in English, and **Cancel** is translated. In Arabic the paths stay readable inside the sentence.
4. Link a game to a launcher and save launch options, then remove a game from a store (**Uninstall**): the questions are in the language. In every file picker the list of file types is translated.
5. Share a play session as text and as Markdown: the labels (**Date**, **Duration**, **Platform**…) are in the language, the values are not changed.
6. Damage a copy of the library on purpose, start GameLobbies and read the repair notice: the text is in the language and names the saved copy.
7. Change the language to **English** again: everything is English with no leftovers.

## Controller input (console view, step 1)

The tests cover every button mapping, the dead zone, repeat, the wait after a start, View + Menu and odd readings. Only real controllers and a real window show the rest. Use **Settings → Appearance → Controller → Test your controller** with a throwaway `GAME_LOBBY_DATA_DIR`. Do each check with an Xbox controller, a PlayStation controller and a Switch Pro controller, each over USB and over Bluetooth.

1. Plug in or connect the controller. It may appear only after you press a button once. It shows its real name, the right layout (Xbox, PlayStation or Nintendo) and **Supported**. If it does not show at all, write down the controller, the connection and what Windows calls it.
2. Press every button one at a time: face buttons, both bumpers, both triggers (lightly and fully), View/Create/`−` and Menu/Options/`+`, the D-pad in all four directions, and the left stick in all four directions. Each lights up the right action and icon once. Note any that are wrong or missing. Check the button order against the table in the plan: on the Switch Pro, **A** (right) is **Select** and **B** (bottom) is **Back**.
3. Press View and Menu together: **Open console view** lights up and **Options** does not appear in the last actions. Press Menu alone: **Options** appears when you let go.
4. Push the stick slowly from the middle: nothing happens until it is about two thirds of the way, and it lets go at about the middle. Push it diagonally: one direction only, no flicker. Hold a direction: it repeats after a short pause and then faster.
5. Turn on **Swap select and back**: the two actions trade buttons at once. Choose **Xbox**, **PlayStation** and **Nintendo** under **Button icons** on a controller of another kind: the icons and the select and back buttons follow the choice.
6. Unplug the controller (USB) or switch it off (Bluetooth) while holding a button: the controller leaves the list, a message names it, and nothing stays lit. Connect it again, still holding the button: nothing counts until you let go.
7. Connect two controllers at once: both are listed, each works on its own, and the icons follow the one you used last.
8. Click another window while a button is held, then come back: the held button does not count until you let go. In Task Manager GameLobbies uses no more CPU with a controller connected and the window in the background than without one.
9. Start a game from GameLobbies with the test page open, press buttons in the game, and close it with the controller: the press that closed the game does not light anything up until every button is let go.
10. Minimize the window or send it to the tray, press buttons and bring it back: nothing from that time shows, and the test page still works.
11. Put the PC to sleep and wake it with the controller: the controller works again (press a button if needed) and a press that woke the PC does not count.
12. Pair two Joy-Cons and connect them as one controller: it is listed with the Nintendo layout and every button works. Connect a single Joy-Con on its side: note whether it is listed and which buttons work; it may not work in the first version.
13. Connect a controller that has no standard layout (an old one): it is listed as **Not supported** and nothing lights up.
14. Press **Try full screen** (mouse, then Tab and Enter): the window fills the screen it is on, including over the taskbar. Press Esc: it returns to the same size and place. Repeat with the same button and with the controller's Back, and with a maximized window (it comes back maximized). Esc does not also close Settings. With two screens, do it on each. Use the title bar's maximize button while full screen: the window leaves full screen.
15. Go full screen, leave Settings with the mouse, and press the controller's Back: the window is not full screen any more. Go full screen with **Close to tray** on and close the window: it comes back from the tray at its normal size. Go full screen and minimize: restoring it shows the window working as before.
16. Play a game full screen on top of GameLobbies: the test reacts to nothing while the game has the focus.
