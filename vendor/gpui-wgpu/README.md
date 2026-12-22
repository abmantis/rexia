# GPUI wgpu backdrop warp patch

Source: the `gpui-pre-wgpu` 0.3.12 crates.io package. Its Apache license is
preserved in `LICENSE-APACHE`.

`src/backdrop_warp.rs` and `src/shaders_backdrop_warp.wgsl` add a backdrop warp:
a quad whose border color is `backdrop_warp_marker(edge, strength)` asks the
renderer to copy the strip already drawn under it and draw it back bent by a
swell toward that edge, with its red and blue split apart there, or both.
rexia's hover sidebar uses it under its edge glow. GPUI has no primitive for
this, and adding one would mean patching `gpui-pre` too, so the request rides on
an ordinary quad; `backdrop_warp.rs` documents the encoding. The quad itself is
never drawn.

`src/backdrop_blur.rs` and `src/shaders_backdrop_blur.wgsl` add a backdrop blur
the same way: a quad whose border color is `backdrop_blur_marker()` asks for
what's drawn under it to be blurred, within its corners, with the dual
Kawase blur compositors use. `set_backdrop_blur_style` sets the passes, offset,
noise and color adjustments, from the compositor's own settings; with none set,
nothing is blurred. rexia uses it behind its translucent floating sidebar,
tab strip, pane headers and floating panes. A frame can have several.

`src/wgpu_renderer.rs` changes:

- The window surface is configured with `COPY_SRC` when the driver supports it.
  Without it, warps are left out and the quad still isn't drawn.
- `render_frame` and `record_frame` take the target texture, and a quads batch
  breaks the main pass at a warp or blur quad, as path batches already do.
- `WgpuResources` owns the warp's and blur's pipelines, so device recovery
  rebuilds them.

`src/shaders.wgsl` changes:

- `edge_glow` draws light along part of a rounded border, for quads made by the
  function of that name in `src/edge_glow.rs`. rexia uses it where a floating
  window's edge can be dragged. `edge_swell` draws light coming in from an edge of
  the window, under the hover sidebar's swell. `outer_shadow` draws the floating
  sidebar's shadow around it only, as GPUI's would darken a translucent one.
- `border_edge_exponent` raises the coverage of a light border's antialiased pixels.
  Blending on gamma-encoded colors dims them, which made rounded corners look
  thinner than straight edges. `tests/border_corners.rs` compares the two.

Keep the remaining upstream code unchanged. The crate's own tests need Zed's
repository and don't run here; `tests/live_sidebar_edges.rs` checks the warp and
the blur by comparing screenshots with and without each.
