// Browser engine: window, chrome UI, tabs backed by WebView2.
use crate::model::{self, Store};
use crate::pages;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tao::dpi::PhysicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopProxy, EventLoopWindowTarget};
use tao::window::{Fullscreen, ResizeDirection, Theme, Window};
use wry::dpi::{LogicalPosition, LogicalSize as WLogicalSize};
use wry::{
    MemoryUsageLevel, NewWindowFeatures, NewWindowResponse, PageLoadEvent, Rect, WebContext,
    WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows,
};

#[derive(Debug)]
pub enum UserEvent {
    Chrome(String),
    Tab(u32, String),
    Nav(u32, String),
    Title(u32, String),
    Load(u32, bool, String),
    NewWindow(u32, String),
    DownloadStarted(String, String),
    DownloadDone(String),
}

pub fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        position: wry::dpi::Position::Logical(LogicalPosition::new(x, y)),
        size: wry::dpi::Size::Logical(WLogicalSize::new(width.max(1.0), height.max(1.0))),
    }
}

pub fn browser_args() -> String {
    // One environment for the whole app. These switches keep the engine as
    // quiet and as small as possible without changing what pages can do.
    let mut args = String::from(
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection \
         --autoplay-policy=no-user-gesture-required \
         --no-first-run --no-default-browser-check \
         --disable-breakpad --disable-crash-reporter \
         --disable-domain-reliability --no-pings \
         --disable-component-update --disable-background-networking \
         --renderer-process-limit=4 --disk-cache-size=268435456",
    );
    if let Ok(port) = std::env::var("BROWSER_HELL_DEBUG_PORT") {
        if !port.is_empty() {
            args.push_str(&format!(" --remote-debugging-port={port}"));
        }
    }
    args
}

pub fn internal_route(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("hell://")?;
    let route = rest.split(['?', '#']).next().unwrap_or(rest);
    match route {
        "newtab" | "settings" | "history" | "bookmarks" | "downloads" | "about" => Some(route),
        _ => None,
    }
}

fn page_title(route: &str) -> &'static str {
    match route {
        "newtab" => "New Tab",
        "settings" => "Settings",
        "history" => "History",
        "bookmarks" => "Bookmarks",
        "downloads" => "Downloads",
        _ => "Browser-Hell",
    }
}

pub struct App {
    window: Window,
    chrome: WebView,
    store: Store,
    proxy: EventLoopProxy<UserEvent>,
    tabs: Vec<Tab>,
    active: Option<u32>,
    next_id: u32,
    rect: (f64, f64, f64, f64),
    overlay: bool,
    chrome_ready: bool,
    pending: Option<Vec<String>>,
    closed: Vec<String>,
    // Rendering + persistence are coalesced so a burst of engine events
    // (title, load, navigation, favicon) becomes a single UI push and a
    // single profile write instead of dozens per second.
    state_dirty: bool,
    last_state: String,
    store_dirty: bool,
    save_at: Option<Instant>,
    data_rev: u64,
}

struct Tab {
    id: u32,
    view: Option<WebView>,
    url: String,
    title: String,
    favicon: String,
    loading: bool,
    internal: Option<String>,
    can_back: bool,
    can_forward: bool,
    zoom: f64,
    seen_rev: u64,
    low_mem: bool,
}

impl App {
    pub fn new(
        window: Window,
        chrome: WebView,
        _ctx: WebContext,
        store: Store,
        proxy: EventLoopProxy<UserEvent>,
    ) -> Self {
        let settings = &store.data.settings;
        let mut pending: Vec<String> = if settings.restore_session && !store.data.session.is_empty()
        {
            store.data.session.clone()
        } else {
            vec![settings.homepage.clone()]
        };
        // A session file can accumulate duplicates over time; collapse them so
        // restoring never spawns two tabs on the same page.
        let mut seen = std::collections::HashSet::new();
        pending.retain(|u| !u.is_empty() && seen.insert(u.clone()));
        pending.truncate(40);
        let size = window.inner_size();
        let scale = window.scale_factor();
        let full_w = size.width as f64 / scale;
        let full_h = size.height as f64 / scale;
        let rect = (6.0, 96.0, full_w - 12.0, (full_h - 102.0).max(80.0));
        Self {
            window,
            chrome,
            store,
            proxy,
            tabs: Vec::new(),
            active: None,
            next_id: 1,
            rect,
            overlay: false,
            chrome_ready: false,
            pending: Some(pending),
            closed: Vec::new(),
            state_dirty: false,
            last_state: String::new(),
            store_dirty: false,
            save_at: None,
            data_rev: 1,
        }
    }

    // ------------------------------------------------------------------
    // Event loop
    // ------------------------------------------------------------------

