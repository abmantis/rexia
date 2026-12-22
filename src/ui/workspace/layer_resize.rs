//! Resizing floating windows by their edges and corners. With the pointer on one, the
//! border near it lights up with a bloom around it, fading along the border with distance
//! and following the pointer, whose cursor shows which way the window resizes.
use super::{Drag, Workspace, floating_layout, motion::HoverFade};
use crate::{
    rex::view::{self, Rect},
    ui::theme::Theme,
};
use gpui::{
    AnyElement, Bounds, Context, CursorStyle, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, Point, SharedString, Window, canvas, div, point, prelude::*, px,
    relative,
};
use std::time::{Duration, Instant};

/// How thick a window's edges are to the pointer, half of it outside the window.
const GRIP: f32 = 10.;
/// How far along each edge a corner reaches.
const CORNER: f32 = 16.;
/// The least height a pane keeps: its header and a few lines.
const MIN_PANE_HEIGHT: f32 = 110.;
/// How long to show new bounds while waiting for the server to take them.
const PENDING: Duration = Duration::from_secs(1);

/// How far the light on the border reaches to either side.
const BLOOM: f32 = 30.;
/// How far from the pointer the light has mostly faded, and the most that is of the
/// window's size, which keeps the opposite edge of a small one dark.
const SPREAD: f32 = 120.;
const SPREAD_SHARE: f32 = 0.28;

/// The edges a handle moves: one, or two at a corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Sides {
    left: bool,
    right: bool,
    top: bool,
    bottom: bool,
}

const fn sides(left: bool, right: bool, top: bool, bottom: bool) -> Sides {
    Sides {
        left,
        right,
        top,
        bottom,
    }
}

const HANDLES: [(&str, Sides); 8] = [
    ("left", sides(true, false, false, false)),
    ("right", sides(false, true, false, false)),
    ("top", sides(false, false, true, false)),
    ("bottom", sides(false, false, false, true)),
    ("top-left", sides(true, false, true, false)),
    ("top-right", sides(false, true, true, false)),
    ("bottom-left", sides(true, false, false, true)),
    ("bottom-right", sides(false, true, false, true)),
];

impl Sides {
    fn cursor(self) -> CursorStyle {
        match (self.left || self.right, self.top || self.bottom) {
            (true, false) => CursorStyle::ResizeLeftRight,
            (false, _) => CursorStyle::ResizeUpDown,
            _ if self.left == self.top => CursorStyle::ResizeUpLeftDownRight,
            _ => CursorStyle::ResizeUpRightDownLeft,
        }
    }

    /// The point on the border at `bounds` that's nearest `at`, which can have been dragged
    /// away from it.
    fn nearest(self, bounds: Bounds<Pixels>, at: Point<Pixels>) -> Point<Pixels> {
        let axis = |at: Pixels, start: Pixels, end: Pixels, low: bool, high: bool| {
            let reach = px(CORNER);
            if low {
                at.clamp(start, start + reach)
            } else if high {
                at.clamp(end - reach, end)
            } else {
                at.clamp(start, end)
            }
        };
        point(
            axis(at.x, bounds.left(), bounds.right(), self.left, self.right),
            axis(at.y, bounds.top(), bounds.bottom(), self.top, self.bottom),
        )
    }
}

/// A resize under way: the edges it moves and the least width and height it leaves.
#[derive(Clone, Copy, Debug)]
pub(super) struct Resize {
    pub sides: Sides,
    pub least: (f64, f64),
}

