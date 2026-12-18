gpui: Deprecated `Window::set_modifiers` and `App::clear_globals`. Use
`VisualTestContext::simulate_modifiers_change` to send a modifier event.
Use a fresh application for isolated global state or `App::remove_global` to
remove a specific global and notify observers.
