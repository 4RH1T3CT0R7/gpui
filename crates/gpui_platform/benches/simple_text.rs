//! Shaping of one line of code or interface text, without the caches above the text system, and
//! whole frames of a chat that opens.
use std::{borrow::Cow, hint::black_box};

use gpui::{
    BenchAppContext, Context, FontRun, IntoElement, ParentElement as _, Render, Styled as _,
    Window, div, font, px, size,
};

#[gpui::bench(inputs = ["code", "cyrillic", "latin"], input_name = "text", group = "SimpleText")]
fn shape_line(case: &&str, cx: &mut BenchAppContext) {
    let (family, text) = match *case {
        "code" => (
            "Consolas",
            "        let layout = system.layout_line(text, px(16.), &[FontRun { font_id, len }]);",
        ),
        "cyrillic" => (
            "Segoe UI",
            "Съешь ещё этих мягких французских булок да выпей же чаю, пожалуйста, друг мой",
        ),
        "latin" => (
            "Segoe UI",
            "The quick brown fox jumps over the lazy dog and then goes home to sleep",
        ),
        _ => unreachable!(),
    };
    let system = gpui_platform::current_text_system();
    let plex = include_bytes!("../../../assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf");
    system.add_fonts(vec![Cow::Borrowed(plex)]).unwrap();
    // These are the code and interface fonts of Windows. Other systems use IBM Plex Sans.
    let font_id = system
        .font_id(&font(family))
        .or_else(|_| system.font_id(&font("IBM Plex Sans")))
        .unwrap();
    let runs = [FontRun {
        font_id,
        len: text.len(),
    }];
    let layout = || system.layout_line(text, px(16.), &runs);
    assert!(layout().width > px(0.));
    cx.bench_iter(|_| {
        black_box(layout());
    });
}

const MESSAGES: usize = 16;

struct Chat {
    opened: usize,
}

impl Render for Chat {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let first = self.opened * MESSAGES;
        div()
            .size_full()
            .font_family("Segoe UI")
            .text_size(px(14.))
            .children((first..first + MESSAGES).map(|message| {
                div().child(format!(
                    "{message}. Съешь ещё этих мягких французских булок да выпей же чаю, а потом \
                     напиши мне, во сколько ты сегодня приедешь и что купить по дороге домой"
                ))
            }))
    }
}

/// Every frame shows messages that no frame before it has shown.
#[gpui::bench]
fn open_chat(cx: &mut BenchAppContext) {
    let mut window = cx.add_empty_window();
    window.simulate_resize(size(px(640.), px(720.)));
    let chat = window.update(|window, cx| window.replace_root(cx, |_, _| Chat { opened: 0 }));
    cx.run_until_idle();
    let glyphs = window.update(|window, _| {
        let counts = window.rendered_scene().primitive_counts();
        counts.monochrome_sprites + counts.subpixel_sprites
    });
    assert!(glyphs > MESSAGES * 100, "only {glyphs} glyphs were drawn");
    cx.bench_renderer(chat, |chat, _, cx| {
        chat.opened += 1;
        cx.notify();
    });
}

gpui::bench_group!(benches, shape_line, open_chat);
gpui::bench_main!(benches);
