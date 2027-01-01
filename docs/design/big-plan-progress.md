# Big plan: progress

Work branch: `feature/big-plan` (local only). Started 2027-01-01 from 2.4.0 (`f1bed8a`).

## Status

| Feature | Size | Version | State |
| --- | --- | --- | --- |
| LobbiesUI rename | Small | 2.4.1 | Done |
| Accent picker and background (Part 1) | Medium | 2.5.0 | Done |
| Statuses, Finished, completion history (Part 2a) | Medium | 2.6.0 | In progress |
| Review section on this PC (Part 2, step 8) | Small | 2.6.1 | Not started |
| ROM folder watching (Part 5) | Medium | 2.7.0 | Not started |
| Languages (Part 3) | Large | 3.0.0 | Not started |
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

## Independent reviews

- **Wallpaper import (2.5.0):** three problems found and fixed: a slow import could be undone by a color
  clicked meanwhile, restoring a backup could leave an unused picture on disk, and some light-on-dark
  themes got another text color in the side menu. If the app crashes at the exact moment between saving
  the picture and saving the setting, one unused picture can stay in the covers folder.

## Differences between the plan and the code

- None found so far.

## Skipped

## Check by hand

- **2.5.0:** "Colors and background" in docs/MANUAL-CHECKS.md.
