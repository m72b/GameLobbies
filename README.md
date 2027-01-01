<p align="center">
  <img src="src-tauri/icons/128x128.png" width="96" height="96" alt="GameLobbies logo">
</p>

<h1 align="center">GameLobbies</h1>

<p align="center">
  A fast, free and open-source game library and launcher for Windows.<br>
  All your games, from every store, emulator and folder, in one place.
</p>

<p align="center">
  <a href="https://github.com/m72b/GameLobbies/actions/workflows/ci.yml"><img src="https://github.com/m72b/GameLobbies/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/m72b/GameLobbies/releases"><img src="https://img.shields.io/github/package-json/v/m72b/GameLobbies?label=version" alt="Version"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-blue" alt="License: GPL-3.0"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078d4" alt="Platform: Windows 10 and 11">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%202-dea584" alt="Built with Rust and Tauri 2">
</p>

<p align="center">
  <img src="docs/images/library.jpg" alt="The GameLobbies library: a side menu with stores and counts, and a grid of game covers" width="900">
</p>
Used My own Pictures and didn't use some random pictures

## About

GameLobbies brings the games you already own into one library: Steam, Epic, GOG, Battle.net, Xbox and other store games, your own PC games, custom launchers and emulator ROM folders. It shows them as a cover-art grid, launches each one through the right store, emulator or launcher, and keeps track of your playtime, all on your own PC.

