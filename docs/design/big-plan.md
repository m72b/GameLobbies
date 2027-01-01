# GameLobbies: the big plan

Status: in progress, see `big-plan-progress.md`. Built: the LobbiesUI rename (2.4.1), Part 1 (2.5.0), Part 2a (2.6.0), the review kept on this PC (2.6.1), Part 5 (2.7.0) and the screens of Part 3 (2.8.0). Checked against 2.3.0 (`219bf8d`).

This is the one place for planned features. It replaces the separate plans for appearance, ROM
folder watching, and console view.

## Overview

| Order | Part | What it adds | Needs first |
| --- | --- | --- | --- |
| 1 | Accent picker and background | Your own accent color; solid, gradient or wallpaper background | Nothing |
| 2 | Backlog status, completion history and Backloggd | Mark games as Playing, Completed and more, keep a history, and fill in your Backloggd log when you finish | Nothing; the Backloggd half (2b) needs its editor mapped first |
| 3 | Multiple languages | English, Arabic, Spanish and French | Nothing, but best before Part 4 |
| 4 | Console view and controller | Full-screen view for Xbox, PlayStation and Nintendo controllers | The controller test (its step 1); looks best after Part 1 |
| 5 | Automatic ROM folder watching | The library updates itself when ROMs are added or removed | Nothing |

### Sizes and versions

Each finished feature gets its own version, and its size decides which number goes up. 2.4.0 (the
folded game page) is already on GitHub, so the next version follows that.

- **Small** raises the last number: a fix, a rename or one small addition to an existing screen.
- **Medium** raises the middle number: a new feature with its own settings, data or screens.
- **Large** raises the first number: it changes the whole app or adds a whole new way to use it.

| Build order | Feature | Size | Why | Version |
| --- | --- | --- | --- | --- |
| 1 | LobbiesUI rename | Small | Only a label changes | 2.4.1 |
| 2 | Accent picker and background (Part 1) | Medium | New settings card, image import, colors across the app | 2.5.0 |
| 3 | Statuses, Finished and completion history (Part 2a) | Medium | New tables, backups, game linking and several screens | 2.6.0 |
| 4 | Review section, saved on this PC (Part 2, step 8) | Small | One folded section on the game page | 2.6.1 |
| 5 | ROM folder watching (Part 5) | Medium | Little to see, but new background work on the library | 2.7.0 |
| 6 | Multiple languages, all screens (Part 3) | Medium | Every screen and right-to-left layout; backend messages are still to do | 2.8.0 |
| Next | Small fixes from the 2.8.0 review | Small | Spacing, order and wording | 2.8.1 |
| Next | Blocked games and PlayStation sync by hand | Medium | New data and a list in Settings | 2.9.0 |
| Next | Colors for the in-app logo | Medium | New settings and a picture import | 2.10.0 |
| Next | HowLongToBeat times entered by hand | Medium | New data, shown before IGDB | 2.11.0 |
| 7 | Console view and controller (Part 4) | Large | A second full interface and a new way to control the app | 3.0.0 |
| Later | Filling in Backloggd (Part 2b) | Medium | Changes what is sent to an outside site | Next middle number |
| Later | Backloggd import (Part 2, step 10) | Small | One import window, no new data | Next last number |

The numbers assume this order. If a feature is skipped, the next one counts on from the last version
used. If only part of a large feature is finished but it is useful, it counts as medium.

- Part 1 and the first half of Part 2 (2a) come first because they are small. Part 1 also fixes text
  color on the accent, which the console view uses. 2b can follow later.
- Part 3 comes before the console view, so that view is built once with translated text and
  right-to-left layout instead of being reworked.
- Part 5 can move earlier, as it shares almost no code with the others.

Already built, so not planned here: RetroAchievements (2.1.0), save backups (2.2.0), and grid density,
collections and the theme repository (2.2.0).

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

## Part 1: Accent picker and background

Built in 2.5.0.

### What you get

In **Settings → Appearance**, a new **Colors and background** card:

- **Accent**: "Use theme color", eight ready-made colors, or a custom one.
- **Background**: "Use theme background", **Solid**, **Gradient** (two colors and a direction) or
  **Wallpaper** (an image from this PC, with a **Darken** slider and **Remove**).
- Changes show at once. **Reset** returns to the theme's own look.
- Your choices sit on top of any LobbiesUI or Theme repository theme, so changing theme keeps them.

### What exists today

