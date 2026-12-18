gpui: Test scheduler controls such as `advance_clock`, `run_until_parked` and
`allow_parking` now require `use gpui::TestBackgroundExecutorExt as _;`.
For direct calls to `block_test`, import `gpui::TestForegroundExecutorExt as _`.
`gpui::prelude::*` includes both traits on supported targets. `#[gpui::test]`
does not require extra imports for its own setup or teardown.
