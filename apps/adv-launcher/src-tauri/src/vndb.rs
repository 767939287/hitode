//! VNDB Kana lookup keeps downloaded metadata separate from the library display title.
use crate::library::{Library, LibraryGame, present_game};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    io::Read,
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::Manager;

const FIELDS: &str =
    "title,alttitle,aliases,released,description,developers.name,image.thumbnail,image.sexual";
static NEXT_REQUEST: Mutex<Option<Instant>> = Mutex::new(None);
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Developer {
    pub name: String,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Image {
    pub thumbnail: String,
    pub sexual: f64,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct Novel {
    pub id: String,
    pub title: String,
    pub alttitle: Option<String>,
    pub aliases: Vec<String>,
    pub released: Option<String>,
    pub description: Option<String>,
    pub developers: Vec<Developer>,
    pub image: Option<Image>,
    #[serde(default)]
    pub cover: Option<String>,
}
#[derive(Serialize, Deserialize)]
pub struct Results {
    pub results: Vec<Novel>,
    pub more: bool,
}

fn identifier(value: &str) -> Result<Option<String>, String> {
    let value = value.trim();
    let valid = |s: &str| {
        s.strip_prefix('v').is_some_and(|n| {
            !n.is_empty() && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit())
        })
    };
    if valid(value) {
        return Ok(Some(value.into()));
    }
    if value.contains("://") || value.starts_with("vndb.org/") || value.starts_with("www.vndb.org/")
    {
        let input = if value.contains("://") {
            value.to_owned()
        } else {
            format!("https://{value}")
        };
        let url = reqwest::Url::parse(&input).map_err(|_| "Invalid VNDB link")?;
        let id = url.path().trim_matches('/');
        if matches!(url.scheme(), "https" | "http")
            && matches!(url.host_str(), Some("vndb.org" | "www.vndb.org"))
            && valid(id)
        {
            return Ok(Some(id.into()));
        }
        return Err("Use a VNDB visual novel link such as https://vndb.org/v17".into());
    }
    Ok(None)
}
pub(crate) fn client() -> Result<Client, String> {
    let builder = Client::builder()
        .timeout(Duration::from_secs(25))
        .user_agent(concat!("Hitode/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none());
    #[cfg(target_os = "android")]
    let builder = builder.tls_certs_only(system_certificates()?);
    builder.build().map_err(|e| e.to_string())
}

/// Android's platform verifier needs JNI setup and a Gradle component. Trust
/// the system store directly instead, honoring user-disabled Conscrypt roots
/// for the calling Android user profile (`uid / 100_000`).
#[cfg(target_os = "android")]
pub(crate) fn system_certificates() -> Result<Vec<reqwest::Certificate>, String> {
    // SAFETY: `getuid` is an always-safe POSIX call with no invariants.
    let user_id = unsafe { libc::getuid() } / 100_000;
    let removed_dir = format!("/data/misc/user/{user_id}/cacerts-removed");
    let disabled: std::collections::HashSet<std::ffi::OsString> = std::fs::read_dir(&removed_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    for dir in [
        "/apex/com.android.conscrypt/cacerts",
        "/system/etc/security/cacerts",
    ] {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let certificates: Vec<_> = entries
            .flatten()
            .filter(|entry| !disabled.contains(&entry.file_name()))
            .filter_map(|entry| std::fs::read(entry.path()).ok())
            .filter_map(|pem| reqwest::Certificate::from_pem(&pem).ok())
            .collect();
        if !certificates.is_empty() {
            return Ok(certificates);
        }
    }
    Err("No system certificates are available".into())
}
/// Split `[publisher] title` and `【publisher】title` shorthand when no
/// separate publisher was entered.
fn bracketed_vendor(query: &str) -> Option<(&str, &str)> {
    for (open, close) in [("[", "]"), ("【", "】"), ("［", "］")] {
        let Some(rest) = query.strip_prefix(open) else {
            continue;
        };
        let Some(at) = rest.find(close) else {
            continue;
        };
        let vendor = rest[..at].trim();
        let title = rest[at + close.len()..].trim();
        if !vendor.is_empty() && !title.is_empty() {
            return Some((vendor, title));
        }
    }
    None
}

fn lookup(query: &str, vendor: Option<&str>, page: u32) -> Result<Results, String> {
    let mut query = query.trim();
    let mut vendor = vendor.map(str::trim).filter(|value| !value.is_empty());
    if let Some((maker, title)) = bracketed_vendor(query) {
        vendor = vendor.or(Some(maker));
        query = title;
    }
    if (query.is_empty() && vendor.is_none())
        || query.chars().count() > 200
        || vendor.is_some_and(|value| value.chars().count() > 200)
        || page == 0
    {
        return Err(
            "Enter a name, VNDB ID, visual novel link or publisher (up to 200 characters)".into(),
        );
    }
    let id = identifier(query)?;
    let filters = if let Some(id) = &id {
        json!(["id", "=", id])
    } else {
        let mut filters = Vec::new();
        if !query.is_empty() {
            filters.push(json!(["search", "=", query]));
        }
        if let Some(vendor) = vendor {
            // VNDB's top-level `search` only matches titles, aliases and
            // release titles. A publisher needs the nested producer filter.
            filters.push(json!(["developer", "=", ["search", "=", vendor]]));
        }
        if filters.len() == 1 {
            filters.pop().unwrap()
        } else {
            json!(["and", filters])
        }
    };
    let sort = if id.is_some() {
        "id"
    } else if query.is_empty() {
        "title"
    } else {
        "searchrank"
    };
    let body =
        json!({"filters": filters, "fields": FIELDS, "sort": sort, "results": 10, "page": page });
    {
        let mut next = NEXT_REQUEST.lock().unwrap();
        if let Some(delay) = next.and_then(|at| at.checked_duration_since(Instant::now())) {
            std::thread::sleep(delay);
        }
        *next = Some(Instant::now() + Duration::from_millis(1600));
    }
    let response = client()?
        .post("https://api.vndb.org/kana/vn")
        .json(&body)
        .send()
        .map_err(|e| e.to_string())?;
    if response.status().as_u16() == 429 {
        return Err("VNDB rate limit reached. Try again later.".into());
    }
    let response = response.error_for_status().map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    response
        .take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("VNDB response is too large".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}
fn cache_cover(novel: &mut Novel, data_dir: &Path) -> Result<(), String> {
    let Some(image) = &novel.image else {
        return Ok(());
    };
    let url = reqwest::Url::parse(&image.thumbnail).map_err(|e| e.to_string())?;
    if url.scheme() != "https" || url.host_str() != Some("t.vndb.org") {
        return Err("Unexpected VNDB image host".into());
    }
    let response = client()?
        .get(url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    let mime = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    if !matches!(mime.as_str(), "image/jpeg" | "image/png" | "image/webp") {
        return Err("Unsupported VNDB cover format".into());
    }
    let mut bytes = Vec::new();
    response
        .take(2 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 2 * 1024 * 1024 {
        return Err("VNDB cover is too large".into());
    }
    let name =
        crate::covers::store(data_dir, &novel.id, &mime, &bytes).map_err(|e| e.to_string())?;
    novel.cover = Some(name);
    Ok(())
}
#[tauri::command]
pub async fn vndb_search(
    query: String,
    vendor: Option<String>,
    page: u32,
) -> Result<Results, String> {
    tauri::async_runtime::spawn_blocking(move || lookup(&query, vendor.as_deref(), page))
        .await
        .map_err(|e| e.to_string())?
}
#[tauri::command]
pub async fn vndb_apply(
    app: tauri::AppHandle,
    id: String,
    vn: String,
    title: String,
) -> Result<LibraryGame, String> {
    let title = title.trim().to_owned();
    if title.is_empty() {
        return Err("Display name cannot be empty".into());
    }
    if identifier(&vn)?.is_none() {
        return Err("Select a VNDB entry".into());
    }
    let data_dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut novel = lookup(&vn, None, 1)?
            .results
            .into_iter()
            .next()
            .ok_or("VNDB entry not found")?;
        cache_cover(&mut novel, &data_dir)?;
        let game = app
            .state::<Mutex<Library>>()
            .lock()
            .unwrap()
            .set_metadata(&id, Some(novel), Some(title))
            .map_err(|e| e.to_string())?;
        Ok(present_game(game))
    })
    .await
    .map_err(|e| e.to_string())?
}
#[tauri::command]
pub fn vndb_unlink(
    state: tauri::State<'_, Mutex<Library>>,
    id: String,
) -> Result<LibraryGame, String> {
    state
        .lock()
        .unwrap()
        .set_metadata(&id, None, None)
        .map(present_game)
        .map_err(|e| e.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requests public VNDB metadata and a thumbnail"]
    fn public_api_metadata_and_cover_round_trip() {
        let dir = std::env::temp_dir().join(format!("adv-vndb-cover-{}", std::process::id()));
        let mut results = lookup("https://vndb.org/v17", None, 1).unwrap();
        assert!(!results.more);
        let novel = &mut results.results[0];
        assert_eq!(novel.id, "v17");
        cache_cover(novel, &dir).unwrap();
        let name = novel.cover.as_ref().unwrap();
        assert!(crate::covers::valid_name(name));
        assert!(crate::covers::directory(&dir).join(name).is_file());
        let by_name = lookup(&novel.title, None, 1).unwrap();
        assert!(by_name.results.iter().any(|vn| vn.id == "v17"));
        let _ = std::fs::remove_dir_all(dir);
    }

    // spec: HOST-VNDB-1
    #[test]
    fn links_only_select_visual_novels_on_vndb() {
        for q in [
            "v17",
            "https://vndb.org/v17#main",
            "vndb.org/v17",
            "https://www.vndb.org/v17/",
        ] {
            assert_eq!(identifier(q).unwrap(), Some("v17".into()));
        }
        for q in [
            "https://example.org/v17",
            "https://vndb.org/r17",
            "https://vndb.org.evil/v17",
        ] {
            assert!(identifier(q).is_err());
        }
        assert_eq!(identifier("a title").unwrap(), None);
    }

    #[test]
    fn bracketed_publisher_splits_from_the_title() {
        assert_eq!(
            bracketed_vendor("[Key] Summer Pockets"),
            Some(("Key", "Summer Pockets"))
        );
        assert_eq!(
            bracketed_vendor("【Key】Summer Pockets"),
            Some(("Key", "Summer Pockets"))
        );
        assert_eq!(
            bracketed_vendor("［Key］ Summer Pockets"),
            Some(("Key", "Summer Pockets"))
        );
        assert_eq!(bracketed_vendor("Summer Pockets"), None);
        assert_eq!(bracketed_vendor("[Key]"), None);
        assert_eq!(bracketed_vendor("[] Summer Pockets"), None);
    }
}
