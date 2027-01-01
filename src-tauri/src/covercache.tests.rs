use super::*;
use crate::db;
use crate::types::GamePatch;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir =
            std::env::temp_dir().join(format!("game-lobby-covers-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn local(url: &Url) -> bool {
    url.scheme() == "http" && url.host_str() == Some("127.0.0.1")
}

fn client(timeout: Duration) -> reqwest::Client {
    http_client(local, timeout).unwrap()
}

fn response(status: &str, headers: &[(&str, String)], body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
    for (name, value) in headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str("\r\n");
    let mut out = out.into_bytes();
    out.extend_from_slice(body);
    out
}

fn ok(body: &[u8]) -> Vec<u8> {
    response(
        "200 OK",
        &[("Content-Length", body.len().to_string())],
        body,
    )
}

type Handler = Arc<dyn Fn(&str, u16) -> Option<Vec<u8>> + Send + Sync>;

async fn serve(handler: Handler) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let handler = handler.clone();
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut buf = [0u8; 1024];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => request.extend_from_slice(&buf[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&request);
                let path = text.split_whitespace().nth(1).unwrap_or("/").to_string();
                match handler(&path, port) {
                    Some(bytes) => {
                        let _ = socket.write_all(&bytes).await;
                        let _ = socket.shutdown().await;
                    }
                    None => tokio::time::sleep(Duration::from_secs(5)).await,
                }
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

fn png(width: u32, height: u32, alpha: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let img = if alpha {
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_fn(width, height, |x, _| {
            image::Rgba([(x % 256) as u8, 40, 90, if x % 2 == 0 { 0 } else { 255 }])
        }))
    } else {
        image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 90])
        }))
    };
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&[0, 0, 0, 0]);
    out
}

fn png_with(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in chunks {
        out.extend(chunk(kind, data));
    }
    out
}

