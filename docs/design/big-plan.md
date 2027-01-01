# GameLobbies: the big plan

Only what is still to do. Finished parts are removed from here; what was built, and the decisions behind it, is in
`big-plan-progress.md` and `CHANGELOG.md`.

## Overview

| Order | Feature | Size | Why | Version |
| --- | --- | --- | --- | --- |
| 1 | Console view and controller (Part 4), steps 4 to 7 | Large | A second full interface, as version 3. Nothing blocks it | 3.0.0 |
| 2 | Backloggd import (Part 2b) | Small | One import window, no new data. Waits for a real export file | Next last number |
| Later | Backloggd: several logs, replays and time to master (Part 2b) | Small | Waits until the first real sends went well | Next last number |

The parts keep their old numbers, so older notes still match.

### Sizes and versions

Each finished feature gets its own version, and its size decides which number goes up.

- **Small** raises the last number: a fix, a rename or one small addition to an existing screen.
- **Medium** raises the middle number: a new feature with its own settings, data or screens.
- **Large** raises the first number: it changes the whole app or adds a whole new way to use it.

The numbers assume this order. If a feature is skipped, the next one counts on from the last version
used. If only part of a large feature is finished but it is useful, it counts as medium.

## Part 2b: Filling in Backloggd, what is left

**Log to Backloggd** on the game page, **Add to Backloggd** in the finish panel, sending **Your review** and **Use
Backloggd's status** are built in 2.15.0. How sending works, and what is known about the real form, is in
`big-plan-progress.md`.

- [ ] **First real send:** the checks under "Backloggd" in `docs/MANUAL-CHECKS.md`, on a game you don't mind changing.
  The tests only use a simulated page.
- [ ] **Backloggd import.** Choose a CSV file, see the matches, then confirm. Existing statuses, ratings and notes are
  never overwritten, and games you don't have are listed and skipped. This needs a real export file first, as Backloggd
  has no official export.
- [ ] **Several logs and replays.** A game with more than one log isn't filled in today. A second finish needs its own
  log, and how the site creates one is not known. The first finish must never be overwritten.
- [ ] **Time to master.** It is only in the editor's Time Tracker tab, which GameLobbies doesn't open.

## Part 3: Languages, what is left

All screens are translated into Arabic, Spanish and French. All three stay marked **Beta**.

- [ ] **Review by fluent speakers** (step 7). You read Arabic and found it good enough for Beta. Spanish and French
  still need a reader.
- Possible later: achievement texts in other languages from Steam, and a translated installer, user guide, changelog
  and website.
- Done when: no message stays in English on a translated screen, and changing language never changes saved data, file
  names, backups or what is sent to other services.

## Part 4: Console view and controller (version 3)

Steps 1 to 3 are done: built in 2.14.0 and tested by you with a real controller. The view itself comes next.

A full-screen view for the sofa or a handheld: a row of large covers, the selected game's artwork
behind it, and everything in it usable with a controller. It is GameLobbies' own design and code. No
code, sounds, logos or button artwork come from One Game Launcher's MYUI pages or from a console maker.

### What you get

- Open it with **F11**, the **Console view** button in the side menu, or **View + Menu** together on
  the controller. It can also open by itself when GameLobbies starts.
- Pick a game, press **A**, play, and come back to the same game when it closes.
- Works with a controller, keyboard, mouse or touch. Button icons follow what you used last: Xbox,
  PlayStation, Nintendo or keyboard.

#### The screen

```text
 12:45                 < Recent | Favorites | All | Steam | My collection >          80%

                           (selected game's artwork, full screen)

  GAME LOGO or title
  Steam · 42 h played · last played yesterday
  [ Play ]  [ Details ]  [ Options ]

  [cover] [COVER] [cover] [cover] [cover] [cover] [cover] ->

  (A) Play    (X) Favorite    (Y) Search    (B) Back    (Menu) Options
```

- **Tabs:** Recent, Favorites, All, Backlog and Playing, then your collections, stores and
  launchers. Empty tabs are left out.
- **Details:** description, playtime, last played, achievement progress and controller support.
- **Options:** choose the version or emulator to play, favorite, hide, go to the game's normal page.
- **Clock**, plus the battery level on devices that have a battery.

It follows your theme, motion settings and **Show only installed games**. Hidden games stay hidden.

### Controls

