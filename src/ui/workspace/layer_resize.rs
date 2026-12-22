//! Resizing floating windows by their edges and corners. With the pointer on one, the
//! border near it lights up with a bloom around it, fading along the border with distance
//! and following the pointer, whose cursor shows which way the window resizes.
use super::{
    Drag, Workspace, floating_layout,
    resize_glow::{CORNER, Grip, Sides, sides},
};
use crate::{
    rex::view::{self, Rect},
    ui::theme::Theme,
};
use gpui::{
    AnyElement, Context, IntoElement, MouseButton, MouseDownEvent, SharedString, Window, div,
    prelude::*, px, relative,
};
use std::time::{Duration, Instant};

/// How thick a window's edges are to the pointer, half of it outside the window.
const GRIP: f32 = 10.;
/// The least height a pane keeps: its header and a few lines.
const MIN_PANE_HEIGHT: f32 = 110.;
/// How long to show new bounds while waiting for the server to take them.
const PENDING: Duration = Duration::from_secs(1);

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

    /// Drop pending bounds the server has taken, or didn't in time.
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
    }

    /// The least size of `layer`, as fractions of the pane area.
    fn layer_least(&self, layer: &view::Layer, theme: &Theme) -> (f64, f64) {
        let (width, columns) = self.layer_min_width(layer, theme);
        let rows = layer.layout.as_ref().map_or(1, floating_layout::rows) as f64;
        let area = f64::from(f32::from(self.area.size.height)).max(1.);
        let height = f64::from(MIN_PANE_HEIGHT) * rows / area;
        ((width * columns).clamp(0.05, 1.), height.min(1.))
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
        let grip = Grip::Layer(id.clone());
        // The window's edge is half a gap inside its slot.
        let edge = gap / 2.;
        let glow = self
            .resize_glow(&grip, theme.radius(), window, theme, cx)
            .map(|glow| {
                glow.absolute()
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
            let pressed = id.clone();
            let session = session.to_owned();
            let handle = div()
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
                .block_mouse_except_scroll();
            self.glowing_handle(handle, grip.clone(), sides, cx)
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
    use gpui::CursorStyle;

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
