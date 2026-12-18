//! A browser-decoded movie with GPUI controls and scroll clipping.

mod backend;

use gpui::{App, Context, NativeView, Window, div, prelude::*, px, rgb, rgba};
use std::borrow::Cow;
use wasm_bindgen::prelude::*;
use web_sys::HtmlVideoElement;

#[wasm_bindgen(inline_js = r#"
export function createVideo() {
    const video = document.createElement("video");
    video.playsInline = true;
    video.loop = true;
    video.style.cssText = "width:100%;height:100%;background:#182332";
    video.crossOrigin = "anonymous";
    video.src = "https://interactive-examples.mdn.mozilla.net/media/cc0-videos/flower.mp4";
    return video;
}
export function setPlaying(video, playing) {
    if (playing) {
        video.play().catch(console.error);
    } else {
        video.pause();
    }
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = createVideo)]
    fn create_video() -> HtmlVideoElement;
    #[wasm_bindgen(js_name = setPlaying)]
    fn set_playing(video: &HtmlVideoElement, playing: bool);
}

struct Movie {
    video: HtmlVideoElement,
    view: NativeView,
}

impl Render for Movie {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let playback = div()
            .id("playback")
            .absolute()
            .bottom_4()
            .left_4()
            .w(px(84.))
            .py_2()
            .bg(rgba(0x10151ee6))
            .hover(|style| style.bg(rgb(0x345578)))
            .rounded_md()
            .flex()
            .justify_center()
            .child(if self.video.paused() { "Play" } else { "Pause" });
        let overlay = div()
            .id("video-overlay")
            .block_mouse_except_scroll()
            .absolute()
            .inset_0()
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                set_playing(&this.video, this.video.paused());
                cx.notify();
            }))
            .child(playback);
        let movie = div()
            .relative()
            .w_full()
            .h(px(360.))
            .bg(rgb(0xef4444))
            .child(self.view.clone())
            .child(overlay);
        div()
            .size_full()
            .bg(rgb(0x10151e))
            .text_color(rgb(0xffffff))
            .flex()
            .flex_col()
            .p_6()
            .gap_4()
            .child("Flower · MDN (CC0)")
            .child(
                div()
                    .id("scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(movie)
                    .child(div().h(px(800.)).pt_4().child(
                        "The browser plays the HTML video. GPUI renders the play/pause button.",
                    )),
            )
    }
}

fn main() {
    gpui_platform::web_init();
    gpui_platform::application_with_web_backend(backend::requested_backend()).run(
        |cx: &mut App| {
            cx.text_system()
                .add_fonts(vec![Cow::Borrowed(include_bytes!(
                    "../../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"
                ))])
                .expect("load example font");
            cx.open_window(Default::default(), |window, cx| {
                let video = create_video();
                let view = gpui_platform_web::native_view(video.clone().into(), window, cx)
                    .expect("mount video");
                cx.new(|_| Movie { video, view })
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        },
    );
}
