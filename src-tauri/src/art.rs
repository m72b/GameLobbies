// Game page art (`art_get`): hero and logo candidate URLs in priority order (the user's choice,
// Steam assets, SteamGridDB cached in `game_art`). Missing art is never an error. Custom values are
// a SteamGridDB https image URL or a `lobby-cover://<name>` file in the covers folder.

use crate::db::{self, CachedArt};
use crate::state::AppState;
use crate::steamgriddb::{self, steam_app_id, GridPrefs};
use crate::types::{now_ms, Game, GameArt, GamePageCustom};
use crate::validation::{self, LOBBY_COVER_PREFIX, PAGE_IMAGE_EXTENSIONS};
use anyhow::{anyhow, bail, Result};
use rusqlite::Connection;
use std::io::{Read, Write};
use std::path::Path;

pub const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Hero,
    Logo,
}

impl Slot {
    fn name(self) -> &'static str {
        match self {
            Self::Hero => "hero",
            Self::Logo => "logo",
        }
    }

    fn field(self, custom: &mut GamePageCustom) -> &mut Option<String> {
        match self {
            Self::Hero => &mut custom.hero,
            Self::Logo => &mut custom.logo,
        }
    }
}

pub const ART_TTL_MS: i64 = 30 * 24 * 3_600_000;
const FUTURE_SKEW_MS: i64 = 24 * 3_600_000;

pub fn steam_art(app_id: &str) -> (String, String) {
    let base = format!("https://cdn.akamai.steamstatic.com/steam/apps/{app_id}");
    (
        format!("{base}/library_hero.jpg"),
        format!("{base}/logo.png"),
    )
}

fn steam_hero_2x(app_id: &str) -> String {
    format!("https://cdn.akamai.steamstatic.com/steam/apps/{app_id}/library_hero_2x.jpg")
}

pub fn is_fresh(cached: &CachedArt, prefs_key: &str, now: i64) -> bool {
    cached.prefs == prefs_key
        && cached.fetched_at <= now + FUTURE_SKEW_MS
        && now - cached.fetched_at < ART_TTL_MS
}

pub fn combine(game: &Game, sgdb: Option<(Vec<String>, Vec<String>)>) -> GameArt {
    let mut art = GameArt::default();
    if let Some(app_id) = steam_app_id(game) {
        let (hero, logo) = steam_art(app_id);
        art.hero.push(steam_hero_2x(app_id));
        art.hero.push(hero);
        art.logo.push(logo);
    }
    if let Some((hero, logo)) = sgdb {
        for (list, extra) in [(&mut art.hero, hero), (&mut art.logo, logo)] {
            for url in extra {
                if !list.contains(&url) {
                    list.push(url);
                }
            }
        }
    }
    art
}

pub fn with_custom(mut art: GameArt, custom: GamePageCustom) -> GameArt {
    for (list, chosen) in [(&mut art.hero, &custom.hero), (&mut art.logo, &custom.logo)] {
        if let Some(url) = chosen {
            list.retain(|u| u != url);
            list.insert(0, url.clone());
        }
    }
    art.custom = custom;
    art
}

pub fn resolve_image_value(raw: &str, covers_dir: &Path) -> Result<String> {
    let value = validation::page_art_value(raw)?;
    if let Some(name) = validation::lobby_cover_name(&value) {
        let exists = std::fs::symlink_metadata(covers_dir.join(name)).is_ok_and(|m| m.is_file());
        if !exists {
            bail!("That image file no longer exists.");
        }
    }
    Ok(value)
}

fn update(
    conn: &Connection,
    game_id: &str,
    change: impl FnOnce(&mut GamePageCustom),
) -> Result<GamePageCustom> {
    let mut custom = db::page_custom(conn, game_id)?;
    change(&mut custom);
    if !db::put_page_custom(conn, game_id, &custom)? {
        bail!("Game not found.");
    }
    Ok(custom)
}

pub fn set_image(
    conn: &Connection,
    covers_dir: &Path,
    game_id: &str,
    slot: Slot,
    value: Option<&str>,
) -> Result<GamePageCustom> {
    let value = value
        .map(|v| resolve_image_value(v, covers_dir))
        .transpose()?;
    if let Some(v) = value.as_deref() {
        if crate::wikimedia::licence::valid_image_url(v)
            && crate::wikimedia::image(conn, v).is_none()
        {
            bail!("Choose Wikimedia images under Customize, so their credit can be shown.");
        }
    }
    update(conn, game_id, |custom| *slot.field(custom) = value)
}

pub fn set_logo_layout(
    conn: &Connection,
    game_id: &str,
    position: &str,
    scale: f64,
) -> Result<GamePageCustom> {
    let (position, scale) = validation::logo_layout(position, scale)?;
    update(conn, game_id, |custom| {
        custom.logo_position = position;
        custom.logo_scale = scale;
    })
}

pub fn sniff_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else if bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && matches!(&bytes[8..12], b"avif" | b"avis" | b"mif1" | b"msf1")
    {
        Some("avif")
    } else {
        None
    }
}

pub fn image_file_name(game_id: &str, slot: Slot, ext: &str) -> String {
    let clean: String = game_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(60)
        .collect();
    format!("{}-{clean}-{}.{ext}", slot.name(), uuid::Uuid::new_v4())
}