| Piece | Today | Consequence |
| --- | --- | --- |
| `applyTheme` (`src/renderer/theme.ts`) | The built-in theme always replaces the stored accent with the default one | The accent must be its own setting, not `theme.accent` |
| `--on-accent` (`styles.css`) | Fixed dark color; the active side menu row also has `#0f1410` written in directly (`styles.css`, `collections.css`) | Text on the accent must follow the chosen color |
| `--accent` | Also colors "OK" states and high scores | A red accent would make "OK" red, so these need their own `--ok` green |
| `.app-shell` background | A fade that is fully opaque at the bottom | It would hide most of a wallpaper or gradient |
| Theme background image | HTTPS addresses only | A local file needs its own route; themes stay HTTPS only |
| `lobby-cover` protocol | Already serves local images to the main window, and the CSP allows it | No new protocol or CSP change |
| `validation::strict` | Drops empty (`null`) values from a settings change | "Use theme" must be saved as a real value, `"theme"` |

### Settings

Two new fields in `Settings`, both with defaults so existing libraries load unchanged:

```ts
accentColor: string            // "theme" or "#rrggbb"
background: {
  kind: 'theme' | 'solid' | 'gradient' | 'image'
  color: string                // "#rrggbb": solid, or the first gradient color
  color2: string               // "#rrggbb": the second gradient color
  angle: number                // 0-359
  image: string                // "" or a wallpaper file name
  dim: number                  // 65-95, default 85
}
```

`image` must match `wallpaper-<uuid>.(png|jpg|webp)`, so the renderer can never point at another file.
No database migration is needed, because settings are stored as JSON.

### Steps

1. **Settings.** Add the fields to `types.rs`, `types.ts`, `defaults.ts` and `SETTINGS_KEYS`, with
   strict checks for colors, ranges and file name in `validation.rs`.
2. **Color rules.** New pure file `src/shared/appearance.ts` with tests:
   - Move an accent toward the theme's text color until it has at least 4.5:1 contrast with
     `surface2`, because it is also used for links. The picker says when it adjusted a color.
   - Pick dark or white text on the accent, whichever has more contrast.
   - Darken a background color until the theme's text has at least 4.5:1 (lighten it for a light
     theme). For a gradient, check both colors.
3. **Styles.** Set `--accent`, `--on-accent` and the background in `applyTheme`. Replace the
   written-in `#0f1410` values, add `--ok`, and replace the opaque fade with the chosen background.
   Keep today's fade for "Use theme background". The game page keeps its plain background, since its
   banner fades into it. The green GameLobbies logo stays as it is.
4. **Wallpaper import.** Two commands: `appearance_choose_wallpaper` and `appearance_remove_wallpaper`.
   - The file comes from the Windows file picker, never from a typed path.
   - Reuse `art::import_image_as`: PNG, JPEG or WebP, at most 20 MB, checked by content.
   - Limit decoded dimensions as `screenshots.rs` does, and scale down to fit 3840 x 2160.
   - Copy it into the covers folder. The original is only read.
   - Save the setting first, then delete the previous wallpaper. A failed import changes nothing.
   - Register both in `command_list.rs`, `lib.rs` and `capabilities/default.json`.
5. **Settings card.** Build it with keyboard support and labels. Preview while dragging, but save
   only after a short pause: every settings save also restarts the scheduled-scan countdown.
6. **Missing file.** If the wallpaper is gone, show the theme background and say so in Settings.

### Readability over a wallpaper

Worst case, a pure white image behind the default theme:

| Darken | Main text | Secondary text | Muted text |
| --- | --- | --- | --- |
| 65% | 4.9:1 | 2.2:1 | 1.6:1 |
| 85% (default) | 10.2:1 | 4.6:1 | 3.2:1 |
| 95% | 13.9:1 | 6.3:1 | 4.4:1 |

So with a wallpaper, muted text uses the secondary text color. Below 85%, small text can become hard
to read on bright images; the slider says this.

### Limits

- Backups contain the wallpaper's name but not the image. On another PC the theme background shows
  until you choose the image again.
- Versions before this one refuse a backup that contains the new fields, as they do for any setting
  they don't know.
- No animated or video wallpapers, and no per-game accent.

### Done when

- Every accent preset and a very dark, very light and red custom accent stay readable on the
  library, game page, statistics, achievements and settings.
- All four background types survive a restart and a theme change.
- Bad colors, other file names, oversized images and renamed non-images are refused by tests.
- With both set to "theme", the app looks the same as 2.3.0.

