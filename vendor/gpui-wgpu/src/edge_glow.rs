//! Edge glows, a rexia addition, which the quad shader draws for quads with the markers
//! below, as GPUI has only linear gradients.
//!
//! `edge_glow` is light along part of a rounded rectangle's border, brightest
//! at one point and fading smoothly along the border and to either side of it:
//!
//! - `border_color`: the marker.
//! - `background`: the light's color, its alpha the light's strength.
//! - `bounds`: the rectangle grown by the bloom's reach.
//! - `corner_radii`: the rectangle's radius, the brightest point's x and y from the quad's
//!   corner, and the bloom's reach, clockwise from the top left.
//! - `border_widths`: how far the light spreads across (top) and down (right).
//!
//! `edge_swell` is light coming in from an edge of the window, faint along all of it and
//! swelling around one point:
//!
//! - `border_color`: hue and saturation are the marker; lightness is the edge, a quarter per
//!   edge in the order left, right, top, bottom; alpha is the swell's strength.
//! - `background`: the light's color, its alpha the light's strength at its brightest.
//! - `bounds`: the strip along the edge, as deep as the light reaches at the swell.
//! - `corner_radii`: the swell's center along the edge, its width before and after that,
//!   and the least the light reaches in, clockwise from the top left.
//!
//! `outer_shadow` is the shadow a rounded rectangle casts around itself. GPUI's own are
//! filled shapes, which darken what's under a translucent element too:
//!
//! - `border_color`: the marker.
//! - `background`: the shadow's color, its alpha the shadow's strength where it's darkest.
//! - `bounds`: the rectangle grown by the shadow's reach.
//! - `corner_radii`: the rectangle's radius, how far down the shadow falls, nothing, and its
//!   reach, clockwise from the top left.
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

/// The swell marker's hue; its saturation is the glow's.
const SWELL_HUE: f32 = 0.271_828_2;

/// A swell of light along an edge: its center, its width before and after there, and how
/// strong it is, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swell {
    pub center: Pixels,
    pub before: Pixels,
    pub after: Pixels,
    pub strength: f32,
}

/// Light coming in from `edge` (0 left, 1 right, 2 top, 3 bottom) over `bounds`, reaching in
/// at least `shallowest`.
pub fn edge_swell(
    bounds: Bounds<Pixels>,
    edge: u32,
    swell: Swell,
    shallowest: Pixels,
    color: Hsla,
) -> PaintQuad {
    quad(
        bounds,
        Corners {
            top_left: swell.center,
            top_right: swell.before,
            bottom_right: swell.after,
            bottom_left: shallowest,
        },
        color,
        Edges::default(),
        Hsla {
            h: SWELL_HUE,
            l: edge.min(3) as f32 / 4.,
            a: swell.strength.clamp(0., 1.),
            ..MARKER
        },
        BorderStyle::Solid,
    )
}

/// The shadow marker's hue; its saturation is the glow's.
const SHADOW_HUE: f32 = 0.381_966;

/// The shadow `bounds` casts around itself, falling `drop` lower than it and gone `reach`
/// away.
pub fn outer_shadow(
    bounds: Bounds<Pixels>,
    radius: Pixels,
    drop: Pixels,
    reach: Pixels,
    color: Hsla,
) -> PaintQuad {
    quad(
        bounds.dilate(reach),
        Corners {
            top_left: radius,
            top_right: drop,
            bottom_right: px(0.),
            bottom_left: reach,
        },
        color,
        Edges::default(),
        Hsla {
            h: SHADOW_HUE,
            ..MARKER
        },
        BorderStyle::Solid,
    )
}
