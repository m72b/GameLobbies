// The wallpaper behind the library. The chosen picture is decoded and written again as a copy in the covers
// folder, so its metadata, animation and any trailing data are left behind; the original is only read.

use crate::db;
use crate::state::AppState;
use crate::types::{AppBackground, Settings};
use anyhow::{anyhow, bail, Result};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use regex::Regex;
use serde_json::{json, Map};
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::LazyLock;
use tauri::{AppHandle, Manager, State, WebviewWindow};

const EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp"];
const MAX_BYTES: u64 = 20 * 1024 * 1024;
const MAX_SOURCE_DIMENSION: u32 = 16_384;
const MAX_DECODED_BYTES: u64 = 512 * 1024 * 1024;
const MAX_WIDTH: u32 = 3840;
const MAX_HEIGHT: u32 = 2160;
const JPEG_QUALITY: u8 = 92;

static WALLPAPER_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\Awallpaper-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\.(png|jpg|webp)\z",
    )
    .unwrap()
});

pub fn wallpaper_name_ok(name: &str) -> bool {
    WALLPAPER_NAME.is_match(name)
}

fn read_source(source: &Path) -> Result<(Vec<u8>, ImageFormat)> {
    let allowed = source
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()));
    if !allowed {
        bail!("Choose a PNG, JPEG or WebP image.");
    }
    let unreadable = || anyhow!("Could not read that image.");
    let too_large = || {
        anyhow!(
            "Choose an image smaller than {} MB.",
            MAX_BYTES / (1024 * 1024)
        )
    };
    let meta = std::fs::metadata(source).map_err(|_| unreadable())?;
    if !meta.is_file() {
        return Err(unreadable());
    }
    if meta.len() > MAX_BYTES {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(source)
        .and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|_| unreadable())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(too_large());
    }
    let format = match crate::covercache::sniff(&bytes) {
        Some("png") => ImageFormat::Png,
        Some("jpg") => ImageFormat::Jpeg,
        Some("webp") => ImageFormat::WebP,
        _ => bail!("That file is not a supported image."),
    };
    Ok((bytes, format))
}

fn decode(bytes: &[u8], format: ImageFormat) -> Result<DynamicImage> {
    let unusable = |_| anyhow!("That image is damaged or too large to open.");
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_DIMENSION);
    limits.max_image_height = Some(MAX_SOURCE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(unusable)?;
    let (width, height) = decoder.dimensions();
    if width == 0
        || height == 0
        || width > MAX_SOURCE_DIMENSION
        || height > MAX_SOURCE_DIMENSION
        || decoder.total_bytes() > MAX_DECODED_BYTES
    {
        bail!("That image is damaged or too large to open.");
    }
    let orientation = decoder.orientation().map_err(unusable)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(unusable)?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn encode(image: &DynamicImage) -> Result<(Vec<u8>, &'static str)> {
    let failed = |_| anyhow!("Could not prepare that image.");
    let see_through = image.color().has_alpha() && image.to_rgba8().pixels().any(|p| p.0[3] < 255);
    let mut out = Cursor::new(Vec::new());
    if see_through {
        DynamicImage::ImageRgba8(image.to_rgba8())
            .write_to(&mut out, ImageFormat::Png)
            .map_err(failed)?;
        return Ok((out.into_inner(), "png"));
    }
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
        .encode_image(&image.to_rgb8())
        .map_err(failed)?;
    Ok((out.into_inner(), "jpg"))
}

pub fn import_wallpaper(covers_dir: &Path, source: &Path) -> Result<String> {
    let (bytes, format) = read_source(source)?;
    let mut image = decode(&bytes, format)?;
    if image.width() > MAX_WIDTH || image.height() > MAX_HEIGHT {
        image = image.resize(MAX_WIDTH, MAX_HEIGHT, image::imageops::FilterType::Triangle);
    }
    let (bytes, ext) = encode(&image)?;
    let name = format!("wallpaper-{}.{ext}", uuid::Uuid::new_v4());
    let failed = |_| anyhow!("Could not save the image.");
    std::fs::create_dir_all(covers_dir).map_err(failed)?;
    let path = covers_dir.join(&name);
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .and_then(|mut f| f.write_all(&bytes).and_then(|()| f.sync_all()));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&path);
        return Err(failed(e));
    }
    Ok(name)
}

