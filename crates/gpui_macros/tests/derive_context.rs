#[test]
fn test_derive_context() {
    use gpui::{App, Window};
    use gpui_macros::{AppContext, VisualContext};

    #[derive(AppContext, VisualContext)]
    struct _MyCustomContext<'a, 'b> {
        #[app]
        app: &'a mut App,
        #[window]
        window: &'b mut Window,
    }
}

#[gpui::test]
fn derived_context_supports_scoped_and_direct_access(cx: &mut gpui::App) {
    use gpui::AppContext as _;

    #[derive(gpui::AppContext)]
    struct Borrowed<'a> {
        #[app]
        app: &'a mut gpui::App,
    }

    let mut context = Borrowed { app: cx };
    let entity = context.new(|_| 1);
    *entity.as_mut(&mut context) += 1;
    context.update_app(|cx| entity.update(cx, |value, _| *value += 1));
    assert_eq!(context.read_app(|cx| *entity.read(cx)), 3);
}
