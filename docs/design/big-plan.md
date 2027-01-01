# GameLobbies: the big plan

Only what is still to do. Finished parts are removed from here; what was built, and the decisions behind it, is in
`big-plan-progress.md` and `CHANGELOG.md`.

## Overview

| Order | Feature | Size | Why | Version |
| --- | --- | --- | --- | --- |
| 1 | Small fixes from the 2.8.0 review | Small | Spacing, order and wording | 2.8.1 |
| 2 | Blocked games and PlayStation sync by hand | Medium | New data and a list in Settings | 2.9.0 |
| 3 | Colors for the in-app logo | Medium | New settings and a picture import | 2.10.0 |
| 4 | HowLongToBeat times entered by hand | Medium | New data, shown before IGDB | 2.11.0 |
| 5 | Console view and controller (Part 4) | Large | A second full interface and a new way to control the app | 3.0.0 |
| Later | Filling in Backloggd (Part 2b) | Medium | Changes what is sent to an outside site | Next middle number |
| Later | Backloggd import (Part 2b, step 10) | Small | One import window, no new data | Next last number |
| Later | Messages made in Rust, translated (rest of Part 3) | Medium | Touches nearly every backend file | Next middle number |

The parts keep their old numbers, so older notes still match.

### Sizes and versions

Each finished feature gets its own version, and its size decides which number goes up.

- **Small** raises the last number: a fix, a rename or one small addition to an existing screen.
- **Medium** raises the middle number: a new feature with its own settings, data or screens.
- **Large** raises the first number: it changes the whole app or adds a whole new way to use it.

The numbers assume this order. If a feature is skipped, the next one counts on from the last version
used. If only part of a large feature is finished but it is useful, it counts as medium.

## Next patch (2.8.1)

Small fixes from testing 2.8.0. Not built yet.

- [ ] **Collections on the game page:** the collection name is a small label and the **Edit** button under it is much
  larger, and the two touch. Scale them to match, with even space between them. Check it with no collection, one,
  and several that wrap onto a second line, and in Arabic.
- [ ] **Sign-in explanation in Settings → Accounts:** the long text about how each sign-in works takes up a lot of room
  in the middle of the page. Move it to the very bottom, below all the store and Backloggd cards. Keep the whole
  text, as it explains where passwords and sign-ins go. Check it in Arabic too.
- [ ] **Updates card (Settings → About and updates):** the **Check for updates** button touches the line of the switch
  below it. Scale and space the two evenly.
- [ ] **Game page links:** move **View on IGDB**, **Wrong game? Search IGDB**, **Wrong item? Find on Wikidata** and the
  data credits from under "Time to beat" to the very bottom of the page. The credits must stay visible.
- [ ] **"Use these hours for all games" (finish panel):** unclear. Say what it does, for example "Always start with
  Steam's hours", with a short line that it only picks the starting choice and changes no saved hours.
- [ ] **Covers that can't be loaded (seen in the log, not reported):** about 33 covers give "not found" or "too large"
  and are tried again four times after every start. Stop retrying these two errors, as they won't fix themselves.

## Next features (from the 2.8.0 review)

Planned, not built. Each gets its own version, before the console view (3.0.0).

### PlayStation entries that come back (medium, 2.9.0)

The PlayStation account also lists apps such as YouTube and music players. After you remove one, the next account
sync adds it again. The list GameLobbies reads doesn't say which entries are apps, so it can't filter them for certain.

- **Block on removal:** removing a game that came from a store or account asks: **Remove**, **Remove and block**, or
  **Cancel**. A blocked game is not added again by any sync or scan. Remember it by the store's own id, not by name.
- **Undo:** a **Blocked games** list in **Settings → Accounts**, with **Allow again** for each entry.
- **PlayStation syncs only by hand:** library scans skip it. It syncs once right after signing in, and after that only
  with **Sync now**. The account row says so and shows when it last synced.
- Blocking works for all stores. Games from your own folders keep the existing **Ignored** list.
- Data: one added table, included in library backups. A game that is linked to others is blocked only for the entry you
  remove. Needs an independent review, as it changes what syncs add.
- Done when: a blocked entry stays away after a sync, a scan, a restart and a restored backup; **Allow again** brings it
  back at the next sync; a library scan doesn't contact PlayStation.