## Part 2: Backlog status, completion history and Backloggd

2a built in 2.6.0, and the review kept on this PC in 2.6.1.

Works without any account. With Backloggd connected, finishing a game can also fill in its Backloggd
log for you.

### What you get

- **Status** on each game, using Backloggd's own words so the two always match: **Backlog** or
  **Playing**, set by hand, and **Completed**, **Shelved** or **Abandoned**, set by ticking **Finished**.
- **Completion history:** every time you finish a game, with its date, the hours it took, an optional
  note and a **100%** mark. Replays are separate entries, and everything can be edited.
- **Side menu:** one entry per status that has games, with its count.
- **Statistics:** games completed per year, with the list for each year.
- Completions also appear in the game's **Memories** timeline.
- **Backloggd review** on the game page: a section that opens and closes, under Achievements.

### Finishing a game

The game page has a **Finished** tick box. Ticking it is the **only** thing that starts the questions
below. Nothing else does: not play time, closing the game, achievements, or changing another status. A
game with 50 hours and no tick stays as it is, with no reminder.

Ticking **Finished** opens one small panel:

1. **How did it end?** **Completed** (already chosen), **Shelved** or **Abandoned**.
2. **Which session is the finish date?** Your sessions are listed with date and length, the latest one
   already picked. **Another date** and **I don't know** are there too. For Shelved and Abandoned it asks
   "Which session was your last?"
3. **Add it to Backloggd?** Shows exactly what will be sent, already filled in, with the same tick boxes
   as **Add full information** below.
   - **Yes** changes the game's status on Backloggd to the one you chose and fills in the ticked details.
   - **No** saves it only in GameLobbies. **Add full information** on the game page can send it later.

- Closing the panel without saving leaves **Finished** unticked and changes nothing.
- Unticking **Finished** later sets the status back to Playing in GameLobbies and keeps the history.
  Backloggd is not changed.
- Question 3 is left out when Backloggd isn't connected, and for hidden games and games set to **Don't
  log**.

### What is filled in on Backloggd

| Backloggd field | Filled from | Notes |
| --- | --- | --- |
| Status | Your choice | Completed, Shelved or Abandoned replaces Playing |
| Rating | Your score on the game page | Both use half stars, 0.5 to 5. Left out if you gave none |
| Started on | Your first session | Left out when older play isn't recorded |
| Finished on | The session or date you picked | Only for Completed |
| Time to finish | The chosen hours up to the end of that session | Only for Completed |
| Time to master | The same, when you tick **100%** | Only for Completed |
| Total time played | The hours you choose, see **Which hours to send** | Starts with the figure on the game page |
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

### Which hours to send

**Total time played** has a list to choose where the hours come from. Only sources that have hours for
this game are shown, each with its figure:

| Choice | Hours sent |
| --- | --- |
| **As on the game page** (default) | The higher of GameLobbies' and the store's hours, never added up |
| **GameLobbies only** | What GameLobbies tracked itself, for every version of the game |
| **Steam only** | What Steam reports |
| **GOG only** | What GOG reports |
| **Steam + GOG** | Both added up, for people who played each version separately |
| **My own number** | What you type |

- Steam and GOG are the only stores GameLobbies gets hours from today. Another store joins the list by
  itself once its hours are imported.
- **Time to finish** and **Time to master** are worked out from the same choice.
- GameLobbies and store hours are never added together, because both usually counted the same play.
- Your choice is remembered for that game. **Use for all games** makes it the usual one; a game without
  that source uses the default.
- This changes only what is sent. The game page, statistics and daily journal entries stay the same.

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

### Backloggd review on the game page

Writing and keeping a review on this PC: built in 2.6.1 as **Your review**. Sending, refreshing and comparing with
Backloggd are not built.

A section named **Backloggd review** at the bottom of the game page, directly under **Achievements**. It
starts closed and shows one line, such as "Your review · 4.5 stars · on Backloggd since 3 Nov 2026". It
remembers whether you left it open.

- **Opened, it shows** the review as it is on Backloggd, its rating and date, and **Open on Backloggd**.
- **Where the text comes from:** what GameLobbies sent, or what it read from your log when you pressed
  **Refresh** or opened **Add full information**. It is kept on this PC, so it shows without a
  connection. It never loads by itself.
- **Write or edit:** write a review here and choose **Save here** or **Save and send**. Unsent changes are
  marked **Not on Backloggd yet**. **Copy from my notes** is a button; notes are never sent by themselves.
