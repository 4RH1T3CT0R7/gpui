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
    return video;
}
export function toggleVideo(video) {
    if (!video.src || video.error) {
        const picker = document.createElement("input");
        picker.type = "file";
        picker.accept = "video/*";
        picker.onchange = () => {
            if (!picker.files.length) return;
            if (video.src) URL.revokeObjectURL(video.src);
            video.src = URL.createObjectURL(picker.files[0]);
            video.play().catch(console.error);
        };
        picker.click();
    } else if (video.paused) {
        video.play().catch(console.error);
    } else {
        video.pause();
    }
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = createVideo)]
    fn create_video() -> HtmlVideoElement;
    #[wasm_bindgen(js_name = toggleVideo)]
    fn toggle_video(video: &HtmlVideoElement);
}

struct Movie {
    video: HtmlVideoElement,
    view: NativeView,
}

impl Render for Movie {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let overlay = div()
            .id("play")
            .absolute()
            .inset_0()
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, _| toggle_video(&this.video)))
            .child(
                div()
                    .absolute()
                    .bottom_4()
                    .left_4()
                    .px_3()
                    .py_2()
                    .bg(rgba(0x000000aa))
                    .rounded_md()
                    .child("GPUI overlay"),
            )
            .child(
                div()
                    .id("fullscreen")
                    .absolute()
                    .bottom_4()
                    .right_4()
                    .px_3()
                    .py_2()
                    .bg(rgb(0x20334b))
                    .rounded_md()
                    .child("Fullscreen")
                    .on_click(|_, window, cx| {
                        cx.stop_propagation();
                        window.toggle_fullscreen();
                    }),
            );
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
            .child("Click to choose a video, then click to pause or play. Scroll to test clipping.")
            .child(
                div()
                    .id("scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(movie)
                    .child(
                        div()
                            .h(px(800.))
                            .pt_4()
                            .child("Scroll back up to the video."),
                    ),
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
                let view = NativeView::from_html_element(video.clone().into(), window, cx)
                    .expect("mount video");
                cx.new(|_| Movie { video, view })
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        },
    );
}
