gpui: `insert_entity` now notifies `observe_new` and associates the entity
with its insertion window just like `new`. Async window contexts fall back
to app-scoped creation only when the window has closed.