    pub fn handle(
        &mut self,
        event: Event<UserEvent>,
        _target: &EventLoopWindowTarget<UserEvent>,
        control_flow: &mut ControlFlow,
    ) {
        match event {
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::CloseRequested => {
                    self.shutdown();
                    *control_flow = ControlFlow::Exit;
                    return;
                }
                WindowEvent::Resized(size) => self.on_resize(size),
                WindowEvent::ScaleFactorChanged { .. } => {
                    let size = self.window.inner_size();
                    self.on_resize(size);
                }
                WindowEvent::ThemeChanged(_) => self.push_settings(),
                WindowEvent::Focused(focused) => self.on_focus(focused),
                _ => {}
            },
            Event::UserEvent(message) => self.on_user_event(message),
            // All queued events are processed; do one UI update + disk flush
            // for the whole batch instead of one per event.
            Event::MainEventsCleared => {
                self.flush(false);
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                self.flush(true);
            }
            Event::LoopDestroyed => {
                self.finish_now();
            }
            _ => {}
        }
        *control_flow = match self.save_at {
            Some(at) if at > Instant::now() => ControlFlow::WaitUntil(at),
            _ => ControlFlow::Wait,
        };
    }

    /// Apply a batched burst of engine events to the UI and the disk.
    fn flush(&mut self, _timed: bool) {
        if self.state_dirty {
            self.state_dirty = false;
            self.push_state_now();
        }
        if self.store_dirty {
            let due = self
                .save_at
                .map(|at| Instant::now() >= at)
                .unwrap_or(true);
            if due {
                self.store_dirty = false;
                self.save_at = None;
                self.store.save();
            }
        }
    }

    fn finish_now(&mut self) {
        if self.store_dirty {
            self.store_dirty = false;
            self.save_at = None;
            self.store.save();
        }
    }

    /// Persist the profile on the next quiet moment instead of on every event.
    fn mark_save(&mut self) {
        self.store_dirty = true;
        let due = Instant::now() + Duration::from_millis(700);
        if self.save_at.map(|at| at > due).unwrap_or(true) {
            self.save_at = Some(due);
        }
    }

    fn on_focus(&mut self, focused: bool) {
        // A background window should not keep every renderer hot.
        let active = self.active;
        let ids: Vec<u32> = self.tabs.iter().map(|t| t.id).collect();
        for id in ids {
            let low = !focused || Some(id) != active;
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                set_tab_memory(tab, low);
            }
        }
    }

    fn touch_memory(&mut self, id: u32, low: bool) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            set_tab_memory(tab, low);
        }
    }

    fn on_resize(&mut self, size: PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 {
            return;
        }
        let scale = self.window.scale_factor();
        let w = size.width as f64 / scale;
        let h = size.height as f64 / scale;
        let _ = self.chrome.set_bounds(rect(0.0, 0.0, w, h));
        let (x, y, cw, ch) = self.rect;
        if x + cw > w {
            self.rect.2 = (w - x - 6.0).max(50.0);
        }
        if y + ch > h {
            self.rect.3 = (h - y - 6.0).max(50.0);
        }
        let r = self.rect;
        if let Some(tab) = self.active_tab() {
            if let Some(view) = &tab.view {
                let _ = view.set_bounds(rect(r.0, r.1, r.2, r.3));
            }
        }
    }

    fn on_user_event(&mut self, message: UserEvent) {
        match message {
            UserEvent::Chrome(body) => self.handle_message(0, &body),
            UserEvent::Tab(id, body) => self.handle_message(id, &body),
            UserEvent::Nav(id, url) => self.on_nav(id, &url),
            UserEvent::Title(id, title) => self.on_title(id, &title),
            UserEvent::Load(id, started, url) => self.on_load(id, started, &url),
            UserEvent::NewWindow(_id, url) => {
                if url.is_empty() {
                    self.add_internal("newtab", true);
                } else if internal_route(&url).is_some() {
                    if let Some(route) = internal_route(&url) {
                        self.open_internal(route, true);
                    }
                } else {
                    let url = model::resolve_input(&url, &self.store.data.settings.search);
                    self.add_tab(None, Some(url), None, true, None);
                }
            }
            UserEvent::DownloadStarted(url, path) => {
                let name = PathBuf::from(&path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "download".into());
                self.store.add_download(&url, &path, &name);
                self.mark_save();
                self.refresh_pages();
            }
            UserEvent::DownloadDone(url) => {
                if let Some(d) = self.store.data.downloads.iter_mut().find(|d| d.url == url) {
                    d.done = true;
                }
                self.mark_save();
                self.refresh_pages();
            }
        }
    }

    // ------------------------------------------------------------------
    // Tabs
    // ------------------------------------------------------------------

    fn active_tab(&self) -> Option<&Tab> {
        let id = self.active?;
        self.tabs.iter().find(|t| t.id == id)
    }

    fn active_tab_mut(&mut self) -> Option<&mut Tab> {
        let id = self.active?;
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn tab_mut(&mut self, id: u32) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    fn build_view(
        &mut self,
        id: u32,
        html: Option<String>,
        url: Option<String>,
        visible: bool,
    ) -> Option<WebView> {
        let proxy = self.proxy.clone();
        let (x, y, w, h) = self.rect;
        let bounds = rect(x, y, w, h);
        // Every tab shares the chrome webview's WebView2 environment. That
        // keeps one browser process and one profile for the whole app instead
        // of re-creating the engine for each tab.
        let env = self.chrome.environment();

        let mut builder = WebViewBuilder::new()
            .with_environment(env)
            .with_bounds(bounds)
            .with_background_color((13, 15, 22, 255))
            .with_devtools(true)
            .with_visible(visible)
            .with_initialization_script(pages::INJECT_JS)
            .with_ipc_handler({
                let proxy = proxy.clone();
                move |req| {
                    let _ = proxy.send_event(UserEvent::Tab(id, req.body().clone()));
                }
            })
            .with_navigation_handler({
                let proxy = proxy.clone();
                move |target: String| {
                    let _ = proxy.send_event(UserEvent::Nav(id, target));
                    true
                }
            })
            .with_on_page_load_handler({
                let proxy = proxy.clone();
                move |event: PageLoadEvent, target: String| {
                    let _ = proxy.send_event(UserEvent::Load(
                        id,
                        matches!(event, PageLoadEvent::Started),
                        target,
                    ));
                }
            })
            .with_document_title_changed_handler({
                let proxy = proxy.clone();
                move |title: String| {
                    let _ = proxy.send_event(UserEvent::Title(id, title));
                }
            })
            .with_new_window_req_handler({
                let proxy = proxy.clone();
                move |target: String, _features: NewWindowFeatures| {
                    let _ = proxy.send_event(UserEvent::NewWindow(id, target));
                    NewWindowResponse::Deny
                }
            })
            .with_download_started_handler({
                let proxy = proxy.clone();
                move |target: String, path: &mut PathBuf| {
                    let destination = unique_download_path(&target);
                    *path = destination.clone();
                    let _ = proxy.send_event(UserEvent::DownloadStarted(
                        target,
                        destination.to_string_lossy().to_string(),
                    ));
                    true
                }
            })
            .with_download_completed_handler({
                let proxy = proxy.clone();
                move |target: String, _path: Option<PathBuf>, _success: bool| {
                    let _ = proxy.send_event(UserEvent::DownloadDone(target));
                }
            });

        builder = if let Some(html) = html {
            builder.with_html(html)
        } else if let Some(url) = url {
            builder.with_url(url)
        } else {
            builder.with_url("about:blank")
        };

        match builder.build_as_child(&self.window) {
            Ok(view) => Some(view),
            Err(err) => {
                dbg_log(&format!("build_view {id} failed: {err}"));
                None
            }
        }
    }

    /// Create a tab. When `lazy` is set the WebView is not built until the tab
    /// is first shown, so restored sessions cost almost no memory.
    fn add_tab(
        &mut self,
        html: Option<String>,
        url: Option<String>,
        internal: Option<String>,
        activate: bool,
        at: Option<usize>,
    ) -> Option<u32> {
        self.add_tab_ex(html, url, internal, activate, at, false)
    }

    fn add_tab_ex(
        &mut self,
        html: Option<String>,
        url: Option<String>,
        internal: Option<String>,
        activate: bool,
        at: Option<usize>,
        lazy: bool,
    ) -> Option<u32> {
        let id = self.next_id;
        self.next_id += 1;
        let display_url = internal
            .as_ref()
            .map(|route| format!("hell://{}", route))
            .or(url)
            .unwrap_or_default();
        let view = if lazy {
            None
        } else {
            let target = if display_url.is_empty() {
                None
            } else {
                Some(display_url.clone())
            };
            Some(self.build_view(id, html, target, activate)?)
        };
        let title = match &internal {
            Some(route) => page_title(route).to_string(),
            None => model::clean_title_from_url(&display_url),
        };
        let tab = Tab {
            id,
            view,
            url: display_url,
            title,
            favicon: String::new(),
            loading: internal.is_none() && !lazy,
            internal,
            can_back: false,
            can_forward: false,
            zoom: 1.0,
            seen_rev: 0,
            low_mem: false,
        };
        let index = at.unwrap_or(self.tabs.len()).min(self.tabs.len());
        self.tabs.insert(index, tab);
        if activate {
            self.switch_to(id);
        } else {
            self.push_state();
        }
        Some(id)
    }

    pub fn start(&mut self) {
        self.window.set_visible(true);
    }

    fn page_boot(&self) -> Value {
        let mut payload = self.store.page_payload();
        if let Some(object) = payload.as_object_mut() {
            object.insert("theme".into(), json!(self.theme()));
        }
        payload
    }

    fn add_internal(&mut self, route: &str, activate: bool) -> Option<u32> {
        let boot = self.page_boot();
        let html = pages::internal_html(route, &boot);
        let index = self.active_index().map(|i| i + 1);
        self.add_tab(Some(html), None, Some(route.to_string()), activate, index)
    }

    fn open_internal(&mut self, route: &str, activate: bool) {
        if let Some(id) = self
            .tabs
            .iter()
            .find(|t| t.internal.as_deref() == Some(route))
            .map(|t| t.id)
        {
            if activate {
                self.switch_to(id);
            }
            return;
        }
        let _ = self.add_internal(route, activate);
    }

    /// Create the WebView for a tab that was restored lazily, and load its
    /// page only at that moment.
    fn ensure_view(&mut self, id: u32, show: bool) -> bool {
        let Some((url, internal, has_view)) = self
            .tabs
            .iter()
            .find(|t| t.id == id)
            .map(|t| (t.url.clone(), t.internal.clone(), t.view.is_some()))
        else {
            return false;
        };
        if has_view {
            return true;
        }
        let view = if let Some(route) = internal {
            let boot = self.page_boot();
            let html = pages::internal_html(&route, &boot);
            self.build_view(id, Some(html), None, show)
        } else if url.is_empty() || url == "about:blank" {
            self.build_view(id, None, None, show)
        } else {
            self.build_view(id, None, Some(url), show)
        };
        let Some(view) = view else { return false };
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            tab.view = Some(view);
            if tab.internal.is_none() && !tab.url.is_empty() {
                tab.loading = true;
            }
        }
        true
    }

    fn switch_to(&mut self, id: u32) {
        if self.active == Some(id) {
            if !self.ensure_view(id, !self.overlay) {
                return;
            }
            if let Some(tab) = self.active_tab() {
                if let Some(view) = &tab.view {
                    let _ = view.set_visible(!self.overlay);
                }
            }
            self.push_state();
            return;
        }
        if let Some(prev) = self.active {
            if let Some(tab) = self.tab_mut(prev) {
                if let Some(view) = &tab.view {
                    let _ = view.set_visible(false);
                }
            }
            self.touch_memory(prev, true);
        }
        self.active = Some(id);
        let (x, y, w, h) = self.rect;
        let show = !self.overlay;
        if !self.ensure_view(id, show) {
            self.push_state();
            return;
        }
        if let Some(tab) = self.active_tab() {
            if let Some(view) = &tab.view {
                let _ = view.set_bounds(rect(x, y, w, h));
                let _ = view.set_visible(show);
                if show {
                    let _ = view.focus();
                }
            }
        }
        self.touch_memory(id, false);
        self.sync_page(id);
        self.push_state();
    }

    /// Push fresh profile data to an internal page if it is out of date.
    fn sync_page(&mut self, id: u32) {
        let rev = self.data_rev;
        let needs = self
            .tabs
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.internal.is_some() && t.seen_rev < rev && t.view.is_some())
            .unwrap_or(false);
        if !needs {
            return;
        }
        let payload = self.page_boot();
        let script = format!("window.hell&&hell.data({})", payload);
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
            if let Some(view) = &tab.view {
                let _ = view.evaluate_script(&script);
            }
            tab.seen_rev = rev;
        }
    }

    fn active_index(&self) -> Option<usize> {
        let id = self.active?;
        self.tabs.iter().position(|t| t.id == id)
    }

    fn close_tab(&mut self, id: u32) {
        let Some(index) = self.tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let was_active = self.active == Some(id);
        let tab = self.tabs.remove(index);
        if !tab.url.is_empty() && !tab.url.starts_with("hell://") && !tab.url.starts_with("about:") {
            self.closed.push(tab.url.clone());
            self.closed.truncate(25);
        }
        drop(tab);
        if was_active {
            self.active = None;
            let next = self
                .tabs
                .get(index.min(self.tabs.len().saturating_sub(1)))
                .map(|t| t.id);
            match next {
                Some(next) => self.switch_to(next),
                None => {
                    self.add_internal("newtab", true);
                }
            }
        } else {
            self.push_state();
        }
        self.capture_session();
        self.mark_save();
    }

    fn reopen_closed(&mut self) {
        if let Some(url) = self.closed.pop() {
            if internal_route(&url).is_some() {
                if let Some(route) = internal_route(&url) {
                    self.open_internal(route, true);
                }
            } else {
                self.add_tab(None, Some(url), None, true, None);
            }
        }
    }

    // ------------------------------------------------------------------
    // Navigation
    // ------------------------------------------------------------------

    fn navigate_active(&mut self, raw: &str) {
        let target = model::resolve_input(raw, &self.store.data.settings.search);
        if target.is_empty() {
            return;
        }
        self.close_overlay();
        if let Some(route) = internal_route(&target) {
            let route = route.to_string();
            self.load_internal_in_active(&route);
            return;
        }
        let rev = self.data_rev;
        if let Some(tab) = self.active_tab_mut() {
            tab.internal = None;
            tab.url = target.clone();
            tab.title = model::clean_title_from_url(&target);
            tab.favicon.clear();
            tab.loading = true;
            tab.can_back = false;
            tab.can_forward = false;
            tab.seen_rev = rev;
            if let Some(view) = &tab.view {
                let _ = view.load_url(&target);
                let _ = view.focus();
            }
        } else {
            self.add_tab(None, Some(target), None, true, None);
        }
        self.push_state();
    }

    fn navigate_tab(&mut self, id: u32, raw: &str) {
        if self.active == Some(id) {
            self.navigate_active(raw);
            return;
        }
        let target = model::resolve_input(raw, &self.store.data.settings.search);
        if target.is_empty() {
            return;
        }
        if self.tabs.iter().find(|t| t.id == id).map(|t| t.view.is_none()).unwrap_or(false) {
            self.ensure_view(id, false);
        }
        if let Some(tab) = self.tab_mut(id) {
            tab.internal = None;
            tab.url = target.clone();
            tab.loading = true;
            if let Some(view) = &tab.view {
                let _ = view.load_url(&target);
            }
        }
    }

    fn load_internal_in_active(&mut self, route: &str) {
        let boot = self.page_boot();
        let html = pages::internal_html(route, &boot);
        let display = format!("hell://{}", route);
        let overlay = self.overlay;
        let rev = self.data_rev;
        if let Some(tab) = self.active_tab_mut() {
            tab.internal = Some(route.to_string());
            tab.url = display;
            tab.title = page_title(route).to_string();
            tab.favicon.clear();
            tab.loading = false;
            tab.can_back = false;
            tab.can_forward = false;
            tab.seen_rev = rev;
            if let Some(view) = &tab.view {
                let _ = view.load_html(&html);
                if !overlay {
                    let _ = view.focus();
                }
            }
        } else {
            self.open_internal(route, true);
            return;
        }
        self.push_state();
    }

    fn nav_action(&mut self, action: &str) {
        let Some(id) = self.active else { return };
        if matches!(action, "back" | "forward" | "reload" | "hard") {
            self.ensure_view(id, true);
        }
        match action {
            "back" => {
                if let Some(tab) = self.tab_mut(id) {
                    if let Some(view) = &tab.view {
                        let _ = view.go_back();
                    }
                }
            }
            "forward" => {
                if let Some(tab) = self.tab_mut(id) {
                    if let Some(view) = &tab.view {
                        let _ = view.go_forward();
                    }
                }
            }
            "reload" => {
                if let Some(tab) = self.tab_mut(id) {
                    tab.loading = true;
                    if let Some(view) = &tab.view {
                        let _ = view.reload();
                    }
                }
            }
            "hard" => {
                if let Some(tab) = self.tab_mut(id) {
                    tab.loading = true;
                    if let Some(view) = &tab.view {
                        let _ = view.evaluate_script("location.reload()");
                    }
                }
            }
            "stop" => {
                if let Some(tab) = self.tab_mut(id) {
                    tab.loading = false;
                    if let Some(view) = &tab.view {
                        let _ = view.evaluate_script("window.stop()");
                    }
                }
            }
            "home" => {
                let home = self.store.data.settings.homepage.clone();
                self.navigate_active(&home);
            }
            _ => {}
        }
        self.push_state();
    }

    fn on_nav(&mut self, id: u32, url: &str) {
        if url == "about:blank" || url.is_empty() {
            return;
        }
        let is_internal = self
            .tabs
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.internal.is_some())
            .unwrap_or(false);
        if is_internal {
            return;
        }
        if let Some(tab) = self.tab_mut(id) {
            if tab.url != url {
                tab.url = url.to_string();
                tab.title = model::clean_title_from_url(url);
                tab.favicon.clear();
            }
        }
        self.push_state();
    }

    fn on_title(&mut self, id: u32, title: &str) {
        if title.trim().is_empty() {
            return;
        }
        if let Some(tab) = self.tab_mut(id) {
            tab.title = title.trim().to_string();
            let url = tab.url.clone();
            if !url.starts_with("hell://") {
                self.store.update_history_title(&url, title);
            }
        }
        self.push_state();
    }

    fn on_load(&mut self, id: u32, started: bool, url: &str) {
        let internal = self
            .tabs
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.internal.is_some())
            .unwrap_or(false);
        if let Some(tab) = self.tab_mut(id) {
            tab.loading = started;
            if !started && !internal && url != "about:blank" && !url.is_empty() {
                tab.url = url.to_string();
                if tab.title.trim().is_empty() || tab.title == model::clean_title_from_url(url) {
                    tab.title = model::clean_title_from_url(url);
                }
            }
            if let Some(view) = &tab.view {
                tab.can_back = view.can_go_back().unwrap_or(false);
                tab.can_forward = view.can_go_forward().unwrap_or(false);
            }
        }
        if !started && !internal {
            let title = self
                .tabs
                .iter()
                .find(|t| t.id == id)
                .map(|t| t.title.clone())
                .unwrap_or_default();
            if !url.is_empty() && url != "about:blank" {
                self.store.record_history(url, &title);
                self.mark_save();
            }
        }
        if !started && internal {
            let rev = self.data_rev;
            let payload = self.page_boot();
            let script = format!("window.hell&&hell.data({})", payload);
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                if let Some(view) = &tab.view {
                    let _ = view.evaluate_script(&script);
                }
                tab.seen_rev = rev;
            }
        }
        self.push_state();
    }

    fn zoom(&mut self, delta: f64) {
        if let Some(tab) = self.active_tab_mut() {
            tab.zoom = (tab.zoom + delta).clamp(0.4, 3.0);
            if let Some(view) = &tab.view {
                let _ = view.zoom(tab.zoom);
            }
        }
        self.push_state();
    }

    fn reset_zoom(&mut self) {
        if let Some(tab) = self.active_tab_mut() {
            tab.zoom = 1.0;
            if let Some(view) = &tab.view {
                let _ = view.zoom(1.0);
            }
        }
        self.push_state();
    }

    // ------------------------------------------------------------------
    // Chrome UI state
    // ------------------------------------------------------------------

    fn theme(&self) -> &'static str {
        match self.store.data.settings.theme.as_str() {
            "light" => "light",
            "system" => match self.window.theme() {
                Theme::Light => "light",
                _ => "dark",
            },
            _ => "dark",
        }
    }

    fn chrome_data(&self) -> Value {
        json!({
            "settings": self.store.data.settings,
            "theme": self.theme(),
            "bookmarks": self.store.value_bookmarks(),
            "history": self.store.recent_history_json(600),
            "downloads": self.store.data.downloads,
            "engines": model::engines_json(),
            "version": env!("CARGO_PKG_VERSION"),
            "engine": "WebView2 / Chromium",
            "profile": model::profile_dir().to_string_lossy(),
            "downloadsDir": model::downloads_dir().to_string_lossy(),
        })
    }

    fn push_boot(&mut self) {
        let payload = self.chrome_data();
        if let Err(err) = self
            .chrome
            .evaluate_script(&format!("window.hell&&hell.boot({})", payload))
        {
            dbg_log(&format!("boot script error: {err}"));
        }
    }

    fn push_state(&mut self) {
        if !self.chrome_ready {
            return;
        }
        self.state_dirty = true;
    }

    fn push_state_now(&mut self) {
        if !self.chrome_ready {
            return;
        }
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .map(|t| {
                json!({
                    "id": t.id,
                    "title": t.title,
                    "url": t.url,
                    "favicon": t.favicon,
                    "loading": t.loading,
                    "internal": t.internal,
                })
            })
            .collect();
        let active = self.active_tab();
        let payload = json!({
            "tabs": tabs,
            "active": self.active,
            "url": active.map(|t| t.url.clone()).unwrap_or_default(),
            "title": active.map(|t| t.title.clone()).unwrap_or_default(),
            "internal": active.and_then(|t| t.internal.clone()),
            "secure": active.map(|t| t.url.starts_with("https://")).unwrap_or(true),
            "loading": active.map(|t| t.loading).unwrap_or(false),
            "canBack": active.map(|t| t.can_back).unwrap_or(false),
            "canForward": active.map(|t| t.can_forward).unwrap_or(false),
            "bookmarked": active.map(|t| self.store.is_bookmarked(&t.url)).unwrap_or(false),
            "zoom": active.map(|t| t.zoom).unwrap_or(1.0),
            "maximized": self.window.is_maximized(),
            "overlay": self.overlay,
        });
        let text = payload.to_string();
        if text == self.last_state {
            return;
        }
        self.last_state = text;
        let script = format!("window.hell&&hell.state({})", payload);
        if let Err(err) = self.chrome.evaluate_script(&script) {
            dbg_log(&format!("state script error: {err}"));
        }
    }

    fn push_settings(&mut self) {
        let payload = json!({
            "settings": self.store.data.settings,
            "theme": self.theme(),
            "engines": model::engines_json(),
        });
        let script = format!("window.hell&&hell.settings({})", payload);
        let _ = self.chrome.evaluate_script(&script);
        let ids: Vec<u32> = self
            .tabs
            .iter()
            .filter(|t| t.internal.is_some() && t.view.is_some())
            .map(|t| t.id)
            .collect();
        for id in ids {
            if let Some(tab) = self.tabs.iter().find(|t| t.id == id) {
                if let Some(view) = &tab.view {
                    let _ = view.evaluate_script(&script);
                }
            }
        }
    }

    /// Profile contents (bookmarks, history, downloads) changed. Only the
    /// visible internal page is updated immediately; the rest are refreshed
    /// the next time they are opened, so a hidden page never costs anything.
    fn refresh_pages(&mut self) {
        self.data_rev = self.data_rev.wrapping_add(1);
        let data = self.chrome_data();
        let script = format!("window.hell&&hell.data({})", data);
        let _ = self.chrome.evaluate_script(&script);
        if let Some(id) = self.active {
            self.sync_page(id);
        }
        self.push_state();
    }

    fn set_overlay(&mut self, open: bool) {
        if self.overlay == open {
            return;
        }
        self.overlay = open;
        if open {
            if let Some(tab) = self.active_tab() {
                if let Some(view) = &tab.view {
                    let _ = view.set_visible(false);
                }
            }
            let _ = self.chrome.focus();
        } else {
            if let Some(tab) = self.active_tab() {
                if let Some(view) = &tab.view {
                    let _ = view.set_visible(true);
                    let _ = view.focus();
                }
            }
        }
        self.push_state();
    }

    fn close_overlay(&mut self) {
        if self.overlay {
            self.overlay = false;
            let _ = self
                .chrome
                .evaluate_script("window.hell&&hell.overlay.forceClose()");
            if let Some(tab) = self.active_tab() {
                if let Some(view) = &tab.view {
                    let _ = view.set_visible(true);
                    let _ = view.focus();
                }
            }
        }
    }

    fn on_layout(&mut self, msg: &Value) {
        let Some(r) = msg.get("rect") else { return };
        let x = r.get("x").and_then(|v| v.as_f64()).unwrap_or(6.0);
        let y = r.get("y").and_then(|v| v.as_f64()).unwrap_or(96.0);
        let w = r.get("w").and_then(|v| v.as_f64()).unwrap_or(800.0);
        let h = r.get("h").and_then(|v| v.as_f64()).unwrap_or(600.0);
        if w < 40.0 || h < 40.0 {
            return;
        }
        self.rect = (x, y, w, h);
        if let Some(tab) = self.active_tab() {
            if let Some(view) = &tab.view {
                let _ = view.set_bounds(rect(x, y, w, h));
            }
        }
        if let Some(urls) = self.pending.take() {
            for url in urls {
                if let Some(route) = internal_route(&url) {
                    let route = route.to_string();
                    self.add_internal(&route, false);
                } else {
                    // Restored tabs stay unloaded until the first click.
                    self.add_tab_ex(None, Some(url), None, false, None, true);
                }
            }
            if self.tabs.is_empty() {
                self.add_internal("newtab", true);
            } else if self.active.is_none() {
                let first = self.tabs[0].id;
                self.switch_to(first);
            }
        }
    }

    // ------------------------------------------------------------------
    // Messages from chrome UI or internal pages
    // ------------------------------------------------------------------

    fn handle_message(&mut self, from: u32, body: &str) {
        let value: Value = match serde_json::from_str(body) {
            Ok(v) => v,
            Err(_) => return,
        };
        let kind = value.get("t").and_then(|v| v.as_str()).unwrap_or("");
        if debug_on() {
            dbg_log(&format!("ipc from={from} kind={kind} body={}", truncate(body, 160)));
        }
        if from == 0 && self.overlay {
            match kind {
                "overlay" | "shortcut" | "layout" | "ready" => {}
                _ => self.close_overlay(),
            }
        }
        match kind {
            "ready" => {
                self.chrome_ready = true;
                self.last_state.clear();
                self.push_boot();
                self.push_state();
                if self.overlay {
                    let _ = self.chrome.evaluate_script("window.hell&&hell.overlay.forceClose()");
                }
            }
            "layout" => self.on_layout(&value),
            "tab.new" => {
                let url = value.get("url").and_then(|v| v.as_str()).unwrap_or("");
                if url.is_empty() {
                    self.add_internal("newtab", true);
                } else {
                    self.open_url(url, true, true);
                }
            }
            "tab.close" => {
                if let Some(id) = value.get("id").and_then(|v| v.as_u64()) {
                    self.close_tab(id as u32);
                }
            }
            "tab.select" => {
                if let Some(id) = value.get("id").and_then(|v| v.as_u64()) {
                    self.switch_to(id as u32);
                }
            }
            "tab.duplicate" => {
                if let Some(id) = value.get("id").and_then(|v| v.as_u64()) {
                    if let Some(url) = self.tabs.iter().find(|t| t.id == id as u32).map(|t| t.url.clone()) {
                        if !url.is_empty() {
                            self.open_url(&url, true, true);
                        }
                    }
                }
            }
            "tab.reopen" => self.reopen_closed(),
            "tab.cycle" => {
                let dir = value.get("dir").and_then(|v| v.as_i64()).unwrap_or(1);
                self.cycle_tab(dir);
            }
            "nav" => {
                let action = value.get("a").and_then(|v| v.as_str()).unwrap_or("");
                self.nav_action(action);
            }
            "go" => {
                let url = value.get("url").and_then(|v| v.as_str()).unwrap_or("");
                if url.is_empty() {
                    return;
                }
                if from == 0 {
                    self.navigate_active(url);
                } else {
                    self.navigate_tab(from, url);
                }
            }
            "openurl" => {
                let url = value.get("url").and_then(|v| v.as_str()).unwrap_or("");
                let new_tab = value.get("newTab").and_then(|v| v.as_bool()).unwrap_or(from == 0);
                let background = value.get("background").and_then(|v| v.as_bool()).unwrap_or(false);
                if url.is_empty() {
                    return;
                }
                if new_tab {
                    if let Some(route) = internal_route(url) {
                        let route = route.to_string();
                        self.open_internal(&route, !background);
                    } else {
                        self.open_url(url, !background, true);
                    }
                } else {
                    self.navigate_tab(if from == 0 { self.active.unwrap_or(0) } else { from }, url);
                }
            }
            "page.open" => {
                let page = value.get("page").and_then(|v| v.as_str()).unwrap_or("newtab");
                if page == "newtab" {
                    self.add_internal("newtab", true);
                } else {
                    self.open_internal(page, true);
                }
            }
            "page.ready" => {
                if from != 0 {
                    let payload = self.page_boot();
                    let rev = self.data_rev;
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == from) {
                        if let Some(view) = &tab.view {
                            let _ = view.evaluate_script(&format!("window.hell&&hell.data({})", payload));
                        }
                        tab.seen_rev = rev;
                    }
                }
            }
            "downloads.open" => {
                if let Some(path) = value.get("path").and_then(|v| v.as_str()) {
                    let _ = open::that(path);
                }
            }
            "open.folder" => {
                let dir = match value.get("which").and_then(|v| v.as_str()) {
                    Some("downloads") => model::downloads_dir(),
                    _ => model::profile_dir(),
                };
                let _ = open::that(dir);
            }
            "bookmark.toggle" => {
                if let Some(url) = value.get("url").and_then(|v| v.as_str()) {
                    let title = value.get("title").and_then(|v| v.as_str()).unwrap_or("");
                    let url = if url.is_empty() {
                        self.active_tab().map(|t| t.url.clone()).unwrap_or_default()
                    } else {
                        url.to_string()
                    };
                    let title = if title.is_empty() {
                        self.active_tab().map(|t| t.title.clone()).unwrap_or_default()
                    } else {
                        title.to_string()
                    };
                    self.store.toggle_bookmark(&url, &title);
                    self.mark_save();
                    self.push_state();
                    self.refresh_pages();
                }
            }
            "bookmark.remove" => {
                if let Some(id) = value.get("id").and_then(|v| v.as_u64()) {
                    self.store.remove_bookmark(id);
                    self.mark_save();
                    self.push_state();
                    self.refresh_pages();
                }
            }
            "history.remove" => {
                if let Some(url) = value.get("url").and_then(|v| v.as_str()) {
                    self.store.remove_history(url);
                    self.mark_save();
                    self.refresh_pages();
                }
            }
            "history.clear" => {
                self.store.clear_history();
                self.mark_save();
                self.refresh_pages();
            }
            "downloads.clear" => {
                self.store.clear_downloads();
                self.mark_save();
                self.refresh_pages();
            }
            "settings.set" => {
                if let (Some(key), Some(val)) = (
                    value.get("key").and_then(|v| v.as_str()),
                    value.get("value"),
                ) {
                    self.set_setting(key, val);
                }
            }
            "overlay" => {
                let open = value.get("open").and_then(|v| v.as_bool()).unwrap_or(false);
                self.set_overlay(open);
            }
            "win" => {
                let action = value.get("a").and_then(|v| v.as_str()).unwrap_or("");
                self.window_action(action, value.get("d").and_then(|v| v.as_str()));
            }
            "zoom" => {
                let delta = value.get("delta").and_then(|v| v.as_f64()).unwrap_or(0.0);
                if delta.abs() < 0.001 {
                    self.reset_zoom();
                } else {
                    self.zoom(delta);
                }
            }
            "devtools" => {
                if let Some(tab) = self.active_tab() {
                    if let Some(view) = &tab.view {
                        if view.is_devtools_open() {
                            view.close_devtools();
                        } else {
                            view.open_devtools();
                        }
                    }
                }
            }
            "print" => {
                if let Some(tab) = self.active_tab() {
                    if let Some(view) = &tab.view {
                        let _ = view.print();
                    }
                }
            }
            "quit" => {
                self.shutdown();
                std::process::exit(0);
            }
            "favicon" => {
                if from != 0 {
                    let href = value.get("href").and_then(|v| v.as_str()).unwrap_or("");
                    let mut changed = false;
                    if let Some(tab) = self.tab_mut(from) {
                        if tab.favicon != href {
                            tab.favicon = href.to_string();
                            changed = true;
                        }
                    }
                    if changed {
                        self.push_state();
                    }
                }
            }
            "url" => {
                if from != 0 {
                    let url = value.get("url").and_then(|v| v.as_str()).unwrap_or("");
                    let mut changed = false;
                    if let Some(tab) = self.tab_mut(from) {
                        if !url.is_empty() && tab.url != url && tab.internal.is_none() {
                            tab.url = url.to_string();
                            changed = true;
                        }
                    }
                    if changed {
                        self.push_state();
                    }
                }
            }
            "shortcut" => {
                let action = value.get("a").and_then(|v| v.as_str()).unwrap_or("");
                self.shortcut(from, action);
            }
            "context.tab" => {
                if let Some(id) = value.get("id").and_then(|v| v.as_u64()) {
                    let payload = json!({ "id": id, "mode": "tabmenu" });
                    let _ = self.chrome.focus();
                    self.set_overlay(true);
                    let _ = self
                        .chrome
                        .evaluate_script(&format!("window.hell&&hell.overlay.show('tabmenu',{})", payload));
                }
            }
            "toast" => {}
            _ => {}
        }
    }

    fn shortcut(&mut self, from: u32, action: &str) {
        if let Some(rest) = action.strip_prefix("tab.") {
            if rest == "last" {
                if let Some(tab) = self.tabs.last() {
                    let id = tab.id;
                    self.switch_to(id);
                }
            } else if let Ok(index) = rest.parse::<usize>() {
                if let Some(id) = self.tabs.get(index).map(|t| t.id) {
                    self.switch_to(id);
                }
            }
            return;
        }
        match action {
            "newtab" => {
                self.add_internal("newtab", true);
            }
            "closetab" => {
                if let Some(id) = self.active {
                    self.close_tab(id);
                }
            }
            "reopen" => self.reopen_closed(),
            "focusbar" | "palette" => {
                let _ = self.chrome.focus();
                self.set_overlay(true);
                let url = self.active_tab().map(|t| t.url.clone()).unwrap_or_default();
                let payload = json!({ "url": url, "internal": self.active_tab().and_then(|t| t.internal.clone()) });
                let _ = self.chrome.evaluate_script(&format!(
                    "window.hell&&hell.overlay.show('palette',{})",
                    payload
                ));
            }
            "menu" => {
                let _ = self.chrome.focus();
                self.set_overlay(true);
                let _ = self
                    .chrome
                    .evaluate_script("window.hell&&hell.overlay.show('menu',{})");
            }
            "reload" => self.nav_action("reload"),
            "hardreload" => self.nav_action("hard"),
            "back" => self.nav_action("back"),
            "forward" => self.nav_action("forward"),
            "home" => self.nav_action("home"),
            "find" => {
                let _ = self.chrome.focus();
                self.set_overlay(true);
                let _ = self
                    .chrome
                    .evaluate_script("window.hell&&hell.overlay.show('palette',{url:'',search:true})");
            }
            "devtools" => {
                let target = self
                    .tabs
                    .iter()
                    .find(|t| t.id == from && t.view.is_some())
                    .map(|t| t.id)
                    .or(self.active);
                if let Some(id) = target {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) {
                        if let Some(view) = &tab.view {
                            if view.is_devtools_open() {
                                view.close_devtools();
                            } else {
                                view.open_devtools();
                            }
                        }
                    }
                }
            }
            "zoom.in" => self.zoom(0.1),
            "zoom.out" => self.zoom(-0.1),
            "zoom.reset" => self.reset_zoom(),
            "fullscreen" => self.toggle_fullscreen(),
            "history" => self.open_internal("history", true),
            "downloads" => self.open_internal("downloads", true),
            "bookmarks" => self.open_internal("bookmarks", true),
            "settings" => self.open_internal("settings", true),
            "about" => self.open_internal("about", true),
            "nexttab" => self.cycle_tab(1),
            "prevtab" => self.cycle_tab(-1),
            "copytaburl" => {
                if let Some(tab) = self.active_tab() {
                    let url = tab.url.clone();
                    if let Some(view) = &tab.view {
                        let _ = view.evaluate_script(&format!(
                            "navigator.clipboard&&navigator.clipboard.writeText({:?})",
                            url
                        ));
                    }
                }
            }
            _ => {}
        }
    }

    fn cycle_tab(&mut self, dir: i64) {
        if self.tabs.len() < 2 {
            return;
        }
        let Some(index) = self.active_index() else { return };
        let len = self.tabs.len() as i64;
        let next = ((index as i64 + dir) % len + len) % len;
        let id = self.tabs[next as usize].id;
        self.switch_to(id);
    }

    fn open_url(&mut self, raw: &str, activate: bool, new_tab: bool) {
        let target = model::resolve_input(raw, &self.store.data.settings.search);
        if target.is_empty() {
            return;
        }
        if let Some(route) = internal_route(&target) {
            let route = route.to_string();
            if new_tab {
                self.open_internal(&route, activate);
            } else {
                self.navigate_active(&target);
            }
            return;
        }
        if new_tab {
            self.add_tab(None, Some(target), None, activate, None);
        } else {
            self.navigate_active(&target);
        }
    }

    // ------------------------------------------------------------------
    // Settings / window / persistence
    // ------------------------------------------------------------------

    fn set_setting(&mut self, key: &str, value: &Value) {
        {
            let s = &mut self.store.data.settings;
            match key {
                "theme" => s.theme = value.as_str().unwrap_or("dark").to_string(),
                "accent" => s.accent = value.as_str().unwrap_or("ember").to_string(),
                "search" => s.search = value.as_str().unwrap_or("google").to_string(),
                "homepage" => s.homepage = value.as_str().unwrap_or("hell://newtab").to_string(),
                "bookmarks_bar" => s.bookmarks_bar = value.as_bool().unwrap_or(true),
                "restore_session" => s.restore_session = value.as_bool().unwrap_or(true),
                "animations" => s.animations = value.as_bool().unwrap_or(true),
                "open_links_new_tab" => {
                    s.open_links_new_tab = value.as_bool().unwrap_or(false)
                }
                _ => {}
            }
        }
        self.mark_save();
        self.push_settings();
        self.refresh_pages();
    }

    fn window_action(&mut self, action: &str, dir: Option<&str>) {
        match action {
            "min" => {
                self.window.set_minimized(true);
                for tab in self.tabs.iter_mut() {
                    set_tab_memory(tab, true);
                }
            }
            "max" => {
                let maximized = self.window.is_maximized();
                self.window.set_maximized(!maximized);
            }
            "close" => {
                self.shutdown();
                std::process::exit(0);
            }
            "drag" => {
                let _ = self.window.drag_window();
            }
            "resize" => {
                let direction = match dir.unwrap_or("") {
                    "e" => ResizeDirection::East,
                    "w" => ResizeDirection::West,
                    "n" => ResizeDirection::North,
                    "s" => ResizeDirection::South,
                    "ne" => ResizeDirection::NorthEast,
                    "nw" => ResizeDirection::NorthWest,
                    "se" => ResizeDirection::SouthEast,
                    "sw" => ResizeDirection::SouthWest,
                    _ => return,
                };
                let _ = self.window.drag_resize_window(direction);
            }
            "fullscreen" => self.toggle_fullscreen(),
            _ => {}
        }
        self.push_state();
    }

    fn toggle_fullscreen(&mut self) {
        if self.window.fullscreen().is_some() {
            self.window.set_fullscreen(None);
        } else {
            self.window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
    }

    fn capture_session(&mut self) {
        if self.store.data.settings.restore_session {
            self.store.data.session = self
                .tabs
                .iter()
                .filter(|t| {
                    !t.url.is_empty()
                        && !t.url.starts_with("hell://")
                        && !t.url.starts_with("about:")
                })
                .map(|t| t.url.clone())
                .collect();
        } else {
            self.store.data.session.clear();
        }
    }

    fn save_session(&mut self) {
        self.capture_session();
        self.finish_now();
    }

    fn shutdown(&mut self) {
        self.save_session();
    }
}

