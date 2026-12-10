gpui: SVG images drawn with `img()` are rasterized at their painted size for
sharper edges, and antialiased edges no longer darken. GPUI scales down
rasters larger than 16,777,216 pixels without changing layout.
Fractional clipping stays within the image's atlas tile.