fn delete_wallpaper(covers_dir: &Path, name: &str) {
    if wallpaper_name_ok(name) {
        let _ = std::fs::remove_file(covers_dir.join(name));
    }
}

fn store(conn: &rusqlite::Connection, background: &AppBackground) -> Result<Settings> {
    let mut patch = Map::new();
    patch.insert("background".into(), json!(background));
    db::put_settings(conn, patch)
}

// The new setting is saved before the old picture goes, and a picture whose setting could not be saved is
// taken away again, so a failure never leaves the setting without its file.
pub fn use_wallpaper(
    conn: &rusqlite::Connection,
    covers_dir: &Path,
    name: &str,
) -> Result<Settings> {
    let saved = db::get_settings(conn).and_then(|current| {
        let old = current.background.image.clone();
        let next = AppBackground {
            kind: "image".into(),
            image: name.into(),
            ..current.background
        };
        store(conn, &next).map(|settings| (settings, old))
    });
    match saved {
        Ok((settings, old)) => {
            if old != name {
                delete_wallpaper(covers_dir, &old);
            }
            Ok(settings)
        }
        Err(e) => {
            delete_wallpaper(covers_dir, name);
            Err(e)
        }
    }
}

/// Settings that come from the window or a backup can't change which wallpaper file is in use.
pub fn keep_wallpaper(
    conn: &rusqlite::Connection,
    patch: &mut serde_json::Map<String, serde_json::Value>,
) -> Result<()> {
    if let Some(serde_json::Value::Object(background)) = patch.get_mut("background") {
        let image = db::get_settings(conn)?.background.image;
        background.insert("image".into(), image.into());
    }
    Ok(())
}

pub fn remove_wallpaper(conn: &rusqlite::Connection, covers_dir: &Path) -> Result<Settings> {
    let current = db::get_settings(conn)?.background;
    let old = current.image.clone();
    let kind = if current.kind == "image" {
        "theme".into()
    } else {
        current.kind.clone()
    };
    let settings = store(
        conn,
        &AppBackground {
            kind,
            image: String::new(),
            ..current
        },
    )?;
    delete_wallpaper(covers_dir, &old);
    Ok(settings)
}

type CmdResult<T> = std::result::Result<T, String>;

#[tauri::command]
pub async fn appearance_choose_wallpaper(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> CmdResult<Option<Settings>> {
    let Some(source) = crate::commands::pick_file(&window, "Images", EXTENSIONS).await else {
        return Ok(None);
    };
    let covers_dir = state.covers_dir();
    let handle = app.clone();
    let settings = tauri::async_runtime::spawn_blocking(move || {
        let name = import_wallpaper(&covers_dir, &source)?;
        let state = handle.state::<AppState>();
        let conn = state.db.lock();
        use_wallpaper(&conn, &covers_dir, &name)
    })
    .await
    .map_err(|_| "Could not prepare that image.".to_string())?
    .map_err(|e| e.to_string())?;
    Ok(Some(crate::commands::notify_settings(&app, settings)))
}

#[tauri::command]
pub async fn appearance_remove_wallpaper(
    app: AppHandle,
    state: State<'_, AppState>,
) -> CmdResult<Settings> {
    let settings =
        remove_wallpaper(&state.db.lock(), &state.covers_dir()).map_err(|e| e.to_string())?;
    Ok(crate::commands::notify_settings(&app, settings))
}

#[cfg(test)]
#[path = "appearance.tests.rs"]
mod tests;
