gpui: `AppContext` now requires only `read_app` and `update_app`.
`Entity::as_mut` requires `BorrowMut<App>` instead of `AppContext`.
If you implement the trait manually,
[delegate scoped access to your application](#migration).

## Implement scoped application access

For a context holding an `ApplicationHandle`, implement:

```rust
impl gpui::AppContext for MyContext {
    fn read_app<R>(&self, read: impl FnOnce(&gpui::App) -> R) -> R {
        self.app.read(read)
    }

    fn update_app<R>(&mut self, update: impl FnOnce(&mut gpui::App) -> R) -> R {
        self.app.update(update)
    }
}
```

Keep overrides that implement special behavior, such as associating new
entities with a window or handling a released app. Remove `AppContext::as_mut`
from manual implementations. For direct borrowing, implement `Borrow<App>`
and `BorrowMut<App>` instead. `#[derive(AppContext)]` now generates both
for contexts holding `&mut App`; remove any duplicate implementations.

In generic code, replace `cx.as_mut(&entity)` with `entity.as_mut(cx)` and
require `C: std::borrow::BorrowMut<gpui::App>` for the context. If you only
have `C: AppContext`, use `entity.update(cx, ...)` or
`cx.update_app(|app| { *entity.as_mut(app) = value; })` instead.
