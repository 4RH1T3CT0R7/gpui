#![windows_subsystem = "windows"]

use gpui::{App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size};

struct Probe(u32);

impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(self.0)).border_1().border_color(rgb(0x0000ff))
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(420.), px(300.)), cx);
        let color = if std::env::var("PROBE_THEME").as_deref() == Ok("light") {
            0xfafafa
        } else {
            0x303030
        };
        cx.open_window(
            WindowOptions {
                titlebar: None,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |_, cx| cx.new(|_| Probe(color)),
        ).detach_and_log_err(cx);
        cx.activate(true);
    });
}