impl Resize {
    /// `from` with its edges moved by `dx` and `dy`, kept inside the pane area.
    pub fn apply(&self, from: Rect, dx: f64, dy: f64) -> Rect {
        let axis = |start: f64, length: f64, least: f64, delta: f64, low: bool, high: bool| {
            let end = start + length;
            // A window already smaller than that can still grow.
            let least = least.min(length);
            if low {
                let start = (start + delta).clamp(0., end - least);
                (start, end - start)
            } else if high {
                let end = (end + delta).clamp(start + least, end.max(1.));
                (start, end - start)
            } else {
                (start, length)
            }
        };
        let (x, w) = axis(
            from.x,
            from.w,
            self.least.0,
            dx,
            self.sides.left,
            self.sides.right,
        );
        let (y, h) = axis(
            from.y,
            from.h,
            self.least.1,
            dy,
            self.sides.top,
            self.sides.bottom,
        );
        Rect { x, y, w, h }
    }
}

/// The handle under the pointer, and the glow it brings up.
#[derive(Clone, Copy, Debug)]
pub(super) struct LayerHover {
    on: Option<Sides>,
    /// The handle the glow is on, which outlasts the pointer's stay as it fades.
    lit: Sides,
    /// Where the pointer last was on it.
    at: Point<Pixels>,
    fade: HoverFade,
}

/// Bounds the server was asked for and hasn't shown yet.
pub(super) struct PendingBounds {
    pub layer: String,
    pub bounds: Rect,
    since: Instant,
}

fn near(a: Rect, b: Rect) -> bool {
    [(a.x, b.x), (a.y, b.y), (a.w, b.w), (a.h, b.h)]
        .iter()
        .all(|(a, b)| (a - b).abs() < 1e-6)
}

impl Workspace {
    fn resizing(&self, layer: &str) -> bool {
        matches!(&self.drag, Some(Drag::Layer { layer_id, resize: Some(_), .. }) if layer_id == layer)
    }

    /// The resize cursor to keep while a window is resized, whatever the pointer passes over.
    pub(super) fn resize_cursor(&self) -> Option<impl IntoElement + use<>> {
        let Some(Drag::Layer {
            resize: Some(resize),
            ..
        }) = &self.drag
        else {
            return None;
        };
        let style = resize.sides.cursor();
        let cursor = canvas(
            |_, _, _| (),
            move |_, _, window, _| window.set_window_cursor_style(style),
        );
        Some(cursor.absolute())
    }

