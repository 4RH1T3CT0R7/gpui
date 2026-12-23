gpui_platform_windows: Encode the PNG for a copied image in the background, so
`App::write_to_clipboard` returns without waiting for it. If a program asks for the
PNG before it is ready, that program and the UI thread of the app wait. If the app
crashes before anyone asked, only the original format can still be pasted.
