gpui_renderer_wgpu: Without a GPU, a window that shows a backdrop effect is no longer
redrawn in full for every change. An effect that reads the pixels below it is redrawn as a
whole when one of them changes. On Linux, a frame that looks like the last one is no longer
drawn when it has backdrop effects, with or without a GPU.
