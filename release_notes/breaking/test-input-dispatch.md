gpui: Removed `Platform::simulated_mouse_move`. Use
`VisualTestContext::simulate_mouse_move` to restore a hidden cursor. For direct
dispatch inside window updates, replace `Window::simulate_mouse_move` with
`Window::dispatch_mouse_move`. Neither window method changes platform cursor
state. `TestAppWindow::simulate_event` now delivers a pending frame before hit
testing, like `VisualTestContext::simulate_event`.
