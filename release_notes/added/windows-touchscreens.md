gpui_platform_windows: Support touchscreens. A tap clicks, a pan scrolls and coasts on,
and views receive long presses and touch drags. A long press that nothing claims is a right
click. An element with a tooltip claims it to show the tooltip. Before, Windows turned the
finger into a mouse. [Controls that are dragged with the mouse](#migration) no longer follow
a finger.

## Let a finger drag a control on Windows

A finger no longer sends mouse moves, so `on_drag`, drag selection and sliders built on
`MouseDownEvent` and `MouseMoveEvent` don't follow it. A drag that starts on such a control
scrolls instead.

If a control should follow a finger too, listen for `TouchDragEvent` and call
`Window::prevent_default` when it starts over the control. The later phases then go to your
listener instead of scrolling:

```rust
window.on_mouse_event(move |event: &TouchDragEvent, phase, window, _| {
    if !phase.bubble() {
        return;
    }
    match event.phase {
        TouchPhase::Started if hitbox.is_hovered(window) => {
            window.prevent_default();
            dragging.set(true);
        }
        TouchPhase::Moved if dragging.get() => move_thumb(event.position),
        TouchPhase::Ended | TouchPhase::Cancelled => dragging.set(false),
        TouchPhase::Started | TouchPhase::Moved => {}
    }
});
```
