gpui_platform_windows: `App::on_memory_warning` now reports low system memory.
After a warning, GPUI waits for Windows to report recovery before notifying
the application again.
