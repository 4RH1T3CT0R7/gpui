gpui: Rename `VisualContext` to `WindowContext`, including the derive macro.
The old name remains a deprecated alias. Manual implementations must
[provide access to the context's window](#migration).

## Implement `update_context_window`

Rename imports, trait bounds and derives to `WindowContext`. Derived
implementations need no other changes. If you implement the trait manually,
implement `update_context_window` alongside `window_handle` and
`update_window_entity`. For a context holding a window handle and an
application context with `type Result<T> = gpui::Result<T>`, use:

```rust
fn update_context_window<R>(
    &mut self,
    update: impl FnOnce(&mut gpui::Window, &mut gpui::App) -> R,
) -> gpui::Result<R> {
    self.window.update(&mut self.app, |_, window, cx| update(window, cx))
}
```

`new_window_entity`, `replace_root_view` and `focus` now use that method by
default. Keep `update_window_entity` separate when an entity's current
window can differ from the context's window.
