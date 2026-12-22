//! The light on whatever the pointer can resize: a floating window's border, the space
//! between two panes, or the sidebar's edge. It's brightest beside the pointer, follows it
//! along the edge and through a drag, and fades once the pointer leaves.
use super::{Drag, Workspace, motion::HoverFade};
use crate::{rex::view, ui::theme::Theme};
use gpui::{
    Bounds, Canvas, Context, CursorStyle, Div, IntoElement, MouseMoveEvent, Pixels, Point,
    Stateful, Window, canvas, point, prelude::*, px,
};
use std::time::Instant;

/// How far along each edge a corner reaches.
pub(super) const CORNER: f32 = 16.;
/// How far the light reaches to either side of the edge.
const BLOOM: f32 = 30.;
/// How far from the pointer the light has mostly faded, and the most that is of the edge's
/// length, which keeps the far side of something small dark.
const SPREAD: f32 = 120.;
const SPREAD_SHARE: f32 = 0.28;

/// Something with an edge to drag.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Grip {
    /// A floating window, by its layer.
    Layer(String),
    /// The space between two panes, by the blocks either side of it.
    Divider(String, String),
    Sidebar,
}

impl Grip {
    pub fn divider(divider: &view::Divider) -> Self {
        Self::Divider(divider.before_block.clone(), divider.after_block.clone())
    }
}

/// The edges of a rectangle that a handle moves: one, or two at a corner. None for a handle
/// on a line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Sides {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

pub(super) const fn sides(left: bool, right: bool, top: bool, bottom: bool) -> Sides {
    Sides {
        left,
        right,
        top,
        bottom,
    }
}