GameLobbies is **my first Rust project**. It started as an Electron app and was rebuilt with a Rust backend on [Tauri 2](https://tauri.app/), which made it much lighter: the installer is about 6 MB instead of 125 MB, and it uses less memory. I'm still learning Rust, so feedback, issues and pull requests are very welcome.

> **Bring your own games.** GameLobbies does not include, download or link to games, ROMs, BIOS or firmware files, or emulators. It only finds and launches what you have installed or own yourself.

## Highlights

**One library**
- Finds installed games from Steam, Epic Games, GOG, Xbox / Microsoft Store, EA app, Battle.net, Ubisoft Connect, Amazon Games, itch.io, Rockstar Games, Riot Games, HoYoPlay, Wargaming, Humble App, IndieGala, Legacy Games, Big Fish Games, Game Jolt, Meta Quest and Google Play Games automatically.
- Optional store sign-ins add the games you own but haven't installed, with their playtime: **Steam** (in your browser), **GOG** (in your browser) and **Battle.net**.
- Scans your own game folders and emulator folders: 23 known emulators and 24 systems, with ROMs matched to the right emulator.
- Custom launchers with your own name, icon, colour and start mode, including launchers that must be open and signed in before a game starts.
- Link several entries into one game (the same game from two stores, or editions like Minecraft Java and Bedrock), each with its own name and launch options.
- A side menu with every view and store and their game counts, search, favourites, a recently added shelf, a storage view with install sizes, and a library health check for missing files and duplicates.

**Rich game pages**

<p align="center">
  <img src="docs/images/game-page.jpg" alt="A game page: hero art and title, the Play bar with playtime, and the activity list" width="900">
</p>

- Cover art, heroes and logos from SteamGridDB, including animated art.
- Descriptions, genres, developers, ratings, screenshots and time to beat from IGDB.
- Built in, with no key: release dates, platforms, developers, publishers and genres from Wikidata, a short description from Wikipedia, and free logos (and covers where a free one exists) from Wikimedia Commons, each credited.
- A screenshot wall, your own score, notes and memories, and controller details.
- Achievements: official Steam and GOG achievements, and RetroAchievements for your ROM games (with your own free key), with progress, points, hardcore marks and an overview of all your games.

**Playtime and statistics**

<p align="center">
  <img src="docs/images/statistics.jpg" alt="The Statistics view: a bar for each store with its share of the library" width="740">
</p>

- Tracks play sessions for games you launch and for games you start elsewhere, including ROMs opened in an emulator.
- Notices when you play a game that isn't in your library and offers to add it, with the time you already played.
- Steam and GOG hours are added to every game they know: each game shows the larger of GameLobbies's own time and the store's, and the activity list says how much came from the store.
- **Statistics**: an overview of your library, what you have and haven't played, your top playtime and how many games each store has.
- Full play history with exact times, corrections, a journal per session, and sharing as text or Markdown.
- Optional: logs your finished sessions in your own Backloggd journal automatically, and fills in a game's log there (status, rating, dates, hours, review) when you choose to.

**Fits your PC**
- A calm dark interface where the cover art brings the colour, readable at any window size: the side menu folds into icons in a smaller window.
- Launch on boot, minimize to tray and close to tray, so playtime tracking keeps running in the background.
- Collections you make yourself, also usable as tags, with a list in the side menu.
- Themes (with a built-in theme repository), a choice of grid density and how much motion you want, and a first-time setup that asks only what it needs.

**Built to be safe**
- Your library, playtime and settings stay on your PC. There is no GameLobbies account and no telemetry.
- Store passwords go only to the store: Steam and GOG sign in on their own websites in your browser, and Battle.net in a private window. What GameLobbies keeps from a sign-in, and every API key, is encrypted with Windows DPAPI and never logged or shared.
- The interface can never choose which program GameLobbies runs: programs and folders come only from Windows file pickers, and new launch settings are confirmed in a Windows dialog.
- The library database is checked at every start and repaired automatically if it is damaged.
- Updates are signed and verified before they install.

## Installation

1. Download `GameLobbies_<version>_x64-setup.exe` from the [releases page](https://github.com/m72b/GameLobbies/releases).
2. Run it. It installs for your Windows user only and needs no administrator rights.

Windows 10 and 11 already include the WebView2 runtime that GameLobbies uses.

**Updating:** use **Settings → About and updates** inside the app; it installs over the old version and keeps your library. If you run a newer installer by hand instead, your library is also kept, as long as you leave **Also delete my library and settings** unticked.

**Coming from Game Lobby:** GameLobbies was called Game Lobby up to 0.9.0. Updating, in the app or with the installer, replaces the old install and keeps your library, settings and accounts.

The installer is not yet signed with a code-signing certificate, so Windows SmartScreen may show a warning the first time. Choose **More info → Run anyway** if you trust the download. App updates are signed separately and verified by the app before they install.

## Getting started

1. Open GameLobbies. A short setup asks which stores you use and whether to sign in to them or only read their installed files; every step can be skipped.
2. Installed store games are found on the first scan. Add your own game and emulator folders in **Settings → Library folders**.
3. Optionally, add API keys for cover art and game details (see below).
4. Press **Play** on any game. GameLobbies minimizes while you play and records the session.

See the [user guide](docs/USER-GUIDE.md) for store accounts, emulators, custom launchers, linked games, play history, statistics, themes and more.

## Store accounts

Signing in is optional; installed games are always found without it.

| Store | How you sign in | What it adds |
| --- | --- | --- |
| Steam | Steam's own page in your browser; with a free Steam Web API key | Games you own but haven't installed, and Steam's playtime |
| GOG | GOG's own page in your browser, then paste the address GOG shows | Owned games and GOG's playtime |
| Battle.net | Battle.net's page in a private GameLobbies window | The games on your account |

GOG and Battle.net have no official sign-in for other apps, so GameLobbies signs in the way their own launchers and websites do; they could stop that at any time. **Settings → Accounts** shows each account, syncs it and signs out (which removes the not-installed games it added). Xbox and Epic Games sign-in will come later; their installed games are found already.

## Optional API keys

Four optional features use free keys that **you** create. They are stored on your PC, encrypted for your Windows user, and are never shared or included in backups. GameLobbies never ships a shared key.

| Feature | What you need | Where to enter it |
| --- | --- | --- |
| Cover art, heroes and logos | A free [SteamGridDB API key](https://www.steamgriddb.com/profile/preferences/api) | **Settings → API keys** |
| Game details, screenshots and time to beat | Your own [Twitch developer application](https://dev.twitch.tv/console) (Client ID and Client Secret) for IGDB | **Settings → API keys** |
| Steam games you own but haven't installed, Steam playtime, and Steam achievements | A free [Steam Web API key](https://steamcommunity.com/dev/apikey), with your Steam profile's game details set to Public | **Settings → API keys** |
| Achievements and progress for ROM games (RetroAchievements) | Your RetroAchievements username and its [Web API key](https://retroachievements.org/controlpanel.php) | **Settings → API keys** |

Settings opens inside the main window (the gear in the side menu, or **Ctrl+,**; **Esc** goes back). **Settings → API keys** lists all four keys with what each unlocks and whether it is set; **Add keys** opens a side sheet with every key at once, with links and short steps. Keys you have set can be changed or removed there.

Without any key, GameLobbies still fills in game details from **Wikidata** (facts, CC0), **Wikipedia** (the first paragraph of the article, CC BY-SA 4.0, credited with a link, only when IGDB has none) and **Wikimedia Commons** (free logos and covers with their author and licence; never fair-use images). It only fills what is missing, IGDB's details come first, and it can be turned off with **Use Wikipedia & Wikidata (no key needed)** in **Settings → API keys** or **Settings → Playtime and stats**. See the [user guide](docs/USER-GUIDE.md#game-details-from-wikipedia-and-wikidata-no-key).

Keep your keys private: don't paste them into issues, screenshots or logs. **Copy diagnostics** in **Settings → About and updates** leaves them out.

RetroAchievements only receives your username, your key and game numbers. GameLobbies identifies a ROM by reading the file on this PC and comparing its checksum with a game list it downloads; ROM files, names, paths and checksums are never uploaded. See the [user guide](docs/USER-GUIDE.md#retroachievements).

## Supported stores

| Store | How games are found |
| --- | --- |
| Steam | Installed games from `appmanifest_*.acf` files; with a sign-in and your own key, also owned games that aren't installed |
| Epic Games | Installed games from the Epic Games Launcher manifests |
| GOG | Owned games from the local GOG Galaxy database, with install state; with a sign-in, every game on your account |
| Battle.net | Installed games from Windows records; with a sign-in, every game on your account |
| EA app, Ubisoft Connect, Amazon Games | Installed games from Windows registry and uninstall records |
| itch.io | Installed games from the itch app folders |
| Rockstar Games, Wargaming | Installed games from Windows uninstall records |
| Riot Games | Installed games from the Riot Client's records |
| HoYoPlay, Legacy Games, Big Fish Games | Installed games from the Windows registry |
| Humble App, IndieGala, Game Jolt | Installed games from each app's own list |
| Meta Quest | Installed PC VR games from the Meta Horizon Link (Oculus) libraries |
| Google Play Games | Installed Android games, from the Start menu shortcuts Google Play Games on PC makes |
| Xbox / Microsoft Store | Installed game packages (best effort) |

Each store can be turned off in **Settings → Libraries**.

## Privacy and data

- Everything is stored locally in `%APPDATA%\app.gamelobby.desktop`: the library database, cached artwork, screenshots and logs.
- GameLobbies only goes online for the features you use: store accounts you sign in to, Backloggd if you connect it, the Steam Web API (your owned games, playtime and achievements, with your own key), the RetroAchievements Web API (your achievements and progress, with your own key; only your username, key and game numbers are sent), SteamGridDB, IGDB, Wikidata, Wikipedia and Wikimedia Commons (unless turned off), the Steam artwork CDN, themes you add, and update checks on GitHub.
- JSON backups include your games, settings, emulators, custom launchers, play history and the Steam App IDs and RetroAchievements games you chose for achievements, but never API keys or store sign-ins.

### Data sources and terms

Each service is used under its own terms:
- **SteamGridDB** artwork belongs to its creators and is for personal, non-commercial use under the [SteamGridDB Terms of Use](https://www.steamgriddb.com/terms).
- **Wikidata** facts are CC0; **Wikipedia** text is CC BY-SA 4.0 and shown with *From Wikipedia*, a link to the article and the licence; **Wikimedia Commons** images are used only under public domain, CC0, CC BY or CC BY-SA and are shown with their author, licence and file page. Requests identify GameLobbies with a descriptive User-Agent and follow Wikimedia's API etiquette (one request at a time, `maxlag`, caching).
- **IGDB** data is requested with your own Twitch application under the [Twitch Developer Services Agreement](https://www.twitch.tv/p/legal/developer-agreement/) and IGDB's terms, and is shown with an "IGDB.com" attribution.
- **Steam** store artwork belongs to Valve and the games' publishers.
- **RetroAchievements** data and badge images belong to RetroAchievements and its community. They are requested with your own key under RetroAchievements' terms and are cached only on your PC.

GameLobbies does not contact HowLongToBeat; that button only opens its search page in your browser, and times you type in from it stay on your PC. It contacts Backloggd only if you connect your account, to log your own play sessions and the details of a game you choose to send; otherwise the Backloggd button only opens a search in your browser. Backloggd has no official way for apps to do this, so check its terms before you connect. Downloaded artwork is cached only on your PC and is never committed to this repository or bundled in the installer.

## Building from source

**Requirements:**
- Node.js 24;
- Rust via `rustup` (the toolchain version is pinned in `rust-toolchain.toml`);
- the Visual Studio C++ Build Tools.

```bash
npm install
npm run dev        # run the app with hot reload
npm test           # Rust unit tests
npm run test:web   # TypeScript tests
npm run build      # release build and NSIS installer
```

`npm run build` makes an unsigned installer in `src-tauri/target/release/bundle/nsis` and needs no signing key. Only the release workflow signs updates; see [docs/RELEASING.md](docs/RELEASING.md).

### Tech stack

| Part | Technology |
| --- | --- |
| Backend | Rust, Tauri 2, SQLite (rusqlite), reqwest, the Windows API |
| Interface | React 19, TypeScript, Vite, Tailwind CSS 4, running in WebView2 |
| Tests and CI | Rust unit tests, Node test runner, GitHub Actions |

### Project layout

| Path | Contents |
| --- | --- |
| `src-tauri/src/` | Rust backend: commands, database, scanners, launchers, play tracking |
| `src-tauri/src/importers/` | One importer per store |
| `src-tauri/src/accounts/` | Store sign-ins and account syncs |
| `src-tauri/src/wikimedia/` | Game details from Wikidata, Wikipedia and Wikimedia Commons |
| `src/renderer/` | React interface |
| `src/shared/` | Types and helpers shared by the interface, with their tests |
| `docs/` | User guide, release process, design notes and manual test checks |

## Contributing

Bug reports, fixes and new store integrations are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for setup, checks and ground rules: no games, ROMs, artwork or secrets in the repository.

Please report security problems privately, as described in [SECURITY.md](SECURITY.md). Changes are listed in the [changelog](CHANGELOG.md).

## License

GameLobbies is licensed under the [GNU General Public License v3.0](LICENSE) (GPL-3.0-only). You may use, modify and redistribute it under that license; if you distribute a modified version, you must keep the same freedoms and share its source code. Third-party dependencies keep their own licenses.

## Trademarks

GameLobbies is an independent project. It is not affiliated with or endorsed by Valve, Epic Games, GOG, Microsoft, Ubisoft, Electronic Arts, Blizzard, Amazon, itch.io, Rockstar Games, Riot Games, HoYoverse, Wargaming, Humble Bundle, IndieGala, Legacy Games, Big Fish Games, Game Jolt, Meta, Twitch, IGDB, SteamGridDB, the Wikimedia Foundation, Playnite, One Game Launcher, or any emulator project. Store names and logos are trademarks of their owners and are used only to identify the stores GameLobbies works with. Store icons come from [Simple Icons](https://simpleicons.org/) (CC0).

## Acknowledgements

- [Playnite](https://playnite.link/) inspired the idea of one library for every store. GameLobbies includes none of its code or assets.
- Cover art comes from the [SteamGridDB](https://www.steamgriddb.com/) community, and game details from [IGDB.com](https://www.igdb.com/), [Wikidata](https://www.wikidata.org/), [Wikipedia](https://en.wikipedia.org/) and [Wikimedia Commons](https://commons.wikimedia.org/).
- Save folder suggestions: source [PCGamingWiki](https://www.pcgamingwiki.com/) and its contributors, through the [Ludusavi manifest](https://github.com/mtkennerly/ludusavi-manifest) by Matthew T. Kennerly and, for a few more games, the [extra manifests](https://github.com/BloodShed-Oni/ludusavi-extra-manifests) by BloodShed (both [MIT License](docs/THIRD-PARTY-NOTICES.md)).
- The [Quantico](https://fonts.google.com/specimen/Quantico) font by Matthew Desmond is bundled through [`@fontsource/quantico`](https://fontsource.org/fonts/quantico) under the [SIL Open Font License 1.1](https://openfontlicense.org/).
- The app icon uses letter shapes from [Roboto](https://fonts.google.com/specimen/Roboto) (Apache License 2.0).
