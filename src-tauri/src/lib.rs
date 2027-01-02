// GameLobbies, a unified local game library and launcher (Tauri backend).
// The single-instance plugin must be registered before every other plugin. Commands run only from
// the `main` window (`windows::require_main`, behind the command ACL); the local protocols
// (`lobby-cover`, `lobby-shot`) answer 403 to any other webview. `GAME_LOBBY_DATA_DIR` is for debug
// builds only. The old repository name still serves update manifests (docs/RELEASING.md).

macro_rules! github_repo {
    () => {
        "m72b/GameLobbies"
    };
}

macro_rules! legacy_github_repo {
    () => {
        "m72b/GameLobby"
    };
}

mod accounts;
mod achievements;
mod appearance;
mod applog;
mod art;
mod autostart;
mod backlog;
mod backloggd;
mod beat_times;
mod blocked;
mod catalog;
mod collection_commands;
mod collections;
mod commands;
mod covercache;
mod db;
mod dbrepair;
mod diagnostics;
mod emulator_watch;
mod emulators;
mod game_shortcuts;
mod health;
mod health_commands;
mod idle;
mod igdb;
mod importers;
mod launch;
mod launcher_commands;
mod launchers;
mod link_commands;
mod links;
mod local;
mod local_commands;
mod localscan;
mod messages;
mod notes;
mod pending_launch;
mod picks;
mod platform;
mod redact;
mod review;
mod reviews;
mod rom_watch;
mod romhash;
mod roots;
mod save_archive;
mod save_backup_commands;
mod save_backups;
mod save_community;
mod save_detection;
mod save_files;
mod save_restore;
mod scan;
mod screenshots;
mod secrets;
mod sessions;
mod state;
mod stats;
mod stats_details;
mod steam_owned;
mod steamgriddb;
mod storage;
mod taken;
mod theme;
mod theme_repo;
mod tracker;
mod tray;
mod types;
mod unknown_game_commands;
mod unknown_games;
mod updater;
mod validation;
mod wikimedia;
mod windows;

use state::AppState;
use std::borrow::Cow;
use std::sync::Mutex;
use tauri::http::{header, Request, Response, StatusCode};
use tauri::{Manager, Runtime, UriSchemeContext};

fn cover_file(covers_dir: &std::path::Path, uri: &tauri::http::Uri) -> Option<std::path::PathBuf> {
    let raw = uri.path().trim_start_matches('/');
    let name = percent_encoding::percent_decode_str(raw).decode_utf8_lossy();
    let file_name = std::path::Path::new(name.as_ref()).file_name()?;
    Some(covers_dir.join(file_name))
}

fn cover_protocol<R: Runtime>(
    ctx: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    if !windows::is_main_label(ctx.webview_label()) {
        return windows::forbidden_response();
    }
    let not_found = || {
        Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Cow::Borrowed(&b"Not found"[..]))
            .unwrap()
    };
    let Some(state) = ctx.app_handle().try_state::<AppState>() else {
        return not_found();
    };
    let Some(file) = cover_file(&state.covers_dir(), request.uri()) else {
        return not_found();
    };
    let Ok(bytes) = std::fs::read(&file) else {
        return not_found();
    };
    let mime = match file
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("avif") => "image/avif",
        _ => "application/octet-stream",
    };
    Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header("X-Content-Type-Options", "nosniff")
        .body(Cow::Owned(bytes))
        .unwrap()
}

#[cfg(debug_assertions)]
fn data_dir_override() -> Option<std::path::PathBuf> {
    let dir = std::path::PathBuf::from(std::env::var_os("GAME_LOBBY_DATA_DIR")?);
    if dir.as_os_str().is_empty() || !dir.is_absolute() {
        log::warn!("GAME_LOBBY_DATA_DIR must be an absolute folder path; ignoring it.");
        return None;
    }
    Some(dir)
}

#[cfg(not(debug_assertions))]
fn data_dir_override() -> Option<std::path::PathBuf> {
    None
}

fn with_single_instance(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    if data_dir_override().is_some() {
        return builder;
    }
    builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
        if autostart::started_by_autostart(&args) {
            return;
        }
        log::info!("A second copy of GameLobbies was started; showing the running one.");
        if let Err(e) = windows::focus_main(app) {
            log::warn!("Could not show the main window: {e}");
        }
    }))
}

