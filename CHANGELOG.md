# Changelog

All notable changes to GameLobbies (called Game Lobby up to 0.9.0) are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). From 2.4.1 on, the size of a change decides its version: a **small** change (a fix, a rename or one small addition) raises the last number, a **medium** one (a new feature with its own settings, data or screens) the middle number, and a **large** one (a change to the whole app or a whole new way to use it) the first number.

Releases start at 0.9.0 on the [releases page](https://github.com/m72b/GameLobbies/releases). The release pages and tags for 0.4.0 to 0.8.0 were removed on 2026-11-22; this file is the record of those versions.

## [2.17.0] — 2027-01-02

### Added
- **Series** on the Statistics page: the series with two or more of your games, biggest first, with their covers, number of games and average rating.
- **Where your games come from**: a world map with each country shaded by how many of your games its developers made (the busiest in the accent color, fewer in less of it), and the top countries as a list. Choose a country on the map or in the list to see its games.
- Game details from IGDB now include the game's series (collections and franchises) and the developers' countries. Stored details are refreshed as games are opened or by **Fetch details**, which shows how many games still need them; older details stay until the new ones arrive.

### Fixed
- A game that IGDB no longer lists keeps its stored details instead of losing them at the next refresh.

## [2.16.0] — 2027-01-02

### Changed
- **Statistics** is now one scrolling page instead of four tabs, with a row of links to its sections: play time with a bar for each of the last 12 months, ratings with a bar for each rating and your highest rated games, most played, the genres you play most, how your taste changed per year, studios (developers or publishers), the platforms you played on, games by decade, finished games (also those finished more than once), a play calendar and the library figures. Everything the old tabs showed is still there.
- Every game on the Statistics page opens its page, and **Back** returns to Statistics at the same place.
- **Include hidden games** applies to every section. Linked games count once. Genres, studios, platforms and release years come from the details already stored for each game; nothing new is fetched and nothing is saved.

## [2.15.0] — 2027-01-01

### Added
- **Log to Backloggd**, next to **Add past sessions…** on the game page: fills in this one game's log on Backloggd. The list shows each field with your value, what Backloggd has now and what will happen. Empty fields start ticked. Anything that replaces another value, and always the review, starts unticked. Rating, dates, hours and platform can be changed for the send. Your usual ticks are remembered, except for the review.
- **Add to Backloggd** in the finish panel, off at first. Nothing visits Backloggd until you tick it; then it shows the same list with the status ticked. Saving in GameLobbies never waits for Backloggd.
- **Your review** shows whether it is on Backloggd, what was last seen there and when, and has **Save and send**, **Refresh** and **Open on Backloggd**. When the two texts differ, both are shown and you choose which to keep.
- **Use Backloggd's status** on the game page, when reading a game's log showed a different status that GameLobbies also has. It never changes by itself.
- Each send lists its result for every field, on the game page and under **Settings → Accounts**. A send that reached Backloggd only in part is shown as **Partly done**, never as sent.
- Backloggd: how filling in works for a game's full log (status, rating, started and finished dates, platform, mastered, time played, time to finish and review), but only the fields you tick and send yourself. Opening the window reads the game's log once; every send is a visit of its own under the same limits, and the game's waiting days go in the next visit, never with the fields. After a send changed the log, that game waits at least a minute. Nothing is filled in when the game has more than one log on Backloggd. A field that changed on Backloggd after the window opened, or that Backloggd shows in a way GameLobbies can't read for certain, is left alone and named. Backloggd keeps the rating, status and toggles as soon as they are clicked, so typed fields go first, then those, the status last, and Save only when everything reads back right; nothing is ever clicked to undo. The page is then reloaded up to three times (about 5, 15 and 30 seconds later), and only fields seen there count as sent. **Nothing was sent** is said only when nothing on the form was changed. Once something was changed, a send that stops, fails or is interrupted needs a look and is never repeated by itself. A ticked status may replace Playing, Backlog or no status even when the window couldn't read it; a finished status only if the window showed it. A new send of a game is added to one still waiting, the new values winning. A date is typed only in a format the game's page confirms. Removing a game forgets its sends, and a finished send keeps no review text.
- Time played is left to Backloggd when it counts your journal days. Hours are never added up. Platform is filled in only for Windows PC, when every way to start the game is a PC store.
- Sends of fields appear in the activity list as waiting, sending, sent, failed, needs a look or needs you. A waiting send can be cancelled. Disconnecting, or connecting another account, drops the sends that still wait. They are kept on this PC only and are never part of a backup.
- **Your review** can keep a spoiler mark. It is part of library backups; a backup without any spoiler mark stays as before. Versions before 2.15.0 can't read a backup that holds a spoiler mark.
- The review text last read from or sent to Backloggd is kept on this PC, never in a backup.

## [2.14.0] — 2027-01-01

### Added
- **Settings → Appearance → Controller**: choose the button icons (automatic, Xbox, PlayStation or Nintendo) and **Swap select and back**, and **Test your controller**. The test shows each connected controller's name, layout and whether it is supported, lights up the action and its button as you press, shows the left stick and lists your last actions. Controllers only work in this test for now; the rest of GameLobbies does not respond to them yet. This is the first stage of the console view.
- A **Try full screen** button in the test. Esc, the same button or the controller's Back leaves full screen, and so does leaving Settings. A full-screen window that is hidden in the tray comes back at its normal size.
- New settings `controllerButtons` and `controllerSwapConfirm`. Older libraries and backups get "automatic" and off. Versions before this one refuse a backup that contains them.

## [2.13.0] — 2027-01-01

### Changed
- Backloggd logging visits the site much less. Visits are at least 3 minutes apart, with at most 6 in any hour and 24 in any day, counted in the library so a restart or a clock change doesn't reset them. When a limit is reached, **Settings → Accounts** shows **Waiting until …** and the waiting days go by themselves later. A visit still opens only Backloggd's home page and the game's page and saves up to 20 waiting days of the game at once.
- A session is sent 15 minutes after the game was closed (was 90 seconds), so playing again right away goes into the same entry and the same visit.
- If Backloggd answers with too many visits (429) or a refusal (403), or shows a check or an unexpected page, all sending stops for 2 hours (or as long as Backloggd asks) or 6 hours, doubling with each further stop up to 7 days. The hidden window is closed after every visit and is no longer opened again by itself to wait for a check or a sign-in.
- **Add past sessions…** says roughly how long sending the picked days takes.

### Added
- When GameLobbies sets a game to **Playing** on Backloggd, the game also shows **Playing** in GameLobbies if it had no status or was in the backlog (and **Move backlog games to Playing** is on). Other statuses are never changed. For linked games the kept game gets it; a removed game is left out.

## [2.12.0] — 2027-01-01

### Changed
- Messages that GameLobbies makes itself now appear in your language (Arabic, Spanish and French): errors, the status of scans, account sign-ins and syncs, save backups and restores, Backloggd, achievements, IGDB, SteamGridDB and Wikimedia, updates and themes. A message without a translation is shown in English, never as something else.
- The Windows dialogs of GameLobbies (the questions before it saves an emulator, a launcher, launch options or a shortcut, the file pickers, the repair notice at start-up), the tray menu and the text you share from a play session follow the language too. The tray menu changes at once when you change the language. Questions that ask you to trust a program always show its full path and arguments, exactly as before.
- The log, the diagnostics report, saved data, backups and anything sent to a website stay in English, so they can be compared and reported. Only what you see is translated.

## [2.11.1] — 2027-01-01

### Fixed
- Linking or unlinking games while a game's page is open now updates its HowLongToBeat times, notes, memories, score, review and controller details at once. Before, the page kept showing the old ones, and editing them could overwrite the other game's. What you are typing is never replaced.
- The texts about removed and blocked games now say that a PlayStation game comes back with **Sync now**, as scans don't contact PlayStation.

## [2.11.0] — 2027-01-01

### Added
- **Enter times** under **Time to beat** on the game page: type the HowLongToBeat times for **Main story**, **Main + extras** and **Completionist** in hours (46, 46.5, 46½, 46h 30m, 30m, also with Arabic digits). They replace IGDB's times, marked **HowLongToBeat, entered by you**, and are never mixed with them; **Edit** changes them and **Remove** brings IGDB's back. GameLobbies still never contacts HowLongToBeat itself.
- Your times are kept only on this PC and in library backups, and follow linked games like notes: the kept game's times win and the other game's come back when you unlink them. Older libraries and backups load as before.

### Changed
- **Time to beat** now has its own place right after **About**, and shows (with **Search on HowLongToBeat** and **Enter times**) even when IGDB has no times or the game has no IGDB or Wikidata match.

### Fixed
- In the smallest window, some Spanish and French page titles were cut off.

## [2.10.0] — 2027-01-01

### Added
- **Logo** in **Settings → Appearance → Colors and background**: the **GameLobbies** name in the side menu and the **GL** mark (collapsed menu and first-time setup) can follow your accent (**Match accent**, the default, and identical to before with the normal green), stay **Original green**, or use a **Solid** color, a **Gradient** (two colors and a direction) or a **Picture**. A color that is hard to see is shown lighter or darker, and the card says so. A picture is imported like a wallpaper: a fresh copy without hidden details, at most 1024 x 1024, and the old copy is removed when it is replaced. **Reset** returns the logo to **Match accent**. The app icon, tray icon and installer stay green.
- Libraries and backups from older versions load with the logo on **Match accent**. A backup remembers the choice but not the picture.

## [2.9.0] — 2027-01-01

### Added
- **Remove and block**: removing a game that came from a store or an account asks **Remove**, **Remove and block** or **Cancel**. A blocked game isn't added again by any sync or scan. It is remembered by the store's own id (PlayStation and Battle.net games also by their name within that store, as their ids can differ), and for a linked game every store entry is blocked. Games from your own folders keep their **Ignored** list.
- **Blocked games** in **Settings → Accounts** lists what you blocked, with **Allow again** for each. An allowed game comes back at the next sync or scan.
- Library backups include the blocked games. After a restore, a game that is in the library is no longer blocked.

### Changed
- **PlayStation syncs only by hand**: library scans no longer ask PlayStation. It syncs once right after signing in or turning it back on, and then only with **Sync now**. The account row says so.
- The question before removing a game is now a GameLobbies window instead of a Windows message box.

## [2.8.1] — 2027-01-01

### Changed
- **Collections** on the game page: the names and the **Edit** button now have the same size and even spacing.
- The explanation of how sign-ins work moved to the bottom of **Settings → Accounts**.
- **View on IGDB**, **Wrong game?**, **Wrong item?** and the data credits moved to the bottom of the game page.
- The finish panel says more clearly what its hours option does: it picks the same source in advance for every game and changes no saved hours.
- **Check for updates** and the switch below it are spaced evenly.

### Fixed
- Covers that no longer exist or are too large were asked for again several times after every start. GameLobbies now waits a month before it tries them again.
- In Arabic, half hours in **Time to beat** were shown in the wrong order.

## [2.8.0] — 2027-01-01

### Added
- GameLobbies now also speaks **العربية**, **Español** and **Français**. Choose one in **Settings → Appearance → Language** or in the first-time setup; it changes at once. **Follow Windows** is the default, so on a Windows in one of these languages GameLobbies starts in it. They are marked **Beta** until a native speaker has read them.
- In Arabic the whole app reads from right to left, including the arrow keys and moving cards. File paths and launch options keep their own order.
- Dates and numbers follow the chosen language.

### Known limits
- Messages made by the background part of GameLobbies stay in English for now: most error messages, scan results and warnings, Windows dialogs and the tray menu.

## [2.7.0] — 2027-01-01

### Added
- **Watch game folders for changes** in **Settings → Library folders**: a game you copy into a game folder is added once the copy is done, and a game you delete is removed a minute later. It is on by default and can be turned off with one switch.
- Each game folder shows whether it is **Watching**, **Waiting for a copy to finish**, **Waiting until your game ends** or **Not watched**, with the reason.
- A file that is still being copied or downloaded is never added, and nothing is marked missing when a drive is unplugged, a folder is moved or renamed, or Windows loses track of changes. Nothing is scanned while you play.
- Folders on USB and other removable drives are not watched all the time, so Windows can still eject the drive. They are checked when GameLobbies starts and when the drive is connected. Network drives are not watched.

## [2.6.1] — 2027-01-01

### Added
- **Your review** on the game page, under **Achievements**: write what you thought of a game. It saves as you type, can start from your notes with **Copy from my notes**, and is kept only on this PC and in library backups.

### Fixed
- Notes: text typed just before switching to another game can no longer be saved to that other game, a failed save is tried again when you leave the field or the page, and saves always finish in the order you typed.

## [2.6.0] — 2027-01-01

### Added
- **Status** for each game: **Backlog** or **Playing** with one click, and **Completed**, **Shelved** or **Abandoned** by ticking **Finished**. It is on the game page and in the right-click menu (**Status…**), and the side menu lists each status that has games.
- **Finish history**: every time you finish a game is kept with its date, hours, a note and a **100%** mark. You can edit and delete entries, and **Start a replay** begins a new round without losing the old one.
- When you tick **Finished** you choose which hours count: as on the game page, GameLobbies, Steam, GOG, both stores together, or your own number. Hours played after the chosen session are left out.
- **Statistics → Completion** shows the games you completed per year, and finished games appear in **Memories**.
- A backlog game becomes **Playing** when you play it. Turn this off under **Settings → Playtime and stats**.
- Statuses and the finish history are part of library backups, and linking games keeps both histories.

## [2.5.0] — 2027-01-01

### Added
- **Colors and background** in **Settings → Appearance**: pick your own accent color (eight ready-made ones or any other) and a solid, gradient or wallpaper background. Your choices stay when you change the theme, and **Reset** goes back to the theme's own look. Colors that would be hard to read are adjusted, and the card says so.
- A **wallpaper** is copied into GameLobbies' own folder and made smaller when it is larger than 4K. The original file is only read, and details stored in the picture, such as where a photo was taken, are not copied.

### Changed
- "OK" marks and high scores stay green when you choose another accent color.

## [2.4.1] — 2027-01-01

### Changed
- The theme loader in **Settings → Appearance** is now called **LobbiesUI** instead of MyUI. Themes work as before.

## [2.4.0] — 2027-01-01

### Changed
- **A calmer game page**: Notes, Memories, Save backups, Launchers, Controller and Install folder are folded to one line each, with a short summary such as the number of memories or the state of the backups. Click a line to open it; what you open stays open for every game.
- **Activity** shows only the latest entry. Open it for the recent sessions, the totals and **All sessions**.

### Removed
- The **Playtime** block at the side of the game page, because the same numbers are in the bar at the top.

## [2.3.0] — 2027-01-01

### Added
- **Games found more than once**: when the same game comes from several places, for example Steam and PlayStation, the main page asks whether to merge them. Every copy is listed with its store or launcher, whether it is installed and its playtime, and you can merge them, choose the details, or keep them separate for good. Nothing is merged without your click, and a merged game can be split again.

### Changed
- PlayStation is asked for at most 100 requests in 15 minutes, far below what is known to cause trouble.
- **Play** on a game with several copies uses the installed one, and never a console copy when there is another.

### Fixed
- Duplicate games are now also looked for after a store scan or an account sync, not only when you have library folders.

## [2.2.0] — 2027-01-01

### Added
- **Collections**: group games into collections of your own and use them as tags. Make them from the side menu or **Settings → Collections**, add a game from its menu or its page (**Add to collection…**), see one by picking it in the side menu, and see a game's collections on its page. A game can be in several collections, they follow linking, unlinking and removing games, and they are part of the library backup. Sorting, search and drag order keep working inside a collection.
- **Grid density**: **Settings → Appearance → Grid density** chooses Comfortable, Default or Compact spacing between posters and under their titles. Default looks as before.
- **Theme repository**: **Settings → Appearance → Theme repository** lists ready-made themes with colour previews and applies one with a click. Five new dark themes are included, and you can point it at another HTTPS theme index. Nothing from an index is run.
- **PlayStation account** (unofficial): sign in under **Settings → Accounts** or in the setup, in a private window showing Sony's own sign-in page, and your PS4 and PS5 games (bought or played) are listed. The PS4 and PS5 versions of a game are one entry. They are console games, so they are listed as not installed and Play explains that they can't be started on this PC. GameLobbies keeps only the playstation.com session, encrypted by Windows; Sony can change its website at any time, and then the account asks you to sign in again.
- **Arrange the library yourself**: drag a game on the main page to move it, or press **Ctrl** with an arrow key. Your order is kept under **Sort → Custom**, and works in every store, launcher and favorites list. Newly added games go to the end.
- **Ten more stores**: installed games from Rockstar Games, Riot Games, HoYoPlay, Wargaming, Humble App, IndieGala, Legacy Games, Big Fish Games, Game Jolt and Meta Quest (PC VR) are found automatically. Each can be turned off under **Settings → Libraries**. No accounts or keys are needed.
- **Google Play Games**: installed Android games from Google Play Games on PC are found and started like the other stores. Google runs every game in the same program, so their playtime is not tracked.
- **Save backups** on the game page: back up a game's save folders, see every backup with its date, size and reason, and restore one after a preview of exactly which files would be added or replaced. The files you have now are always backed up first, other files in the folder are left alone, and a restore that fails puts everything back. One game can have several save folders, and linked versions of a game keep theirs apart.
- **Finding save folders**: **Settings → Backup and sync → Find saves in your library** looks for the saves of every game at once, shows the folders with their size, and backs up the ones you leave ticked. GameLobbies knows about 11,000 games, recognized by their Steam or GOG number, or by their exact name when they have none (Epic Games titles, games from other launchers and games you added yourself). Most come from the community-made [Ludusavi](https://github.com/mtkennerly/ludusavi-manifest) list (source: [PCGamingWiki](https://www.pcgamingwiki.com/)), and you confirm the folder before it is used. For every other game, choose the folder on its page.
- **Automatic save backups** after a tracked game has closed. They are off until you turn them on under **Settings → Backup and sync**, and each game can have its own choice. Saves that haven't changed make no new backup.
- **Backup history**: name, pin, export, import, restore and delete backups. Older ones are removed when a game has more than you want to keep or the space limit is reached, but never a pinned one or the newest usable one.
- **Backup location**: move your save backups to another folder or drive. They are copied and checked first, and the old copy stays until you delete it.

### Changed
- The side menu lists every store that has games, not only the first eight.
- Xbox and Epic Games are shown as **Installed games only** instead of promising a sign-in later.

### Removed
- The **Plugins / Add-ons** settings page. It only stored a name that nothing used, and its link to the Playnite catalog suggested that Playnite add-ons work in GameLobbies. They don't: they are programs made for Playnite.

### Fixed
- Games from stores that start from their own program (EA app, Ubisoft Connect, Amazon Games, itch.io and others) now start in their own folder, so games that look for their files there no longer fail to open.
- Labels, buttons and artwork can no longer be selected or dragged like text on a web page. Notes, file paths, descriptions and error messages can still be selected and copied.

## [2.1.0] — 2026-12-31

### Added
- **Steam achievements** on the game page: the game's official achievements with icons, descriptions, unlock dates, global unlock percentages and your progress. It uses the Steam Web API key and SteamID64 you already saved, and needs your Steam profile's game details to be Public. Hidden achievements stay hidden until you unlock or reveal them. Games borrowed through family sharing, which Steam does not report online, use the progress the Steam app saved on this PC. Results are cached, checked when the page opens (at most every 15 minutes) and after a play session, and **Refresh** checks right away.
- **Memories timeline** on the game page: written memories, the achievements you unlocked (with their unlock time) and your screenshots (with when they were taken) in one list, grouped by day, with filters. Screenshots now keep the date they were taken, and the picture viewer shows it.
- **GOG achievements** on the game page of your GOG games, with unlock dates, how rare each one is and your progress. It uses the GOG account you signed in to under **Settings → Accounts**; no key is needed. A game with both a Steam and a GOG entry shows Steam's first, with a switch to GOG's. GOG records achievements only when you play while signed in to GOG Galaxy.
- **Link to Steam** for games you own outside Steam: enter the Steam App ID (or the game's Steam store address) to see its official achievements. This only shows achievements; it doesn't change how the game launches and doesn't unlock anything.
- **Games that aren't in your library**: when you play one, GameLobbies asks whether to add it, and the time you already played counts. **Not a game** stops it asking about that program. Turn it off with **Ask about games that aren't in your library** in **Settings → Playtime and stats**.
- **Playtime for games opened inside an emulator**: ROM games in your library are tracked when you open the emulator yourself, and tracking follows when you switch games inside it. How well this works depends on the emulator.
- **Automatic Backloggd logging**: connect your account under **Settings → Accounts** and finished sessions are added to your Backloggd journal. A game you play for the first time is set to Playing with its start date. Hidden and excluded games are never logged. Backloggd has no official way for apps to do this, so check its terms first; a change to its site can stop it. **Add past sessions…** on a game's page sends older sessions too, one entry per day.
- **RetroAchievements** for ROM games in the same Achievements section as Steam and GOG: the game's official achievements with badges, descriptions, points and unlock dates, your softcore and hardcore progress, a link to the game's RetroAchievements page and a manual **Refresh**. A game with more than one provider (Steam, GOG, RetroAchievements) gets a switch between them. Add your username and Web API key under **Settings → API keys** (encrypted, never shown again, with **Test connection**, an on/off switch and **Refresh progress**).
- **Automatic ROM matching**: GameLobbies reads each ROM on this PC, works out its RetroAchievements checksum (NES, SNES, Nintendo 64, Game Boy, Game Boy Advance, Nintendo DS, Mega Drive, PlayStation, PlayStation 2, PSP, Saturn, Dreamcast, GameCube and arcade) and looks it up in a local game list. ROM files are never uploaded, and games are never matched by a similar title alone. When a game is not found, is ambiguous or uses a format that cannot be read (`.7z`, `.chd`, `.cso`, `.rvz`), search by name, enter a game number or page address, identify again or remove the match.
- **Achievements overview** in the side menu: every game with achievements from Steam, GOG and RetroAchievements, with provider and system, progress, hardcore counts, points and last unlock. Filter by provider and by recently unlocked, in progress or completed. Games whose progress was never loaded say so and are left out of totals.
- **Unlock notices**: a card in the bottom right corner when Steam, GOG or RetroAchievements confirms a new achievement (never for the ones already unlocked when a game is first loaded), with the game, points, provider and a hardcore mark, never shown twice. Turn them off under **Settings → Playtime and stats**.
- RetroAchievements unlocks appear in the **Memories** timeline with their points, and a game with two providers names the provider on each entry.

### Changed
- A game that sits directly in a shared folder, such as `D:\Games\game.exe`, now has its playtime tracked.

## [1.1.0] — 2026-12-29

### Added
- **Launch types** on the game page of local games and custom launcher games: add any files the game can start with (its launcher, the game's own .exe, a .bat file, a shortcut or any other file), name each one, and pick which one Play uses. Every file is confirmed in a Windows dialog first; an edited script or shortcut must be chosen again.
- A **Configure** button for a game's settings program or setup file.

### Changed
- Folder scans skip a setup or settings shortcut that sits next to the game's own shortcut.
- The title bar is gone. The window buttons sit in the top right corner of the page, the sidebar has the same background as the rest of the app, and the top row of every page (and of the sidebar) drags the window.
- The sidebar shows the GameLobbies name in the green gradient of the logo; collapsed, it shows the GL logo as before.
- The running game and its timer moved from the title bar to the bottom of the sidebar.

### Security
- Updated the `cookie` library, which had a moderate security advisory that doesn't affect GameLobbies on Windows.

## [1.0.2] — 2026-12-27

### Fixed
- GameLobbies no longer keeps drawing its page while it is hidden in the tray or minimized. The page is paused a few seconds after the window disappears and continues when you open it again; playtime tracking and scans keep running.

## [1.0.1] — 2026-12-08

### Added
- Custom launchers in **Open it first** mode can now run a user-picked `.cmd` setup script, wait for **Continue**, then start the game's own file. Script edits invalidate the confirmation; scripts are limited to 1 MB and cannot run in **Start games through it** mode.

## [1.0.0] — 2026-11-27

### Renamed to GameLobbies
- The app is now called **GameLobbies**: window title, tray, setup, settings, About, Windows dialogs, the installer and uninstaller, shortcuts and Apps & features. The logo is unchanged.
- Your library, settings, covers, screenshots, signed-in accounts and keys stay where they are (`%APPDATA%\app.gamelobby.desktop`); nothing has to be set up again.
- Updating from Game Lobby 0.9.0 or older, in the app or with the installer, replaces the old install: GameLobbies is installed to `%LOCALAPPDATA%\GameLobbies`, the old Game Lobby program, its uninstall entry and the Start menu and desktop shortcuts that started it are removed, and those shortcuts are created again under the new name. **Launch on boot** carries over (the Windows startup entry is now named GameLobbies).
- The in-app update works from 0.5.0 and newer. Game Lobby 0.4.0 can't find updates (its update address no longer exists); install GameLobbies with the installer, and it replaces 0.4.0 the same way.
- An old install in a folder you chose moves to `%LOCALAPPDATA%\GameLobbies` when it is updated in the app; your data is not affected.
- Windows removes a taskbar pin of the old shortcut; pin GameLobbies again.
- The program file is now `GameLobbies.exe` and the installer `GameLobbies_<version>_x64-setup.exe`.
- The repository moves to [m72b/GameLobbies](https://github.com/m72b/GameLobbies); links and the update check use the new name, and the old one keeps working.

### New look
- A calmer dark interface: graphite surfaces with one green accent, and the cover art brings the colour. Text is larger (12 px and up) and in sentence case; page and game titles use Quantico, and hours and counts line up in a fixed-width font.
- A side menu with labels and game counts replaces the icon rail: the library views, every store and custom launcher, Settings and Quit. The selected entry is green. The menu folds into icons with the button at its top, and on its own in a window narrower than 1100 px.
- The whole app fits smaller windows, down to 800 × 600: the toolbar, game page, Settings, Statistics and dialogs wrap or shrink instead of overflowing.
- **Add game** is one button with a menu: a store link or launcher, or **Add local game…**.
- Every bar in Statistics is green.
- A green dot marks what is live (a game running, playtime tracking, a connected account) and no longer pulses; game cards lift slightly on hover instead of zooming and glowing.
- Edit mode is removed from the side menu; **Edit metadata** stays in each game's menu.

### Fixed
- **Close to tray** could ignore the close button once, until another click, after GameLobbies was brought back from the tray or by starting it a second time. Windows sometimes refuses to bring a window to the front, and the fallback then faked an Alt key press that swallowed the next click; GameLobbies now comes forward without it.
- If an update's installer failed to start, the close button quit GameLobbies instead of hiding it to the tray until the next restart.

## [0.9.0] — 2026-11-22

### Game details without a key: Wikidata, Wikipedia and Wikimedia Commons
- New built-in game details source that needs no key: release date, platforms, developer, publisher and genres from Wikidata (CC0), the first paragraph of the English Wikipedia article when IGDB has no description (shown with *From Wikipedia*, a link to the article and CC BY-SA 4.0), and free logos, plus a cover where a free one exists, from Wikimedia Commons, each credited with author, licence and a link to its file page. On by default; **Use Wikipedia & Wikidata (no key needed)** in **Settings → API keys** and **Settings → Playtime and Stats** turns it off.
- Only free images: a Commons file is used only when Commons hosts it under public domain, CC0, CC BY or CC BY-SA (never fair use, NonFree, NonCommercial, NoDerivatives, GFDL-only or unclear licences), and only from the Commons upload folder.
- Only fills what is missing: IGDB and your own values come first; titles, genres, covers and logos you set are never changed. Wikimedia logos are fallbacks behind Steam and SteamGridDB; Wikimedia covers are never set on their own and are offered under **Customize → Cover** (small ones marked *Low resolution*). A Wikimedia image is only shown with its credit: images restored from a backup are checked on Commons again in the background (at most hourly) and appear once confirmed, and chosen images are removed only when Commons explicitly says the file is gone or no longer free (renamed files are followed; errors change nothing).
- Matching by Steam app ID or IGDB entry first (one batched query), editions count as their game, then by exact title; when several items match, Game Lobby asks instead of guessing (**Find details on Wikidata** on the game page, with **Use automatic match** to undo). **Customize** shows Commons logos under **Logo** and free covers under **Cover**.
- Requests go strictly one at a time (images too) to the four Wikimedia API hosts only (https, checked redirects, size caps, `maxlag`, Retry-After; a rate limit pauses all Wikimedia requests for 10 minutes), with a descriptive User-Agent; images go through the cover cache (Commons uploads only). Results are cached for 30 days (7 when nothing was found) and are not part of backups.

## [0.8.0] — 2026-11-22

### Store accounts and first-time setup
- New first-time setup inside the main window when the library is empty: welcome, the stores you use, how to use each (sign in, installed files only or skip), Steam sign-in and API key, library folders, optional keys, then **Finish and scan**. Every step can be skipped. Existing libraries get a dismissible **Add store accounts** banner instead.
- New **Settings → Accounts**: per-store status, **Sign in through Steam**, **Sync now**, **Sign out**, **Use** (Account or Installed files only) and **Run setup again**. GOG and Battle.net sign in too (below); Xbox and Epic Games are listed as coming in a later version; EA app, Ubisoft Connect and itch.io stay installed files only. Amazon and Humble account sign-in are not planned.
- **Sign in through Steam** opens Steam's sign-in page in your default web browser (approve with Steam Guard as usual); the password goes only to Steam. Steam returns the browser to a one-time address on this PC (`127.0.0.1`, random port), where Game Lobby checks the OpenID answer (nonce, endpoint, return address, signed fields, freshness, one use) and confirms it with Steam before the SteamID64 is saved in the existing encrypted owned-games setting, so the Steam Web API key is the only thing left to enter. The tab then shows a fixed page saying whether the sign-in was saved, Game Lobby comes to the front and stops listening (slow or idle connections don't hold it up; pressing the button again reopens the same page); cancel or 10 minutes also stop it (not while Steam's answer is being checked). Signing in to another Steam account removes the previous account's not-installed games; a sign-out during the check wins.
- The locked-down embedded sign-in window (InPrivate, host allowlist checked by the app and by WebView2, no popups, downloads, permissions, app links, context menu or browser shortcuts) is used by Battle.net; Steam and GOG sign in in the browser.
- **Installed files only** for Steam asks first, then pauses the owned-games import and removes the not-installed games it added (games with your data stay); saving Steam credentials again resumes it.
- **GOG account** (unofficial: GOG Galaxy's public app id, the way Heroic and Lutris sign in): **Sign in to GOG in your browser** opens GOG's sign-in in the default browser, where every GOG sign-in method works (e-mail, Google, Discord, ...). You paste the address GOG ends on (`embed.gog.com/on_login_success…`) into Game Lobby, which checks it strictly, exchanges the one-time code for GOG's tokens (kept encrypted, renewed on their own) and lists your games with their titles and GOG's playtime (a large library is covered over several syncs; counted like Steam's, with **Added from GOG** entries). **Not you? Sign out** appears next to the signed-in GOG name.
- **Battle.net account** (unofficial; reads the data Battle.net's own account pages use): **Sign in to Battle.net** opens Game Lobby's private sign-in window; when the account overview appears, the session is checked and kept encrypted, and the games on the account are listed, with launch links for well-known Blizzard and Activision titles. Battle.net's sign-in options (Google, Apple, Facebook, Discord, Steam, Nintendo, PlayStation, Xbox) work in that window: only those providers' exact sign-in sites are allowed, only for Battle.net, and the title shows the provider's site; Google may still refuse sign-in inside an app window. The window's diagnostic never receives form data (no request events, no post data or bodies kept). The window writes the kind of each page problem (script error class, blocked or failed request, HTTP error) to the log, as sites and paths only and never the page's messages, to find sign-in problems.
- For both: nothing already in the library is changed, removals wait for complete lists behind the mass-removal guard (an empty list after a full one is never believed), syncs run with scans at most every 6 hours and stop after 5 minutes, and **Sign out** / **Installed files only** remove the not-installed games they added. The sign-in notice names the account when the store reports it (GOG user name, BattleTag). A game that is owned but has nothing to launch says so when you press Play.
- The prototype freeze that protects Game Lobby's own window now runs from its first script instead of Tauri's app-wide setting, which also applied it to store sign-in pages and can break them.

### Security
- Every app command is now in the Tauri app manifest, and only the main window is granted them (`capabilities/default.json`); the backend also refuses commands from any other window, and the `lobby-cover` / `lobby-shot` protocols answer other windows with 403. Sign-in windows can call nothing.
- Store sessions (GOG tokens, Battle.net cookies) are sealed with Windows DPAPI per store; Battle.net cookies are filtered to its own cookie domains, GOG's token is sent only to GOG's API hosts, and both go only to the store's listed hosts over https (redirects checked hop by hop), and never reach the renderer, logs, backups or diagnostics (yes/no only).
- Logs and the diagnostics report also redact OAuth codes, `gamekeys`, every `openid.*` value, `Cookie` / `Set-Cookie` headers and JSON Web Tokens.
- Technical: new commands `accounts_status`, `accounts_sign_in`, `accounts_cancel_sign_in`, `accounts_sign_out`, `accounts_set_mode`, `accounts_sync`, `setup_get`, `setup_save` (enum inputs only); event `accounts:changed` (main window only); settings section id `accounts`. New `settings` row `setup` (not in backups) and `library_connections` rows `account:<store>`; no schema version change.

### Interface
- **Settings → Startup and Behavior** now works: **Launch on boot**, **Minimize to tray** and **Close to tray** (all off by default). Launch on boot writes a per-user Windows startup entry (`HKCU\...\Run`, value `Game Lobby`, the quoted program path plus `--autostart`, never `HKLM`) and starts minimized, in the tray when a tray option is on; it is checked at every start and on every settings change, so a moved program path is corrected and turning the option off removes the entry (the uninstaller removes it too). A tray icon (tooltip "Game Lobby", left-click opens the window, menu **Open Game Lobby** and **Quit**) exists only while Minimize to tray or Close to tray is on. Minimizing hides the window to the tray; the close button hides it and Game Lobby keeps running (playtime tracking continues), with a one-time hint the next time the window is shown. Quit from the tray, the side rail's Quit and update installs exit for real, and a second launch shows the hidden window.
- Technical: new stored settings `launchOnBoot`, `minimizeToTray` and `closeToTray` (booleans; older settings default to off); the `tray-icon` feature of the `tauri` crate; new event `tray:hint`. No new commands or permissions.

## [0.7.0] — 2026-11-19

### Statistics
- New **Statistics** view, opened from the side rail or the library bar (it replaces the **Recently played** view and button; **Play history** is unchanged). It opens in place of the library like Settings (**Back** or **Esc** to leave) with four tabs: **Overview** (all, installed, not installed, hidden and favorite games, total and average play time, total install size), **Completion** (played and not played), **Top playtime** (the 50 most played games with time and share of the total, sortable) and **Library** (games and share per store or custom launcher). Hidden games are left out unless **Include hidden games** is on. The average is over games with play time; games with several routes count once under the store shown on their card; installed games without a measured size are counted separately.
- Steam playtime: the Steam owned-games import now also saves the hours Steam reports (`playtime_forever`) for each owned game, so Statistics include time played outside Game Lobby. Per game the larger of tracked and Steam time counts (never the sum), the Overview says when Steam time is included and a tooltip shows both figures. It is stored apart from Game Lobby's own playtime, which is never changed, refreshed on each import, cleared by **Remove** and left out of backups.
- Steam hours everywhere: for every game with a Steam app id, **Play time** on the game page, the hours on library cards and the **Playtime** sort now use the larger of tracked and Steam time (a game with 165 h on Steam shows 165 h even if Game Lobby tracked 40 h); linked games use the largest figure across their Steam routes. **Last played** (page and sort) is the newer of tracked and Steam's `rtime_last_played`. **Last two weeks** and **First played** stay tracked-only. The library updates right after a Steam import.
- Added from Steam: the game page's Activity list and the full play history show one read-only entry per game, **Added from Steam · 125 h** (Steam's total minus what Game Lobby tracked, dated at the last sync, with a Steam icon and a tooltip with both figures). It is hidden when the difference is zero, is not a session (no edit, delete, share or export; **Sessions** counts real sessions only) and never changes tracked playtime or sessions.
- Technical: new read-only command `stats_store_times`; `tracking_stats` gains an optional `store` and counts Steam's figure in `totalSeconds` and `lastPlayed`; `sessions_page` gains `storeEntries` (first page only); `store_playtime` gains a nullable `lastPlayed` column (added in place when missing, older builds ignore it). Tracked tables (`games`, `play_sessions`) are not written.
- Technical: new read-only command `stats_summary` (one boolean argument, computed in one pass in Rust); new table `store_playtime(source, appId, seconds, updatedAt)` (added table, no schema version change; older builds ignore it).

## [0.6.0] — 2026-11-19

### Interface
- Settings now opens inside the main window instead of a separate window: the gear, **Ctrl+,** and every "open settings" link switch the library to Settings with its own section list; **Back** or **Esc** returns to the library where you were. Changes show in the library immediately.
- New **Settings → API keys** tab: the SteamGridDB key, the IGDB (Twitch) Client ID and Secret, and the Steam Web API key with SteamID64, each with what it unlocks, its status and **Add**, **Change** and **Remove**. **Add keys** opens a sheet from the right with all of them at once and short steps. Finding a cover or searching IGDB without a key offers **Add API key**. The old places show a status line and **Manage in API keys**. Keys stay write-only: the app only learns whether each is set.
- Transitions: a game page grows out of the clicked poster (and shrinks back on close when the poster is still on screen); changing launcher, store or Installed/All fades the old games out and the new ones in; Settings and the keys sheet slide in.
- Micro-interactions: buttons, cards, rail and menu items shrink slightly while pressed and ease back (no bounce). Covers, heroes, logos and previews show a small spinning ring while loading (not at all for cached images), then fade in.
- New **Settings → Appearance → Reduce motion**: Full (always animate), Follow Windows (default), Reduced (short fades only) or Off (no animation at all). When Windows' animation effects are off, Follow Windows reduces motion and Settings says so; choose Full to animate anyway.
- Game page open and close are clearer and smoother: the poster lifts, its cover grows into the hero (cropped, never stretched) while the library dims and recedes, then the title, play bar and content follow one after another; closing shrinks the art back onto the poster. All motion uses clean ease curves, with no springy overshoot.
- Technical: the separate settings window and its page are gone, so the `settings` window label is removed from the capabilities (no permission was added); `settings_open` focuses the main window and sends it a `settings:open` event with the section (now also `api-keys`). New stored setting `motion` (older settings default to following Windows).

## [0.5.1] — 2026-11-16

### Custom launchers
- Fixed: pressing **Play** on a game of a custom launcher that wasn't running opened the launcher twice and the game never started. Game Lobby started the launcher on its own, then on **Continue** started it a second time with the game as an argument, which launchers that aren't single-instance, or don't understand those arguments, can't handle. A launcher set to run games through its program is now started once, with the game, and no longer waits.
- New: each launcher with a program has a start mode, chosen under **When you play one of its games**:
  - **Open it first, then start games directly (for launchers you sign in to)**, the default for new launchers: Play opens the launcher on its own, with no arguments, when it isn't running, shows **Waiting for …** until you continue (once you're signed in), then starts the game itself from its own file, exactly like a local game or ROM: the `.exe` in its folder, a plain or confirmed shortcut, or a ROM with its emulator (a ROM no emulator fits names the file). When the launcher is already running, the game starts right away. The launcher's arguments aren't used, identifiers aren't available, a game added as a folder can't start this way, and launch options are the game's own `.exe` options.
  - **Start games through it (it takes the game as an argument)**: what launchers did before. Launchers you already have keep this mode.
  - Changing the mode shows a Windows confirmation saying what will run, and linking a game to a launcher one click at a time is only possible for the mode you confirmed. The link dialog and the waiting dialog describe the launcher's mode.
- Launchers that are opened first:
  - Linking one to a game of another launcher always shows its Windows dialog, which says the game will start from that launcher's file directly, outside that launcher; confirming it doesn't count as confirming the launcher for later links. The launcher's own games aren't affected.
  - The link dialog says a ROM starts with its emulator, and names the emulator when one is set up.
  - The save dialog also lists the arguments kept for **Start games through it**, marked as not used now, so everything stored is shown when you confirm it.
  - A ROM with launch options left from **Start games through it** is refused with a message saying to remove them, instead of starting without them. An internet shortcut (`.url`), read again at every Play, must open a store's plain game link (like `steam://rungameid/400`). A game's launch options are kept when its file is written with a different case or `/` instead of `\`.
- The user guide's launcher argument examples no longer read like options every launcher supports: check your launcher's own documentation for its command line.
  - Note: the start mode is a new `startMode` column of `custom_launchers` and of `launcher_confirmed` (no schema version change; launchers and confirmations stored before count as **Start games through it**). Backups include the start mode only for launchers that are opened first. Older versions of Game Lobby ignore the column, so they run the games of a launcher that is opened first through its program with its arguments, and refuse to import a backup that contains such a launcher.

## [0.5.0] — 2026-11-16

### Library
- Optional: Steam games you own but haven't installed. Add your own free Steam Web API key and SteamID64 under **Settings → Libraries → Steam** and they show under All, marked not installed. Without a key Steam stays installed-games only. Installed state from the local scan wins, nothing you changed is overwritten, Steam is asked at most every 30 minutes, and a failed check (offline, private profile, rejected key) keeps the previous list and explains why. The key and SteamID are encrypted by Windows and left out of backups, logs and diagnostics; **Remove** clears them and the games they added.

### Linked games and launch routes
- Launch routes can have their own name (up to 60 characters), shown after the store or launcher under **Play from**, in the game page's **Stores** list and on the **Play** button, so two routes of one store read apart: **Xbox · Java Edition** and **Xbox · Bedrock Edition**. Names are display only (they never change what runs) and rescans keep them.
- **Link other games…** links two or more entries, including entries from the same store, after a review step: it lists what is combined and lets you choose the kept entry, title (or your own), cover, page art, notes and score, IGDB details and favourite, and shows the resulting routes with suggested names (from known Xbox packages such as Minecraft's, from the entries' own titles, or from `.exe` names). Every route keeps its own store, target, install state and playtime; sessions, screenshots and memories move over, playtime is added up, and details you didn't pick are kept for unlinking instead of deleted.
- Unlink a route from the game page: a route that came from a linked entry brings that entry back with its own title, cover, favourite, notes, page art, IGDB match, screenshots, memories, the sessions it brought and its playtime. Sessions played after linking stay with the linked game (sessions are recorded per game, not per route). A route that was never linked becomes a new game of its own. Unlinked games aren't suggested as duplicates again. Entries can be unlinked in any order and each gets its own details back, an entry linked into a game that was then linked into another comes back too, and an entry a scan or backup adds back as a game gets its own details back.
- Unlinking never takes a route the kept game already had: when a linked entry had a route the game already had, the route stays and the entry comes back with a copy. Unlinking is refused while the game is running. Launch options are also refused for shells, script hosts, interpreters and programs in the Windows folder, and for proxy, host-rule, certificate and `--require` options, and paths hidden behind `;` or `,` in a value are checked.
- Launch options per route for games Game Lobby starts from their own `.exe`: checked like emulator and launcher arguments (no shell, no code-loading or debugging options, files only inside the game's folder), at most 24 options of 200 characters (1,000 in all), shown in a Windows confirmation with the exact program and arguments before they are saved, and checked again at every launch. They only run on the `.exe` they were confirmed for: options from a backup or an older version, or on a route whose `.exe` changed, show **Needs confirmation** and don't run until confirmed again. Moving the `.exe` in library health drops them, and merged routes keep them only for the same `.exe`. Store, Xbox and emulator routes, and launchers without a program, say where to set options instead.
- Library health and scan duplicates only suggest linking; **Link…** opens the review. Launcher games folders no longer add a found game to an existing game just because the titles match: it is added on its own and offered under Review to link.
  - Note: linked entries are recorded in a new `game_links` table and confirmed launch options in `launch_args_confirmed` (no schema version change; confirmations are never part of a backup). Backups include route names, linked entries and the notes, controller details and page art kept for them; a restore never replaces a live link and skips linked entries that don't fit the library. Older versions of Game Lobby show linked games and their routes, but drop route names when they next save a game, can't unlink, start local games without their launch options, and refuse to import a backup that contains route names or linked games.

### Fixes
- Choosing a match with **Find details on IGDB** also renames the game to the IGDB name. Automatic matching never renames, and later scans keep the new name.
- Game page heroes follow the art's own shape, so much less is cut off, and Steam games use Steam's double-size hero when it has one, so the hero is sharper.
- Store games whose install folder has nothing to start (for example only DLL files) no longer show as installed. Folders on a drive that isn't connected are left as they are.
- Clearer installer wording when an older version is installed: the screen says your library is kept, the choices read "Uninstall the old version first (your library is kept)" and "Install over the old version", and the uninstaller's box now reads "Also delete my library and settings (permanent)". In-app updates skip these screens and never delete data.

### Custom launchers
- **Link to launcher**: link any game to a custom launcher in one click, from the game page's **⋯** menu, the game page's **Launchers** block, or a library card's right-click menu. The list shows each launcher with its icon and colour, greys out the ones that can't take the game (with the reason), and shows **Linked** with **Unlink** for the ones it is linked to. Game Lobby picks what the launcher gets from the game itself (its first way to start first; a file, then a folder, then a store id) and says **Linked to … Play now starts it through …** with **Undo**; **Choose which file…** appears only when the game offers several. No Windows dialog is shown when you already confirmed that launcher's program, arguments, working folder and target kinds on this PC when saving it; a launcher saved by an older version, restored from a backup or changed without its dialog asks once, and then links in one click. Both the launcher's save dialog and that link dialog say right after the program, where a long argument list can't push it off screen, that confirming lets any game in your library be linked later without asking, and name every kind of target the launcher takes (file, folder, store id). A link dialog too long to read whole still links the game but leaves the launcher unconfirmed, so the next link asks again. Launch options are added afterwards under **Play from** and are always confirmed. A store link can't be given a store id the game doesn't already have, so linking can only pass a launcher an id the game really has.
  - Note: confirmed launcher commands are recorded in a new `launcher_confirmed` table (no schema version change; never part of a backup, and a restored launcher is confirmed again on its first link). The game page's **Add to a launcher…** picker and its launch options box are replaced by **Link to launcher…**.
- Add any game already in your library to any custom launcher from its game page (**Launchers → Add to a launcher…**). The game shows under that launcher, and Play runs it through the launcher's program with the game's own file, install folder or store id (whichever the launcher takes), after a Windows confirmation showing exactly what will run. The game's original way to start stays under "Play from", the Play button names the launcher, and removing it from the launcher takes away only what was added. Assignments survive rescans and are included in backups. When none of the game's targets fit the launcher, the page says why instead of adding a route that can't work.
- Playing through a custom launcher whose program isn't running starts the launcher on its own first and shows "Waiting for …" until you press Continue (it shows when the launcher is running). The waiting launch can be continued once, within five minutes. Stores and emulators start as before.
  - Note: older versions of Game Lobby show a game added this way as a normal game of that launcher (without the remove option), and refuse to import a backup that contains one, so avoid going back to an older version after using it.
- Launch options for games played through a custom launcher with a program: extra arguments for one game, added after the launcher's own arguments and the game's target. They follow the launcher-argument rules (no shell, no code-loading or debugging options, files only inside the launcher's folder, no `{` or `}`), at most 24 options of 200 characters (1,000 in all), and a Windows dialog shows the program, the whole numbered command line (saying which arguments are the game's options) and the working folder before they are saved. They are bound to exactly that command line: changing the launcher's program, arguments or working folder, or the game's target, shows **Needs confirmation** and Play refuses until you confirm again. A launcher that isn't running yet is still started on its own without arguments, and **Continue** checks the options again. Launchers without a program don't take options.
- Easier launch options: the game page shows the chosen route's options under **Play from** (**Options: -windowed -nosplash**) with **Edit**, a **Launch options** button when it has none, and **Needs confirmation** with a one-click **Confirm…**. The editor checks the text as you type, shows why it would be refused or what will run, has an example and links to the user guide. **Add to a launcher…** has an optional **Launch options** box, confirmed in the same Windows dialog as the new route.
  - Note: launch options on launcher routes are stored in the route's existing launch options field, which backups already include; confirmations are kept in `launch_args_confirmed` as before (never in a backup), so restored options need confirming. Older versions of Game Lobby keep these options but start launcher games without them.

## [0.4.0] — 2026-11-15

The first public release. Version 1.0.0 follows once the release pipeline and hands-on test pass are done.

### Library
- Detects installed games from Steam, Epic Games, GOG, Xbox / Microsoft Store, Ubisoft Connect, EA app, Battle.net, itch.io and Amazon Games, grouped by library.
- Scans your own game folders and emulator / ROM folders, including hidden and system folders and a games folder that contains the emulators folder.
- Emulator profiles with ROM routes; duplicate emulator entries show the ROM file name.
- Custom games from folders, shortcuts and programs.
- Custom launchers: your own launcher with its name, icon, colour, program and arguments, its own side-rail entry and library filter. Changes to its program or arguments are confirmed in a Windows dialog.
- Custom launcher games folders: scan an app folder for PC games, shortcuts, emulators and ROMs in one go. Emulators are registered without duplicates, ROMs are matched to them (uncertain matches go to Review), games already in the library get an extra "Play from" route named after the launcher, and rescans never touch your titles, covers, favourites, notes or playtime.
- Custom launchers can allow several target kinds (file, folder, identifier), and the program is optional: without one, games run directly with the launcher as their label.
  - Note: older versions of Game Lobby treat a launcher's games folders as plain game folders (without the launcher's label or routes), so avoid going back to one after adding them. Launcher games folders, like other library folders, aren't included in backups: add them again after restoring one.
- Storage view: install sizes per game, a total, and "Uninstall…" that hands off to the game's own launcher.
- Recently added shelf for newly discovered games.
- Library health: finds missing or moved files and duplicate games or launch routes, and helps repair them.

### Game page
- Artwork from SteamGridDB (covers, heroes and logos, 50 per page with "Load more"), including animated art.
- Game details from IGDB: description, genres, developer, publisher, ratings, screenshots and time to beat, with a guided Twitch setup.
- Screenshot wall with your own screenshots and Steam screenshot import.
- Your score, notes, memories, and controller details (support level from Steam, preferred controller, input notes).

### Play tracking
- Playtime for games started from Game Lobby or detected while it runs.
- Full play history with exact start and end times, editing and deleting sessions, crash and shutdown recovery, a journal per session, and share or export as text or Markdown.

### App
- Game Lobby minimizes when a game starts (can be turned off).
- Only one copy runs at a time; opening it again brings up the running window.
- Log file and "Copy diagnostics" for bug reports, with keys and personal paths left out.
- Signed automatic updates.
- New GL app icon.

### Safety
- Game Lobby's interface can never choose which program, link or arguments the app runs: programs and folders come only from Windows file pickers, store links must match one known shape per store, and emulator arguments are checked.
- API keys are stored encrypted with Windows DPAPI and never logged.
- The library database is checked at every start and repaired automatically if it is damaged; backups use SQLite's own backup method.
