gpui_platform_windows: End a pending dead key when the app handles Backspace or
Enter. Backspace removes only the accent, Enter sends the accent with the text,
and the bindings for Ctrl+Backspace and Ctrl+Enter run instead of being skipped.
