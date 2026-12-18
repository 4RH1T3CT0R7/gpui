gpui: Removed `App::skip_drawing` and `TestAppContext::skip_drawing`. Tests
now use the same drawing path as applications. For tests that don't need a
window, use `TestAppContext` without opening one. To drain ready tasks without
a display tick, import `gpui::TestBackgroundExecutorExt as _` and call
`cx.executor().run_until_parked()`.
