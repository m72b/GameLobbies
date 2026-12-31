// Wikimedia Commons licence filter (pure). An image is used only when Commons itself hosts it and
// its licence is public domain, CC0, CC BY or CC BY-SA; everything else (NC, ND, GFDL-only, GPL,
// fair use, `NonFree`, anything unclear) is refused. The display file must come from
// `upload.wikimedia.org/wikipedia/commons/` and must not be an SVG.

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::LazyLock;

pub const IMAGE_HOST: &str = "upload.wikimedia.org";
pub const COMMONS_PATH: &str = "/wikipedia/commons/";
const MAX_URL_LEN: usize = 1024;
const MAX_TEXT_CHARS: usize = 200;

const DISPLAY_EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
const SOURCE_MIMES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/svg+xml"];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct CommonsImage {
    pub file: String,
    pub src: String,
    pub width: u32,
    pub height: u32,
    pub original_width: u32,
    pub original_height: u32,
    pub licence: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licence_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit: Option<String>,
    pub source_page: String,
    #[serde(default)]
    pub attribution_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restrictions: Option<String>,
}

pub type Reject = &'static str;

static LICENCE_CODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:pd|cc0|cc-zero|cc-by-[0-9](?:\.[0-9])?(?:-[a-z0-9]+)*|cc-by-sa-[0-9](?:\.[0-9])?(?:-[a-z0-9]+)*)$")
        .unwrap()
});
static LICENCE_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:public domain|cc0(?: 1\.0)?|cc by(?:-sa)?(?: [0-9](?:\.[0-9])?)?(?: [a-z]{2,})?)$",
    )
    .unwrap()
});
static NOT_FREE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:\bnc\b|-nc\b|\bnd\b|-nd\b|fair[ _-]?use|non-?free|noncommercial|no ?deriv)")
        .unwrap()
});
static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());

pub fn licence_verdict(code: &str, short_name: &str, non_free: &str) -> Result<String, Reject> {
    let non_free = non_free.trim().to_ascii_lowercase();
    if !non_free.is_empty() && non_free != "false" && non_free != "0" {
        return Err("marked non-free");
    }
    let code = code.trim().to_ascii_lowercase();
    let name = short_name.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = name.to_lowercase();
    if NOT_FREE.is_match(&code) || NOT_FREE.is_match(&lower) {
        return Err("NonCommercial, NoDerivatives or non-free licence");
    }
    let accepted = if code.is_empty() {
        LICENCE_NAME.is_match(&lower)
    } else {
        LICENCE_CODE.is_match(&code)
    };
    if !accepted {
        return Err("licence not on the allow list");
    }
    if !name.is_empty() {
        return Ok(plain_text(&name).unwrap_or(name));
    }
    Ok(match code.as_str() {
        "pd" => "Public domain".into(),
        "cc0" | "cc-zero" => "CC0".into(),
        other => other.to_ascii_uppercase().replace('-', " "),
    })
}

pub fn plain_text(html: &str) -> Option<String> {
    let text = TAGS.replace_all(html, " ");
    let text = text
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#039;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    let text: String = crate::igdb::clean_name(&text)?
        .chars()
        .take(MAX_TEXT_CHARS)
        .collect();
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

pub fn display_url(raw: &str) -> Option<String> {
    if raw.len() > MAX_URL_LEN {
        return None;
    }
    let mut url = url::Url::parse(raw.trim()).ok()?;
    url.set_query(None);
    url.set_fragment(None);
    valid_image_url(url.as_str()).then(|| url.to_string())
}

pub fn valid_image_url(raw: &str) -> bool {
    if raw.len() > MAX_URL_LEN {
        return false;
    }
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    let path = url.path();
    let ext = path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    url.scheme() == "https"
        && url.host_str() == Some(IMAGE_HOST)
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && path.starts_with(COMMONS_PATH)
        && !path.contains("..")
        && !path.contains('\\')
        && DISPLAY_EXTENSIONS.contains(&ext.as_str())
}

fn description_page(raw: &str, file: &str) -> String {
    let ok = url::Url::parse(raw).ok().filter(|u| {
        u.scheme() == "https"
            && u.host_str() == Some("commons.wikimedia.org")
            && u.port().is_none()
            && u.username().is_empty()
            && u.query().is_none()
            && u.path().starts_with("/wiki/File:")
    });
    match ok {
        Some(url) => url.to_string(),
        None => {
            let mut url = url::Url::parse("https://commons.wikimedia.org/wiki/").unwrap();
            url.path_segments_mut()
                .expect("has a path")
                .pop()
                .push(&format!("File:{}", file.replace(' ', "_")));
            url.to_string()
        }
    }
}

fn licence_link(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let raw = if let Some(rest) = raw.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        raw.replacen("http://", "https://", 1)
    };
    let url = url::Url::parse(&raw).ok()?;
    (url.scheme() == "https"
        && url.host_str() == Some("creativecommons.org")
        && url.port().is_none()
        && url.username().is_empty()
        && raw.len() <= 200)
        .then(|| url.to_string())
}

