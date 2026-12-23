gpui_platform_windows: Offer copied images as bitmaps too, for programs that can't
paste PNG or the original format. This also applies to PNG images. SVG images and
formats without an installed Windows codec get no bitmap. It shows the first frame
and is decoded on the UI thread when a program asks for it or the app quits.