| Action | Xbox | PlayStation | Nintendo | Keyboard |
| --- | --- | --- | --- | --- |
| Move | D-pad or left stick | same | same | Arrow keys |
| Select / Play | A (bottom) | Cross (bottom) | A (right) | Enter |
| Back | B (right) | Circle (right) | B (bottom) | Esc |
| Favorite | X (left) | Square (left) | Y (left) | F |
| Search | Y (top) | Triangle (top) | X (top) | Ctrl+K |
| Previous / next tab | LB / RB | L1 / R1 | L / R | Page Up / Page Down |
| Previous / next letter in All | LT / RT | L2 / R2 | ZL / ZR | Home / End |
| Options | Menu | Options | + | O |
| Open console view | View + Menu | Create + Options | − and + | F11 |

- On a Nintendo controller **A** selects and **B** goes back, as on a Switch, even though those two
  buttons sit the other way round from Xbox. Favorite and Search keep their position.
- Holding a direction repeats, and speeds up in long lists.
- **Back** on the main screen offers **Return to desktop view** or **Quit**. It never closes at once.
- **Settings → Appearance → Console view:** button icons (automatic, Xbox, PlayStation, Nintendo) and
  **Swap select and back**.

#### Button icons

- One set each for Xbox, PlayStation, Nintendo and keyboard, in `src/renderer/button-icons.tsx`.
- The Nintendo set: **A, B, X, Y, L, R, ZL, ZR, +, −**, the D-pad and the left stick.
- Drawn by us as simple one-color SVG shapes that follow the theme. No official artwork, logos or
  brand colors, and nothing to download.
- "Automatic" looks at the controller's maker ID (`045e` Xbox, `054c` PlayStation, `057e` Nintendo)
  and uses the Xbox set when it can't tell. Many other brands report themselves as Xbox, so the
  setting can be changed by hand.
- Each icon has a spoken name for screen readers, such as "ZL button".

### What exists today

| Piece | Today | Consequence |
| --- | --- | --- |
| Controller input | None; the app only stores each game's controller support | New, but needs no new dependency: the browser's Gamepad API |
| `App.tsx` keyboard handler | Handles arrows, Enter and Esc for the library | Must be off while console view is open, or each press counts twice |
| Starting a game | `launch()` in `App.tsx`, `library_launch`, `LauncherWaitDialog` | Reuse the same route choice and checks; only the dialog needs controller support |
| PlayStation copies | `isConsoleRoute`; `defaultRoute` avoids them | A game with only such copies shows **Not on this PC** instead of Play |
| Artwork | `lobby.art.get(gameId)` per game | Can contact art services, so wait until you stop on a game |
| `minimizeOnLaunch` | Minimizes the window after Play; the page is then put to sleep (`idle.rs`) | Coming back must be done in Rust, since a sleeping page can't do it |
| End of a game | `tracker.rs` already has a list of ended games (`tick.ended`) | The place to trigger the return |
| Full screen | Only minimize, maximize and close exist | One new command |
| Windows confirmation dialogs | Used for launch options, emulators, uninstall and others | Can't be relied on with a controller, so those actions stay in desktop view |

### Steps

#### 1. Prove controller input

Before building the view, test the Gamepad API in the real WebView2 window with an Xbox, a
PlayStation and a Nintendo Switch Pro controller: detection, button order, disconnecting, returning from a game, and waking from sleep.
For Joy-Cons, check a pair and a single one. If it is unreliable, read XInput from Rust instead. That covers Xbox-compatible controllers only.

#### 2. Controller input

- `src/shared/gamepad.ts`: pure and tested. Turns button and stick states into actions, with a stick
  dead zone, hold-to-repeat, the Nintendo select/back order and the swap setting.
- `src/renderer/use-gamepad.ts`: reads controllers only while one is connected **and** the window is
  in front, so playing a game never moves the menu behind it.
- After starting, switching window or returning from a game, wait until every button is released.
  Otherwise the press that closed a game could start another.
- Add the button icons, and change them when another kind of controller is used.
- Any connected controller can be used. When one disconnects, show a short message.

#### 3. Full screen

- New command `window_set_fullscreen(on)`, registered in `command_list.rs`, `lib.rs` and
  `capabilities/default.json`.
- Leaving returns to the earlier size, or to maximized. Use the screen the window is on.

#### 4. The view

- `src/renderer/console-view.tsx` and `console-view.css`, shown instead of the normal layout. Move the
  list, filter and launch logic it needs out of `App.tsx` into shared helpers, so both views agree.
- `src/shared/console-nav.ts`: pure and tested. Decides where focus goes between tabs, row, buttons
  and panels, and remembers the position in each tab.
