gpui: Test windows now draw through platform frame requests instead of
redrawing at the end of every update. Call `cx.run_until_parked()` on a
`TestAppContext` or `VisualTestContext` before inspecting rendered state.
Each call drains ready tasks, delivers at most one scheduled frame per window,
then drains tasks started by those frames. For animations, advance the test
clock between frames. Use `cx.executor().run_until_parked()` to drain tasks
without delivering a frame.