fn main_window_only<F>(handler: F) -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static
where
    F: Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static,
{
    move |invoke| {
        if !windows::is_main_label(invoke.message.webview_ref().label()) {
            invoke.resolver.reject(windows::NOT_MAIN);
            return true;
        }
        handler(invoke)
    }
}

pub fn run() {
    with_single_instance(tauri::Builder::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updater::Updates::default())
        .on_window_event(tray::on_window_event)
        .register_uri_scheme_protocol("lobby-cover", cover_protocol)
        .register_uri_scheme_protocol("lobby-shot", screenshots::protocol)
        .setup(|app| {
            let (data_dir, development) = match data_dir_override() {
                Some(dir) => (dir, true),
                None => (app.path().app_data_dir()?, false),
            };
            if let Err(e) = applog::init(&data_dir) {
                eprintln!("Could not start the log file: {e}");
            }
            diagnostics::log_startup(app, &data_dir);
            if development {
                log::info!("Using the development data folder {}", data_dir.display());
            } else {
                match db::migrate_from_electron(&data_dir) {
                    Ok(true) => {
                        log::info!("Copied the library from the Electron build of GameLobbies.")
                    }
                    Ok(false) => {}
                    Err(e) => log::error!("Could not copy the Electron library: {e:#}"),
                }
            }
            let (database, repair) = db::Db::open_checked(
                &data_dir.join("library.sqlite"),
                Some(&data_dir.join("screenshots")),
            )?;
            match &repair {
                None => log::info!("Library database quick_check: ok."),
                Some(notice) => log::error!(
                    "Library database quick_check failed; repaired and replaced: {}; error: {}.",
                    notice.replaced,
                    notice.error.as_deref().unwrap_or("none")
                ),
            }
            let startup = db::get_settings(&database.lock())?;
            messages::set_language_setting(&startup.language);
            let hours = startup.scan_interval_hours;
            match accounts::retire_humble(&mut database.lock()) {
                Ok(0) => {}
                Ok(n) => log::info!("Removed {n} games of the retired Humble account."),
                Err(e) => log::warn!("Could not clean up the retired Humble account: {e:#}"),
            }
            let fresh_install = accounts::setup::is_fresh(&database.lock())?;
            app.manage(AppState {
                db: database,
                data_dir,
                tracker: Default::default(),
                scan_lock: tokio::sync::Mutex::new(()),
                last_scan: Mutex::new(None),
                scan_timer: Mutex::new(None),
                cover_fetch_lock: tokio::sync::Mutex::new(()),
                local_scan_lock: tokio::sync::Mutex::new(()),
                covers: Default::default(),
                igdb: Default::default(),
                wikimedia: Default::default(),
                picks: Default::default(),
                pending_launches: Default::default(),
                accounts: accounts::AccountsState::new(fresh_install),
                achievements: Default::default(),
                gog_achievements: Default::default(),
                save_backups: Default::default(),
            });
            scan::configure_schedule(app.handle(), hours);
            tracker::start(app.handle());
            rom_watch::start(app.handle());
            backloggd::start(app.handle());
            save_backup_commands::start(app.handle());
            let mode = tray::init(
                app.handle(),
                &startup,
                autostart::started_by_autostart(std::env::args()),
            );
            tray::sync_autostart(startup.launch_on_boot);
            windows::create(app.handle(), mode)?;
            if let Some(notice) = repair {
                use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
                app.dialog()
                    .message(notice.message())
                    .title(messages::word(if notice.replaced {
                        "Library repaired"
                    } else {
                        "Library damaged"
                    }))
                    .kind(if notice.replaced {
                        MessageDialogKind::Info
                    } else {
                        MessageDialogKind::Warning
                    })
                    .show(|_| {});
            }
            covercache::spawn_startup(app.handle());
            wikimedia::spawn_auto(app.handle(), std::time::Duration::from_secs(20));
            Ok(())
        })
        .invoke_handler(main_window_only(tauri::generate_handler![
            commands::window_minimize,
            commands::window_toggle_maximize,
            commands::window_set_fullscreen,
            commands::window_close,
            commands::window_is_maximized,
            commands::app_quit,
            commands::library_list,
            commands::library_scan,
            commands::library_stores,
            commands::library_launch,
            commands::library_launch_continue,
            commands::library_launch_cancel,
            commands::library_launch_pending,
            commands::library_save,
            link_commands::library_link_preview,
            link_commands::library_link,
            link_commands::library_unlink_preview,
            link_commands::library_unlink,
            game_shortcuts::library_shortcuts,
            link_commands::library_route_rename,
            link_commands::library_route_args,
            link_commands::library_route_args_pending,
            link_commands::library_route_args_check,
            commands::library_remove,
            commands::library_reset_playtime,
            commands::library_add,
            commands::library_set_cover,
            commands::library_choose_cover,
            commands::library_open_install_folder,
            commands::settings_get,
            commands::settings_save,
            commands::settings_open,
            commands::theme_load,
            commands::theme_reset,
            appearance::appearance_choose_wallpaper,
            appearance::appearance_remove_wallpaper,
            appearance::appearance_choose_logo,
            appearance::appearance_remove_logo,
            commands::theme_repo_list,
            commands::theme_repo_apply,
            collection_commands::collections_list,
            collection_commands::collections_create,
            collection_commands::collections_rename,
            collection_commands::collections_delete,
            collection_commands::collections_set_for_game,
            backlog::backlog_list,
            backlog::backlog_get,
            backlog::backlog_finish_info,
            backlog::backlog_set_status,
            backlog::backlog_finish,
            backlog::backlog_save_completion,
            backlog::backlog_delete_completion,
            reviews::review_text_get,
            reviews::review_text_save,
            beat_times::beat_times_get,
            beat_times::beat_times_save,
            blocked::blocked_games_list,
            blocked::blocked_games_allow,
            diagnostics::diagnostics_report,
            diagnostics::diagnostics_open_logs,
            local_commands::emulators_list,
            local_commands::emulators_save,
            local_commands::emulators_scan,
            local_commands::emulators_remove,
            local_commands::emulators_catalog,
            local_commands::emulators_ignored,
            local_commands::emulators_unignore,
            local_commands::emulators_browse_executable,
            local_commands::roots_list,
            local_commands::roots_add,
            local_commands::roots_browse,
            local_commands::roots_set_enabled,
            local_commands::roots_remove,
            local_commands::roots_rescan,
            rom_watch::roots_watch_status,
            local_commands::review_list,
            local_commands::review_resolve,
            local_commands::review_ignored,
            local_commands::review_unignore,
            health_commands::health_check,
            health_commands::health_use_found,
            health_commands::health_locate,
            health_commands::health_remove_route,
            health_commands::health_dismiss,
            health_commands::health_merge_routes,
            local_commands::library_set_emulator,
            local_commands::library_add_local_game,
            launcher_commands::launchers_list,
            launcher_commands::launchers_save,
            launcher_commands::launchers_remove,
            launcher_commands::launchers_browse_executable,
            launcher_commands::launchers_browse_folder,
            launcher_commands::launchers_browse_games_folder,
            launcher_commands::launchers_add_folder,
            launcher_commands::launchers_choose_icon,
            launcher_commands::launchers_add_game,
            launcher_commands::launchers_assignments,
            launcher_commands::launchers_assign,
            launcher_commands::launchers_link,
            launcher_commands::launchers_assign_check,
            launcher_commands::launchers_unassign,
            commands::backup_export,
            commands::backup_import,
            notes::notes_get,
            notes::notes_set_rating,
            notes::notes_set_text,
            notes::notes_save_memory,
            notes::notes_delete_memory,
            notes::input_get,
            notes::input_save,
            notes::input_refresh,
            achievements::achievements_get,
            achievements::achievements_refresh,
            achievements::achievements_set_source,
            achievements::achievements_clear_source,
            achievements::retro_commands::retro_status,
            achievements::retro_commands::retro_save,
            achievements::retro_commands::retro_test,
            achievements::retro_commands::retro_remove,
            achievements::retro_commands::retro_set_enabled,
            achievements::retro_commands::retro_refresh_progress,
            achievements::retro_commands::retro_search,
            achievements::retro_commands::retro_rematch,
            achievements::retro_commands::achievements_dashboard,
            steam_owned::steam_owned_status,
            steam_owned::steam_owned_save,
            steam_owned::steam_owned_remove,
            commands::steamgriddb_status,
            commands::steamgriddb_save_key,
            commands::steamgriddb_test_key,
            commands::steamgriddb_search,
            commands::steamgriddb_apply,
            commands::steamgriddb_fetch_missing,
            commands::tracking_status,
            commands::tracking_sessions,
            commands::tracking_stats,
            commands::tracking_set_excluded,
            commands::art_get,
            commands::art_set_hero,
            commands::art_set_logo,
            commands::art_choose_hero_file,
            commands::art_choose_logo_file,
            commands::art_set_logo_layout,
            commands::steamgriddb_search_heroes,
            commands::steamgriddb_search_logos,
            screenshots::screenshots_list,
            screenshots::screenshots_add,
            screenshots::screenshots_import_steam,
            screenshots::screenshots_remove,
            screenshots::screenshots_set_as_hero,
            sessions::sessions_page,
            sessions::sessions_update,
            sessions::sessions_delete,
            sessions::sessions_set_journal,
            sessions::sessions_share_text,
            sessions::sessions_export,
            commands::igdb_status,
            commands::igdb_save_credentials,
            commands::igdb_clear_credentials,
            commands::igdb_test,
            commands::igdb_get,
            commands::igdb_search,
            commands::igdb_choose,
            commands::igdb_reset_match,
            commands::igdb_fetch_all,
            commands::igdb_cancel_fetch_all,
            commands::igdb_progress,
            commands::wikimedia_get,
            commands::wikimedia_search,
            commands::wikimedia_choose,
            commands::wikimedia_reset_match,
            commands::wikimedia_use_logo,
            commands::wikimedia_use_cover,
            storage::storage_list,
            storage::storage_rescan,
            storage::storage_uninstall,
            storage::recent_list,
            storage::recent_dismiss,
            stats::stats_summary,
            stats::stats_store_times,
            stats_details::stats_details,
            updater::updates_check,
            updater::updates_auto_check,
            updater::updates_last,
            updater::updates_install,
            accounts::accounts_status,
            accounts::accounts_sign_in,
            accounts::accounts_cancel_sign_in,
            accounts::accounts_sign_out,
            accounts::accounts_set_mode,
            accounts::accounts_sync,
            accounts::accounts_submit_code,
            accounts::setup::setup_get,
            accounts::setup::setup_save,
            unknown_game_commands::unknown_games_list,
            unknown_game_commands::unknown_games_add,
            unknown_game_commands::unknown_games_dismiss,
            unknown_game_commands::unknown_games_ignored,
            unknown_game_commands::unknown_games_unignore,
            backloggd::backloggd_status,
            backloggd::backloggd_connect,
            backloggd::backloggd_cancel,
            backloggd::backloggd_disconnect,
            backloggd::backloggd_set_auto,
            backloggd::backloggd_show,
            backloggd::backloggd_retry,
            backloggd::backloggd_resolve,
            backloggd::backloggd_game,
            backloggd::backloggd_set_game,
            backloggd::backloggd_past_sessions,
            backloggd::backloggd_add_sessions,
            backloggd::backloggd_fields,
            backloggd::backloggd_send_fields,
            backloggd::backloggd_cancel_fields,
            backloggd::backloggd_review,
            save_backup_commands::save_backups_get,
            save_backup_commands::save_backups_detect,
            save_backup_commands::save_backups_search,
            save_backup_commands::save_backups_browse_folder,
            save_backup_commands::save_backups_use_candidate,
            save_backup_commands::save_backups_set_mapping,
            save_backup_commands::save_backups_remove_mapping,
            save_backup_commands::save_backups_set_override,
            save_backup_commands::save_backups_create,
            save_backup_commands::save_backups_files,
            save_backup_commands::save_backups_preview_restore,
            save_backup_commands::save_backups_restore,
            save_backup_commands::save_backups_recover,
            save_backup_commands::save_backups_update,
            save_backup_commands::save_backups_delete,
            save_backup_commands::save_backups_delete_game,
            save_backup_commands::save_backups_export,
            save_backup_commands::save_backups_import,
            save_backup_commands::save_backups_cancel,
            save_backup_commands::save_backups_overview,
            save_backup_commands::save_backups_set_settings,
            save_backup_commands::save_backups_move_storage,
            save_backup_commands::save_backups_remove_old_storage,
            save_backup_commands::save_backups_open_folder,
        ]))
        .run(tauri::generate_context!())
        .expect("error while running GameLobbies");
}

#[cfg(test)]
mod command_list {
    include!("../command_list.rs");
}

#[cfg(test)]
#[path = "lib.tests.rs"]
mod tests;
