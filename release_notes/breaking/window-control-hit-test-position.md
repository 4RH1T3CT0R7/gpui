gpui: The callback of `PlatformWindow::on_hit_test_window_control` now takes the position
to test, in logical window coordinates. Custom Windows backends should pass the point from
`WM_NCHITTEST`.