- **If both changed,** both texts are shown and you choose which to keep.
- **Spoiler mark:** kept, and can be set, if step 4 shows it can be read reliably.
- The text is always shown as plain text. Links and code in it do nothing.
- Without a review it says so and offers **Write a review**. Without Backloggd connected, the section
  appears only if a review is already saved.

### Keeping both sides matched

- New games are already set to **Playing** on Backloggd after the first session. GameLobbies then shows
  **Playing** too, if the game has no status or is in the Backlog.
- When GameLobbies reads another status while logging, such as Completed, the game page offers **Use
  Backloggd's status**. It never changes yours by itself.
- Setting Backlog or Playing by hand changes only GameLobbies and asks nothing. **Add full information**
  can send it.
- Playing a completed game again changes nothing by itself. The game page
  offers **Start a replay**, which unticks **Finished** for the new round.

### Rules

- Changing the status later never deletes history.
- When you play a game marked **Backlog**, it becomes **Playing**. This can be turned off.
- A game is never marked finished for you, and nothing about finishing is sent without your **Yes**.
- The time you choose or enter on the panel changes only what is sent and that history entry, never
  your recorded sessions.

### Steps

**2a: in GameLobbies.** Can be released by itself.

1. **Data.** New `src-tauri/src/backlog.rs` with three added tables, created the same way as
   `collections` (no change to existing tables):
   - `game_status(gameId, status, updatedAt)`
   - `game_completions(id, gameId, outcome, date, sessionId, finishSeconds, full, note, createdAt)`
   - `backloggd_reviews(gameId, text, spoilers, onSite, syncedAt, updatedAt)`, where `onSite` is the
     text last seen on Backloggd
2. **Keep it with the game.** Treat all three like notes when games are linked, unlinked, removed or
   merged (`links.rs`, `db.rs`), and count them as the user's own data. When linked games have different
   statuses, the preview shows which one is kept. Histories are combined. Add them to library backups
   as optional fields, so older backups still load. A deleted session leaves its completion in place.
3. **Screens.** Game page, right-click menu, side menu, statistics, Memories, and the finish panel. The
   hours for each choice are worked out in one tested helper, `src/shared/backlog.ts`. The backend must
   also give Steam and GOG hours separately, as `StoreTime` holds only one of them today.

**2b: on Backloggd.**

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
8. **Review section.** `src/renderer/backloggd-review.tsx`, placed after `AchievementsSection` in
   `game-page.tsx`. Limit the length, and never write review text to the log file.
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
- Achievements don't decide whether a game is completed.
- The user guide says today that GameLobbies never marks a game as finished on Backloggd. That changes to
  "only when you ask for it".

### Done when

- Status and history survive a restart, a backup and restore, and linking then unlinking games.
- Only ticking **Finished** opens the finish panel, and a 50-hour game never causes a question.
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

## Part 3: Multiple languages

Built in 2.8.0, except step 3 (backend messages), Windows dialogs and the tray menu, and the review by fluent speakers
(step 7).

### What you get

**Settings → Appearance → Language:** **Follow Windows** (default), **English**, **العربية**,
**Español** or **Français**. It changes at once, without a restart. The first-time setup offers it too.

| Language | Direction | Needs extra care |
| --- | --- | --- |
| English | Left to right | The original text, also used when a translation is missing |
| Arabic | Right to left | Mirrored layout, six plural forms, a different heading font |
| Spanish | Left to right | Text is often longer than English |
| French | Left to right | Text is often longer, and has its own spacing before : ; ! ? |

### What exists today

| Piece | Today | Consequence |
| --- | --- | --- |
| On-screen text | Written directly in about 45 files; a rough count gives 2,000 texts | The largest part of the work; done screen by screen |
| Backend messages | Roughly 700 English texts in Rust, sent as plain text | They need a message name so they can be translated |
| `lobby-api.ts` | Every backend error passes through one place | Errors can be translated there |
| Plurals | Built by hand, such as adding "s" | Wrong in other languages; must use plural rules |
| Dates and numbers | Follow the system language, not an app setting | Must follow the chosen language |
| Layout | About 120 left/right rules in the CSS | Must become start/end rules for Arabic |
| Heading font (Quantico) | No Arabic letters | Use a Windows font for Arabic headings |
| Running-scan message | Recognized by its English wording (`library-settings.tsx`) | Must use the message name instead |

### How it works

- One file per language: `src/shared/locales/en.json`, `ar.json`, `es.json` and `fr.json`. Only English
  and the chosen language are loaded.
