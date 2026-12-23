gpui_platform_windows: Fire timers on time. They waited for the next system clock tick,
up to 15.6 ms late, so an animation limited with `Animation::with_max_fps` drew fewer
frames than it asked for. Some timers also fired a millisecond early.