pub fn import_image_file(
    covers_dir: &Path,
    game_id: &str,
    slot: Slot,
    source: &Path,
) -> Result<String> {
    let name = import_image_as(
        covers_dir,
        source,
        &ImageRules {
            extensions: PAGE_IMAGE_EXTENSIONS,
            kinds: "PNG, JPEG, WebP, GIF or AVIF",
            max_bytes: MAX_IMAGE_BYTES,
        },
        |ext| image_file_name(game_id, slot, ext),
    )?;
    Ok(format!("{LOBBY_COVER_PREFIX}{name}"))
}

pub struct ImageRules {
    pub extensions: &'static [&'static str],
    pub kinds: &'static str,
    pub max_bytes: u64,
}

pub fn import_image_as(
    covers_dir: &Path,
    source: &Path,
    rules: &ImageRules,
    name: impl FnOnce(&str) -> String,
) -> Result<String> {
    let ext_ok = source
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| rules.extensions.contains(&e.to_ascii_lowercase().as_str()));
    if !ext_ok {
        bail!("Choose a {} image.", rules.kinds);
    }
    let max = rules.max_bytes;
    let too_large = || anyhow!("Choose an image smaller than {} MB.", max / (1024 * 1024));
    let unreadable = || anyhow!("Could not read that image.");
    let meta = std::fs::metadata(source).map_err(|_| unreadable())?;
    if !meta.is_file() {
        return Err(unreadable());
    }
    if meta.len() > max {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(source)
        .and_then(|f| f.take(max + 1).read_to_end(&mut bytes))
        .map_err(|_| unreadable())?;
    if bytes.len() as u64 > max {
        return Err(too_large());
    }
    let ext = crate::covercache::sniff(&bytes)
        .filter(|ext| rules.extensions.contains(ext))
        .ok_or_else(|| anyhow!("That file is not a supported image."))?;
    std::fs::create_dir_all(covers_dir)?;
    let name = name(ext);
    let path = covers_dir.join(&name);
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut f| f.write_all(&bytes));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&path);
        return Err(anyhow!("Could not save the image: {e}"));
    }
    Ok(name)
}

pub async fn get(state: &AppState, game_id: &str) -> Result<GameArt> {
    let (game, cached, prefs, custom) = {
        let conn = state.db.lock();
        (
            db::get_game(&conn, game_id)?,
            db::cached_art(&conn, game_id)?,
            GridPrefs::from_settings(&db::get_settings(&conn)?),
            db::page_custom(&conn, game_id)?,
        )
    };
    let Some(game) = game else {
        return Ok(GameArt::default());
    };
    let key = prefs.art_cache_key();
    let now = now_ms();
    let cached = cached.filter(|c| c.prefs == key);
    let sgdb = match cached {
        Some(c) if is_fresh(&c, &key, now) => Some((c.hero, c.logo)),
        stale => match steamgriddb::fetch_art(state, &game, &prefs).await {
            Ok(Some((hero, logo))) => {
                let entry = CachedArt {
                    hero,
                    logo,
                    prefs: key,
                    fetched_at: now,
                };
                if let Err(e) = db::put_cached_art(&state.db.lock(), game_id, &entry) {
                    log::warn!("Could not cache game art: {e:#}");
                }
                Some((entry.hero, entry.logo))
            }
            Ok(None) => stale.map(|c| (c.hero, c.logo)),
            Err(e) => {
                log::warn!("SteamGridDB art lookup failed: {e:#}");
                stale.map(|c| (c.hero, c.logo))
            }
        },
    };
    let conn = state.db.lock();
    let wiki = crate::wikimedia::logo_urls(&conn, game_id);
    let art = with_custom(with_wikimedia(combine(&game, sgdb), wiki), custom);
    Ok(with_credits(&conn, &state.covers_dir(), art))
}

pub fn uncredited(conn: &Connection, game_id: &str) -> Vec<String> {
    let custom = db::page_custom(conn, game_id).unwrap_or_default();
    let values: Vec<String> = [custom.hero, custom.logo].into_iter().flatten().collect();
    crate::wikimedia::uncredited(conn, &values)
}

pub fn with_wikimedia(mut art: GameArt, logos: Vec<String>) -> GameArt {
    for url in logos {
        if !art.logo.contains(&url) {
            art.logo.push(url);
        }
    }
    art
}

pub fn with_credits(conn: &Connection, covers_dir: &Path, mut art: GameArt) -> GameArt {
    let mut items = Vec::new();
    for (list, kind) in [(&mut art.hero, "hero"), (&mut art.logo, "logo")] {
        list.retain(|v| {
            !crate::wikimedia::licence::valid_image_url(v)
                || crate::wikimedia::image(conn, v).is_some()
        });
        for value in list.iter_mut() {
            if crate::wikimedia::licence::valid_image_url(value) {
                let display = crate::covercache::cached_value(conn, covers_dir, value);
                items.push((value.clone(), display.clone(), kind));
                *value = display;
            }
        }
    }
    art.credits = crate::wikimedia::credits_for(conn, &items);
    art
}

#[cfg(test)]
#[path = "art.tests.rs"]
mod tests;