### Colors for the in-app logo (medium, 2.10.0)

With a purple accent, the green GameLobbies name clashes. This covers the name at the top of the side menu, the **GL**
mark when the menu is collapsed, and the mark in the first-time setup. The app icon, tray icon and installer stay green.

- New **Logo** row in **Settings → Appearance → Colors and background**: **Match accent** (default), **Original green**,
  **Solid**, **Gradient** (two colors and a direction) and **Picture**.
- With the normal green accent, **Match accent** looks exactly as today.
- **Picture** fills the letters with your image. It is imported like the wallpaper: a fresh copy without hidden photo
  details, and cleaned up when it is replaced.
- Keep the letters readable: the same contrast rule as the accent, and a light outline or darkening for pictures.
- One setting for the name and the mark, so they always match. **Reset** returns to **Match accent**.

### Time to beat from HowLongToBeat, entered by hand (medium, 2.11.0)

Decided on 2027-01-01: GameLobbies never reads HowLongToBeat by itself, because the site blocks automated reading.

- **Search on HowLongToBeat** stays and opens the site in your browser, as today.
- New **Enter times** button beside it: type **Main story**, **Main + extras** and **Completionist**. Each is optional,
  and accepts hours such as 46, 46.5 or 46½.
- Times you enter are shown first and marked **HowLongToBeat, entered by you**. Without them, IGDB's times are shown as
  today. The two are never mixed in one row, so the source is always clear.
- **Edit** and **Remove** bring IGDB's times back. The button is there even when IGDB has no times for the game.
- Data: one added table, kept like notes when games are linked, unlinked or removed, and included in library backups.
- Done when: nothing is ever requested from howlongtobeat.com by GameLobbies itself.

## Part 2b: Filling in Backloggd

Statuses, **Finished**, the finish history and **Your review** are built and work without an account. This part sends
them to Backloggd, and only when you ask for it. It waits for the check of Backloggd's real form; the steps for that
are in `big-plan-progress.md`.

### When you finish a game

The finish panel gets a last question, **Add it to Backloggd?** It shows exactly what will be sent, already filled in,
with the same tick boxes as **Add full information** below.

- **Yes** changes the game's status on Backloggd to the one you chose and fills in the ticked details.
- **No** saves it only in GameLobbies. **Add full information** on the game page can send it later.
- The question is left out when Backloggd isn't connected, and for hidden games and games set to **Don't log**.
- Unticking **Finished** later doesn't change Backloggd.

### What is filled in on Backloggd

| Backloggd field | Filled from | Notes |
| --- | --- | --- |
| Status | Your choice | Completed, Shelved or Abandoned replaces Playing |
| Rating | Your score on the game page | Both use half stars, 0.5 to 5. Left out if you gave none |
| Started on | Your first session | Left out when older play isn't recorded |
| Finished on | The session or date you picked | Only for Completed |
| Time to finish | The chosen hours up to the end of that session | Only for Completed |
| Time to master | The same, when you tick **100%** | Only for Completed |
| Total time played | The hours you choose in the finish panel | Starts with the figure on the game page |
| Journal days | Your sessions | Already sent today; waiting days go first |
| Platform | The version you played | Only when it matches one of Backloggd's choices for certain |
| Review | The review you wrote on the game page | Public on your profile, so never ticked by itself |

- **Example:** 50 hours chosen and 4 tracked hours after the session you picked gives 46 hours to
  finish and 50 in total. Older hours without a date count as before the finish, and the panel says so.
- **What is already on Backloggd** isn't lost. Empty fields are filled in. If a field has a different
  value, both are shown and it is replaced only if you tick it. When you finish a game, the status is
  ticked from the start, since that is what you just chose.
- Field names come from Backloggd's [1.14 changes](https://backloggd.com/changelog/1_14_0) and must be
  checked in the real editor first (step 4).

### Hours

**Total time played**, **Time to finish** and **Time to master** use the hours choice the finish panel already has.
Each choice sends exactly the figure shown next to it. GameLobbies and store hours are never added together, because
both usually counted the same play. The choice never changes the game page, statistics or daily journal entries.

### Add full information

An extra button, **Add full information**, in the Backloggd part of the game page. It works at any time,
for finished and unfinished games, and asks nothing about finishing.

