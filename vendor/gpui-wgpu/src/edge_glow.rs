//! Edge glow, a rexia addition: light along part of a rounded rectangle's border, brightest
//! at one point and fading smoothly along the border and to either side of it. GPUI has
//! only linear gradients, so the quad shader draws it for quads with the marker below:
//!
//! - `border_color`: the marker.
//! - `background`: the light's color, its alpha the light's strength.
//! - `bounds`: the rectangle grown by the bloom's reach.
//! - `corner_radii`: the rectangle's radius, the brightest point's x and y from the quad's
//!   corner, and the bloom's reach, clockwise from the top left.
//! - `border_widths`: how far the light spreads across (top) and down (right).
use gpui::{
    BorderStyle, Bounds, Corners, Edges, Hsla, PaintQuad, Pixels, Point, Size, px, quad,
};

/// The marker's color, which `shaders.wgsl` repeats: one no theme or element would pick.
const MARKER: Hsla = Hsla {
    h: 0.161_803_4,
    s: 0.314_159,
    l: 0.25,
    a: 1.,
};

/// Light along the border of `bounds` around `center`, which fades over `spread` along it
/// and is gone `reach` to either side.
pub fn edge_glow(
    bounds: Bounds<Pixels>,
    radius: Pixels,
    center: Point<Pixels>,
    spread: Size<Pixels>,
    reach: Pixels,
    color: Hsla,
) -> PaintQuad {
    let bounds = bounds.dilate(reach);
    let center = center - bounds.origin;
    quad(
        bounds,
        Corners {
            top_left: radius,
            top_right: center.x,
            bottom_right: center.y,
            bottom_left: reach,
        },
        color,
        Edges {
            top: spread.width,
            right: spread.height,
            bottom: px(0.),
            left: px(0.),
        },
        MARKER,
        BorderStyle::Solid,
    )
}