- Draw only the covers near the screen (the app's virtual list), so thousands of games stay smooth.
- Load artwork after about 250 ms on a game, keep recent results, and ignore late answers. Without
  artwork, use a blurred cover, or the background chosen in Settings. Darken it enough for text to stay readable on a white image.
- One visible focus at all times, labels for screen readers, and text readable from a distance:
  at least 20 px on a 1080p screen, scaled for 4K and handhelds.

#### 5. Search

A small on-screen keyboard for the controller, with results updating as you type. It has a layout for
each of the four languages. A real keyboard
types directly. It uses the same search as the library.

#### 6. Starting and coming back

- Play uses `library_launch`. Errors and "launcher isn't running" appear as panels that a controller
  can use, and pressing A twice starts a game once.
- **Return to console view when the game closes** (on by default). Rust remembers a game started from
  console view and, when the tracker says it ended, wakes and shows the window on that game.
- It returns only for that game, never while another tracked game is running, and not if you closed
  or left console view yourself in the meantime.
- Windows may refuse to bring a window to the front. The taskbar button then flashes instead.

#### 7. Settings and documents

- New settings: `consoleOnStart` (off), `consoleReturn` (on), `controllerButtons` (automatic) and
  `controllerSwapConfirm` (off, relative to that controller's normal order), with strict checks and defaults for existing libraries.
- **Launch on boot** still starts quietly; console view then opens when you first show the window.
- Update the user guide, changelog and manual checks.

Steps 2 and 3 can be built separately. Steps 4 to 6 depend on both. Each step is its own commit.

### Limits

- **The Xbox or PS button** can't be used: Windows and Steam keep it for themselves.
- **A single Joy-Con** held sideways may not work in the first version.
- **Controllers without a standard layout**, mostly older ones, may not work in the first version.
- **Steam's desktop controller layout** can turn presses into mouse and keyboard input as well, so an
  action may happen twice. The guide will explain how to turn it off for GameLobbies.
- **Returning after a game** needs playtime tracking on and a game the tracker can recognize.
- **Store launchers** such as Steam or EA may show their own windows, which GameLobbies can't control.
- **Desktop view** responds to the controller only for opening console view. Settings, adding games,
  covers and save backups stay there.
- No sounds, vibration, video backgrounds or changeable layouts in the first version.
- Versions before this one refuse a library backup that contains the new settings.

### Done when

- From opening to playing and back, every step works with only a controller. The same is true with
  only a keyboard.
- Nothing in the view opens a Windows dialog or leaves you without a way back.
- Controller presses during a game change nothing in GameLobbies.
- Moving through 5,000 games stays smooth, and a fast scroll doesn't request art for every game.
- Unplugging and reconnecting a controller works at any moment.
- Each controller kind shows its own icons, and the icon shown always matches the button to press.
- It is usable at 1280 x 800, 1920 x 1080 and 4K, with every theme and with motion reduced or off.
- With console view closed and no controller connected, nothing runs in the background for it.

## Checks for every part

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`
- `npm run typecheck`, `npm run test:web`, `npm run build:web`
- New on-screen text goes into all four language files, and new screens are checked in Arabic too.
- An independent review of every change to data, linking, backups or what
  is sent to Backloggd.
- New entries in `docs/MANUAL-CHECKS.md`, tried on a throwaway library (`GAME_LOBBY_DATA_DIR`):
  - **Part 2b:** finishing, shelving and abandoning a test game on a real Backloggd account.
  - **Part 4:** real Xbox, PlayStation and Nintendo controllers over USB and Bluetooth, a Steam game,
    a direct `.exe`, an emulator, a launcher that has to open first, two screens, sleep and wake.
- `CHANGELOG.md` and `docs/USER-GUIDE.md` updated with each part.

## Choices made here, open to change

| Choice | Default in this plan | Alternative |
| --- | --- | --- |
| Statuses | Backlog, Playing, Completed, Shelved, Abandoned | Add Backloggd's Retired, Played and Wishlist |
| Values already on Backloggd | Shown, and replaced only when ticked | Always replace, or never replace |
| Hours sent to Backloggd | As on the game page | GameLobbies, Steam or GOG only, for every game |
| Console view opens at start | Off | On |
| Coming back after a game | On | Off |
| Layout | Covers at the bottom, like the MYUI "PSB" page | Covers at the top, or a grid |
| Controller in desktop view | Only opens console view | Move through the normal library too (more work) |
| Select on Nintendo controllers | A, on the right | The bottom button, as on Xbox |