It opens a window listing everything GameLobbies can fill in, each with a tick box:

```text
 Add full information to Backloggd: Hades

  =  Status              Playing            Backloggd: Playing       same
 [x] Rating              4.5 stars          Backloggd: empty         will be added
 [x] Started on          3 Nov 2026         Backloggd: empty         will be added
 [ ] Total time played   50 h [Steam only v]  Backloggd: 42 h        will be replaced
 [x] Journal days        6 days not sent    [Choose days]
 [x] Platform            Windows PC         Backloggd: empty         will be added
 [ ] Review              [Read or edit]     Public on your profile
  -  Finished on         Not finished yet   [Choose a session]

 [Tick all]  [Untick all]                          [Cancel]  [Add 4 items]
```

- **Ticked at first:** everything that is empty on Backloggd. **Not ticked:** anything that would replace a
  different value, and the review. Fields that are already the same are shown but not sent.
- **Can't be used:** a field with nothing to send is grey and says why, such as "You haven't given a
  score". Finished on, Time to finish and Time to master need a finish session, which can be chosen
  right there.
- **Editable:** rating, dates, hours and platform can be changed in the window before sending.
- **Journal days** opens the day list that **Add past sessions…** uses today, with its two-year limit.
  It covers days that were never sent. Days already waiting from automatic logging go either way.
- The window reads the game's Backloggd log when it opens, which takes a moment. If that fails, it still
  opens, says the current values are unknown, and ticks nothing by itself (only the status, when you
  are finishing a game).
- Ticks for fields, but not the review, are remembered as your usual choice for other games. Something
  that would replace a different value always starts unticked.
- Nothing is sent until you press the **Add** button. Untick everything and the button is off.
- The button is hidden when Backloggd isn't connected, and for hidden games and games set to **Don't
  log**.

The finish panel uses the same list for its last question. That panel opens only when you tick
**Finished**; this window opens only from its own button.

### Your review on Backloggd

**Your review** on the game page already saves a review on this PC. Still to add:

- **Shows** the review as it is on Backloggd, its rating and date, and **Open on Backloggd**. The closed section shows
  one line, such as "Your review · 4.5 stars · on Backloggd since 3 Nov 2026".
- **Where that text comes from:** what GameLobbies sent, or what it read from your log when you pressed **Refresh** or
  opened **Add full information**. It is kept on this PC and never loads by itself.
- **Save and send.** Unsent changes are marked **Not on Backloggd yet**. Notes are never sent by themselves.
- **If both changed,** both texts are shown and you choose which to keep.
- **Spoiler mark:** kept, and can be set, if step 4 shows it can be read reliably.
- The text is always shown as plain text. Links and code in it do nothing.

### Keeping both sides matched

- New games are already set to **Playing** on Backloggd after the first session. GameLobbies then shows
  **Playing** too, if the game has no status or is in the Backlog.
- When GameLobbies reads another status while logging, such as Completed, the game page offers **Use
  Backloggd's status**. It never changes yours by itself.
- Setting Backlog or Playing by hand changes only GameLobbies. **Add full information** can send it.

### Steps

Steps 1 to 3 are built.

4. **Map the editor.** Use the existing structure reader (`Op::Structure`) on a test game to record the
   controls for each field. A field that can't be identified for certain is left out of the feature,
   not guessed. Also learn how total time relates to journal days, so hours are never counted twice.
5. **The list.** One shared window part, `src/renderer/backloggd-fields.tsx`, used by **Add full
   information** and the finish panel. Which fields are offered, ticked or grey is decided in
   `src/shared/backlog.ts`, so it can be tested.
6. **Read, then fill.** Extend `page.js`, `script.rs` and `job.rs`, keeping today's rules: every selector
   in `SEL`, every answer checked, nothing saved before **Save**. Today the script reads only the hours
   and minutes of a day. It would now also read the fields above, and
   only for a game whose window or finish panel you opened, or whose review you refreshed.
7. **Send it safely.** Only ticked fields are sent, all in one save. Each send is its own entry in the
   activity list, with the same pauses, **Retry** and **Needs you** states. Waiting days of that
   game are sent first. After saving, the editor is read again; a field that didn't take is named instead of reported as done. Sending the same values again
   sets the same values, so nothing is added twice.
