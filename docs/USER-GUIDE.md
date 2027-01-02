# GameLobbies user guide

Detailed reference for GameLobbies's features. For an overview, installation and setup, see the [README](../README.md).

## Contents

- [First-time setup](#first-time-setup)
- [Store libraries](#store-libraries)
- [Emulators and ROM library](#emulators-and-rom-library)
- [Custom launchers](#custom-launchers)
- [Collections](#collections)
- [Linked games, versions and launch options](#linked-games-versions-and-launch-options)
- [Launch options](#launch-options)
- [Play session history](#play-session-history)
- [Backloggd logging](#backloggd-logging)
- [Steam achievements](#steam-achievements)
- [RetroAchievements](#retroachievements)
- [Memories timeline](#memories-timeline)
- [Save backups](#save-backups)
- [Statistics](#statistics)
- [Themes](#themes)
- [Local data](#local-data)

## First-time setup

When GameLobbies starts with an empty library (no games and no library folders), it opens a short setup in the main window. Every step has **Skip this step**, and **Skip setup** at the top leaves it at once; everything can be changed later.

1. **Welcome**: what GameLobbies does without any account.
2. **Your stores**: pick the stores you use.
3. **How to use each store**: for Steam, GOG and Battle.net, **Sign in**, **Installed files only** or **Skip**. PlayStation: **Sign in** or **Skip** (it has no installed files on a PC). Xbox, Epic Games, EA app, Ubisoft Connect and itch.io are installed files only. Amazon Games, Rockstar, Riot and the other stores, and emulators, need no setup.
4. **Sign in** (only when you chose to sign in somewhere): one card per store. Steam: sign in through Steam, then add a free Steam Web API key in the same form as under **Settings → API keys** (see [Steam games you own](#steam-games-you-own-but-havent-installed)). GOG: see [Signing in to GOG](#signing-in-to-gog). Battle.net: see [Signing in to Battle.net](#signing-in-to-battlenet). PlayStation: see [Signing in to PlayStation](#signing-in-to-playstation).
5. **Library folders**: add folders with PC games, ROMs or emulators.
6. **Optional keys**: SteamGridDB and IGDB, as in [API keys](#api-keys).
7. **All set**: **Finish and scan** scans your stores and folders.

A library that already has games shows an **Add store accounts** banner above the games instead; **Set up** opens the same setup and **×** hides the banner for good. **Settings → Accounts → Run setup again** opens it any time.

### Accounts

**Settings → Accounts** lists the store accounts. Steam shows whether you are signed in, the last sync, and **Sign in through Steam**, **Sync now**, **Sign out** and **Use**: **Account** (owned games and Steam playtime) or **Installed files only** (asks first; keeps the sign-in, removes the not-installed games it added and stops asking Steam until you choose Account again). Signing in to a different Steam account than before removes the previous account's not-installed games first. **Sign out** forgets the SteamID and the Steam Web API key and removes the not-installed games they added; games you favourited, played, rated or customized stay. GOG, Battle.net and PlayStation work the same way with **Sign in to …** (below; for PlayStation, **Use** is **Account** or **Off**); if a saved sign-in stops working, the row says **Sign in again**. Xbox and Epic Games have no sign-in here and show **Installed only**: the games installed on this PC are found.

### Signing in through Steam

**Sign in through Steam** opens Steam's sign-in page (steamcommunity.com) in your default web browser. Sign in there as usual and approve with Steam Guard if you use it. When Steam confirms, the browser tab says *Signed in to Steam. You can close this tab and return to GameLobbies.*, GameLobbies comes to the front and Settings shows **Signed in**. GameLobbies then knows your SteamID64, so you don't have to look it up; add a free Steam Web API key to list the games you own. While it waits, GameLobbies shows **Continue in your browser…** with **Cancel sign-in**; pressing **Sign in through Steam** again opens the same Steam page again. If the sign-in was cancelled or you signed out while Steam was being asked, the tab says *Return to GameLobbies* and nothing is saved.

- You sign in on Steam's own site in your own browser, so the password and the Steam Guard approval go only to Steam: GameLobbies never sees, reads or stores them. All GameLobbies keeps is the SteamID64 that Steam confirms, encrypted for your Windows user like the API keys. If you are already signed in to Steam in that browser, Steam may only ask you to confirm.
- Steam sends the browser back to GameLobbies on this PC only (`127.0.0.1` with a random port that is open just for this sign-in). GameLobbies checks Steam's answer (it must come from Steam, for this sign-in, recently, and only once) and asks Steam to confirm it, then stops listening. The browser's history keeps that one-time address; it can't be used again.
- Only one sign-in runs at a time. **Cancel sign-in** stops it; after 10 minutes it stops by itself. If the tab says the link is not for the sign-in GameLobbies is waiting for, start the sign-in again from GameLobbies.

### Signing in to GOG

**Sign in to GOG in your browser** opens GOG's own sign-in page in your default web browser. Sign in any way GOG offers: e-mail and password, Google, Discord, and the others. GOG then shows a page saying you are signed in; its address starts with `https://embed.gog.com/on_login_success`. Copy that whole address from the browser's address bar, paste it into the field GameLobbies shows (Settings → Accounts, or the setup) and choose **Continue**. GameLobbies checks it with GOG, says **Signed in to GOG as …** and lists your games. If that is not your GOG account, choose **Not you? Sign out** next to it.

- Each address works once and only for a few minutes. If GameLobbies says GOG did not accept it, choose **Open GOG's page again**, sign in, and paste the new address. **Cancel sign-in** stops; after 10 minutes the sign-in stops by itself.
- **Unofficial**: GOG has no sign-in for other apps, so GameLobbies signs in as GOG Galaxy does, with Galaxy's public app id (the same way open-source launchers such as Heroic and Lutris do). GOG has not approved this and could stop it at any time; **Installed files only** keeps everything found on this PC.
- **What is read**: the games you own and their titles, and GOG's playtime per game (a large library is covered over several syncs, the games checked longest ago first), counted like Steam's: the larger of GOG's and GameLobbies's own time, with the difference shown as **Added from GOG** in the activity. Play opens the game in GOG Galaxy.
- **Your sign-in**: your password goes only to GOG. GameLobbies keeps GOG's sign-in tokens, encrypted for your Windows user (never in backups, logs or **Copy diagnostics**, which only says whether you are signed in), and renews them on its own. **Sign out** deletes them and removes the not-installed games they added.

### Signing in to Battle.net

**Sign in to Battle.net** opens a small GameLobbies window titled *Sign in to Battle.net – <site>* with Battle.net's own sign-in page. Sign in as usual, with Battle.net's two-step check if you use it. When the account overview appears, GameLobbies checks the session with Battle.net, closes the window, says **Signed in** and lists your games. Battle.net's other sign-in options work too: Google, Apple, Facebook, Discord, Steam, Nintendo, PlayStation and Xbox (Microsoft account). The window then shows that provider's own sign-in page, and its title shows the provider's site (for example *accounts.google.com*), so you can see whose page you are typing into. Only those exact sign-in sites are allowed, and only in the Battle.net window. GameLobbies keeps nothing from the provider: the sign-in counts only once Battle.net's account overview appears. **Google may refuse** with "This browser or app may not be secure", because Google blocks sign-in in windows inside apps; use another option or your Battle.net e-mail and password then.

- **What is read**, from Rust, never from the page: the games on your account and its classic games. Well-known Blizzard and Activision games get a Battle.net launch link; others are listed as owned without one (Play explains why).
- **Unofficial**: Battle.net has no public interface for this; GameLobbies reads the data Battle.net's own account pages use, with your session, so it can stop working or ask you to sign in again at any time.
- **Your sign-in**: the window is private (InPrivate) and keeps nothing after it closes. GameLobbies keeps only Battle.net's session cookies, encrypted for your Windows user. **Sign out** deletes them and removes the not-installed games it added.
- **If the sign-in doesn't finish** (the page doesn't show its sign-in form, or stays on a page after you signed in): close the window; after 10 minutes the sign-in stops by itself. GameLobbies's log lists the pages the window showed and the kind of each problem the page ran into (for example a script error such as TypeError, a blocked request or an HTTP error), as sites and paths only: never the page's messages or anything you typed. That helps find the cause. Choose **Installed files only** for Battle.net meanwhile.

### Signing in to PlayStation

**Sign in to PlayStation** opens a small GameLobbies window titled *Sign in to PlayStation – <site>* with Sony's own sign-in page (my.account.sony.com). Sign in as usual, with Sony's two-step check if you use it. When playstation.com appears, GameLobbies checks the session with PlayStation, closes the window, says **Signed in to PlayStation** and lists your games.

- **What is read**, from Rust, never from the page: the PS4 and PS5 games you bought (the **Purchased** list of your PlayStation game library) and the games you played recently. PS Plus monthly games, pre-orders and expired items are left out, unless you played them. The PS4 and PS5 versions of one game become one entry. PS3, PS Vita and PS Plus streaming games are not listed.
- **Console games**: they can't run on a PC, so they are listed as not installed and **Play** says *… is a PlayStation console game, so it can't be started on this PC*. GameLobbies never starts anything for them. When you also have the game on PC (for example on Steam), GameLobbies asks whether to [merge the two](#linked-games-versions-and-launch-options).
- **Unofficial**: Sony has no public interface for this; GameLobbies reads the data PlayStation's own library website uses, with your web session, so it can stop working or ask you to sign in again at any time. It does not use the PlayStation app's sign-in.
- **Requests and risk**: Sony doesn't publish a limit for this, and its terms don't allow unauthorized software, so there is a small risk you take with your account. GameLobbies keeps it low: a sync is one request for every 100 games you bought plus one for the games you played, and never more than 100 requests in 15 minutes. PlayStation syncs only by hand: once right after you sign in or choose **Account** again, and then only when you press **Sync now**. Library scans never ask PlayStation; the account row says so and shows when it last synced. It only reads your lists; it never changes anything, sends messages or looks at other players.
- **Your sign-in**: the window is private (InPrivate) and keeps nothing after it closes. GameLobbies keeps only the playstation.com session cookies, encrypted for your Windows user, and never your Sony account cookie. When the session expires, the row says **Sign in again**. **Sign out** deletes the cookies and removes the games it added; games you favourited, rated or customized stay. To switch to another PlayStation account, sign out first.
- **If the sign-in doesn't finish**: close the window; after 10 minutes the sign-in stops by itself. The log lists the pages the window showed, as sites and paths only.

### What the GOG, Battle.net and PlayStation accounts add

Games you already have (installed games found on this PC, or a game of the same store with the same title) are left exactly as they are; new ones are added as not installed. Games that leave your account later are removed again unless you played, rated or customized them. PlayStation is the exception: its games are only ever added, because Sony's list of played games can be cut short, and they go when you sign out or choose **Off**. For the other stores, a sudden much shorter list is held back until a second sync agrees, and an empty list after a full one is never believed. GOG and Battle.net are synced with library scans at most every 6 hours (30 minutes after an error, up to an hour when the store asks to slow down), and at once with **Sync now**. PlayStation syncs only with **Sync now** (see above).

### Removing and blocking store games

When you remove a game that came from a store or an account, GameLobbies asks **Remove**, **Remove and block** or **Cancel**. A removed store game comes back at the next sync or scan (a PlayStation game with **Sync now**, because scans don't contact PlayStation). **Remove and block** keeps it away: no account sync, Steam import or store scan adds it again. This is meant for entries such as the YouTube or music apps in a PlayStation library. Games from your own folders and launchers, and links added by hand, offer only **Remove**; folders have their own **Ignored** list.

- A blocked game is remembered by its store and the store's own id, so the same game in another store is still added. PlayStation and Battle.net can list one game under different ids, so there GameLobbies also recognizes it by its name. For a linked game, each of its store entries is blocked.
- **Settings → Accounts → Blocked games** lists each blocked game with its store and the date. **Allow again** removes it from the list; it comes back at the next sync or scan, and a PlayStation game with **Sync now**.
- The list is part of library backups. After you restore a backup, a game that is in the library is no longer blocked, so the list never shows a game you have.

## Store libraries

The Windows scanners support these sources:

| Store | Current import method |
| --- | --- |
| Steam | Auto-detected installed games from `appmanifest_*.acf` files; optionally owned games that aren't installed, from the Steam Web API (see below) |
| Epic Games | Auto-detected installed games from the Epic Games Launcher `.item` manifests |
| GOG | Owned titles from the local GOG Galaxy database, with installed state when available |
| EA app, Battle.net, Ubisoft Connect, Amazon Games | Best-effort installed-game discovery from Windows registry and uninstall records |
| itch.io | Installed games found in the local itch app folders |
| Rockstar Games, Wargaming | Installed games from Windows uninstall records |
| Riot Games | Installed games from the Riot Client's records |
| HoYoPlay, Legacy Games, Big Fish Games | Installed games from the Windows registry |
| Humble App, IndieGala, Game Jolt | Installed games from each app's own list |
| Meta Quest | Installed PC VR games from the Meta Horizon Link (Oculus) libraries |
| Google Play Games | Installed Android games, from the Start menu shortcuts Google Play Games on PC makes. A game whose shortcut you delete there counts as not installed. They start through Google Play Games, which runs every game in the same program, so their playtime is not tracked |
| Xbox / Microsoft Store | Best-effort installed game-package scan; package-name matching can miss games |

Riot Games, HoYoPlay and Wargaming games start through their own launcher, and playtime counts from the game's folder, not the launcher. If a store's games are on a drive that isn't connected, that store's scan reports it and its entries stay as they are.

All stores are detected automatically; no store accounts or keys are needed. **Settings → Libraries** shows which stores and launchers were found on this PC, lets you turn each one off, and sets the scan interval. In the library, **Sort → Library** orders games by store, then title.

**Your own order.** Drag a game in the library to move it; **Esc** while dragging puts it back. With the keyboard, select a game with the arrow keys and press **Ctrl** with an arrow key. The first move starts from the order on screen and switches **Sort** to **Custom**. The other sorts never change your order: pick **Custom** again to return to it. All lists (stores, launchers, Favorites) share one order, and newly added games go to the end. Games can't be moved while searching. The order is kept on this PC and isn't part of backups.

### API keys

Every optional key lives in **Settings → API keys**: the SteamGridDB key (cover art, heroes, logos), the IGDB Client ID and Client Secret from a free Twitch application (game details), the Steam Web API key with your SteamID64 (owned games), and your RetroAchievements username with its Web API key (achievements for ROM games, see [RetroAchievements](#retroachievements)). Each row shows what it unlocks and whether it is **Set**, **Incomplete** or **Not set**, with the last error if a test or import failed, and has **Add** or **Change** and **Remove**. **Add keys** opens a sheet that slides in from the right and shows all four at once, with links to where to get each and the steps; **Esc** or a click outside closes it. Places that need a missing key (finding a cover, searching IGDB) offer **Add API key**, which opens the same sheet. Keys are encrypted for your Windows user and never shown again after saving.

### Game details from Wikipedia and Wikidata (no key)

GameLobbies has a built-in source of game details that needs no key or account: **Wikidata**, **Wikipedia** and **Wikimedia Commons**. It is on by default; turn it off with **Use Wikipedia & Wikidata (no key needed)** under **Settings → Playtime and stats** (or the same switch at the top of **Settings → API keys**). When it is off, nothing is requested from those sites and their details, logos and covers are hidden (a cover you already chose keeps its credit).

- **What it fetches**: from Wikidata, the release date, platforms, developer, publisher and genres (CC0, credited as *Facts from Wikidata*). From English Wikipedia, the first paragraph of the game's article, shown only when IGDB has no description, with *From Wikipedia*, a link to the article and its licence (CC BY-SA 4.0). From Wikimedia Commons, free logos, and a cover where a free one exists, each credited with its author and licence and a link to its file page.
- **Only free images**: GameLobbies uses an image only when Wikimedia Commons hosts it under public domain, CC0, CC BY or CC BY-SA. Fair-use and other non-free images (most box art on Wikipedia) are never used, and nor are NonCommercial, NoDerivatives, GFDL-only or unclear licences. Many logos are trademarks; the credit notes it.
- **Only what is missing**: IGDB's details come first when you use IGDB; Wikidata fills only what IGDB has not got. Your own title, genre, cover and logo are never changed. A Wikimedia logo is used only when Steam and SteamGridDB have none (or theirs fail to load). Wikimedia covers are never set on their own; they are offered under **Customize → Cover** for you to choose. A Wikimedia image is only ever shown with its credit; one restored from a backup appears once Commons has confirmed it again (checked in the background), and one you chose is removed only when Commons says the file is gone or no longer free (the automatic art or default cover comes back).
- **Choosing yourself**: on the game page, **⋯ → Find details on Wikidata** (or **Find on Wikidata** in the About section) lists matching Wikidata items; your choice is kept for that game, and **Use automatic match** forgets it. When you link two games, the kept game's choice stays; the other entry's is dropped. When several items share the game's title (for example *Doom* 1993 and 2016), GameLobbies does not guess: the About section says so and offers the choice. **Customize** shows the free Commons logos under **Logo**, and free covers under **Cover** when any were found (small ones are marked *Low resolution*); choosing one replaces the current logo or cover.
- **How**: games are matched by their Steam app ID (or IGDB entry) first, then by exact title. Lookups run in the background one request at a time, when you open a game page and after scans (if Wikimedia asks GameLobbies to slow down, it pauses for 10 minutes), and are cached for 30 days (7 days when nothing was found). Requests go only to www.wikidata.org, query.wikidata.org, en.wikipedia.org, commons.wikimedia.org and, for images, upload.wikimedia.org. Nothing from these sites is included in the installer.

### Motion

Screens and game pages animate subtly: a game page grows out of the poster you clicked, the library fades when you switch launcher or filter, and buttons respond to a press. **Settings → Appearance → Reduce motion** sets this: **Full** always animates, **Follow Windows** (the default) uses Windows' animation setting, **Reduced** keeps only short fades, and **Off** turns every animation off. If Windows' *Animation effects* are off, Follow Windows reduces motion and Settings shows a note saying so; choose **Full** to see every animation anyway.

### Grid density

**Settings → Appearance → Grid density** sets how much room the library has between posters and under their titles. **Default** follows your theme's spacing, **Comfortable** is looser and **Compact** is tighter, so more games fit on screen. It works together with **Poster width** and with the spacing a theme sets.

### Controller

**Settings → Appearance → Controller** is the first stage of the console view: for now controllers only work in its **Test your controller** area, and the rest of GameLobbies does not respond to them.

- **Button icons** choose which buttons are drawn: **Automatic** follows the controller you use (Xbox, PlayStation or Nintendo, and Xbox when GameLobbies cannot tell), or pick one by hand. Many other brands report themselves as Xbox.
- **Swap select and back** reverses the two buttons. On a Nintendo controller **A** (right) selects and **B** (bottom) goes back, as on a Switch; on Xbox and PlayStation it is the other way round. The setting swaps whichever order the controller has.
- **Test your controller** lists each connected controller with its name, layout and whether it is supported, lights up the action and its button as you press, shows the left stick and keeps the last few actions. If nothing shows, press a button on the controller. Controllers without the standard layout (mostly older ones) are listed as not supported.
- The D-pad and the left stick move; holding a direction repeats, faster the longer you hold. View and Menu together ("open console view") never also count as Options. After you start, switch back to the window or return from a game, every button must be let go first.
- **Try full screen** makes the window fill the screen. **Esc**, the same button (now **Leave full screen**) or the controller's Back brings it back to its earlier size (or maximized) on the same screen. GameLobbies stops reading the controller while its window is not in front.
- The Xbox or PS button can't be used, because Windows and Steam keep it. Steam's desktop controller layout can turn presses into keyboard input as well, so an action may happen twice.

### Startup and behavior

**Settings → Startup and behavior** has three options, all off by default.

- **Launch on boot** starts GameLobbies when you sign in to Windows, minimized: in the tray if **Minimize to tray** or **Close to tray** is on, otherwise as a minimized taskbar button. It adds a per-user entry (`Run`, for your Windows user only, no administrator rights); turning the option off, or uninstalling GameLobbies, removes it. GameLobbies checks the entry each time it starts and when you change settings, so it keeps working after an update moves the program.
- **Minimize to tray** hides the window to the notification area (the icon next to the clock, possibly under the **^** arrow) when you minimize it, instead of leaving a taskbar button.
- **Close to tray** makes the window's close button hide GameLobbies instead of exiting. It keeps running, so playtime tracking and scheduled scans continue. The first time this happens, the next time you open the window it tells you GameLobbies is still in the tray.

The tray icon appears only while one of the two tray options is on. Click it to open GameLobbies; right-click it for **Open GameLobbies** and **Quit**. **Quit** (and Quit at the bottom of the side menu) exits for real, and so does installing an update. Starting GameLobbies a second time brings the hidden window back. If **Minimize when a game starts** is on together with **Minimize to tray**, pressing Play sends GameLobbies to the tray.
### Steam games you own but haven't installed

Steam is installed-games only unless you set this up. The easiest way is **Settings → Accounts → Sign in through Steam** (see [Signing in through Steam](#signing-in-through-steam)), which fills in your SteamID64; then add the API key below. To enter both yourself instead, open **Settings → API keys** (also reachable from the Steam row in **Settings → Libraries**), choose **Add keys** and fill in the **Steam Web API key and SteamID64** card:

1. Get a free Steam Web API key at [steamcommunity.com/dev/apikey](https://steamcommunity.com/dev/apikey) (any domain name, such as `localhost`, works).
2. Find your SteamID64: it is the 17-digit number starting with `7656119`, shown as "Steam ID" on your [Steam account page](https://store.steampowered.com/account/).
3. Set **Game details** to **Public** in your Steam profile's privacy settings; otherwise Steam returns no games.
4. Paste both and choose **Save**. GameLobbies asks Steam at once and shows the result on the status line.

Owned games that aren't installed are added as Steam games marked not installed; they show under **All** when **Show only installed games** is off, and **Play** asks Steam to install them. What the installed-games scan finds always wins, there are no duplicates, and your titles, covers, favourites, notes and tracked playtime are never changed. Steam's own playtime (`playtime_forever`) is saved separately, only for the [Statistics](#statistics) view; it is never added to the playtime GameLobbies tracks. Library scans ask Steam at most every 30 minutes (10 minutes after a failure). If Steam can't be reached, the profile is private or the key is rejected, the games from the last successful check stay and the status line says why; after "Key rejected", save a new key. Games that leave your Steam account later are removed again unless you favourited, played, rated or customized them.

The key and SteamID are encrypted for your Windows user, are never shown again, and are left out of backups, logs and **Copy diagnostics**. **Remove** clears both and removes the not-installed games the import added (again, games you put something into stay).

Scanning combines routes when their stable source and external app identity match. Games with the same title remain separate unless a source provides a shared identity; use **Link other games…** on a game's page to combine them yourself after a review (see [Linked games](#linked-games-versions-and-launch-options)). This avoids merging unrelated games such as different releases with identical names. On a game's page, **Play from** chooses the store or launcher to start it with. Installed discovery for the other listed stores is local-only; those integrations do not retrieve complete online account catalogs.

Windows playtime tracking looks for a running process inside the selected game's install folder while GameLobbies is open. It records elapsed time and last-played time locally. A game that sits directly in a shared folder, such as `D:\Games\game.exe`, is recognised by that exact program. Other routes without a usable install folder can still update last-played when launched, but cannot be process-tracked.

**Games that aren't in your library.** When a program looks like a game and isn't in your library, GameLobbies asks whether you want to add it. It asks after about a minute when the program clearly uses a game engine or sits in a store's games folder, and after three minutes when the only sign is that it fills the screen. The question stays if you quit the game first.
- **Add to library** shows the program in a Windows dialog, then adds it. The time you already played counts too.
- **Scan libraries** appears instead for games installed by a store, so the store's own entry is added.
- **Not a game** never asks about that program again. Undo it under **Settings → Playtime and stats** with **Ask again**.
- The **X** asks again the next time you start the program, and forgets the time noticed so far.

Unanswered questions, and the time noticed for them, are forgotten when GameLobbies closes. Games that run through a shared program, such as Java, are not noticed; add those yourself. Turn the questions off with **Ask about games that aren't in your library**; they also need **Track playtime** and **Detect games launched outside GameLobbies**.

Emulators are configured as profiles and can be found automatically in emulator folders. See [Emulators and ROM library](#emulators-and-rom-library).

## Emulators and ROM library

Add library folders in **Settings → Library folders**: one or more **Game folders** and **Emulator folders**, chosen with **Browse** (folders and programs are never typed in). Each folder can be enabled or disabled, rescanned, or removed. **Scan all** scans every folder, and the library **Scan** also runs a folder scan.

**Game folders** hold one subfolder per system, named for it, such as `PS3`, `Sony 3`, `PlayStation 3`, `Switch`, `PS1`, `Wii`, `GameCube`, `NES`, or `PC`. Names are matched loosely. GameLobbies supports 24 systems: PS1, PS2, PS3, PS4, PSP, PS Vita, GameCube, Wii, Wii U, Switch, 3DS, DS, GBA, GB/GBC, N64, SNES, NES, Genesis/Mega Drive, Dreamcast, Saturn, Xbox, Xbox 360, Arcade, and PC.

- Multi-file games count once. `.m3u`, `.cue`, `.gdi`, `.ccd`, and `.mds` files claim the files they list, but only files in the same folder or below it.
- Some games are folders rather than single files: PS3 (`PS3_GAME/USRDIR/EBOOT.BIN`, with the title read from `PARAM.SFO`), PS4 (`eboot.bin` with `sce_sys`), Wii U (`code/*.rpx`), and Xbox 360 (`default.xex`). Switch updates and DLC are skipped.
- Under **PC**, each subfolder is one game. The main `.exe` is chosen automatically, or the game goes to **Review** when the choice is unclear.
- Internet shortcuts (`.url`) are accepted only for supported store links, such as `steam:` and Epic links. A `.lnk` that points to a plain `.exe` is stored as that `.exe`. Any other `.lnk`, such as one with arguments or a non-`.exe` target, goes to **Review**, must be confirmed, and will not launch if it changes after confirmation.

**Add game → Add local game** in the library adds a single `.exe`, `.lnk`, or `.url` by browsing, using the same shortcut rules.

**Emulator folders** are searched up to four levels deep for known emulators: Dolphin, PCSX2, RPCS3, DuckStation, PPSSPP, Ryujinx, yuzu forks, Cemu, xemu, Xenia and Xenia Canary, melonDS, Azahar/Lime3DS/Citra, mGBA, Project64, Snes9x, Mesen, Flycast, Vita3K, shadPS4, and RetroArch. Emulators can also be added manually with **Browse**. Each profile has editable launch arguments (a new emulator, or a new program or arguments, is confirmed in a Windows dialog) with the placeholders `{rom}`, `{romdir}`, and `{romname}`. Quotes group text. If `{rom}` is missing, the ROM path is appended. RetroArch needs its core set in the arguments before it can be used. The default argument templates come from each emulator's documentation; edit them if your build differs. A removed emulator stays removed on rescan, and you can restore it from **Ignored emulators**. A second copy of an already-known emulator is added disabled.

Each ROM game uses the best matching enabled emulator, or the one you pick on its game page. Launching never uses a shell: each argument is passed separately, so file names with spaces, quotes, `&`, `%`, or `^` are safe. 

**Playtime for emulator games** is tracked for ROM games in your library, also when you open the emulator yourself (with **Detect games launched outside GameLobbies** on) and when you switch games inside it. GameLobbies recognises the game from the ROM file the emulator has open, its window title, the command it was started with, or RetroArch's history. It looks only at emulators and never reads their memory. How well this works depends on the emulator: some load a small ROM and close the file. If the game can't be recognised, a game started from GameLobbies counts until the emulator closes, and one opened in the emulator isn't tracked. An emulator running as administrator can be recognised less often.

Rescans are safe. Titles, favorites, covers, playtime, and emulator choices are kept, and nothing is duplicated. Possible duplicates go to **Settings → Review**, where you can keep them separate, link them after reviewing what is combined, or dismiss them. Offline or unreadable folders never remove games. If a scan would remove more than half of a folder's games (and more than 20), it holds off and reports it. Unreadable subfolders and unsupported files are listed in the scan summary and in Review.

**Watching game folders.** With **Watch game folders for changes** on (the default, in **Settings → Library folders**), you don't need to press **Rescan** after copying games. A game you copy into a game folder is added about 10 seconds after the copy ends, with its cover, and a game you delete is removed about a minute later. Each game folder shows what it is doing:

- **Watching**: changes are noticed as they happen.
- **Waiting for a copy to finish**: a file is still being copied or downloaded. It is added only when no program is writing to it any more. A file that a program keeps open (some download programs do this while they share the file) is added by the next **Rescan**.
- **Waiting until your game ends**: nothing is scanned while you play, so your game isn't slowed down.
- **Not watched**, with the reason: for example the folder is turned off, can't be found, is on a network drive, or has not been scanned yet (press **Rescan** once to start watching it).

Folders on USB sticks and other removable drives are not watched all the time, because that would stop Windows from ejecting the drive. They are checked when GameLobbies starts and each time the drive is connected. Watching follows the same safety rules as **Rescan**: an unplugged drive, a renamed or moved folder, or a busy disk never marks games as missing. The games folders of custom launchers are watched too; emulator folders are not. A very large folder may still need **Scan everything** once, as the scan summary says.

Folder rules: use full local paths only. System and program folders, network paths, and links (junctions) are refused. Folders of the same kind cannot overlap, and one folder cannot be both a game folder and an emulator folder. A game folder may contain the emulator folder (and the other way round): each scan skips the other. Emulator folders cannot be Downloads, Desktop, or Temp.

## Custom launchers

**Settings → Custom launchers** sets up your own launchers, such as Playnite, a mod manager, an older store client or a launcher you sign in to. Each has a name, an icon (24 built-in icons, or a PNG, JPEG, WebP or GIF image of your own), a colour, a program (an `.exe` on a local drive, chosen with **Browse**), how Play uses that program (below), and what each of its games uses: a **file**, a **folder** (both chosen with a file picker), or an **identifier** you type (up to 200 letters, digits, spaces and `. _ : @ # ( ) ' + , ! -`, not starting with `-` or `@` or like a drive such as `C:`). Script files (`.bat`, `.cmd`, `.ps1`) can't be used as launchers. Adding a launcher, or changing its program, start mode, arguments, target kind or working folder, shows exactly what will run in a confirmation dialog first; the same goes for a new emulator or a new emulator program or arguments.

**When you play one of its games**, a launcher with a program works in one of two ways:

- **Open it first, then start games directly (for launchers you sign in to).** This is the default for a new launcher. Use it for launchers that must be open, and you signed in, before their games can start, for example because they keep the games' files locked until then. When you press **Play** and the launcher isn't running, GameLobbies opens its program on its own, with no arguments, and shows **Waiting for …** (see below). When you continue, or right away when the launcher was already running, GameLobbies starts the game itself from its own file, exactly as it would start that file without any launcher: an `.exe` in its own folder, a plain shortcut or one you confirmed under **Review**, or a ROM with its emulator (the emulator chosen for that ROM on the game page, else your default emulator for its system). Every check of a normal local game or ROM applies. The launcher never gets the game, and its arguments aren't used, so the **Arguments** box is hidden. Games use files (or folders); identifiers aren't available in this mode, because there is no file to start. A game added as a folder can't start this way (GameLobbies doesn't start folders by itself): add it from its `.exe` or ROM file. A ROM no emulator of yours fits says which file it is and what to do. [Launch options](#launch-options) on these games are the game's own `.exe` options, confirmed for that `.exe`, like on a local game.
- **Start games through it (it takes the game as an argument).** Play runs the launcher's program once, with the [launcher arguments](#launcher-arguments) and the game's file, folder or identifier. Use this only when the launcher's own documentation says it can start a game from its command line, and with the arguments it documents. Launchers saved before this choice existed keep working this way until you change it.

Changing between the two is confirmed in a Windows dialog that says what will run. A launcher without a program has neither: its games run directly.

Heroic starts games through `heroic://launch/<runner>/<game>` links. Those can't be a launcher identifier (identifiers can't contain `/`, and `{target}` can't be glued to other text). For Heroic games, create a desktop shortcut in Heroic and add that shortcut with **Add local game**; a shortcut with arguments is confirmed once under **Review**.

A launcher may allow several of these (for example files and identifiers); **Add game** then asks which one the game uses. The program is optional: leave it empty to run each game directly, with the launcher's name as the label (an "app folder" such as a portable collection of games and emulators).

**Games folders.** Each launcher can have games folders (**Add folder…**, chosen with a folder picker). A scan looks through the folder and its subfolders and sorts what it finds: emulator programs it knows (added to your emulator list with their standard settings, never twice), PC games (a folder with one main `.exe`, also in `bin` or `x64` subfolders, or a shortcut), and ROMs (in a folder named after their system, or a file type only one system uses). A ROM type several systems share (such as `.iso` or `.rvz`) is matched to the one system an emulator of yours runs; otherwise it waits under **Review** for you to pick the emulator. Loose programs in the folder (such as the app's own `.exe`) are never guessed to be games. With a program, each game is passed to it as its file (or folder); without one, games run directly. Their launch routes show the launcher's name under **Play from**. A game that is already in your library (the same file or folder) gets another route instead of a copy, and its title, cover, favourite, notes and playtime are never changed. A game that only has the same title as one in your library is added on its own and offered under **Review** to link: the same name may be another edition. Rescans only update what the folder added and mark vanished files as not installed. Removing a games folder asks whether to keep its games or remove them. Scanning never runs, opens or reads the files it finds beyond their names, sizes and the metadata the library scan already uses; shortcuts with arguments still need your confirmation, and emulators in Downloads, the Desktop or a Temp folder are not added.

Each launcher appears in the side bar with its icon and colour and filters the library. **Add game** (or **Add game to …** while a launcher is selected) adds a game to it; covers come from SteamGridDB by title. Playtime is tracked while the launcher's process runs. Deleting a launcher with games asks whether to keep them (as Custom games without the launcher) or remove them. Launchers are included in library backups and checked again when a backup is imported.

**Adding a game you already have: Link to launcher.** Any game in your library can be linked to any custom launcher. Open **Link to launcher…** from the game page's **⋯** menu, from **Link to launcher…** under **Launchers** on the right of the game page, or by right-clicking the game's card in the library (or its **⋯** button). The list shows every custom launcher with its icon and colour; click **Link** next to one and the game is linked straight away. A short message says so (**Linked to Heroic. Play now starts it through Heroic.**, or for a launcher that is opened first **Linked to … Play now opens … first, then starts the game from its own file.**) with **Undo**. Launchers that can't take the game are greyed out with the reason, and launchers it is already linked to show **Linked** with **Unlink**.

For a launcher with a program, the game is passed to it as something the game already has: its file (a PC game or ROM), its install folder, or its store id (such as a Steam app id), whichever the launcher's target kinds allow. GameLobbies picks it: the game's first way to start comes first, and within it a file, then a folder, then a store id. Nothing is typed in. When the game offers the launcher more than one, **Choose which file…** under that launcher lets you pick another. **Play** then uses the launcher (the button names it): a launcher set to **Open it first** is opened, and the game then starts from that file; a launcher set to **Start games through it** gets the file, folder or id as its argument. The game's original way to start stays under **Play from**. A folder can't be linked to a launcher that is opened first. For a launcher without a program, the game is only listed under it and keeps starting as before.

Linking is usually one click, with no Windows dialog. When you saved the launcher, its Windows dialog showed the program, arguments and working folder and said that any game in your library can then be linked to it without asking again; linking runs exactly that command with each game's own file, folder or store id. A Windows dialog showing exactly what will run appears only in these cases. **The first link to a launcher saved before this version of GameLobbies, or restored from a backup**: it asks once, and after you confirm, later links are one click again. **After you change the launcher's program, arguments, working folder or target kinds**: Settings shows its save dialog once for the new command, and once you confirm it there, links stay one click. **When adding launch options**: they always get their own confirmation. (A launcher with a very long argument list is the exception: when its dialog is too long to fit on screen, every link asks.) **A launcher that is opened first, linked to another launcher's game**: the game would start from that launcher's file directly, outside that launcher, so this link always asks and doesn't count as confirming the launcher for later links. Its own games aren't affected. The link dialog of a launcher that is opened first says how the game starts: from its own file, or for a ROM with its emulator (named when one is set up). When you save a launcher that is opened first, its dialog also lists the arguments kept for **Start games through it**, marked as not used now.

**Launch options** for the launcher route are added afterwards with **Launch options** under **Play from** on the game page; they always get their own Windows confirmation. If none of the game's files, folders or ids fit what the launcher takes (for example a launcher for files and a game that is only a store id), the list says so and nothing is added. **Unlink** (or the **×** next to the launcher on the game page) removes only what linking added; games added through the launcher itself or its games folders stay. Rescans keep these links, a game's own store route stays even when the store stops listing it, and library backups include them. Built-in stores can't take games from elsewhere, and ROMs choose their emulator in the emulator picker on the same page.

**Waiting for a launcher.** This is for launchers set to **Open it first**. When you play one of their games and the launcher's program isn't running (checked by its exact path in the Windows process list), GameLobbies opens the launcher on its own, with no arguments, and shows **Waiting for …**. It shows when the launcher is running; press **Continue** once it is open and you are signed in, and GameLobbies starts the game directly from its own file, checking it again first (it refuses if the game, the launcher's program or its start mode changed meanwhile). **Cancel** leaves the launcher open and starts nothing. The waiting launch lasts five minutes and can be continued once; after that, press **Play** again. When the launcher is already running, the game starts straight away. A game that couldn't start anyway says so before the launcher is opened: for example a ROM without an emulator, a ROM that still has launch options from **Start games through it** (remove them under **Launch options**; a ROM uses its emulator's arguments), or an internet shortcut (`.url`) whose link isn't a store's plain game link such as `steam://rungameid/400`. Launchers set to **Start games through it** never wait: they are started once, with the game.

For a game that needs a setup menu first, choose its `.cmd` setup script as the program of an **Open it first** custom launcher. GameLobbies asks you to confirm the script, opens it through Windows Command Prompt, then waits for **Continue** before starting the game's own file. Scripts can run commands on your PC; use one only if you wrote or trust it. Editing the script invalidates its confirmation, so save the launcher again to review and approve the changed file. Scripts are limited to 1 MB and can't be used in **Start games through it** mode.


### Launcher arguments

Arguments are only used by launchers set to **Start games through it**; a launcher that is opened first gets no arguments at all. Which arguments a launcher accepts, if any, is up to that launcher: check its own documentation for its command line. GameLobbies can't know them, and a launcher that doesn't understand them may open without the game, or open twice.

The arguments are the command line after the launcher's program. GameLobbies splits them into pieces and starts the program with those pieces directly, one argument each. No shell is used.

- The only placeholder is `{target}`. It must be an argument on its own, such as `--start {target}`. It can't be glued to other text (`--id={target}`, `-x{target}`, `@{target}`), and no other `{…}` text is allowed.
- `{target}` becomes what the game uses, as one argument, whatever it contains:
  - **File**: the game's full path, such as `D:\Games\Retro\Chrono.iso`.
  - **Folder**: the game's full folder path, such as `D:\Games\Pac-Man`.
  - **Identifier**: the identifier exactly as typed, such as `game-42`.
- Without `{target}`, the target is added as the last argument.
- Quotes only group text: `--name="My Game"` becomes `--name=My Game`. Backslashes are always literal, so `D:\Games` needs no escaping. An unclosed quote is refused. Pipes and `&&` don't work and aren't needed, because each argument is passed as it is.

**Refused in arguments**, with the reason shown when you save:

- Tabs, line breaks and other control characters.
- `&`, `|`, `<`, `>`, `^`, `%` and the backtick, which only a shell would use.
- Non-ASCII punctuation, such as curly quotes pasted from a web page. Letters and digits of any language are fine.
- Options that let a program run other programs, load code or accept remote control. An option is refused when its name, without its leading `--`, `-` or `/` and in any letter case, starts with one of these: `inspect`, `remote-debugging`, `gpu-launcher`, `no-sandbox`, `load-extension`, `disable-web-security`, `renderer-cmd-prefix` (and any name containing `cmd-prefix`), `js-flags`, `browser-subprocess-path`, `proxy-server`, `proxy-pac-url`, `host-rules`, `host-resolver-rules`, `ignore-certificate-errors`, `disable-gpu-sandbox` and `require`. The parts after `=` are checked too.
- Paths must stay inside the program's folder. An absolute path (`C:\…`) must be inside that folder. A relative path (`cores\x.dll`) must start with a letter, digit, `_` or `.`, and can't use `..`. Network paths, web addresses (`https://…`) and root-relative paths (`\x.dll`) are refused. Paths are also checked after `=`, `;` and `,`.

**Limits**

- Arguments: at most 2,048 characters and 128 pieces.
- Program: a full path to an `.exe` on a local drive. `.bat`, `.cmd`, `.ps1`, network paths and relative paths are refused.
- File or folder targets: full local paths that must still exist when the game starts. A `.lnk` or `.url` file is passed only if GameLobbies could start it itself: a plain shortcut to an `.exe`, a store link, or a shortcut you confirmed under **Review**.
- Working folder: a full local path that must exist at launch. By default it is the program's folder.

**Saving**

- The **Arguments** box shows a **Preview** of the command line with a sample target. **Save** stays disabled while the preview is invalid.
- Saving a new launcher, or changing its program, start mode, arguments, target kinds or working folder, opens a Windows confirmation, **Save this launcher?**. For **Start games through it** it lists the program, each argument on its own line (with `{target}` for the game), the working folder and the name. For **Open it first** it lists the program, says that it is opened on its own with no arguments and that the game then starts directly from its own file, and the working folder and the name. Name, icon and colour changes save without it.
- With **No program**, there are no arguments and no working folder. Each game runs directly, as an ordinary game from the launcher's games folders, labelled with the launcher's name.
- Launcher arguments apply to every game of that launcher. A game can add its own [launch options](#launch-options) on top: they come after the launcher's arguments and the game's target, follow the same rules (files only inside the launcher's folder, no `{` or `}`), and are confirmed in their own Windows dialog with the whole command line. Changing the launcher's program, arguments or working folder later means each game's options show **Needs confirmation** until you confirm them again.

**Examples**

These show how the arguments are put together, for made-up launchers. They are not options every launcher supports: use what your launcher's own documentation gives for its command line.

- A launcher documented to open a game file with `--open <file>`: program `ModHub.exe`, arguments `--open {target}`, target **File**. It runs `ModHub.exe --open D:\Games\Retro\Chrono.iso`.
- A launcher documented to take a game id with `--launch <id>`: program `StoreHub.exe`, arguments `--launch {target}`, target **Identifier**, id `game-42`. It runs `StoreHub.exe --launch game-42`.
- A fixed flag with a folder: program `ArcadeBox.exe`, arguments `--portable --folder {target}`, target **Folder**. It runs `ArcadeBox.exe --portable --folder D:\Arcade\Pac-Man`.
- The first example with launch options `-windowed -nosplash` on one game: it runs `ModHub.exe --open D:\Games\Retro\Chrono.iso -windowed -nosplash`. The confirmation lists the four arguments and says that 3 and 4 are the game's launch options.
- A launcher that doesn't take games on its command line (for example one you only sign in to, which then unlocks its games' files): don't use arguments; set it to **Open it first, then start games directly** instead.

## Collections

Collections group games the way you like, for example "Co-op nights" or "Finish this year". They also work as tags: a game can be in as many collections as you want.

- **Make one:** press **New collection** under **Collections** in the side menu, or use **Settings → Collections**. A name can have up to 40 characters, names are not case-sensitive ("Co-op" and "co-op" are the same), and you can have up to 100 collections.
- **Add a game:** right-click a game and choose **Add to collection…**, or open its page and use **⋯ → Add to collection…** or the **Collections** block on the page. Tick the collections you want and press **Save**. You can also create a new collection in the same window.
- **See a collection:** pick it under **Collections** in the side menu. The number next to it counts the games you can see (hidden games, and not-installed games when you show installed games only, are not counted). Sorting, search and your own drag order keep working inside a collection. Pick it again to go back to all games. When the side menu is folded, each collection shows its first letter.
- **Rename or delete:** in **Settings → Collections**. Deleting a collection never deletes any game.

Collections are kept when you remove a game from the library, link games (the linked game is in every collection its entries were in) and unlink them again (both games stay in the collections of the original). A game that is in a collection counts as customised, so a scan never removes it. Collections are part of **Back up library** and come back with **Restore**; backups made before collections existed still restore, and games that are not in your library are skipped.

## Linked games, versions and launch options

**Linking.** Two or more library entries can be one game with several ways to play it: the same game from two stores, or two editions or versions, even from the same store (for example Minecraft Java Edition and Minecraft Bedrock Edition, which both come from Xbox). On a game's page, open **⋯ → Link other games…**, select one or more entries and choose **Review link…**. The review lists every entry with its store, playtime and sessions and shows how the details that differ are resolved, with a choice for each: which entry is kept, the title (one of theirs or your own), the cover, the game page art (hero and logo), your score and notes, the IGDB details and favourite. It also lists the launch routes the linked game will have under **Play from**, with suggested names. Nothing is linked until you press **Link games**. Library health (**Settings → Review → Check library**) and folder scans only *suggest* likely duplicates (same title on the same system, same store id, same file); they never link anything on their own, and **Link…** on a suggestion opens the same review.

**When a game is found more than once.** After a scan or an account sync, the main page tells you when the same game came from several places, for example Steam and PlayStation. **Review** lists every copy with its store or launcher, whether it is installed and how long you played it. **Merge** links them with the usual choices (an installed copy is kept first), **Choose details…** opens the full review, and **Keep separate** never asks about them again. With three or more copies, untick the ones that don't belong. **Later** hides the message until something new is found; everything stays under **Settings → Review**. Games are matched by title, and a console name in a PlayStation title (*PS4 & PS5*) is ignored. Hidden games are not asked about. If you sign out of a store later, a merged game stays in your library.

What linking keeps: every launch route with its own store, target, install state, owned flag, playtime and name; all play sessions, screenshots and memories; playtime is added up. Details you didn't pick (for example the other entry's notes) are not deleted: they are kept in the library for that entry and come back if you unlink it. Removing the linked game removes them too.

**Route names.** Every route can have a name of up to 60 characters, shown after its store or launcher: **Play from**, the **Stores** list on the game page and the **Play** button read **Xbox · Java Edition** and **Xbox · Bedrock Edition**, so you always see which version Play starts. Linking suggests names: known Xbox packages name their edition (Minecraft's `Microsoft.4297127D64EC6` is Java Edition, `Microsoft.MinecraftUWP` is Bedrock Edition), an entry titled "Hades: Demo" next to the shared title "Hades" becomes "Demo", and two routes that would still read the same get their `.exe` name. Rename a route with the pencil next to it under **Stores** (empty removes the name). A name only changes how the route reads; it never changes what Play runs, and rescans keep it.

**Launch options.** Each route can have its own launch options, set on the game page under **Play from** or with the sliders button next to the route under **Stores**. See [Launch options](#launch-options).

**Unlinking.** The unlink button next to a route (shown when the game has more than one) splits it off into a game of its own, after a preview of what moves and what stays. If the route came from an entry you linked, every route that entry brought leaves together (an entry that was itself linked into it comes along, and can be unlinked from it afterwards) and the entry comes back as it was: its id, title, cover, favourite, hidden flag, notes, page art, IGDB match, controller details, screenshots, memories, the sessions it brought and the playtime it brought (taken off the linked game). Sessions played after linking stay with the linked game, because GameLobbies records sessions per game, not per route. A route that was never linked becomes a new game titled "<game> (<route name or store>)" with the store's cover; your notes, sessions and playtime stay with the original game. Unlinked games aren't suggested as duplicates of each other again. Entries can be unlinked in any order; each gets its own details back. A route the entry had that the game already had before linking (the same store and target) stays with the game when the entry is unlinked, and the entry comes back with a copy of it. Unlinking is refused while the game is running; close it first. If a scan or a backup adds an entry back as a game of its own while it is still linked, it gets its own details back the same way (its routes stay in the linked game) and is no longer linked.

**Backups and older versions.** Library backups include route names, what each linked entry brought and the notes, controller details and page art kept for linked entries, so unlinking still works after a restore, also into an empty library (it then restores the entry's title, cover, flags, notes, page art, controller details, sessions and playtime; screenshots, memories and IGDB matches stay with the linked game, because backups don't carry them for entries). A restore never replaces a link that is in the library now, and skips linked entries that don't fit the library as it is (their game is missing or no longer has their routes, or the entry is a game itself). Launch options in a backup are restored but need confirming before they run. Older versions of GameLobbies show linked games and their routes but drop route names when they save the game, can't unlink, run local games and launcher games without their launch options, and refuse to import a backup that contains route names or linked games.
## Launch options

Launch options are extra arguments for one way of starting a game, such as `-windowed -nosplash`. They work for:

- **Games started from their own `.exe`** (games added from a folder, a scan or **Add local game**): the options are passed to the game's `.exe`.
- **Games played through a custom launcher with a program** (added with the launcher's **Add game**, found in its games folders, or added with **Add to a launcher…**): for a launcher set to **Start games through it**, the options are added after the launcher's own arguments and the game's target (see [Launcher arguments](#launcher-arguments)). For a launcher set to **Open it first**, the launcher gets nothing: the options go to the game's own `.exe`, exactly like on a game started from its own `.exe`, and the same confirmation covers both (shortcuts, folders and ROMs can't take options there).

Store routes (`steam://`, Xbox apps, Epic, GOG and the others), launchers without a program and emulators start the game themselves, so the page says where to set options instead (for example in Steam, on the game's own `.exe` route, or under **Settings → Emulators**).

**Setting them.** On a game's page, under **Play from**, the chosen route shows its options (**Options: -windowed -nosplash**) or a **Launch options** button; **Edit** changes them. The sliders button next to each route under **Stores** does the same for any route. While you type, GameLobbies checks the options and either says why they can't be used or shows what will run (**Runs** with the program and every argument). **Save options…** opens a Windows dialog that shows the program, every argument on its own numbered line (for a launcher: its arguments, the game's target, then your options, with a line saying which numbers are yours) and the working folder before anything is saved; the game, route and launcher names come last. The options are saved only if the game, and for a launcher route the launcher's program, arguments and working folder, didn't change while the dialog was open. **Remove** (or an empty box) clears them without a dialog.

**When adding a game to a launcher.** **Add to a launcher…** has an optional **Launch options** box for launchers with a program. Whatever you type is checked the same way and shown in the same Windows dialog as the new route, so one confirmation covers both.

**Rules.** Options are passed as separate arguments, never through a command prompt, and get the same checks as emulator and launcher arguments: no shell characters (`&`, `|`, `<`, `>`, `^`, `%` or a backtick), no control or look-alike characters, no options that let a program run other code, redirect its network traffic or be remote-controlled, and files only inside the program's folder (also after a `;` or `,` in a value): the game's folder for a game's own `.exe`, and the launcher's folder for a launcher route, exactly like the launcher's own arguments (for example `-config plugins\settings.ini`). If a launcher has a working folder other than its program's folder, its options can't use relative paths (they would be looked up in the working folder): use a full path inside the launcher's folder instead. On a launcher route, `{` and `}` aren't allowed: the launcher's own arguments already pass the game with `{target}`. Shells, script hosts and interpreters (such as `cmd.exe`, `powershell.exe`, `python.exe`, `node.exe` or `java.exe`) and programs inside the Windows folder can't take launch options at all, as a game or as a launcher. At most 24 options of up to 200 characters each, 1,000 characters in all. On a launcher route the whole command line must also fit the Windows dialog: at most 24 arguments counting the launcher's own and the game's target, and 2,000 characters for the program, every argument and the working folder; a launcher with very many arguments or a game with a very long path can't take launch options.

**Needs confirmation.** Options are checked again at every launch, and they only run for exactly what you confirmed: the game's `.exe`, or for a launcher route the launcher's program, its working folder and the whole command line (the launcher's arguments, the game's target and your options). Options that came from a backup or an older version of GameLobbies, a route whose `.exe` or target moved or changed, and a launcher whose program, arguments or working folder changed show **Needs confirmation** under **Play from** (with **Confirm…**) and in the editor (**Confirm options…**), and Play refuses to start the game until you confirm them again or clear them. When a launcher isn't running yet, it is first started on its own without the game and without your options; **Continue** then starts the game with the options checked again, and refuses if they changed in the meantime.

**Other notes.** Moving a game's `.exe` with **Locate…** in library health drops its options, and merging two routes keeps them only when both start the same `.exe`. A game that needs administrator rights can't get launch options on its own `.exe` (Windows doesn't pass them), and Play says so.

### Launch types

Some games come with more than one way to start: a launcher, the game's own `.exe`, or a `.bat` file. On the page of a local game or a custom launcher game, click **Launch types**, type a name such as **Launcher** or **Direct**, and choose the file. Leave the name empty to use the file's name.

- Any file type works. Programs are started directly; scripts and other files are opened by Windows with the app set for their type. An internet shortcut (`.url`) must be a store link, and a shortcut can't point to another shortcut.
- Windows shows what the file runs and asks you to confirm it. Scripts can run any command on your PC, so only add files you trust.
- **Launch type** next to **Play from** sets what **Play** uses, also from the library. **Normal** starts the game as before. A launch type skips the custom launcher and its launch options.
- If a script or shortcut changes after you confirmed it, it won't start: remove it and choose it again. Game updates don't affect `.exe` files.
- **Configure** is a separate button for a settings program or setup file. It doesn't count as play time when it is an `.exe`; a script, or a program that needs administrator rights, may count if it runs from the game's folder.
- Launch types aren't part of library exports.

## Play session history

Every tracked session (game, start, end, duration and whether it was launched from GameLobbies or detected running) is kept in the library. The game page lists recent sessions with their date and start and end times; **All sessions** (shown when **Activity** is open on the game page), and **Play history** in the side menu, open the full history for one game or for all games, loaded 50 at a time.

- **Limits.** Sessions are only recorded while GameLobbies is running. A game that starts and ends while GameLobbies is closed isn't recorded, and detection relies on the game's process being seen with a game window.
- **Crashes and shutdowns.** Playtime is saved every few seconds while a game runs. If GameLobbies closes unexpectedly, the next start ends the open session at the last time the game was seen running and marks it **Interrupted**; it is never counted up to the current time.
- **Corrections.** You can correct a finished session's start and end (the end must be after the start, not in the future, and not overlap another session of the same game) or delete it after confirming. Corrected sessions are marked **Edited**, and the game's playtime changes by the same amount. Playtime imported from stores is kept.
- **Added from Steam.** For a game Steam reports time for (needs the Steam Web API key, see [Steam games you own but haven't installed](#steam-games-you-own-but-havent-installed)), the activity list and the full history show one extra entry, **Added from Steam · 125 h**, with a small Steam icon, dated at the last Steam sync. It is the hours Steam has that GameLobbies didn't track (Steam's total minus what GameLobbies recorded, for example 165 h on Steam and 40 h recorded add 125 h); hover it for both figures. It is hidden when there is nothing to add. It is not a session: it can't be edited, deleted, shared or exported, and it isn't counted under **Sessions**. A game linked from several Steam entries uses the largest Steam figure.
- **Journal.** Each session can have a short note (up to 2,000 characters) and screenshots you added to the game.
- **Share.** **Share session** builds a plain-text or Markdown summary (game, date, start and end, duration, store or emulator and system, note) to copy or save through a Save dialog, and can open a Backloggd search for the game in your browser. Sharing sends nothing by itself: nothing leaves your PC unless you copy, save or open a link.
- **Storage and backups.** History, notes and screenshot links are stored in the local library database in the app data folder (see [Local data](#local-data)). Library backups include finished sessions and their notes; importing a backup restores them for games in the library and skips sessions you already have.

## Backloggd logging

GameLobbies can add your finished play sessions to your own [Backloggd](https://backloggd.com) journal. It is off until you connect an account.

Backloggd has no official way for apps to do this. GameLobbies fills in the site's own log form in a window you signed in to, so check Backloggd's terms first, and expect that a change to the site can stop it until GameLobbies is updated. Your sessions always stay in GameLobbies.

**Connect.** Choose **Settings → Accounts → Connect Backloggd** and sign in on Backloggd's own page. GameLobbies never reads your password. The sign-in is kept on this PC in the app data folder. What gets logged appears on your profile.

**What is logged**
- Sessions that start after you connect, once the game has been closed for 15 minutes, so that restarting it right away ends up in the same entry (for older ones, see **Past sessions** below). The time is added to what that day already has. A session past midnight counts for the day it started. Days with less than a minute are skipped.
- A game you play for the first time is set to **Playing**, and that day is marked as **Started**. The same goes for a game that is only in your Backlog or Wishlist. A finished status, such as Completed, is never changed by this, and GameLobbies marks a game as finished there only when you ask for it (see **Log to Backloggd** below). If GameLobbies can't read a game's status for certain, it logs the time and tells you to set Playing yourself.
- When GameLobbies sets a game to **Playing** on Backloggd, it also shows **Playing** for it in GameLobbies, but only if the game had no status here or was in your backlog, and only while **Settings → Playtime and stats → Move backlog games to Playing** is on. A status you chose here, such as Completed or Shelved, is never changed. For linked games the kept game gets the status. GameLobbies doesn't copy any other status from Backloggd by itself (see **Use Backloggd's status** below).
- Hidden games, games you left out of tracking and games set to **Don't log** on their page are never logged. That also goes for what you played meanwhile, if you show or include the game again later.
- Shortening or deleting a session in GameLobbies doesn't change what is already on Backloggd.

**Past sessions.** Choose **Add past sessions…** in the Backloggd part of a game's page to send sessions from before you connected, or others that weren't logged. Tick whole days or single sessions. Each day becomes one entry with all the time you picked for it, and up to 20 days are saved together in one visit. The dialog says roughly how long sending takes, as visits are spaced out (see **How often GameLobbies visits Backloggd** below). The time is added to what Backloggd already shows, and GameLobbies can't tell which days you logged there yourself, so leave those out. An existing start date isn't changed. The game is set to Playing only if you played it in the last 30 days. Sessions more than two years old can't be added, and time imported from a store has no dates, so it isn't listed.

**Which game.** GameLobbies uses the game's saved IGDB page. If there is none, the entry shows **Needs the game**: paste the game's Backloggd address once. You can change the page on the game's own page in GameLobbies.

**How often GameLobbies visits Backloggd.** One visit opens Backloggd's home page and the game's page, and saves all waiting days of that game at once. Visits are at least 3 minutes apart, with at most 6 in any hour and 24 in any day. These counts are kept in the library, so restarting GameLobbies or moving the clock doesn't reset them. GameLobbies doesn't check the site in the background, doesn't load pages just to test the connection, and closes its hidden window after each visit. When a limit is reached, the card shows **Waiting until …** and the waiting days go by themselves later.

**When Backloggd objects.** If Backloggd answers that there are too many visits (429), refuses a visit (403), shows a check or shows a page GameLobbies doesn't expect, all sending stops: for 2 hours after too many visits (longer if Backloggd asks for longer), otherwise for 6 hours. Each further stop in a row doubles the wait, up to 7 days. Nothing is lost: the days wait and go by themselves afterwards.

**When something needs you.** The activity list under **Settings → Accounts** shows every entry. If Backloggd asks for a check or a new sign-in, choose **Open Backloggd** and finish it yourself; GameLobbies never answers such checks and never tries again past one. After a check, sending still waits until the time the card shows. If a save may or may not have gone through, GameLobbies reads the day again, and asks you when it still can't tell, so time isn't added twice.

**Pause or disconnect.** Turn off **Log sessions automatically** to keep sessions waiting. **Disconnect** removes the sign-in from this PC; nothing already on Backloggd is removed.

**Log to Backloggd.** This button, next to **Add past sessions…** on a game's page, fills in the rest of that one game's log: status, rating, started and finished dates, platform, mastered, time played, time to finish and review. Only what you tick is sent, and only when you press **Add**. The button needs a linked Backloggd page and is hidden for hidden games and games set to **Don't log**.
- Each line shows your value, what Backloggd has now and what will happen. What is empty on Backloggd starts ticked. What would replace a different value starts unticked. What is already the same isn't sent, and what can't be used is grey with the reason.
- You can change the rating, dates, hours and platform for the send. That changes nothing in GameLobbies. Time to finish follows the hours you choose, and the started date is left out when older play has no dates.
- **The review is never ticked by itself**, also not by **Tick all**: sending it makes it public. Your other ticks are remembered as your usual choice.
- **Choose days…** opens **Add past sessions**; days are sent separately.
- A new send is added to one of the same game that is still waiting; where both have a field, the new one counts. The list says so first.

**When you finish a game.** The panel that opens when you tick **Finished** has the option **Add to Backloggd**, off at first. Backloggd is visited only after you tick it. Then the same list appears with the status ticked. The game is saved in GameLobbies in any case, also while the list still loads or when Backloggd can't be reached. Leaving the option off, or closing the panel, sends nothing. Unticking **Finished** later changes nothing on Backloggd.

**What is public.** Everything you add, including your rating, dates, hours and review, appears on your public Backloggd profile. Your notes, memories and the note of a finish are never sent.

**Results.** Each send is listed on the game page and under **Settings → Accounts** with the result for every field. **Cancel** works only until the send starts. Backloggd keeps some changes, such as the rating and status, as soon as they are made, and can take some seconds to show them. So a send can be **Partly done**, a field can be **not confirmed yet**, and a field that needs a look says what Backloggd now shows. A field nobody ticked that Backloggd changed by itself, such as a finished date after Completed, is listed too. Then choose **Log to Backloggd** again to see what Backloggd shows. **Dismiss** only takes an entry off the list.

**Use Backloggd's status.** When reading a game's log showed a status that differs from yours and GameLobbies also has it, the game page offers it under **Status**. Playing and Backlog are set at once; for Completed, Shelved and Abandoned the finish panel opens with it chosen. The offer is kept until GameLobbies closes.

**How filling in works**
- Opening the window reads the game's log once, which counts as a visit. If a limit or pause holds, it opens anyway with the current values unknown and says **Waiting until …**.
- Each send is one more visit under the same limits, right after the read if you send at once and it worked. Waiting days of that game go in the next visit. After a send changed the log, nothing reads or sends that game for a minute.
- Nothing is filled in when the game has more than one log on Backloggd.
- A field that changed on Backloggd after the window opened is left alone, and so is a date Backloggd shows in a way GameLobbies can't read for certain. A date is typed only in a format the game's page confirms. The result names each such field.
- A ticked status may replace Playing, Backlog or no status, also when the window couldn't read Backloggd, because the log is read again when the send runs. A finished status is replaced only if the window showed it.
- Time played is left to Backloggd when it counts your journal days. Hours are never added up.
- The platform is filled in only as Windows PC, and only when every way to start the game is a PC store. Emulated, console and Steam Deck games are not guessed.
- A finished status on Backloggd is never turned back into Playing or Backlog.
- Typed fields go first, then mastered, spoilers and rating, and the status last; Save is pressed only when everything reads back right, and nothing is ever clicked to undo a change. Afterwards the page is reloaded up to three times, and only fields seen there count as sent. **Nothing was sent** means nothing on the form was changed. Once something was changed, a send that stops or is interrupted needs a look and is never sent again by itself: open the window again to see what Backloggd shows.

## Steam achievements

The **Achievements** section on a game's page shows the game's official Steam achievements: icon, name, description, whether you unlocked it and when, and the share of players who have it (when Steam reports one). At the top you see how many you unlocked, the completion percentage and a progress bar. The list starts with the first eight; **Show all** expands it, and a filter (**All**, **Unlocked**, **Locked**) appears for longer lists. Unlocked achievements come first, newest first, then the locked ones in the game's own order.

- **What you need.** The Steam Web API key and SteamID64 from [Steam games you own but haven't installed](#steam-games-you-own-but-havent-installed), and your Steam profile's **Game details** set to **Public**. Without them the section says what is missing and opens **Settings → API keys**. If the profile is private, GameLobbies can still show the achievement list, and your progress only when the Steam app on this PC has it.
- **Hidden achievements.** A hidden achievement that is still locked shows only "Hidden achievement"; its name, description and icon are not shown. **Reveal** shows one when you want to see it. They show normally once unlocked.
- **When it refreshes.** The last result is kept on your PC and shown at once. It is checked with Steam when the page opens (at most every 15 minutes per game) and after a play session ends. **Refresh** checks right away. If Steam can't be reached, the key is rejected or Steam asks you to wait, the last saved data stays on screen with the reason and its date.
- **Borrowed games.** Steam's online service does not share progress for some games you play through family sharing, even with a public profile. Whenever Steam has no progress for you online, GameLobbies looks at what the Steam app saved on this PC (read only). If your account never ran the game here but another Steam account did, that account's progress is shown, and both the section and **Memories** say it is from another account.
- **Games from Steam** use their Steam App ID automatically.
- **Games from outside Steam.** For a game you own elsewhere, or a copy installed from somewhere else, choose **Link to Steam** and enter its Steam App ID or the address of its Steam store page. The App ID is the number after `/app/` in that address, for example `620` in `store.steampowered.com/app/620`. For a ROM game, use **Show Steam achievements for this game** at the bottom of the section. **Change Steam App ID** changes it, and **Remove link** removes a link you made.
- **What linking does not do.** It only shows the achievements Steam defines for that game. It doesn't change how the game launches, and it doesn't unlock anything. Progress always comes from Steam: a copy played outside Steam doesn't record achievements on Steam, so they stay locked, and the section says Steam has no recorded progress.

The key stays in the backend, encrypted for your Windows user; the page never sees it.

Achievements you unlocked also show up in the game's [Memories](#memories-timeline), on the day the store says you unlocked them. An achievement without an unlock date isn't listed there.

### GOG achievements

A game with a GOG entry shows its GOG achievements in the same section, with the same filters, hidden achievements, refresh times and Memories entries.

- **What you need.** A GOG sign-in under **Settings → Accounts**, set to **Account**, with GOG turned on under **Libraries**. No key is needed.
- **When GOG records them.** Only when you play while signed in to GOG Galaxy (or another program that reports to GOG). A game from an offline installer that you play without it doesn't send anything to GOG, so its achievements stay locked.
- **A copy you added from a folder.** Link it to the game's GOG entry with **⋯ → Link other games…** and it shows that entry's achievements.
- **Steam comes first.** A game with both a Steam and a GOG entry shows Steam's list first, with a switch to GOG's. **Show Steam achievements for this game** at the bottom of a GOG list links a Steam App ID; **Remove link** goes back to GOG alone.
- **Unofficial.** GOG has no public service for this, so GOG could change or stop it at any time. GameLobbies only reads achievements and never changes them. If GOG doesn't share one game's list, only that game says so.

Signing in to GOG again, signing out, or choosing installed files only removes the saved GOG progress; it loads again while your GOG account is in use.

## RetroAchievements

[RetroAchievements](https://retroachievements.org) adds official achievements to retro games. GameLobbies shows them in the same **Achievements** section as Steam and GOG, for the ROM games in your library, together with the progress recorded on your RetroAchievements account. Steam and GOG achievements are not affected.

**Setup.** Open **Settings → API keys** and choose **Add** on **RetroAchievements username and Web API key**. Enter your username and your Web API key, then **Save**. The form links to your RetroAchievements [settings page](https://retroachievements.org/controlpanel.php), where the key is shown, and to the [official API instructions](https://api-docs.retroachievements.org/getting-started.html). Saving tests the connection; **Test connection** repeats it. **Use RetroAchievements** turns the whole feature off without removing the key, **Refresh progress** updates your overview now, and **Remove** deletes the key from this PC. The key is encrypted for your Windows user and never shown again, and it is left out of backups, exports and **Copy diagnostics**. After saving, the form shows progress such as "Checking ROMs 3 of 40" while your ROM games are identified.

**Which games are identified automatically.** GameLobbies reads each ROM file on this PC, works out its RetroAchievements checksum and looks it up in lists it keeps locally. A file is only read, once, and the result is remembered, so large files are not read again.

- **Cartridge systems:** NES, SNES, Nintendo 64, Game Boy and Game Boy Color, Game Boy Advance, Nintendo DS and Mega Drive (Genesis). Files inside a `.zip` work.
- **Disc systems:** PlayStation, PlayStation 2, PSP, Saturn, Dreamcast and GameCube, from `.iso`, `.bin` with its `.cue`, or `.gdi` images.
- **Arcade:** matched by the ROM set's file name.
- **Not identified automatically:** `.7z`, `.chd`, `.cso`, `.rvz` and similar compressed formats, and systems RetroAchievements does not cover. Choose the game by hand instead.

**What is sent, and what is not.** Only your username, your Web API key and game numbers are sent to retroachievements.org. ROM files, their names, their paths and their checksums are never uploaded; checksums are compared on this PC against a downloaded game list. Nothing is ever matched by a similar title alone: when a file could be more than one game, the section lists the candidates and you choose.

**On the game page.** The section shows the game's title and system, a link **View on RetroAchievements**, how many achievements you unlocked and the points you earned, with a progress bar. Each achievement has its badge (grey while locked), name, description, points and, when unlocked, the date.

- **Softcore and hardcore.** RetroAchievements records unlocks in two modes. The summary counts both, for example "12 of 40 unlocked, 8 hardcore", the bar has a second, solid part for hardcore, and each hardcore unlock is marked **Hardcore** in words. A hardcore unlock counts as unlocked in both.
- **When there is no match.** The section says why (not identified, a system or file type that cannot be identified automatically, or you removed the match). **Search RetroAchievements** (or **Change match**) opens a dialog where you search by name, enter a game number or the address of its RetroAchievements page, choose **Identify again**, or **Remove match**. A removed match stays removed until you identify the game again. If more than one game fits, you pick from the list.
- **Games without a set.** A matched game that has no achievements on RetroAchievements says so. This is different from having unlocked nothing.
- **Problems.** A wrong key, an unknown username, a turned-off feature or a missing key each say what to fix and open **Settings → API keys**. If RetroAchievements cannot be reached or asks you to wait, the last saved data stays on screen with its date. When progress is not available, no percentage is shown; it is never shown as 0%.
- **Refresh.** The last result is kept on your PC and shown at once. It is checked when the page opens (at most every 15 minutes per game) and after a play session ends. **Refresh** checks right away. Achievements are never requested for every game at startup, and requests are paced to respect RetroAchievements' limits.
- **Games with more than one provider.** A game that has Steam, GOG or RetroAchievements together shows a switch with their names; each keeps its own progress and its own link.

**Achievements overview.** **Achievements** in the side menu opens an overview of every game with achievements, in place of the library: **Back** or **Esc** returns, and **Refresh** asks for the latest progress. The tiles total your games, unlocks, completed games and RetroAchievements points, for Steam, GOG and RetroAchievements together; games whose progress was never loaded say "Progress not loaded" and are left out of every total and percentage. Filter by provider (**All providers**, **Steam**, **GOG**, **RetroAchievements**) and by **All**, **Recently unlocked**, **In progress** or **Completed**. Each row shows the provider, the system, a progress bar, how many are unlocked (and how many in hardcore), the points and the last unlock; opening it goes to the game in your library, or to its RetroAchievements page when it is not in the library. **Recently unlocked** lists the newest unlocks first. A problem with one provider shows as a note and never hides the others. The Steam and GOG lists only have games whose achievements were already loaded on their game page.

**Unlock notices.** When a new unlock is confirmed by Steam, GOG or RetroAchievements, a small card appears in the bottom right corner with the achievement, the game, its points and the provider, plus **Hardcore** when it applies. At most three show at once, the rest wait their turn, and each closes after a few seconds (not while the pointer or keyboard focus is on it) or with its close button. Choosing a card opens the game. The same unlock is never announced twice, and the achievements already unlocked when a game's achievements are first loaded (or after you change accounts) are not announced. Turn them off with **Show a notice when an achievement is unlocked** under **Settings → Playtime and stats**.

Your RetroAchievements unlocks also appear in the game's [Memories](#memories-timeline), with their points; a game with more than one provider names the provider on each entry.

## Memories timeline

**Notes**, **Memories**, **Save backups**, **Launchers**, **Controller** and **Install folder** on a game's page are folded to one line with a short summary. Click the line to open or fold it; your choice is remembered and applies to every game. **Activity** shows the latest entry until you open it, and **All sessions** is there once it is open.

**Memories** on a game's page is one timeline, newest day first, with a heading for each day in your local time. A day can hold three kinds of entries:

- **Written memories** that you add with **Add memory**. You can edit or delete these, and link one of the game's screenshots to it.
- **Achievements** you unlocked that day, with icon, name, description and time. They come from Steam (see [Steam achievements](#steam-achievements)), GOG (see [GOG achievements](#gog-achievements)) or RetroAchievements (see [RetroAchievements](#retroachievements), shown with their points and a **Hardcore** mark) and only appear with an unlock date. A game with more than one provider names the provider on each entry.
- **Screenshots** of the game, as thumbnails with when they were taken. Click one to open it in the picture viewer, which also shows when it was taken.

Achievements and screenshots are shown from data GameLobbies already has. They are never saved as memories, can't be edited or deleted there, and update by themselves when you refresh achievements or remove a screenshot. A screenshot that is linked to a written memory shows with that memory and isn't listed again. Pictures whose file is missing are left out.

The date of a screenshot comes from its file name when it has a date in it (for example a Steam or Windows capture name), or else from the file's own date. When neither is known it says **Added** with the day it was added to GameLobbies instead of **Taken**. When you pick a screenshot for a new memory and haven't changed the date yet, the date becomes the day the picture was taken.

**All**, **Written**, **Achievements** and **Screenshots** filter the timeline when it has more than one kind. The first five days show, with **Show all** for the rest. Within a day, long lists are cut to 6 achievements and 8 screenshots, with **Show more** to expand them.

## Save backups

The **Save backups** section on a game's page copies that game's save files so you can go back to an earlier one. It is separate from **Export library**, which never contains save files.

**Set it up.** The quickest way is **Settings → Backup and sync → Find saves in your library**. It looks for the saves of every game in your library that isn't hidden or already set up, and lists the folders with their number of files and size. A game with one likely folder is ticked for you; one with several possible folders, a folder over 300 MB or an emulated game is not. Check the list and press **Back up**. You can also do it for one game on its page.

GameLobbies knows where about 11,000 games usually keep their saves, and offers the folder when it exists on your PC. A game is recognized by its Steam or GOG number. If it has none, or the number isn't known, its exact name is used, for example for Epic Games titles, games from other launchers and games you added yourself; the suggestion then says so. Games that run in an emulator are never matched by name. Most of these come from the community-made [Ludusavi](https://github.com/mtkennerly/ludusavi-manifest) list, built from [PCGamingWiki](https://www.pcgamingwiki.com/), and a few from BloodShed's [extra manifests](https://github.com/BloodShed-Oni/ludusavi-extra-manifests). It is part of GameLobbies, is updated with new versions, and nothing is looked up online. It can be wrong for your version, so check the folder before you use it. When a game has a folder for each account, each one is offered separately. Some games also keep saves in the Windows registry, which isn't backed up. For every other game, use **Choose folder…**. **Configure folders** adds more folders, picks the game version they belong to, and lists files to leave out, one per line: a name (`cache`), a pattern (`*.log`) or a path inside the folder (`Logs/old*`). Whole drives, Windows folders, your whole Documents or AppData folder and folders on a network share (`\\server\...`) can't be chosen. Linked files and folders inside a save folder are left out.

**Back up now** copies the files, checks the copy and adds it to **View history**. When nothing has changed, no new backup is made. A backup can hold up to 50,000 files and 20 GB.

**Automatic backups** are off until you turn on **Back up automatically** under **Settings → Backup and sync**. A backup is then made within about a minute after a game has closed, if GameLobbies tracked it (playtime tracking must be on). If any of the game's programs is still running, or GameLobbies can't tell, the backup waits and tries again for half an hour. A game without a save folder set up gets one automatically only when it is one of the few dozen games whose folder GameLobbies knows for certain; folders from the community list always wait for your choice. **Automatic backup for this game** overrides the setting for one game. Games in an emulator are backed up automatically only with **Always back up**, because memory cards and save states can be shared between games.

**Restore.** Choose a backup in the history (or **Restore…** for the latest one). The preview lists which files would be added and replaced. Files that aren't part of the backup are left alone. Close the game first: a running game blocks the restore, and when GameLobbies can't tell, it asks you to confirm. Before anything is replaced, your current files are saved as a **Before a restore** backup; if that fails, nothing is changed. To go back, restore that backup; files the first restore added stay in the folder, because they weren't part of it. If a file can't be replaced, the files already replaced are put back. If the PC or the app stops during a restore, the game's page offers **Undo the restore** or **Keep files as they are**.

**Cloud saves.** Steam Cloud and similar services work on the same files and may replace restored ones the next time they sync. GameLobbies doesn't control them, so check the store's sync state before you play.

**Linked games.** Each version keeps its own save folders and backups. Restoring one version's backup into another's folder needs an extra confirmation. When a backup with several folders goes into a save location it wasn't made from, you choose where each folder goes. Unlinking a version gives its folders and backups back to it.

**Keep and clean up.** Under **Settings → Backup and sync** you choose how many backups to keep for each game (20 at first) and a space limit (10 GB at first, 0 for none). Older backups are removed first. Pinned backups and the newest usable backup of each save location are never removed this way, so the limit can be exceeded; Settings says so when it is.

**Export and import.** **Export** writes one backup to a `.zip` file with the save files and a list of them, without any folder names from your PC. **Import…** in the history adds such a file as a pinned backup. It is checked first and never restored by itself. A backup made for another game shows a warning.

**Location.** Backups are kept in GameLobbies's data folder. **Change location…** copies them to another folder and checks the copy; the old copy stays until you choose **Delete the old copy**. Each backup is deleted there only after its copy in the current location has been checked; backups that exist only in the old location are kept. A folder that already holds other save backups is refused, unless GameLobbies has no backups yet, for example after a reinstall: then it takes them over. If the chosen drive isn't connected, backups stop with a message instead of starting over somewhere else.

**Removing a game** asks separately whether to delete its save backups. If you keep them, they stay listed under **Settings → Backup and sync**. Your real save files are never deleted.
## Statistics

**Statistics** in the side menu opens a Statistics page in place of the library, like Settings: **Back** or **Esc** returns. It is one scrolling page; the row of links under the title jumps to a section. Every game on the page opens its page, and **Back** there brings you back to Statistics at the same place. Everything is calculated from your library on this PC; nothing is sent anywhere.

**Include hidden games** (top right) is off by default: hidden games are left out of every figure. The **Hidden** tile always shows how many games you have hidden.

**Your games** are the games you played, rated or finished; the page says how many there are. A game is *played* when it has play time, a last-played date or a recorded session. A game with several ways to play (see [Linked games](#linked-games-versions-and-launch-options)) counts once everywhere. Genres, studios, platforms and release years come from the details on each game's page (IGDB first, then Wikidata); series and countries come only from IGDB. For them GameLobbies asks IGDB, in the same request as the other details, for the names of the game's collections and franchises and for the country of each company that worked on it. Details stored by version 2.16.0 or earlier don't have these yet: they are refreshed as you open games, and the Series and map sections say how many still need them with a **Fetch details** button, which fetches details for your whole library (with progress and **Cancel**, like the button in Settings). Without an IGDB key these sections say so and link to API keys. Ratings are the stars you gave on the game page. A section without anything to show is left out or says in one line what it needs.

- **Play time.** Total play time, games played and the average per played game, then a bar for each of the last 12 months; the busiest month is in the accent color and each bar shows its hours when you point at it or move to it with the keyboard. The months hold only sessions GameLobbies recorded, because Steam and GOG give totals without dates.
- **Ratings.** Your average rating, how many games you rated, and a bar for each rating from half a star to 5 stars with the number of games above it. Click a bar to list its games. **Highest rated** shows their covers, best first, then the most played.
- **Most played.** The top 5 with a bar for their time. **Show all** opens the sortable table of the 50 games with the most time (click a column heading to sort; hover the time for where it comes from).
- **Genres you play most.** How many of your games have each genre, with their average rating when some are rated. A game can have several genres. Clearly equal names from IGDB and Wikidata are merged; well-known IGDB genres are shown in your language.
- **How your taste changed.** For each year, newest first, the three genres of the games you played that year (recorded sessions) or finished (finish entries with a date).
- **Studios.** Switch between **Developers** and **Publishers**: how many of your games each made, with their average rating.
- **Platforms you played on.** A game counts on a platform only when every way to play it is on that platform. The others are counted once as "platform not known for certain".
- **Series.** The series with at least two of your games, biggest first: their covers, how many of your games they have and their average rating. A game's series are its IGDB collections and franchises; a name that is both counts once.
- **Where your games come from.** A world map of the countries of your games' developers (not the publishers): the country with the most of your games is in your accent color, countries with fewer games have less of it, and countries with none stay plain. The list beside the map has the same figures and also covers places too small to see on the map. Choose a country on the map or in the list to see its games. A game made by studios in several countries counts for each.
- **Games by decade.** For each release decade its average rating, how many games are rated, and the covers, best rated first.
- **Finished.** Completed games per year, as before, and **Finished more than once** with the number of times.
- **Play calendar.** Choose a year: each day is shaded by how long you played, in your local time on the day a session started (like Play history). Choose a day or a month to list what you played.
- **Library.** All games, Installed, Not installed, Hidden, Favorites and Total install size, played and not played, and how many games each store or custom launcher has. Install size adds up the sizes Storage has measured for installed games; installed games without a known size are counted on the tile and not guessed (run **Rescan sizes** in Storage to measure them). A game counts once, under the store or launcher shown on its card.

**Store playtime.** With a Steam Web API key (see [Steam games you own but haven't installed](#steam-games-you-own-but-havent-installed)), each import also saves the hours Steam reports for every game you own. For each game the Statistics use the larger of what GameLobbies tracked and what Steam reports, never the sum, because Steam usually already counts the hours you played through GameLobbies. **Play time** says "includes Steam playtime" when Steam's figure adds hours, and the time tooltip in the full Most played table lists both numbers. The same rule applies everywhere playtime is shown: for every game with a Steam app id (linked games use the largest figure across their Steam routes) the game page's **Play time**, the hours on the library cards and the library's **Playtime** sort use the larger of tracked and Steam time, and **Last played** (page and library sort) is the newer of GameLobbies's and Steam's last-played time. **Last two weeks** and **First played** stay GameLobbies's own. Steam's hours never change GameLobbies's tracked playtime or sessions: they are saved separately, refreshed with each Steam import (the library updates when it finishes), removed with **Remove** in API keys, and not part of backups. Playtime shown comes from Steam's own figure, so it can only be as current as the last import.

## Status and finish history

Each game can have a status, shown on its page under **Status** and in the right-click menu as **Status…**:

- **Backlog** and **Playing** are set with one click. Click again to clear it. A backlog game becomes **Playing** when you play it; turn that off with **Move backlog games to Playing** under **Settings → Playtime and stats**.
- **Completed**, **Shelved** and **Abandoned** are set by ticking **Finished**. GameLobbies never decides that a game is finished.

**Ticking Finished** asks how it ended, which session was the last one (or another date, or **I don't know**) and which hours count:

| Choice | Hours |
| --- | --- |
| As on the game page | The higher of GameLobbies' and the store's hours |
| GameLobbies only | What GameLobbies tracked itself |
| Steam only, GOG only | What that store reports |
| Steam + GOG | Both added up, if you played each version separately |
| My own number | What you type |

Hours tracked after the chosen session are taken off, so 50 hours with 4 played afterwards gives 46. You can also mark it **100%** and add a note. **Cancel** leaves everything as it was.

**Finish history** on the game page lists every time you finished the game. The pencil edits an entry, the bin deletes it. Unticking **Finished**, or **Start a replay**, sets the game to Playing and keeps the history.

The side menu has one entry for each status that has games. Completed games per year are under **Statistics → Finished**, and dated entries also appear in **Memories**. Everything here stays on this PC unless you send a game's details yourself with **Add to Backloggd** or **Log to Backloggd** (see [Backloggd logging](#backloggd-logging)). It is part of library backups. When you link two games with different statuses, the review step asks which one to keep, and both histories are kept.

## Your review

**Your review**, under **Achievements** on the game page, is a place for what you thought of a game. It saves as you type and is shown as plain text, so links and code in it do nothing. **Copy from my notes** adds your notes below it. Mark it with **Contains spoilers** if it gives away the story. The review is kept on this PC and in library backups, and is never sent by itself.

With Backloggd connected, the section also shows:
- **Not on Backloggd yet**, or that it is the same as there, with the text last seen on Backloggd and when. That text comes from your last send or read and is kept on this PC.
- **Save and send** sends the review as it is now. It becomes public on your Backloggd profile.
- **Refresh** reads the game's log on Backloggd once. It counts as a visit and never happens by itself.
- When the two texts are different, both are shown: **Keep mine and send it**, or **Use the one from Backloggd**, which replaces your text here.

When you link two games that both have a review, the review step asks which one to show. The other one comes back if you unlink them.

## Time to beat

**Time to beat** on the game page comes right after **About**. It shows IGDB's times when IGDB has them. **Search on HowLongToBeat** opens the site in your browser; GameLobbies itself never contacts HowLongToBeat. To use its times, press **Enter times** and type **Main story**, **Main + extras** and **Completionist** in hours, for example `46`, `46.5`, `46½`, `46h 30m` or `30m`. Each one is optional. **Enter** saves and **Escape** cancels.

Times you enter replace IGDB's completely and are marked **HowLongToBeat, entered by you**; the two are never mixed. **Edit** changes them and **Remove** brings IGDB's times back. Your times are kept only on this PC and in library backups. When you link two games, the kept game's times are shown; the other game's times come back if you unlink them.

## Language

**Settings → Appearance → Language** offers **Follow Windows** (the default), **English**, **العربية**, **Español** and **Français**. It changes at once, without a restart. The first-time setup asks too.

Arabic, Spanish and French are marked **Beta**: they are complete for the screens, but no native speaker has read them yet. A text that is missing is shown in English. The messages GameLobbies makes itself, such as errors, scan and sync results, the Windows dialogs that ask you to confirm a program, the tray menu and the text you share from a play session, follow the language too; the tray menu changes at once. Program paths, file names, game names and the text of a store or website stay as they are. The log and the diagnostics report are always in English. Game titles, descriptions, store names, achievements, and your own notes, reviews and collections are never translated. Changing the language changes only what you see, never your library or backups.

## Themes

GameLobbies ships with a built-in dark fallback theme. Additional themes can be loaded from HTTPS JSON or token-only CSS URLs and applied without restarting the app. Theme values are validated design tokens; remote CSS is not injected as executable stylesheet content. A theme may define its name, colors, font, corner radius, spacing, hover effect, and an HTTPS background image. Loaded theme data is cached locally for offline use.

Theme JSON example: [`themes/example.json`](../themes/example.json). CSS themes should define supported `--token-name` values inside a `:root` block.

### Colors and background

**Settings → Appearance → Colors and background** changes three things on top of any theme, so they stay when you switch themes:

- **Accent**: the theme's own color, one of eight ready-made colors, or **Custom**. If a color would be hard to read, a lighter or darker version is used and the card says so. "OK" marks and high scores stay green.
- **Background**: the theme's own, **Solid**, **Gradient** (two colors and a direction) or **Wallpaper**. Solid and gradient colors are also adjusted when text would be hard to read on them. The game page keeps a plain background, because its banner fades into it.

A wallpaper is a PNG, JPEG or WebP picture of at most 20 MB. GameLobbies keeps its own copy (made smaller if it is larger than 4K, without the details stored in the picture) and never changes your file. **Darken** sets how much of the theme color lies over it; below 85%, small text can be hard to read on bright pictures. **Remove wallpaper** deletes the copy. A library backup remembers that you use a wallpaper but doesn't contain the picture: on another PC the theme background shows until you choose it again.

- **Logo**: the **GameLobbies** name at the top of the side menu and the **GL** mark (collapsed menu and first-time setup) always share one look. **Match accent** (the default) follows the accent you chose and looks exactly as before with the normal green. **Original green** is always the old green. **Solid** and **Gradient** use colors you pick (a gradient also has a direction), and a color that would be hard to see on the menu is shown a little lighter or darker, and the card says so. **Picture** fills the letters with your image, under a light layer so they stay readable. The picture is imported like a wallpaper (PNG, JPEG or WebP, at most 20 MB, a fresh copy without hidden details, at most 1024 x 1024), and **Remove picture** deletes the copy. If the picture file is missing, **Match accent** is shown. The app icon, tray icon and installer stay green. A library backup remembers the logo choice but not the picture.

Changes show at once. **Reset** goes back to the theme's look, with the logo on **Match accent**. Library backups made from 2.5.0 on can't be read by older versions.

### Theme repository

**Settings → Appearance → Theme repository** lists ready-made themes. Press **Browse themes** to load the list, then **Apply** on a card; the colours on each card show what the theme looks like. The built-in list comes from this project's [`themes`](../themes/index.json) folder. To use another list, paste its HTTPS address into **Index address**; **Use the default index** goes back.

An index is a small JSON file: `{ "version": 1, "themes": [{ "name", "author", "description", "file" }] }`. Each `file` is the name of a theme file (JSON or token-only CSS) in the same folder as the index. Only listed files in that folder are fetched, and they are checked the same way as any remote theme, so a theme can only change colours, corners, spacing, the font and the hover effect. Nothing is run. The address must be HTTPS on a public website name (no IP addresses or local names). The list is only fetched when you press **Browse themes** or **Apply**.

## Local data


The SQLite database is managed by `src-tauri/src/db.rs` and is stored in `%APPDATA%\app.gamelobby.desktop`, together with cached cover art. On first launch, GameLobbies copies an existing library and custom covers from the earlier Electron build (`%APPDATA%\game-lobby`), leaving the original untouched; re-enter API keys once, because keys encrypted by the Electron build can't be read. It uses write-ahead logging and foreign-key checks. JSON backups include game metadata, launch routes, settings, emulator profiles, custom launchers and play session history with notes, but never API keys.

GameLobbies has no telemetry and no account of its own. It contacts the internet only for the features you use: the services listed under [Data sources and terms](../README.md#data-sources-and-terms), remote themes you add, and update checks against GitHub.

For development, debug builds honour `GAME_LOBBY_DATA_DIR` (an absolute folder) to use a separate data folder. Release builds ignore it.
