//! The sidebar's width: drag its inner edge to resize it, and the width is remembered.
//! Double-clicking the edge puts it back to the default. The edge glows as it's resized,
//! whether the sidebar is docked beside the panes or floats over them.
use super::{
    Workspace,
    resize_glow::{Grip, Sides, sides},
};
use crate::{settings::SidebarEdge, ui::theme::Theme};
use gpui::{
    AnyElement, Context, CursorStyle, Div, IntoElement, MouseButton, MouseDownEvent, Pixels, Point,
    Stateful, Styled, Window, div, prelude::*, px,
};

pub const DEFAULT: f32 = 260.;
pub const MIN: f32 = 180.;
pub const MAX: f32 = 480.;
/// Half the edge's width: it reaches this far into the sidebar and into the panes.
const HALF: f32 = 4.;

/// A drag of the sidebar's edge: where it started and the width then.
pub struct Resizing {
    start: Pixels,
    width: f32,
}

impl Workspace {
    /// The sidebar's width now, in pixels: the one being dragged to, else the saved one.
    pub fn sidebar_width(&self) -> f32 {
        self.sidebar_drag_width
            .unwrap_or(self.settings.interface.sidebar_width)
            .clamp(MIN, MAX)
    }

    /// The handle on a docked sidebar's edge, `width` from the window's: 8 pixels across the
    /// seam with the panes, which glows down the middle.
    pub(super) fn render_sidebar_edge(
        &self,
        edge: SidebarEdge,
        width: f32,
        window: &Window,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let glow = self.resize_glow(&Grip::Sidebar, px(0.), window, theme, cx);
        let at = px(width - HALF);
        self.sidebar_handle(Sides::default(), cx)
            .top_0()
            .bottom_0()
            .map(|d| match edge {
                SidebarEdge::Right => d.right(at),
                _ => d.left(at),
            })
            .children(glow.map(|glow| glow.absolute().top_0().bottom_0().left(px(HALF)).w(px(0.))))
            .into_any_element()
    }

    /// The handle on a floating sidebar's inner edge, and the glow around its border. They're
    /// placed against the sidebar's own bounds, rounded by `radius`.
    pub(super) fn render_floating_edge(
        &self,
        edge: SidebarEdge,
        radius: Pixels,
        window: &Window,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if edge.horizontal() {
            return Vec::new();
        }
        let on_left = edge == SidebarEdge::Right;
        let handle = self
            .sidebar_handle(sides(on_left, !on_left, false, false), cx)
            .occlude()
            .top(radius)
            .bottom(radius)
            .map(|d| {
                if on_left {
                    d.left(px(-HALF))
                } else {
                    d.right(px(-HALF))
                }
            });
        self.resize_glow(&Grip::Sidebar, radius, window, theme, cx)
            .map(|glow| glow.absolute().inset_0().into_any_element())
            .into_iter()
            .chain([handle.into_any_element()])
            .collect()
    }

    fn sidebar_handle(&self, sides: Sides, cx: &mut Context<Self>) -> Stateful<Div> {
        let handle = div()
            .id("sidebar-edge")
            .absolute()
            .w(px(HALF * 2.))
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|ws, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if event.click_count >= 2 {
                        ws.sidebar_resizing = None;
                        ws.sidebar_drag_width = None;
                        ws.update_settings(|s| s.interface.sidebar_width = DEFAULT, cx);
                        return;
                    }
                    ws.sidebar_resizing = Some(Resizing {
                        start: event.position.x,
                        width: ws.sidebar_width(),
                    });
                    cx.notify();
                }),
            );
        self.glowing_handle(handle, Grip::Sidebar, sides, cx)
    }

    /// Follow the pointer while the edge is held; `true` when this move was the resize.
    pub(super) fn sidebar_resize_moved(
        &mut self,
        at: Point<Pixels>,
        pressed: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(resizing) = &self.sidebar_resizing else {
            return false;
        };
        if !pressed {
            self.sidebar_resize_released(cx);
            return true;
        }
        // On the right, the edge is on the sidebar's left: dragging left widens it.
        let moved = f32::from(at.x - resizing.start);
        let moved = if self.settings.interface.sidebar_edge == SidebarEdge::Right {
            -moved
        } else {
            moved
        };
        self.sidebar_drag_width = Some((resizing.width + moved).clamp(MIN, MAX).round());
        self.move_glow(&Grip::Sidebar, at);
        cx.notify();
        true
    }

    /// The edge was let go: keep the width.
    pub(super) fn sidebar_resize_released(&mut self, cx: &mut Context<Self>) -> bool {
        if self.sidebar_resizing.take().is_none() {
            return false;
        }
        self.grip_released(&Grip::Sidebar, cx);
        if let Some(width) = self.sidebar_drag_width.take() {
            self.update_settings(|s| s.interface.sidebar_width = width, cx);
        }
        cx.notify();
        true
    }
}