8. **Review section.** Extend `src/renderer/your-review.tsx` and the `game_reviews` table with added, optional columns
   for the text last seen on Backloggd, the spoiler mark and the time. Never write review text to the log file.
9. **Replays.** A second finish needs its own log on Backloggd. If step 4 shows that can be created
   reliably, offer it. Until then GameLobbies says so and never overwrites the first finish.
10. **Backloggd import (optional, last).** Choose a CSV file, see the matches, then confirm. Existing
   statuses, ratings and notes are never overwritten, and games you don't have are listed and skipped.
   This needs a real export file first, as Backloggd has no official export.

### Limits

- Backloggd has no official way for apps to do this. GameLobbies fills in the site's own form, so a
  change to the site can stop it. Saving in GameLobbies always works.
- What is sent appears on your Backloggd profile. The panel says this.
- Removing a completion in GameLobbies doesn't remove it from Backloggd.
- The user guide says today that GameLobbies never marks a game as finished on Backloggd. That changes to
  "only when you ask for it".

### Done when

- Each choice of hours sends exactly the figure shown next to it, and time to finish follows it.
- A review sent, changed on Backloggd, then refreshed shows the new text, and no edit is ever lost.
- Choosing Completed and Yes changes a Playing game on Backloggd to Completed with the chosen date,
  hours and rating. Shelved and Abandoned work the same, without finish fields.
- Choosing No, or closing the panel, sends nothing.
- An unticked field is never changed on Backloggd, and every field in the window can be unticked.
- If Backloggd changed between opening the window and sending, the changed field is skipped and named.
- A lost connection, a closed window or a changed page never leaves a wrong status reported as sent.
- Different values already on Backloggd are never replaced without asking.
- All of this passes against the simulated site in the tests, then on a real account with a test game.

## Part 3: Languages, what is left

All screens are translated into Arabic, Spanish and French. All three stay marked **Beta**.

- [ ] **Messages made in Rust** (step 3, about 700 texts). Rust sends a message name, its values and the English text.
  Screens show the translation, or the English text if there is none. Start with the common ones: starting games,
  scans, accounts and backups. Messages saved in the library, such as the last scan result, are saved by name. Errors
  can be translated in `lobby-api.ts`, as they all pass through it. Logs and diagnostics stay in English.
- [ ] **Windows dialogs, the tray menu and share text** are made in Rust too, so Rust reads the same language files.
- [ ] **Review by fluent speakers** (step 7). You read Arabic and found it good enough for Beta. Spanish and French
  still need a reader.
- Possible later: achievement texts in other languages from Steam, and a translated installer, user guide, changelog
  and website.
- Done when: no message stays in English on a translated screen, and changing language never changes saved data, file
  names, backups or what is sent to other services.

## Part 4: Console view and controller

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
- An independent review of blocked games, the logo picture import, and every change to data, linking, backups or what
  is sent to Backloggd.
- New entries in `docs/MANUAL-CHECKS.md`, tried on a throwaway library (`GAME_LOBBY_DATA_DIR`):
  - **Part 2b:** finishing, shelving and abandoning a test game on a real Backloggd account.
  - **Part 4:** real Xbox, PlayStation and Nintendo controllers over USB and Bluetooth, a Steam game,
    a direct `.exe`, an emulator, a launcher that has to open first, two screens, sleep and wake.
- `CHANGELOG.md` and `docs/USER-GUIDE.md` updated with each part.

## Choices made here, open to change

| Choice | Default in this plan | Alternative |
| --- | --- | --- |
| Logo colors | Match the accent | Stay green until changed |
| Statuses | Backlog, Playing, Completed, Shelved, Abandoned | Add Backloggd's Retired, Played and Wishlist |
| Values already on Backloggd | Shown, and replaced only when ticked | Always replace, or never replace |
| Hours sent to Backloggd | As on the game page | GameLobbies, Steam or GOG only, for every game |
| Console view opens at start | Off | On |
| Coming back after a game | On | Off |
| Layout | Covers at the bottom, like the MYUI "PSB" page | Covers at the top, or a grid |
| Controller in desktop view | Only opens console view | Move through the normal library too (more work) |
| Select on Nintendo controllers | A, on the right | The bottom button, as on Xbox |
