pub const CHROME_HTML: &str = include_str!("../ui/chrome.html");
pub const APP_HTML: &str = include_str!("../ui/app.html");
pub const INJECT_JS: &str = include_str!("../ui/inject.js");

/// Build an internal page (new tab, settings, ...) with its boot data inlined.
pub fn internal_html(route: &str, boot: &serde_json::Value) -> String {
    let json = boot
        .to_string()
        .replace('<', "\\u003c")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    APP_HTML
        .replace("__ROUTE__", route)
        .replace("__BOOT__", &json)
}