    /// Ask the server to move or resize a floating window, showing it there meanwhile.
    pub(super) fn set_layer_bounds(
        &mut self,
        session: &str,
        layer: String,
        bounds: Rect,
        cx: &mut Context<Self>,
    ) {
        self.call(
            "session.resize_layer",
            serde_json::json!({"session_id": session, "layer_id": layer,
                "bounds": [bounds.x, bounds.y, bounds.w, bounds.h]}),
        );
        self.pending_bounds = Some(PendingBounds {
            layer,
            bounds,
            since: Instant::now(),
        });
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(PENDING + Duration::from_millis(20))
                .await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// Drop pending bounds the server has taken, or didn't in time, and the glow of windows
    /// that have gone.
    pub(super) fn settle_layers(&mut self, tab: &view::Window) {
        let layer = |id: &str| {
            tab.layers
                .iter()
                .find(|layer| layer.layer_id.as_deref() == Some(id))
        };
        self.pending_bounds.take_if(|pending| {
            pending.since.elapsed() >= PENDING
                || layer(&pending.layer).is_none_or(|layer| near(layer.rect(), pending.bounds))
        });
        self.layer_hovers.retain(|id, _| {
            layer(id).is_some_and(|layer| layer.state.as_deref() != Some("minimized"))
        });
    }

    /// The least size of `layer`, as fractions of the pane area.
    fn layer_least(&self, layer: &view::Layer, theme: &Theme) -> (f64, f64) {
        let (width, columns) = self.layer_min_width(layer, theme);
        let rows = layer.layout.as_ref().map_or(1, floating_layout::rows) as f64;
        let area = f64::from(f32::from(self.area.size.height)).max(1.);
        let height = f64::from(MIN_PANE_HEIGHT) * rows / area;
        ((width * columns).clamp(0.05, 1.), height.min(1.))
    }

    /// The pointer came onto the handle `on` of `layer`, or left its handles, at `at`.
    fn layer_hovered(
        &mut self,
        layer: &str,
        on: Option<Sides>,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let hover = self.layer_hovers.get(layer).copied();
        // While it's being resized, the glow stays wherever the pointer gets to.
        let over = on.is_some() || self.resizing(layer);
        let fade = match hover {
            Some(hover) if hover.fade.over == over => hover.fade,
            _ => HoverFade {
                over,
                from: self.hover_level(hover.map(|h| h.fade), cx).0,
                started: Instant::now(),
            },
        };
        let (lit, at) = match (on, hover) {
            (None, Some(hover)) => (hover.lit, hover.at),
            _ => (on.unwrap_or_default(), at),
        };
        self.layer_hovers
            .insert(layer.to_owned(), LayerHover { on, lit, at, fade });
        cx.notify();
    }

    /// The pointer moved along a handle of `layer`, or is dragging one.
    pub(super) fn move_layer_glow(&mut self, layer: &str, at: Point<Pixels>) {
        if let Some(hover) = self.layer_hovers.get_mut(layer) {
            hover.at = at;
        }
    }

    /// A resize ended: the glow goes too, unless the pointer is still on a handle.
    pub(super) fn layer_released(&mut self, layer: &str, cx: &mut Context<Self>) {
        if let Some(hover) = self.layer_hovers.get(layer) {
            self.layer_hovered(layer, hover.on, hover.at, cx);
        }
    }

    /// The handles around a floating window drawn at `rect`, and its glow.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_layer_frame(
        &self,
        session: &str,
        layer: &view::Layer,
        rect: Rect,
        gap: f32,
        window: &Window,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let id = layer.layer_id.clone()?;
        let hover = self.layer_hovers.get(&id).copied();
        let (level, moving) = self.hover_level(hover.map(|hover| hover.fade), cx);
        if moving {
            window.request_animation_frame();
        }
        // The window's edge is half a gap inside its slot.
        let edge = gap / 2.;
        let glow = hover.filter(|_| level > 0.).map(|hover| {
            let (color, radius) = (theme.primary, theme.radius());
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let center = hover.lit.nearest(bounds, hover.at);
                    let spread = bounds
                        .size
                        .map(|length| (length * SPREAD_SHARE).clamp(px(BLOOM), px(SPREAD)));
                    window.paint_quad(gpui_wgpu::edge_glow(
                        bounds,
                        radius,
                        center,
                        spread,
                        px(BLOOM),
                        color.opacity(level),
                    ));
                },
            )
            .absolute()
            .top(px(edge))
            .right(px(edge))
            .bottom(px(edge))
            .left(px(edge))
        });
        let least = self.layer_least(layer, theme);
        let handles = HANDLES.map(|(name, sides)| {
            let start = px(edge - GRIP / 2.);
            let along = start + px(CORNER);
            let corner = (sides.left || sides.right) && (sides.top || sides.bottom);
            let thickness = px(if corner { CORNER } else { GRIP });
            let (hovered, passed, pressed) = (id.clone(), id.clone(), id.clone());
            let session = session.to_owned();
            div()
                .id(SharedString::from(format!("resize-{name}-{id}")))
                .absolute()
                .map(|d| match (sides.left, sides.right) {
                    (true, _) => d.left(start).w(thickness),
                    (_, true) => d.right(start).w(thickness),
                    _ => d.left(along).right(along),
                })
                .map(|d| match (sides.top, sides.bottom) {
                    (true, _) => d.top(start).h(thickness),
                    (_, true) => d.bottom(start).h(thickness),
                    _ => d.top(along).bottom(along),
                })
                .cursor(sides.cursor())
                .block_mouse_except_scroll()
                .on_hover(cx.listener(move |ws, over: &bool, window, cx| {
                    let at = window.mouse_position();
                    let on = ws.layer_hovers.get(&hovered).and_then(|hover| hover.on);
                    // Moving to the next handle, this one may hear last that it was left.
                    if *over {
                        ws.layer_hovered(&hovered, Some(sides), at, cx);
                    } else if on == Some(sides) {
                        ws.layer_hovered(&hovered, None, at, cx);
                    }
                }))
                .on_mouse_move(cx.listener(move |ws, event: &MouseMoveEvent, _, cx| {
                    ws.move_layer_glow(&passed, event.position);
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |ws, event: &MouseDownEvent, _, cx| {
                        ws.drag = Some(Drag::Layer {
                            session: session.clone(),
                            layer_id: pressed.clone(),
                            start: event.position,
                            origin: rect,
                            bounds: rect,
                            resize: Some(Resize { sides, least }),
                        });
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
        });
        let frame = div()
            .absolute()
            .left(relative(rect.x as f32))
            .top(relative(rect.y as f32))
            .w(relative(rect.w as f32))
            .h(relative(rect.h as f32))
            .child(self.track_bounds(format!("layer:{id}"), cx))
            .children(glow)
            .children(handles);
        Some(frame.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FROM: Rect = Rect {
        x: 0.2,
        y: 0.2,
        w: 0.4,
        h: 0.4,
    };

    fn resize(sides: Sides, dx: f64, dy: f64) -> Rect {
        let least = (0.1, 0.2);
        Resize { sides, least }.apply(FROM, dx, dy)
    }

    fn assert_near(actual: Rect, x: f64, y: f64, w: f64, h: f64) {
        assert!(near(actual, Rect { x, y, w, h }), "{actual:?}");
    }

    #[test]
    fn edges_move_alone_and_corners_move_two() {
        let left = sides(true, false, false, false);
        assert_near(resize(left, 0.1, 0.1), 0.3, 0.2, 0.3, 0.4);
        let corner = sides(false, true, false, true);
        assert_near(resize(corner, 0.1, -0.1), 0.2, 0.2, 0.5, 0.3);
    }

    #[test]
    fn windows_stay_in_the_area_and_keep_a_least_size() {
        let corner = sides(true, false, true, false);
        assert_near(resize(corner, -9., -9.), 0., 0., 0.6, 0.6);
        // The far edges stay where they are.
        assert_near(resize(corner, 9., 9.), 0.5, 0.4, 0.1, 0.2);
        let corner = sides(false, true, false, true);
        assert_near(resize(corner, 9., 9.), 0.2, 0.2, 0.8, 0.8);
        assert_near(resize(corner, -9., -9.), 0.2, 0.2, 0.1, 0.2);
    }

    #[test]
    fn the_glow_stays_on_the_edge_being_dragged() {
        let bounds = Bounds::from_corners(point(px(0.), px(0.)), point(px(200.), px(100.)));
        let right = sides(false, true, false, false);
        let nearest = right.nearest(bounds, point(px(20.), px(60.)));
        assert_eq!(nearest, point(px(200. - CORNER), px(60.)));
        let corner = sides(true, false, true, false);
        let nearest = corner.nearest(bounds, point(px(-50.), px(5.)));
        assert_eq!(nearest, point(px(0.), px(5.)));
    }

    #[test]
    fn cursors_point_along_the_resize() {
        let cursor = |name| {
            let (_, sides) = HANDLES.iter().find(|(each, _)| *each == name).unwrap();
            sides.cursor()
        };
        assert_eq!(cursor("left"), CursorStyle::ResizeLeftRight);
        assert_eq!(cursor("top"), CursorStyle::ResizeUpDown);
        assert_eq!(cursor("top-left"), CursorStyle::ResizeUpLeftDownRight);
        assert_eq!(cursor("bottom-right"), CursorStyle::ResizeUpLeftDownRight);
        assert_eq!(cursor("top-right"), CursorStyle::ResizeUpRightDownLeft);
        assert_eq!(cursor("bottom-left"), CursorStyle::ResizeUpRightDownLeft);
    }
}