fn meta<'a>(ext: &'a Value, key: &str) -> &'a str {
    ext.get(key)
        .and_then(|v| v.get("value"))
        .and_then(Value::as_str)
        .unwrap_or_default()
}

fn dimension(value: Option<&Value>) -> u32 {
    value
        .and_then(Value::as_u64)
        .filter(|v| *v <= 100_000)
        .unwrap_or(0) as u32
}

pub fn file_key(name: &str) -> String {
    let name = name.trim();
    let name = name
        .strip_prefix("File:")
        .or_else(|| name.strip_prefix("file:"))
        .unwrap_or(name);
    let name = name.replace('_', " ");
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

pub fn check_page(page: &Value) -> Result<CommonsImage, Reject> {
    if page
        .get("missing")
        .is_some_and(|m| m.as_bool() != Some(false))
    {
        return Err("not on Commons");
    }
    if page.get("imagerepository").and_then(Value::as_str) != Some("local") {
        return Err("not hosted by Commons");
    }
    let title = page
        .get("title")
        .and_then(Value::as_str)
        .ok_or("no title")?;
    let file = file_key(title);
    if file.is_empty() || file.len() > 255 {
        return Err("bad file name");
    }
    let info = page
        .get("imageinfo")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .ok_or("no image info")?;
    let mime = info.get("mime").and_then(Value::as_str).unwrap_or_default();
    if !SOURCE_MIMES.contains(&mime) {
        return Err("unsupported image type");
    }
    let ext = info.get("extmetadata").ok_or("no licence metadata")?;
    let licence = licence_verdict(
        meta(ext, "License"),
        meta(ext, "LicenseShortName"),
        meta(ext, "NonFree"),
    )?;
    let original_width = dimension(info.get("width"));
    let original_height = dimension(info.get("height"));
    let thumb = info.get("thumburl").and_then(Value::as_str);
    let (raw, width, height) = match thumb {
        Some(t) => (
            t,
            dimension(info.get("thumbwidth")),
            dimension(info.get("thumbheight")),
        ),
        None if mime != "image/svg+xml" => (
            info.get("url").and_then(Value::as_str).unwrap_or_default(),
            original_width,
            original_height,
        ),
        None => return Err("no raster rendering"),
    };
    let src = display_url(raw).ok_or("image URL not on the Commons upload host")?;
    if width == 0 || height == 0 {
        return Err("unknown image size");
    }
    let flag = |key: &str| meta(ext, key).trim().eq_ignore_ascii_case("true");
    let restrictions = meta(ext, "Restrictions")
        .split('|')
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    Ok(CommonsImage {
        src,
        width,
        height,
        original_width: if original_width == 0 {
            width
        } else {
            original_width
        },
        original_height: if original_height == 0 {
            height
        } else {
            original_height
        },
        licence,
        licence_url: licence_link(meta(ext, "LicenseUrl")),
        artist: plain_text(meta(ext, "Artist")),
        credit: plain_text(meta(ext, "Credit")),
        source_page: description_page(
            info.get("descriptionurl")
                .and_then(Value::as_str)
                .unwrap_or_default(),
            &file,
        ),
        attribution_required: flag("AttributionRequired"),
        restrictions: plain_text(&restrictions),
        file,
    })
}

#[cfg(test)]
#[path = "licence.tests.rs"]
mod tests;