impl Sides {
    pub fn cursor(self) -> CursorStyle {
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

/// The handle under the pointer, and the glow it brings up.
#[derive(Clone, Copy, Debug)]
pub(super) struct GripHover {
    on: Option<Sides>,
    /// The handle the glow is on, which outlasts the pointer's stay as it fades.
    lit: Sides,
    /// Where the pointer last was on it.
    at: Point<Pixels>,
    fade: HoverFade,
}

impl Workspace {
    fn resizing(&self, grip: &Grip) -> bool {
        match (&self.drag, grip) {
            (_, Grip::Sidebar) => self.sidebar_resizing.is_some(),
            (Some(Drag::Divider { divider, .. }), Grip::Divider(..)) => {
                Grip::divider(divider) == *grip
            }
            (
                Some(Drag::Layer {
                    layer_id,
                    resize: Some(_),
                    ..
                }),
                Grip::Layer(id),
            ) => layer_id == id,
            _ => false,
        }
    }

    /// The resize cursor to keep during a resize, whatever the pointer passes over.
    pub(super) fn resize_cursor(&self) -> Option<impl IntoElement + use<>> {
        let style = match &self.drag {
            _ if self.sidebar_resizing.is_some() => CursorStyle::ResizeLeftRight,
            Some(Drag::Divider { divider, .. }) if divider.horizontal => CursorStyle::ResizeColumn,
            Some(Drag::Divider { .. }) => CursorStyle::ResizeRow,
            Some(Drag::Layer {
                resize: Some(resize),
                ..
            }) => resize.sides.cursor(),
            _ => return None,
        };
        let cursor = canvas(
            |_, _, _| (),
            move |_, _, window, _| window.set_window_cursor_style(style),
        );
        Some(cursor.absolute())
    }

    /// The pointer came onto the handle `on` of `grip`, or left its handles, at `at`.
    fn grip_hovered(
        &mut self,
        grip: &Grip,
        on: Option<Sides>,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let hover = self.grip_hovers.get(grip).copied();
        // While it's being resized, the glow stays wherever the pointer gets to.
        let over = on.is_some() || self.resizing(grip);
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
        self.grip_hovers
            .insert(grip.clone(), GripHover { on, lit, at, fade });
        cx.notify();
    }

    /// The pointer moved along a handle of `grip`, or is dragging one.
    pub(super) fn move_glow(&mut self, grip: &Grip, at: Point<Pixels>) {
        if let Some(hover) = self.grip_hovers.get_mut(grip) {
            hover.at = at;
        }
    }

    /// A resize ended: the glow goes too, unless the pointer is still on a handle.
    pub(super) fn grip_released(&mut self, grip: &Grip, cx: &mut Context<Self>) {
        if let Some(hover) = self.grip_hovers.get(grip) {
            self.grip_hovered(grip, hover.on, hover.at, cx);
        }
    }

    /// Forget the glow on what's no longer in `tab`, which never hears the pointer leave.
    pub(super) fn keep_grips(&mut self, tab: &view::Window) {
        self.grip_hovers.retain(|grip, _| match grip {
            Grip::Layer(id) => tab.layers.iter().any(|layer| {
                layer.layer_id.as_ref() == Some(id) && layer.state.as_deref() != Some("minimized")
            }),
            Grip::Divider(before, after) => {
                tab.zoomed_block_id.is_none()
                    && tab.block(before).is_some()
                    && tab.block(after).is_some()
            }
            Grip::Sidebar => true,
        });
    }

    /// `handle` brings up the glow of `grip` along `sides` of it.
    pub(super) fn glowing_handle(
        &self,
        handle: Stateful<Div>,
        grip: Grip,
        sides: Sides,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let passed = grip.clone();
        handle
            .on_hover(cx.listener(move |ws, over: &bool, window, cx| {
                let at = window.mouse_position();
                let on = ws.grip_hovers.get(&grip).and_then(|hover| hover.on);
                // Moving to the next handle, this one may hear last that it was left.
                if *over {
                    ws.grip_hovered(&grip, Some(sides), at, cx);
                } else if on == Some(sides) {
                    ws.grip_hovered(&grip, None, at, cx);
                }
            }))
            .on_mouse_move(cx.listener(move |ws, event: &MouseMoveEvent, _, cx| {
                ws.move_glow(&passed, event.position);
                cx.notify();
            }))
    }

    /// The glow of `grip` along the border of the element's own bounds, rounded by `radius`.
    /// Bounds with no width or no height are a line.
    pub(super) fn resize_glow(
        &self,
        grip: &Grip,
        radius: Pixels,
        window: &Window,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Option<Canvas<()>> {
        let hover = self.grip_hovers.get(grip).copied()?;
        let (level, moving) = self.hover_level(Some(hover.fade), cx);
        if moving {
            window.request_animation_frame();
        }
        let color = theme.primary.opacity(level);
        (level > 0.).then(|| {
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let center = hover.lit.nearest(bounds, hover.at);
                    let spread =
                        |length: Pixels| (length * SPREAD_SHARE).clamp(px(BLOOM), px(SPREAD));
                    let mut spread = bounds.size.map(spread);
                    if bounds.size.width == px(0.) {
                        spread.width = spread.height;
                    } else if bounds.size.height == px(0.) {
                        spread.height = spread.width;
                    }
                    window.paint_quad(gpui_wgpu::edge_glow(
                        bounds,
                        radius,
                        center,
                        spread,
                        px(BLOOM),
                        color,
                    ));
                },
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_glow_stays_on_the_edge_being_dragged() {
        let bounds = Bounds::from_corners(point(px(0.), px(0.)), point(px(200.), px(100.)));
        let right = sides(false, true, false, false);
        let nearest = right.nearest(bounds, point(px(20.), px(60.)));
        assert_eq!(nearest, point(px(200. - CORNER), px(60.)));
        let corner = sides(true, false, true, false);
        let nearest = corner.nearest(bounds, point(px(-50.), px(5.)));
        assert_eq!(nearest, point(px(0.), px(5.)));
        // On a line, it's the nearest point along it.
        let line = Bounds::from_corners(point(px(50.), px(0.)), point(px(50.), px(100.)));
        let nearest = Sides::default().nearest(line, point(px(70.), px(40.)));
        assert_eq!(nearest, point(px(50.), px(40.)));
    }
}