fn webp_with(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut body = b"WEBP".to_vec();
    for (kind, data) in chunks {
        body.extend_from_slice(*kind);
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        body.extend_from_slice(data);
        if data.len() % 2 == 1 {
            body.push(0);
        }
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

#[test]
fn sweep_keeps_igdb_images_of_cached_metadata() {
    let dir = TempDir::new();
    let db = Db::memory().unwrap();
    let conn = db.lock();
    crate::db::save_game(
        &conn,
        &crate::types::GamePatch {
            title: Some("G".into()),
            store: Some("Steam".into()),
            ..crate::types::GamePatch::new("g")
        },
    )
    .unwrap();
    let meta = serde_json::json!({"igdbId": 1, "name": "G", "screenshots": ["s1"], "shape": crate::igdb::CACHE_SHAPE});
    crate::db::put_metadata(
        &conn,
        "g",
        &crate::db::CachedMetadata {
            igdb_id: Some(1),
            json: Some(meta.to_string()),
            fetched_at: 1,
            source: "auto".into(),
        },
    )
    .unwrap();
    let kept = "https://images.igdb.com/igdb/image/upload/t_1080p/s1.jpg";
    let dropped = "https://images.igdb.com/igdb/image/upload/t_1080p/old.jpg";
    for (url, body) in [(kept, b"one".as_slice()), (dropped, b"two".as_slice())] {
        let name = file_name(url, body, "jpg");
        std::fs::write(dir.0.join(&name), body).unwrap();
        commit(&conn, url, &name).unwrap();
    }
    assert_eq!(sweep(&conn, &dir.0).unwrap(), 1);
    assert!(lookup(&conn, kept).unwrap().is_some());
    assert!(lookup(&conn, dropped).unwrap().is_none());
    crate::db::delete_metadata(&conn, "g").unwrap();
    assert_eq!(sweep(&conn, &dir.0).unwrap(), 1);
}

#[test]
fn sweep_keeps_covers_of_linked_entries() {
    let dir = TempDir::new();
    let db = Db::memory().unwrap();
    let conn = db.lock();
    let mut files = Vec::new();
    for (url, body) in [
        ("https://cdn2.steamgriddb.com/grid/a.png", b"one".as_slice()),
        ("https://cdn2.steamgriddb.com/grid/b.png", b"two".as_slice()),
        (
            "https://cdn2.steamgriddb.com/grid/c.png",
            b"three".as_slice(),
        ),
    ] {
        let name = file_name(url, body, "png");
        std::fs::write(dir.0.join(&name), body).unwrap();
        commit(&conn, url, &name).unwrap();
        files.push((url, name));
    }
    let snapshot = serde_json::json!({
        "title": "Entry",
        "cover": local_value(&files[0].1),
        "defaultCover": local_value(&files[1].1),
    });
    conn.execute(
        "INSERT INTO game_links(memberId,gameId,linkedAt,snapshot) VALUES('m','g',1,?)",
        [snapshot.to_string()],
    )
    .unwrap();
    assert_eq!(sweep(&conn, &dir.0).unwrap(), 1);
    assert!(lookup(&conn, files[0].0).unwrap().is_some());
    assert!(lookup(&conn, files[1].0).unwrap().is_some());
    assert!(lookup(&conn, files[2].0).unwrap().is_none());
    assert!(dir.0.join(&files[0].1).exists() && !dir.0.join(&files[2].1).exists());
    conn.execute("DELETE FROM game_links", []).unwrap();
    assert_eq!(sweep(&conn, &dir.0).unwrap(), 2);
}

#[test]
fn only_https_covers_on_allowed_hosts_are_cached() {
    for ok in [
        "https://cdn2.steamgriddb.com/grid/abc.png",
        "https://steamgriddb.com/x.jpg",
        "https://cdn.akamai.steamstatic.com/steam/apps/400/library_600x900.jpg",
        "https://CDN.Cloudflare.SteamStatic.com/steam/apps/400/library_600x900.jpg",
        "https://shared.akamai.steamstatic.com/a.jpg",
        "https://steamcdn-a.akamaihd.net/steam/apps/400/header.jpg",
        "https://images.igdb.com/igdb/image/upload/t_screenshot_big/sc6lrc.jpg",
    ] {
        assert!(cacheable(ok, is_allowed).is_some(), "{ok} should be cached");
    }
    let long = format!("https://cdn2.steamgriddb.com/{}", "a".repeat(2100));
    for bad in [
        "http://cdn2.steamgriddb.com/grid/abc.png",
        "https://cdn2.steamgriddb.com:8443/grid/abc.png",
        "https://user:pw@cdn2.steamgriddb.com/grid/abc.png",
        "https://cdn3.steamgriddb.com/grid/abc.png",
        "https://evilsteamgriddb.com/x.png",
        "https://cdn2.steamgriddb.com.evil.example/x.png",
        "https://evil.example/?u=cdn2.steamgriddb.com",
        "https://cdn1.epicgames.com/x.jpg",
        "http://images.igdb.com/igdb/image/upload/t_thumb/x.jpg",
        "https://images.igdb.com.evil.example/x.jpg",
        "https://img.igdb.com/x.jpg",
        "file:///C:/Windows/win.ini",
        "lobby-cover://cache-0123456789abcdef-0123456789ab.png",
        "C:\\covers\\a.png",
        "",
        long.as_str(),
    ] {
        assert!(
            cacheable(bad, is_allowed).is_none(),
            "{bad} should not be cached"
        );
    }
}

#[tokio::test]
async fn downloads_refuse_disallowed_urls_and_redirects_to_other_hosts() {
    let base = serve(Arc::new(|path, port| match path {
        "/image.png" => Some(ok(&png(4, 6, false))),
        "/hop" => Some(response(
            "302 Found",
            &[
                ("Location", "/image.png".into()),
                ("Content-Length", "0".into()),
            ],
            b"",
        )),
        "/away" => Some(response(
            "302 Found",
            &[
                ("Location", format!("http://localhost:{port}/image.png")),
                ("Content-Length", "0".into()),
            ],
            b"",
        )),
        "/loop" => Some(response(
            "302 Found",
            &[("Location", "/loop".into()), ("Content-Length", "0".into())],
            b"",
        )),
        _ => Some(response(
            "404 Not Found",
            &[("Content-Length", "0".into())],
            b"",
        )),
    }))
    .await;
    let client = client(Duration::from_secs(5));
    let max = MAX_IMAGE_BYTES;
    assert!(download(&client, &format!("{base}/image.png"), local, max)
        .await
        .is_ok());
    assert!(download(&client, &format!("{base}/hop"), local, max)
        .await
        .is_ok());
    assert_eq!(
        download(&client, &format!("{base}/away"), local, max).await,
        Err(FetchError::NotAllowed)
    );
    assert_eq!(
        download(&client, &format!("{base}/loop"), local, max).await,
        Err(FetchError::NotAllowed)
    );
    assert_eq!(
        download(&client, &format!("{base}/missing.png"), local, max).await,
        Err(FetchError::Http(404))
    );
    assert_eq!(
        download(&client, &format!("{base}/image.png"), is_allowed, max).await,
        Err(FetchError::NotAllowed)
    );
    assert_eq!(
        download(&client, "not a url", local, max).await,
        Err(FetchError::NotAllowed)
    );
}

#[tokio::test]
async fn the_size_cap_is_enforced_while_streaming() {
    let body = vec![7u8; 5000];
    let declared = body.clone();
    let base = serve(Arc::new(move |path, _| match path {
        "/stream" => Some(response("200 OK", &[], &body)),
        "/declared" => Some(ok(&declared)),
        _ => Some(ok(&[1, 2, 3])),
    }))
    .await;
    let client = client(Duration::from_secs(5));
    for path in ["stream", "declared"] {
        assert_eq!(
            download(&client, &format!("{base}/{path}"), local, 1000).await,
            Err(FetchError::TooLarge),
            "{path}"
        );
        assert_eq!(
            download(&client, &format!("{base}/{path}"), local, 5000)
                .await
                .map(|b| b.len()),
            Ok(5000),
            "{path}"
        );
    }
}

#[tokio::test]
async fn a_silent_server_times_out() {
    let base = serve(Arc::new(|_, _| None)).await;
    let client = client(Duration::from_millis(300));
    let result = download(&client, &format!("{base}/slow.png"), local, 1000).await;
    assert!(matches!(result, Err(FetchError::Network(_))), "{result:?}");
}

#[tokio::test]
async fn content_is_checked_by_magic_bytes() {
    let html = b"<!doctype html><html><body>Not an image</body></html>".to_vec();
    let page = html.clone();
    let base = serve(Arc::new(move |_, _| {
        Some(response(
            "200 OK",
            &[
                ("Content-Type", "image/png".into()),
                ("Content-Length", page.len().to_string()),
            ],
            &page,
        ))
    }))
    .await;
    let dir = TempDir::new();
    let client = client(Duration::from_secs(5));
    let result = fetch_to_file(&client, &dir.0, &format!("{base}/cover.png"), local).await;
    assert_eq!(result, Err(FetchError::NotImage));
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);

    assert_eq!(prepare(html), Err(FetchError::NotImage));
    assert_eq!(prepare(Vec::new()), Err(FetchError::NotImage));
    assert_eq!(sniff(b"GIF89a\x01\0\x01\0"), Some("gif"));
    assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
    assert_eq!(sniff(b"<svg xmlns='http://www.w3.org/2000/svg'/>"), None);
}

#[test]
fn animations_are_detected_and_kept_byte_for_byte() {
    let ihdr: &[u8] = &[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0];
    let apng = png_with(&[
        (b"IHDR", ihdr),
        (b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]),
        (b"IDAT", &[0]),
    ]);
    let late = png_with(&[(b"IHDR", ihdr), (b"IDAT", &[0]), (b"acTL", &[0; 8])]);
    assert!(is_apng(&apng));
    assert!(!is_apng(&late), "acTL after IDAT is not an animation");
    assert!(!is_apng(&png(3, 3, false)));
    assert!(!is_apng(&apng[..20]), "truncated");
    assert!(!is_apng(b"not a png"));

    let animated = webp_with(&[
        (b"VP8X", &[0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        (b"ANIM", &[0; 6]),
    ]);
    let anim_only = webp_with(&[(b"ICCP", &[1, 2, 3]), (b"ANIM", &[0; 6])]);
    let still = webp_with(&[
        (b"VP8X", &[0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        (b"VP8 ", &[0; 10]),
    ]);
    let simple = webp_with(&[(b"VP8L", &[0x2f, 0, 0, 0, 0])]);
    assert!(is_animated_webp(&animated));
    assert!(is_animated_webp(&anim_only));
    assert!(!is_animated_webp(&still));
    assert!(!is_animated_webp(&simple));
    assert!(!is_animated_webp(&animated[..14]));

    let mut big_apng = apng.clone();
    big_apng.extend(vec![0u8; SHRINK_ABOVE_BYTES + 10]);
    assert_eq!(prepare(big_apng.clone()), Ok((big_apng, "png")));
    assert_eq!(prepare(animated.clone()), Ok((animated, "webp")));
    let gif = b"GIF89a\x01\0\x01\0\0\0\0;".to_vec();
    assert_eq!(prepare(gif.clone()), Ok((gif, "gif")));
}

#[test]
fn large_static_covers_are_scaled_down_to_fit() {
    let dims = |bytes: &[u8]| {
        image::load_from_memory(bytes)
            .map(|i| (i.width(), i.height()))
            .unwrap()
    };
    let (bytes, ext) = prepare(png(1200, 1200, false)).unwrap();
    assert_eq!((dims(&bytes), ext), ((600, 600), "jpg"));
    assert_eq!(sniff(&bytes), Some("jpg"));

    let (bytes, ext) = prepare(png(1000, 2000, true)).unwrap();
    assert_eq!(
        (dims(&bytes), ext),
        ((450, 900), "png"),
        "transparency keeps PNG"
    );

    let (bytes, ext) = prepare(png(1800, 900, false)).unwrap();
    assert_eq!((dims(&bytes), ext), ((600, 300), "jpg"));

    let igdb = "https://images.igdb.com/igdb/image/upload/t_1080p/abc.jpg";
    assert_eq!(bounds_for(igdb), SCREENSHOT_BOUNDS);
    assert_eq!(
        bounds_for("https://cdn2.steamgriddb.com/grid/a.png"),
        COVER_BOUNDS
    );
    assert_eq!(
        bounds_for("https://images.igdb.com.evil.example/x.jpg"),
        COVER_BOUNDS
    );
    let wide = png(1280, 720, false);
    assert_eq!(
        dims(&prepare_with(wide.clone(), SCREENSHOT_BOUNDS).unwrap().0),
        (1280, 720)
    );
    let (bytes, _) = prepare_with(png(3840, 2160, false), SCREENSHOT_BOUNDS).unwrap();
    assert_eq!(dims(&bytes), (1920, 1080));

    let small = png(300, 450, false);
    assert_eq!(prepare(small.clone()), Ok((small, "png")));
    let exact = png(600, 900, false);
    assert!(exact.len() <= SHRINK_ABOVE_BYTES);
    assert_eq!(prepare(exact.clone()), Ok((exact, "png")));

    let mut broken = b"\x89PNG\r\n\x1a\n".to_vec();
    broken.extend(vec![0xAB; SHRINK_ABOVE_BYTES + 1]);
    assert_eq!(prepare(broken.clone()), Ok((broken, "png")));
}

#[test]
fn file_names_come_only_from_hashes() {
    let url = "https://cdn2.steamgriddb.com/grid/../../..%2F..%5Cevil/CON.png?x=/a\\b";
    let name = file_name(url, b"content", "png");
    assert!(is_cache_file_name(&name), "{name}");
    assert!(!name.contains(['/', '\\', ':']) && !name.contains(".."));
    assert!(crate::validation::lobby_cover_name(&local_value(&name)).is_some());
    assert_eq!(name, file_name(url, b"content", "png"), "stable");
    assert_ne!(
        name,
        file_name(url, b"other", "png"),
        "new content, new name"
    );
    assert_ne!(
        name,
        file_name("https://cdn2.steamgriddb.com/b.png", b"content", "png")
    );

    let dir = TempDir::new();
    let covers = dir.0.join("covers");
    write_file(&covers, &name, b"one").unwrap();
    assert_eq!(std::fs::read(covers.join(&name)).unwrap(), b"one");
    write_file(&covers, &name, b"one").unwrap();
    for bad in [
        "../escape.png",
        "..\\escape.png",
        "C:\\escape.png",
        "/abs/cache-0123456789abcdef-0123456789ab.png",
        "cache-0123456789abcdef-0123456789ab.png/../../x.png",
        "custom-1.png",
        "cache-0123456789abcdef-0123456789ab.exe",
    ] {
        assert!(write_file(&covers, bad, b"x").is_err(), "{bad}");
    }
    assert!(!dir.0.join("escape.png").exists());
    let entries: Vec<_> = std::fs::read_dir(&covers)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, [name], "no temporary files left behind");
}

fn game(db: &Db, id: &str, cover: Option<&str>, default_cover: Option<&str>) {
    db::save_game(
        &db.lock(),
        &GamePatch {
            title: Some(id.into()),
            cover: cover.map(str::to_owned),
            default_cover: default_cover.map(str::to_owned),
            ..GamePatch::new(id)
        },
    )
    .unwrap();
}

fn covers_of(db: &Db, id: &str) -> (Option<String>, Option<String>) {
    let g = db::get_game(&db.lock(), id).unwrap().unwrap();
    (g.cover, g.default_cover)
}

#[tokio::test]
async fn the_pass_caches_remote_covers_and_keeps_failures_remote() {
    let image = png(4, 6, false);
    let served = image.clone();
    let base = serve(Arc::new(move |path, _| match path {
        "/a.png" | "/b.png" => Some(ok(&served)),
        _ => Some(response("500 Oops", &[("Content-Length", "0".into())], b"")),
    }))
    .await;
    let (a, b, broken) = (
        format!("{base}/a.png"),
        format!("{base}/b.png"),
        format!("{base}/broken.png"),
    );
    let custom = "lobby-cover://steam_400-1b2c.png";
    let foreign = "https://cdn1.epicgames.com/x.jpg";
    let db = Db::memory().unwrap();
    game(&db, "store", Some(&a), Some(&a));
    game(&db, "chosen", Some(&b), Some(&a));
    game(&db, "custom", Some(custom), Some(&a));
    game(&db, "broken", Some(&broken), Some(&broken));
    game(&db, "foreign", Some(foreign), None);
    game(&db, "skipped", Some(&format!("{base}/skip.png")), None);
    game(&db, "none", None, None);

    let dir = TempDir::new();
    let client = client(Duration::from_secs(5));
    let mut batches = 0;
    let skip = |url: &str| url.ends_with("/skip.png");
    let outcome = run_pass(&db, &dir.0, &client, local, &skip, &mut || batches += 1)
        .await
        .unwrap();
    assert_eq!(outcome.cached, 2);
    assert_eq!(outcome.failed, std::slice::from_ref(&broken));
    assert!(batches >= 1, "the library is told about the new covers");

    let (cover, default_cover) = covers_of(&db, "store");
    let cover = cover.unwrap();
    assert!(cover.starts_with("lobby-cover://cache-"), "{cover}");
    assert_eq!(
        Some(&cover),
        default_cover.as_ref(),
        "not customized: still equal"
    );
    let file = cover.strip_prefix(LOBBY_COVER_PREFIX).unwrap();
    assert_eq!(std::fs::read(dir.0.join(file)).unwrap(), image);

    let (chosen, chosen_default) = covers_of(&db, "chosen");
    assert_ne!(chosen, chosen_default, "still customized");
    assert_eq!(chosen_default.as_ref(), Some(&cover));
    assert!(chosen.unwrap().starts_with("lobby-cover://cache-"));
    assert_eq!(
        covers_of(&db, "custom"),
        (Some(custom.into()), Some(cover.clone()))
    );
    assert_eq!(
        covers_of(&db, "broken"),
        (Some(broken.clone()), Some(broken))
    );
    assert_eq!(covers_of(&db, "foreign"), (Some(foreign.into()), None));
    assert_eq!(
        covers_of(&db, "skipped").0,
        Some(format!("{base}/skip.png"))
    );
    assert_eq!(covers_of(&db, "none"), (None, None));
    {
        let conn = db.lock();
        assert_eq!(source_of(&conn, &cover).unwrap(), a);
        assert_eq!(source_of(&conn, custom).unwrap(), custom);
        assert_eq!(source_of(&conn, foreign).unwrap(), foreign);
    }

    game(&db, "chosen", chosen_default.as_deref(), None);
    assert_eq!(sweep(&db.lock(), &dir.0).unwrap(), 1);
    game(&db, "none", Some(&a), None);
    let mut again = 0;
    let outcome = run_pass(&db, &dir.0, &client, local, &|_| true, &mut || again += 1)
        .await
        .unwrap();
    assert_eq!((outcome.cached, again), (1, 1));
    assert_eq!(covers_of(&db, "none").0, Some(cover));
}

#[tokio::test]
async fn a_cover_that_is_gone_is_asked_for_once_a_month() {
    let requests = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = requests.clone();
    let base = serve(Arc::new(move |_, _| {
        seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Some(response(
            "404 Not Found",
            &[("Content-Length", "0".into())],
            b"",
        ))
    }))
    .await;
    let url = format!("{base}/gone.png");
    let db = Db::memory().unwrap();
    game(&db, "a", Some(&url), Some(&url));
    let dir = TempDir::new();
    let client = client(Duration::from_secs(5));
    let count = || requests.load(std::sync::atomic::Ordering::SeqCst);

    let first = run_pass(&db, &dir.0, &client, local, &|_| false, &mut || {})
        .await
        .unwrap();
    assert_eq!(first.gone, std::slice::from_ref(&url));
    assert!(first.failed.is_empty(), "no quick retries");
    assert_eq!(count(), 1);
    let second = run_pass(&db, &dir.0, &client, local, &|_| false, &mut || {})
        .await
        .unwrap();
    assert_eq!(second, PassOutcome::default());
    assert_eq!(count(), 1, "remembered in the library, not in memory");

    for failed_at in [crate::types::now_ms() - GONE_RETRY_MS - 1, i64::MAX] {
        let before = count();
        db.lock()
            .execute("UPDATE cover_failures SET failedAt=?", [failed_at])
            .unwrap();
        run_pass(&db, &dir.0, &client, local, &|_| false, &mut || {})
            .await
            .unwrap();
        assert_eq!(count(), before + 1);
    }
    assert_eq!(covers_of(&db, "a"), (Some(url.clone()), Some(url)));
}

#[test]
fn only_lasting_errors_stop_the_retries() {
    for error in [
        FetchError::Http(404),
        FetchError::Http(410),
        FetchError::TooLarge,
    ] {
        assert!(error.is_permanent(), "{error}");
    }
    for error in [
        FetchError::Http(403),
        FetchError::Http(429),
        FetchError::Http(500),
        FetchError::NotImage,
        FetchError::Network("offline".into()),
        FetchError::Io("full".into()),
    ] {
        assert!(!error.is_permanent(), "{error}");
    }
}

#[test]
fn chosen_covers_are_adopted_only_while_their_file_exists() {
    let dir = TempDir::new();
    let db = Db::memory().unwrap();
    let url = "https://cdn2.steamgriddb.com/grid/a.png";
    let name = file_name(url, b"x", "png");
    let local = local_value(&name);
    game(&db, "g", Some(url), Some(url));
    {
        let conn = db.lock();
        assert_eq!(
            adopt(&conn, &dir.0, url, Some(&name)).unwrap(),
            url,
            "no file"
        );
        assert_eq!(adopt(&conn, &dir.0, url, Some("../a.png")).unwrap(), url);
        assert_eq!(adopt(&conn, &dir.0, url, None).unwrap(), url);
        assert_eq!(lookup(&conn, url).unwrap(), None);
        std::fs::write(dir.0.join(&name), b"x").unwrap();
        assert_eq!(adopt(&conn, &dir.0, url, Some(&name)).unwrap(), local);
    }
    assert_eq!(covers_of(&db, "g"), (Some(local.clone()), Some(local)));
    std::fs::remove_file(dir.0.join(&name)).unwrap();
    assert_eq!(restore_missing(&db.lock(), &dir.0).unwrap(), 1);
    assert_eq!(covers_of(&db, "g"), (Some(url.into()), Some(url.into())));
    assert_eq!(lookup(&db.lock(), url).unwrap(), None);
}

#[test]
fn orphan_cleanup_only_removes_unreferenced_cache_files() {
    let dir = TempDir::new();
    let db = Db::memory().unwrap();
    let write = |name: &str| std::fs::write(dir.0.join(name), b"x").unwrap();
    let used = file_name("https://cdn2.steamgriddb.com/used.png", b"1", "png");
    let unused = file_name("https://cdn2.steamgriddb.com/unused.png", b"2", "png");
    let page = file_name("https://cdn2.steamgriddb.com/page.png", b"3", "png");
    let (upload, old_upload) = ("custom_abc-1f2e.png", "custom_abc-0000.png");
    for name in [&used, &unused, &page, upload, old_upload] {
        write(name);
    }
    game(
        &db,
        "a",
        Some(&local_value(&used)),
        Some(&local_value(&used)),
    );
    game(&db, "b", Some(&format!("lobby-cover://{upload}")), None);
    {
        let conn = db.lock();
        commit(&conn, "https://cdn2.steamgriddb.com/used.png", &used).unwrap();
        commit(&conn, "https://cdn2.steamgriddb.com/unused.png", &unused).unwrap();
        commit(&conn, "https://cdn2.steamgriddb.com/page.png", &page).unwrap();
        conn.execute(
            "INSERT INTO game_page_custom(gameId,hero,updatedAt) VALUES('a',?,0)",
            [local_value(&page)],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO cover_cache(url,file,fetchedAt) VALUES('https://cdn2.steamgriddb.com/x.png',?,0)",
            [old_upload],
        )
        .unwrap();
        assert_eq!(sweep(&conn, &dir.0).unwrap(), 1);
    }
    for name in [&used, &page, upload, old_upload] {
        assert!(dir.0.join(name).exists(), "{name} must be kept");
    }
    assert!(!dir.0.join(&unused).exists());
    let conn = db.lock();
    assert_eq!(
        lookup(&conn, "https://cdn2.steamgriddb.com/unused.png").unwrap(),
        None
    );
    assert_eq!(
        lookup(&conn, "https://cdn2.steamgriddb.com/used.png").unwrap(),
        Some(used.clone())
    );

    db::remove_game(&conn, "a").unwrap();
    conn.execute("DELETE FROM game_page_custom", []).unwrap();
    assert_eq!(sweep(&conn, &dir.0).unwrap(), 2);
    assert!(dir.0.join(upload).exists() && dir.0.join(old_upload).exists());

    let stray = file_name("https://cdn2.steamgriddb.com/stray.png", b"4", "png");
    let fresh = file_name("https://cdn2.steamgriddb.com/fresh.png", b"5", "png");
    let temp = format!("{stray}.{}.tmp", uuid::Uuid::new_v4());
    for name in [&stray, &fresh, &temp] {
        write(name);
    }
    let old = SystemTime::now() - Duration::from_secs(3600);
    for name in [&stray, &temp, &old_upload.to_string()] {
        std::fs::File::options()
            .write(true)
            .open(dir.0.join(name))
            .unwrap()
            .set_modified(old)
            .unwrap();
    }
    assert_eq!(sweep_files(&conn, &dir.0).unwrap(), 2);
    assert!(!dir.0.join(&stray).exists() && !dir.0.join(&temp).exists());
    assert!(dir.0.join(&fresh).exists());
    assert!(dir.0.join(upload).exists() && dir.0.join(old_upload).exists());
}
