//! Tauri commands for the programs `unknown_games` noticed. The renderer only names an entry by
//! its random id: the program path is never accepted from it, adding needs a native
//! confirmation, and the time played so far is credited by the tracker's poll, not here.

use crate::local::{self, LocalFile};
use crate::local_commands::{
    confirm_natively, id_arg, ignored, notify_library, store_local_game, unignore, AddedLocalGame,
    CmdResult, IgnoredPath,
};
use crate::state::AppState;
use crate::tracker::normalize_path;
use crate::unknown_games::{Kind, UnknownGame};
use crate::{db, localscan};
use tauri::{AppHandle, Emitter, State, WebviewWindow};

const GONE: &str = "That program is not listed any more.";

fn emit_changed(app: &AppHandle, state: &AppState) -> Vec<UnknownGame> {
    let list = {
        let mut unknown = state.tracker.unknown();
        unknown.take_changed();
        unknown.list()
    };
    let _ = app.emit("unknown-games:changed", &list);
    list
}

/// Text shown in a native dialog: no line breaks, control or hidden characters.
fn plain(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() || crate::validation::is_bidi_or_hidden(c) {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// Longest title shown in the native add dialog, in characters.
const DIALOG_TITLE_CHARS: usize = 100;

/// A title for the native dialog: [`plain`], runs of spaces collapsed, at most
/// [`DIALOG_TITLE_CHARS`] characters (then `…`), so the program path below it always shows.
fn dialog_title(text: &str) -> String {
    let collapsed = plain(text).split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= DIALOG_TITLE_CHARS {
        return collapsed;
    }
    let cut: String = collapsed.chars().take(DIALOG_TITLE_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

/// What may be added: refuses store-installed programs and programs that no longer exist.
fn addable(entry: Option<UnknownGame>) -> CmdResult<UnknownGame> {
    let entry = entry.ok_or(GONE)?;
    if entry.kind == Kind::Store {
        return Err(
            "This game is installed by a store. Scan your library instead, so it is added once, with the store's own entry.".into(),
        );
    }
    Ok(entry)
}

/// The programs ready to be asked about.
#[tauri::command]
pub async fn unknown_games_list(state: State<'_, AppState>) -> CmdResult<Vec<UnknownGame>> {
    Ok(state.tracker.unknown().list())
}

/// Adds a listed program to the library after the user confirms it in a native dialog; `null`
/// when they cancel. The time played so far is credited by the next poll.
#[tauri::command]
pub async fn unknown_games_add(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<Option<AddedLocalGame>> {
    let id = id_arg(&id, "Program")?;
    let entry = addable(state.tracker.unknown().get(&id))?;
    if localscan::has_odd_chars(&entry.exe) {
        return Err("This program's path has hidden characters and can't be added.".into());
    }
    let prompt = format!(
        "Add \"{}\" to your library?\n\nIt will start this program:\n{}",
        dialog_title(&entry.title),
        entry.exe
    );
    if !confirm_natively(&window, "Add game", &prompt, "Add game").await {
        return Ok(None);
    }
    // The dialog may have been open for a while: the program may be gone or have been answered.
    let again = addable(state.tracker.unknown().get(&id))?;
    if again.exe != entry.exe {
        return Err(GONE.into());
    }
    let confirmed =
        db::shortcut_confirmations(&state.db.lock()).map_err(crate::local_commands::err)?;
    let path = std::path::PathBuf::from(&entry.exe);
    let file = crate::platform::on_thread(move || local::game_for_file(&path, &confirmed))
        .await
        .map_err(crate::local_commands::err)?
        .map_err(crate::local_commands::err)?;
    let LocalFile::Game(mut game) = file else {
        return Err("That program can't be added.".into());
    };
    game.title = entry.title.chars().take(300).collect();
    let added = store_local_game(&state, game)?;
    notify_library(&app, &state);
    Ok(Some(added))
}

/// Answers "not now" (`forever` = false: asked again when the program is started again) or
/// "not a game" (`forever`: never asked about again, until it is taken off the list). Returns
/// the programs still listed.
#[tauri::command]
pub async fn unknown_games_dismiss(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    forever: bool,
) -> CmdResult<Vec<UnknownGame>> {
    let id = id_arg(&id, "Program")?;
    let entry = state.tracker.unknown().get(&id).ok_or(GONE)?;
    if forever {
        let key = localscan::path_key(&entry.exe).ok_or("That path is invalid.")?;
        db::add_ignore(&state.db.lock(), db::IGNORE_NOT_GAME, &key, &entry.exe)
            .map_err(crate::local_commands::err)?;
        let mut keys = vec![key];
        keys.extend(normalize_path(&entry.exe));
        state.tracker.unknown().add_ignored(keys);
    }
    if !state
        .tracker
        .unknown()
        .dismiss(&id, forever, crate::types::now_ms())
    {
        return Err(GONE.into());
    }
    Ok(emit_changed(&app, &state))
}

/// Programs the user said are not games.
#[tauri::command]
pub async fn unknown_games_ignored(state: State<'_, AppState>) -> CmdResult<Vec<IgnoredPath>> {
    ignored(&state, db::IGNORE_NOT_GAME)
}

/// Takes a program off the not-a-game list; it may be suggested again.
#[tauri::command]
pub async fn unknown_games_unignore(
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<Vec<IgnoredPath>> {
    unignore(&state, db::IGNORE_NOT_GAME, &path)?;
    state.tracker.unknown().forget_ignored();
    ignored(&state, db::IGNORE_NOT_GAME)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::now_ms;

    fn entry(kind: Kind) -> UnknownGame {
        UnknownGame {
            id: "a".into(),
            title: "Foo".into(),
            exe: r"D:\Foo\foo.exe".into(),
            kind,
            running: true,
            started_at: now_ms(),
            seconds: 120,
        }
    }

    #[test]
    fn unknown_and_store_programs_are_refused() {
        assert_eq!(addable(None).unwrap_err(), GONE);
        let refused = addable(Some(entry(Kind::Store))).unwrap_err();
        assert!(refused.contains("Scan your library"), "{refused}");
        assert_eq!(addable(Some(entry(Kind::Program))).unwrap().id, "a");
    }

    #[test]
    fn dialog_text_has_no_line_breaks_or_hidden_characters() {
        assert_eq!(plain("Foo\nBar\u{202e}x"), "Foo Bar x");
        assert_eq!(plain("Plain Name"), "Plain Name");
    }

    #[test]
    fn dialog_titles_are_collapsed_and_bounded_so_the_path_shows() {
        assert_eq!(dialog_title("  Foo \t\n  Bar  "), "Foo Bar");
        let long = format!("{}{}", "A".repeat(150), " ".repeat(5000));
        let shown = dialog_title(&long);
        assert_eq!(shown.chars().count(), DIALOG_TITLE_CHARS);
        assert!(shown.ends_with('…'));
        let wide = "界".repeat(300);
        assert_eq!(dialog_title(&wide).chars().count(), DIALOG_TITLE_CHARS);
        assert_eq!(dialog_title(&"x".repeat(100)), "x".repeat(100));
    }
}
