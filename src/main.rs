#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod model;
mod pages;

use tao::dpi::LogicalSize;
use tao::event_loop::EventLoopBuilder;
use tao::window::{Theme, WindowBuilder};
use wry::{WebContext, WebViewBuilder, WebViewBuilderExtWindows};

fn main() -> wry::Result<()> {
    let event_loop = EventLoopBuilder::<app::UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let store = model::Store::load();
    let theme = match store.data.settings.theme.as_str() {
        "light" => Theme::Light,
        _ => Theme::Dark,
    };

    let window = WindowBuilder::new()
        .with_title("Browser-Hell")
        .with_inner_size(LogicalSize::new(1360.0, 880.0))
        .with_min_inner_size(LogicalSize::new(940.0, 620.0))
        .with_decorations(false)
        .with_resizable(true)
        .with_theme(Some(theme))
        .with_visible(false)
        .build(&event_loop)
        .expect("could not create the Browser-Hell window");

    if let Some(icon) = app::app_icon() {
        let _ = window.set_window_icon(Some(icon));
    }
    let _ = window.set_background_color(Some((7, 8, 12, 255)));

    let size = window.inner_size();
    let scale = window.scale_factor();
    let width = size.width as f64 / scale;
    let height = size.height as f64 / scale;

    let mut context = WebContext::new(Some(model::profile_dir()));

    let debug_args = app::browser_args();

    let chrome = WebViewBuilder::new_with_web_context(&mut context)
        .with_additional_browser_args(debug_args)
        .with_html(pages::CHROME_HTML)
        .with_bounds(app::rect(0.0, 0.0, width, height))
        .with_background_color((7, 8, 12, 255))
        .with_devtools(true)
        .with_ipc_handler({
            let proxy = proxy.clone();
            move |request| {
                let _ = proxy.send_event(app::UserEvent::Chrome(request.body().clone()));
            }
        })
        .build_as_child(&window)?;

    let mut app = app::App::new(window, chrome, context, store, proxy);
    app.start();

    event_loop.run(move |event, target, control_flow| {
        app.handle(event, target, control_flow);
    });
}
