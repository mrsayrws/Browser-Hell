// Data model + persistence for Browser-Hell.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    pub ts: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Bookmark {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub ts: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Download {
    pub id: u64,
    pub url: String,
    pub name: String,
    pub path: String,
    pub ts: u64,
    pub done: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub theme: String,     // dark | light | system
    pub accent: String,    // ember | violet | azure | mint | rose
    pub search: String,    // engine key
    pub homepage: String,  // url or "hell://newtab"
    pub bookmarks_bar: bool,
    pub restore_session: bool,
    pub animations: bool,
    pub open_links_new_tab: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            accent: "ember".into(),
            search: "google".into(),
            homepage: "hell://newtab".into(),
            bookmarks_bar: true,
            restore_session: true,
            animations: true,
            open_links_new_tab: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Profile {
    pub settings: Settings,
    pub history: Vec<HistoryEntry>,
    pub bookmarks: Vec<Bookmark>,
    pub downloads: Vec<Download>,
    pub session: Vec<String>,
    pub next_bookmark: u64,
}

pub struct Store {
    pub path: PathBuf,
    pub data: Profile,
}

fn roaming_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("Browser-Hell");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn profile_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("Browser-Hell").join("Engine");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn downloads_dir() -> PathBuf {
    let base = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("Downloads").join("Browser-Hell");
    let _ = fs::create_dir_all(&dir);
    dir
}

impl Store {
    pub fn load() -> Self {
        let path = roaming_dir().join("profile.json");
        let data = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Profile>(&bytes).ok())
            .unwrap_or_default();
        Self { path, data }
    }

    pub fn save(&self) {
        let json = match serde_json::to_vec(&self.data) {
            Ok(j) => j,
            Err(_) => return,
        };
        let tmp = self.path.with_extension("json.tmp");
        if fs::write(&tmp, &json).is_ok() {
            let _ = fs::rename(&tmp, &self.path);
        }
    }

    // ---------- history ----------
    pub fn record_history(&mut self, url: &str, title: &str) {
        if url.is_empty() || url.starts_with("hell://") || url == "about:blank" {
            return;
        }
        let title = if title.trim().is_empty() {
            clean_title_from_url(url)
        } else {
            title.trim().to_string()
        };
        self.data.history.retain(|h| h.url != url);
        self.data.history.insert(
            0,
            HistoryEntry {
                url: url.to_string(),
                title,
                ts: now_ms(),
            },
        );
        self.data.history.truncate(2500);
    }

    pub fn update_history_title(&mut self, url: &str, title: &str) {
        if url.is_empty() || title.trim().is_empty() {
            return;
        }
        if let Some(entry) = self.data.history.iter_mut().find(|h| h.url == url) {
            entry.title = title.trim().to_string();
        }
    }

    pub fn remove_history(&mut self, url: &str) {
        self.data.history.retain(|h| h.url != url);
    }

    pub fn clear_history(&mut self) {
        self.data.history.clear();
    }

    // ---------- bookmarks ----------
    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.data.bookmarks.iter().any(|b| b.url == url)
    }

    pub fn toggle_bookmark(&mut self, url: &str, title: &str) -> bool {
        if url.is_empty() || url.starts_with("hell://") {
            return false;
        }
        if let Some(pos) = self.data.bookmarks.iter().position(|b| b.url == url) {
            self.data.bookmarks.remove(pos);
            false
        } else {
            self.data.next_bookmark += 1;
            self.data.bookmarks.push(Bookmark {
                id: self.data.next_bookmark,
                url: url.to_string(),
                title: if title.trim().is_empty() {
                    clean_title_from_url(url)
                } else {
                    title.trim().to_string()
                },
                ts: now_ms(),
            });
            true
        }
    }

    pub fn remove_bookmark(&mut self, id: u64) {
        self.data.bookmarks.retain(|b| b.id != id);
    }

    // ---------- downloads ----------
    pub fn add_download(&mut self, url: &str, path: &str, name: &str) -> u64 {
        let id = now_ms();
        self.data.downloads.insert(
            0,
            Download {
                id,
                url: url.to_string(),
                name: name.to_string(),
                path: path.to_string(),
                ts: id,
                done: false,
            },
        );
        self.data.downloads.truncate(200);
        id
    }

    pub fn finish_download(&mut self, path: &str) {
        if let Some(d) = self.data.downloads.iter_mut().find(|d| d.path == path) {
            d.done = true;
        }
    }

    pub fn clear_downloads(&mut self) {
        self.data.downloads.clear();
    }

    pub fn value_bookmarks(&self) -> Value {
        json!(self.data.bookmarks)
    }

    pub fn recent_history_json(&self, limit: usize) -> Value {
        json!(self
            .data
            .history
            .iter()
            .take(limit)
            .cloned()
            .collect::<Vec<_>>())
    }

    pub fn page_payload(&self) -> Value {
        json!({
            "settings": self.data.settings,
            "bookmarks": self.value_bookmarks(),
            "history": self.recent_history_json(500),
            "downloads": self.data.downloads,
            "engines": engines_json(),
            "info": {
                "version": env!("CARGO_PKG_VERSION"),
                "profile": profile_dir().to_string_lossy(),
                "downloads": downloads_dir().to_string_lossy(),
            }
        })
    }
}