/// Ask WebView2 to trim a tab that is not on screen. This is the single
/// biggest RAM saver for users with many open tabs and costs no behaviour.
fn set_tab_memory(tab: &mut Tab, low: bool) {
    if tab.low_mem == low {
        return;
    }
    if let Some(view) = &tab.view {
        let level = if low {
            MemoryUsageLevel::Low
        } else {
            MemoryUsageLevel::Normal
        };
        if view.set_memory_usage_level(level).is_ok() {
            tab.low_mem = low;
        }
    }
}

fn unique_download_path(url: &str) -> PathBuf {
    let cleaned = url.split(['?', '#']).next().unwrap_or(url);
    let mut name = cleaned
        .rsplit('/')
        .next()
        .unwrap_or("download")
        .to_string();
    if name.is_empty() || name == "." || name == ".." {
        name = "download".into();
    }
    name = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if (c as u32) < 32 => '_',
            c => c,
        })
        .collect();
    if name.len() > 120 {
        name.truncate(120);
    }
    let dir = model::downloads_dir();
    let candidate = dir.join(&name);
    if !candidate.exists() {
        return candidate;
    }
    let path = PathBuf::from(&name);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "download".into());
    let ext = path
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    for i in 1..500 {
        let next = dir.join(format!("{} ({}){}", stem, i, ext));
        if !next.exists() {
            return next;
        }
    }
    dir.join("download.bin")
}

pub fn app_icon() -> Option<tao::window::Icon> {
    let bytes = include_bytes!("../assets/icon.png");
    let decoder = png::Decoder::new(&bytes[..]);
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer).ok()?;
    let rgba = buffer[..info.buffer_size()].to_vec();
    tao::window::Icon::from_rgba(rgba, info.width, info.height).ok()
}

fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Debug logging is opt-in through BROWSER_HELL_DEBUG_PORT. Cached so the
/// hot IPC path never touches the environment or formats a string.
fn debug_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BROWSER_HELL_DEBUG_PORT").is_some())
}

fn dbg_log(line: &str) {
    if !debug_on() {
        return;
    }
    use std::io::Write;
    let path = std::env::temp_dir().join("browser-hell.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}