- `src/shared/i18n.ts`: a small, tested helper that fills in names and numbers and picks the plural form
  with the browser's own `Intl` tools. No new dependency.
- Rust sends an error as a message name, its values and the English text. Screens show the
  translation, or the English text if there is none. Logs and diagnostics stay in English.
- Windows dialogs, the tray menu and share text are made in Rust, so Rust reads the same files.

### Steps

1. **Foundation.** The helper, the setting (`language`, default `system`), the English file, and tests.
   Move one small screen first to prove it.
2. **English text out of the code,** one screen per commit, with no visible change. New features then
   add their text to the file from the start.
3. **Backend messages.** The common ones first: starting games, scans, accounts and backups. Messages
   saved in the library, such as the last scan result, are saved by name.
4. **Right to left.** Turn left/right CSS into start/end. Mirror arrows, the side menu, panels, sliders,
   drag-to-arrange and arrow keys. File paths, launch options, codes and the play button's triangle
   are not mirrored.
5. **Translations.** Spanish and French, then Arabic. Keep a short word list per language, so "route",
   "launcher" and "backlog" are always translated the same way. Names such as GameLobbies, LobbiesUI,
   Steam and Backloggd stay as they are.
6. **Dates and numbers.** Use the chosen language, always with the Gregorian calendar and the digits
   0-9, so saved dates and playtime read the same everywhere.
7. **Review.** I can write the first translations, but someone fluent should read each language before
   it is released. Until then it is marked **Beta** in the list.

### Limits

- Game titles, descriptions, store names, your own notes and collections are not translated.
- Achievement texts stay in English at first. Steam can send other languages, which can follow later.
- The installer, user guide, changelog and website stay in English at first.
- A language not yet complete shows English for the missing texts.

### Done when

- A test fails if a language lacks a text, has an unknown one, or uses different placeholders.
- A test fails when new on-screen text is written directly in a screen.
- Every screen is checked in all four languages at 800 x 600 and at full size, with nothing cut off.
- In Arabic the whole app reads right to left, and paths and numbers inside sentences stay in order.
- Changing language never changes saved data, file names, backups or what is sent to other services.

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

- **Tabs:** Recent, Favorites, All, Backlog and Playing (Part 2), then your collections, stores and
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
  artwork, use a blurred cover, or the background chosen in Part 1. Darken it enough for text to stay readable on a white image.
- One visible focus at all times, labels for screen readers, and text readable from a distance:
  at least 20 px on a 1080p screen, scaled for 4K and handhelds.

#### 5. Search

A small on-screen keyboard for the controller, with results updating as you type. It has a layout for
each language from Part 3, plus English. A real keyboard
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

## Part 5: Automatic ROM folder watching

Built in 2.7.0.

### What you get

- Add, rename or delete a ROM in a game folder and the library updates by itself, usually within
  about 20 seconds of the copy finishing.
- Changes made while GameLobbies was closed are picked up shortly after it starts.
- One switch, **Watch game folders for changes**, in **Settings → Library folders**. Each folder
  shows **Watching**, **Waiting for a copy to finish**, **Waiting until your game ends** or
  **Not watched**, with the reason.

Game folders can hold ROMs and PC games together, so new PC games in them are found too. Folders of
custom launchers are included. Emulator folders are not watched.

### Approach

Windows reports that something changed; GameLobbies then runs the **existing scan** for that one
folder. The watcher never edits the library itself, so these protections keep working:

- Titles, covers, favorites, playtime and emulator choices are kept.
- Offline, unreadable or partly scanned folders never remove games.
- If more than 20 games and more than half of a folder look missing, nothing is marked missing.
- Uncertain ROMs go to **Review**.

### Steps

1. **Prove the watcher.** Add the `notify` crate (a new dependency) and test on Windows: create,
   rename, delete, move a whole folder, thousands of changes at once, and removal of the watched
   folder. Lost events must be detected and lead to a rescan. If `notify` can't do that, use
   Windows' `ReadDirectoryChangesW` directly.
2. **Timing logic.** New `src-tauri/src/rom_watch.rs`, with the decisions kept free of files and
   clocks so they can be tested:
   - React only to folders and to file types the scanner knows. Saves, logs and artwork are ignored.
   - Wait for 10 quiet seconds after additions and 60 after deletions, then scan that folder once.
   - Treat a new file as finished when its size and time are unchanged over 5 seconds **and** no
     program has it open for writing. Size alone is not enough, as a copy can reserve it up front.
   - Don't let one long download hold back the rest: scan, but leave the unfinished new files out,
     then check them again. The scanner's `skip_files` only works in custom launcher folders today
     (`mixed_folder` in `localscan.rs`), so extend it to system folders. Never leave out a known
     file, or it would look missing.