// ---------------------------------------------------------------------------
// Search engines + address bar parsing
// ---------------------------------------------------------------------------

pub const ENGINES: &[(&str, &str, &str)] = &[
    ("google", "Google", "https://www.google.com/search?q="),
    ("duckduckgo", "DuckDuckGo", "https://duckduckgo.com/?q="),
    ("bing", "Bing", "https://www.bing.com/search?q="),
    ("brave", "Brave", "https://search.brave.com/search?q="),
    ("startpage", "Startpage", "https://www.startpage.com/sp/search?query="),
    ("yandex", "Yandex", "https://yandex.com/search/?text="),
    ("ecosia", "Ecosia", "https://www.ecosia.org/search?q="),
    ("perplexity", "Perplexity", "https://www.perplexity.ai/search?q="),
];

pub fn engines_json() -> Value {
    let list: Vec<Value> = ENGINES
        .iter()
        .map(|(key, name, _)| json!({ "key": key, "name": name }))
        .collect();
    json!(list)
}

pub fn engine_name(key: &str) -> &'static str {
    ENGINES
        .iter()
        .find(|(k, _, _)| *k == key)
        .map(|(_, n, _)| *n)
        .unwrap_or("Google")
}

pub fn search_url(key: &str, query: &str) -> String {
    let template = ENGINES
        .iter()
        .find(|(k, _, _)| *k == key)
        .map(|(_, _, u)| *u)
        .unwrap_or("https://www.google.com/search?q=");
    format!("{}{}", template, pct(query))
}

fn pct(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", byte)),
        }
    }
    out
}

fn host_like(input: &str) -> bool {
    let first = input
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim();
    if first.is_empty() || first.contains(' ') {
        return false;
    }
    let host = first.split(':').next().unwrap_or("");
    if host == "localhost" || host.parse::<std::net::Ipv4Addr>().is_ok() {
        return true;
    }
    if let Some(tld) = host.rsplit('.').next() {
        if host.contains('.')
            && tld.len() >= 2
            && tld.chars().all(|c| c.is_ascii_alphabetic())
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')
        {
            return true;
        }
    }
    false
}

/// Turn raw address-bar input into a real URL.
pub fn resolve_input(input: &str, engine: &str) -> String {
    let raw = input.trim();
    if raw.is_empty() {
        return String::new();
    }
    // bang shortcuts: "!g rust", "!d rust"
    if let Some(rest) = raw.strip_prefix('!') {
        if let Some((bang, query)) = rest.split_once(' ') {
            let key = match bang.to_ascii_lowercase().as_str() {
                "g" => "google",
                "d" | "ddg" => "duckduckgo",
                "b" => "bing",
                "br" => "brave",
                "s" | "sp" => "startpage",
                "y" => "yandex",
                "e" => "ecosia",
                "p" => "perplexity",
                _ => "",
            };
            if !key.is_empty() && !query.trim().is_empty() {
                return search_url(key, query.trim());
            }
        }
    }
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("file://")
        || lower.starts_with("about:")
        || lower.starts_with("hell://")
        || lower.starts_with("view-source:")
    {
        return raw.to_string();
    }
    if lower.starts_with("localhost") || lower.starts_with("127.") || lower.starts_with("[::1]") {
        return format!("http://{}", raw);
    }
    if !raw.contains(' ') && host_like(raw) {
        return format!("https://{}", raw);
    }
    search_url(engine, raw)
}

pub fn clean_title_from_url(url: &str) -> String {
    let without_scheme = url
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(url);
    let host = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(without_scheme);
    if host.is_empty() {
        url.to_string()
    } else {
        host.trim_start_matches("www.").to_string()
    }
}

pub fn host_of(url: &str) -> String {
    let without_scheme = url
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(url);
    without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_string()
}
