gpui: `ApplicationHandle` is now cloneable and implements `AppContext`.
`update` flushes synchronous effects before returning; use `read` for
read-only access. An embedder can use `ApplicationHandle::open_window`
between event-loop turns, including with a builder that borrows local data.
During an update, keep using `App::open_window` to queue a request.
Tests borrowing `.app` directly should [use scoped access](#migration).

## Access the application through its context

Test and benchmark contexts now use embedded applications. Instead of
borrowing a test context's raw `.app` cell, import `gpui::AppContext` and
use `cx.read_app(...)` or `cx.update_app(...)`. `AppCell`,
`AppRef` and `AppRefMut` are now internal. `TestApp`, `HeadlessAppContext`
and `VisualTestAppContext` request shutdown when their last owner is dropped.