3. **Scanning.** Give `scan::scan_local` a "watch" mode that:
   - waits for `local_scan_lock` instead of failing when another scan runs;
   - waits while a game is running, to avoid disk stutter;
   - doesn't replace the scan summary shown in Settings;
   - fetches missing covers afterwards, which a folder rescan doesn't do today.
4. **Following changes.** Start after the library opens. Update the watch list when a folder is
   added, turned on or off, or removed, when a launcher or its folders change, after a backup import,
   and when the switch changes. Changing the switch must not restart unrelated timers.
5. **Catching up.** Scan the watched folders once, about 30 seconds after start, when a drive comes
   back, and after lost events or a watcher error.
6. **External drives.** An open watch can stop Windows from safely ejecting a drive. USB drives are
   therefore not watched live: they are scanned at start and when reconnected, and the folder says so.
   Check for drives by drive letter only, so a sleeping disk isn't woken.
7. **Settings.** Add `watchFolders` (default on), the switch and the folder states. No pop-ups: new
   games appear in the library and under **Recently added**.

### Limits

- A renamed ROM counts as a new game and the old entry becomes missing, the same as with **Rescan**
  today. Carrying playtime across a rename is separate work.
- Deleting the last game in a folder marks nothing missing, because an empty result is treated as a
  possible fault. This is also today's behavior.
- Folders over the quick scan's limit (250,000 entries or 8 levels) still need a full scan.
- Network drives stay unsupported.

### Done when

- One copied ROM causes one scan and one new game, and a copy in progress is never added.
- Copying 500 ROMs causes a few scans, not hundreds.
- Unplugging a drive or losing access marks nothing missing.
- A deleted ROM is marked missing only after the 60-second wait.
- A manual **Rescan** and a scheduled scan still work while watching is on.
- With nothing changing, the watcher uses no noticeable processor time and doesn't wake idle disks.

## Checks for every part

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`
- `npm run typecheck`, `npm run test:web`, `npm run build:web`
- An independent review of the wallpaper import and the folder watcher, because they handle user
  files, and of Part 2's data, linking, backup and Backloggd changes.
- New entries in `docs/MANUAL-CHECKS.md`, tried on a throwaway library (`GAME_LOBBY_DATA_DIR`):
  - **Part 2:** finishing, shelving and abandoning a test game on a real Backloggd account.
  - **Part 3:** each language on every screen, and Arabic with mouse, keyboard and drag-to-arrange.
  - **Part 4:** real Xbox, PlayStation and Nintendo controllers over USB and Bluetooth, a Steam game,
    a direct `.exe`, an emulator, a launcher that has to open first, two screens, sleep and wake.
  - **Part 5:** real copies, a download, a USB drive, sleep and wake, and a game running during a copy.
- `CHANGELOG.md` and `docs/USER-GUIDE.md` updated with each part.

## Choices made here, open to change

| Choice | Default in this plan | Alternative |
| --- | --- | --- |
| The four languages | English, Arabic, Spanish, French | German, Simplified Chinese, Russian, Portuguese or others |
| Backlog game you start playing | Becomes Playing by itself | Only changed by hand |
| Statuses | Backlog, Playing, Completed, Shelved, Abandoned | Add Backloggd's Retired, Played and Wishlist |
| Values already on Backloggd | Shown, and replaced only when ticked | Always replace, or never replace |
| Hours sent to Backloggd | As on the game page | GameLobbies, Steam or GOG only, for every game |
| Backloggd review section | Starts closed | Starts open |
| Watching after the update | On for everyone | Off until turned on |
| Unreadable accent colors | Adjusted automatically, and the picker says so | Allowed, with a warning |
| USB drives | Scanned at start and on reconnect | Watched live, but ejecting may fail |
| Deleted ROMs | Marked missing after 60 seconds | Only on a manual or scheduled scan |
| Console view opens at start | Off | On |
| Coming back after a game | On | Off |
| Layout | Covers at the bottom, like the MYUI "PSB" page | Covers at the top, or a grid |
| Controller in desktop view | Only opens console view | Move through the normal library too (more work) |
| Select on Nintendo controllers | A, on the right | The bottom button, as on Xbox |
