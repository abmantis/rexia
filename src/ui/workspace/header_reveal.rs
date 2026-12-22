//! Pane headers that aren't always there: on hover, a pane's header fades in over the top of
//! its terminal when the pointer comes near, and goes once the pointer leaves it; Reveal
//! Pane Header shows the focused pane's for a moment. Neither moves the terminal, so
//! showing one doesn't resize it.
//!
//! Where the pointer is comes from mouse events and hit tests rather than GPUI's hover
//! styles, which count nothing as hovered from a key press until the mouse next moves.
use super::{
    Workspace, motion,
    reveal::{Slide, backdrop_blur},
};
use crate::{
    settings::{PaneHeaders, SidebarEdge},
    ui::theme::Theme,
};
use gpui::{
    AnyElement, Bounds, Context, Corners, DispatchPhase, Div, Hitbox, HitboxBehavior, Hsla,
    IntoElement, MouseExitEvent, MouseMoveEvent, Pixels, Point, Window, canvas, div, prelude::*,
    px,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Duration};

/// How long Reveal Pane Header shows the header.
const REVEAL_FOR: Duration = Duration::from_secs(4);
/// A pane header's height: its islands and the space around them.
pub(super) const HEADER_HEIGHT: f32 = 36.;
/// How far past a header the pointer can stray before it goes.
const SLACK: f32 = 12.;
/// How near one of a header's islands the pointer is after it, rather than the window edge
/// beside it, or the one above, which has no other way in from there.
const BESIDE_ISLAND: f32 = 16.;
const ABOVE_ISLAND: f32 = 4.;

/// Which pane headers are showing over their panes.
#[derive(Default)]
pub struct HeaderReveal {
    /// The pane the pointer is near the top of.
    hovered: Option<String>,
    /// The pane whose header Reveal Pane Header is showing.
    revealed: Option<String>,
    /// Headers fading in or out, by pane.
    fades: HashMap<String, Slide>,
    _timer: Option<gpui::Task<()>>,
}

impl HeaderReveal {
    fn shows(&self, block: &str) -> bool {
        self.hovered.as_deref() == Some(block) || self.revealed.as_deref() == Some(block)
    }

    fn shown(&self) -> Vec<String> {
        let mut shown: Vec<_> = self.hovered.iter().chain(&self.revealed).cloned().collect();
        shown.dedup();
        shown
    }
}

/// A pane as drawn this frame, and what of it the pointer can be on: its card, and its
/// header over that.
struct Spot {
    block: String,
    bounds: Bounds<Pixels>,
    hitboxes: Vec<Hitbox>,
}

/// The panes drawn this frame, back to front.
#[derive(Clone, Default)]
pub(super) struct Spots(Rc<RefCell<Vec<Spot>>>);

impl Spots {
    /// Records the pane card it's a child of; the card must be `relative`.
    pub fn card(&self, block: &str) -> impl IntoElement + use<> {
        let (spots, block) = (self.0.clone(), block.to_owned());
        canvas(
            move |bounds, window, _| {
                spots.borrow_mut().push(Spot {
                    block,
                    bounds: bounds.intersect(&window.content_mask().bounds),
                    hitboxes: vec![window.insert_hitbox(bounds, HitboxBehavior::Normal)],
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// Records the header island it's a child of, which keeps the pointer from the card
    /// under it.
    fn header(&self, block: &str) -> impl IntoElement + use<> {
        let (spots, block) = (self.0.clone(), block.to_owned());
        canvas(
            move |bounds, window, _| {
                let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
                if let Some(spot) = spots.borrow_mut().iter_mut().find(|s| s.block == block) {
                    spot.hitboxes.push(hitbox);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full()
    }

    /// The pane under the pointer, with nothing else over it there, and how far down it
    /// the pointer is.
    fn under(&self, at: Point<Pixels>, window: &Window) -> Option<(String, f32)> {
        let spots = self.0.borrow();
        let spot = spots
            .iter()
            .rev()
            .find(|spot| spot.hitboxes.iter().any(|h| h.is_hovered_at(at, window)))?;
        Some((spot.block.clone(), f32::from(at.y - spot.bounds.top())))
    }
}

impl Workspace {
    /// Headers have their own row above each terminal, rather than showing over it.
    pub(super) fn headers_docked(&self) -> bool {
        self.settings.interface.pane_headers == PaneHeaders::Always
    }

    /// Whether `block`'s header shows, given the header setting and any reveal.
    pub fn header_shown(&self, block: &str) -> bool {
        self.headers_docked() || self.reveal.headers.shows(block)
    }

    /// `block`'s header is drawn: showing, or still fading away.
    pub(super) fn header_drawn(&self, block: &str) -> bool {
        self.header_shown(block)
            || self
                .reveal
                .headers
                .fades
                .get(block)
                .is_some_and(|fade| !fade.showing && fade.running())
    }

    /// The pointer is on an island of a header that's showing, or close by. What floats in
    /// from the window's `edge` leaves it alone there, as it would cover what it's after.
    pub(super) fn pointer_near_header(&self, edge: SidebarEdge, at: Point<Pixels>) -> bool {
        let reach = px(match edge {
            SidebarEdge::Top => ABOVE_ISLAND,
            _ => BESIDE_ISLAND,
        });
        let model = self.model();
        let Some(tab) = model.view().and_then(|view| view.active_window()) else {
            return false;
        };
        tab.panes()
            .iter()
            .filter(|pane| self.header_shown(&pane.block_id))
            .flat_map(|pane| ["header", "header-buttons"].map(|key| (key, &pane.block_id)))
            .filter_map(|(key, block)| self.element_bounds(&format!("{key}:{block}")))
            .any(|island| island.dilate(reach).contains(&at))
    }

    /// Watches the pointer for the panes in `spots`, wherever it is in the window: a pane
    /// under something else doesn't hear it move, nor does one it has left.
    pub(super) fn header_pointer(
        &self,
        spots: Spots,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let moved = cx.listener(move |ws, event: &MouseMoveEvent, window, cx| {
            // A press that reaches a pane's top, such as selecting text, isn't after its
            // header, and one that began on a header keeps it.
            if event.pressed_button.is_none() {
                ws.track_header_pointer(spots.under(event.position, window), cx);
            }
        });
        let exited = cx.listener(|ws, _: &MouseExitEvent, _, cx| ws.track_header_pointer(None, cx));
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        moved(event, window, cx);
                    }
                });
                window.on_mouse_event(move |event: &MouseExitEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        exited(event, window, cx);
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    /// The pointer is on `under`, a pane and how far down it: near its top, its header
    /// shows, and stays until the pointer is clear of it.
    fn track_header_pointer(&mut self, under: Option<(String, f32)>, cx: &mut Context<Self>) {
        let Some((block, down)) = under else {
            if self.reveal.headers.hovered.is_some() && self.context_menu.is_none() {
                self.change_headers(|headers| headers.hovered = None, cx);
            }
            return;
        };
        let reveal = self.settings.interface.reveal_distance.max(1.);
        let reach = if self.reveal.headers.shows(&block) {
            reveal.max(HEADER_HEIGHT + SLACK)
        } else {
            reveal
        };
        let hovered = (down <= reach).then_some(block);
        if hovered != self.reveal.headers.hovered && self.context_menu.is_none() {
            self.change_headers(|headers| headers.hovered = hovered, cx);
        }
    }

    /// Change which headers show, fading in those that come and out those that go.
    fn change_headers(&mut self, change: impl FnOnce(&mut HeaderReveal), cx: &mut Context<Self>) {
        let before = self.reveal.headers.shown();
        change(&mut self.reveal.headers);
        let after = self.reveal.headers.shown();
        let went = before.iter().filter(|b| !after.contains(b));
        let came = after.iter().filter(|b| !before.contains(b));
        for (block, showing) in went.map(|b| (b, false)).chain(came.map(|b| (b, true))) {
            let Some(fade) = self.next_slide(showing, cx) else {
                self.reveal.headers.fades.remove(block);
                continue;
            };
            self.reveal.headers.fades.insert(block.clone(), fade);
            let block = block.clone();
            // Once it's done, draw the header settled, or not at all.
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(fade.duration + Duration::from_millis(20))
                    .await;
                let _ = this.update(cx, |ws, cx| {
                    let fades = &mut ws.reveal.headers.fades;
                    if fades.get(&block).is_some_and(|f| f.key == fade.key) {
                        fades.remove(&block);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// `client.pane_header.reveal`: show the focused pane's header for a moment.
    pub fn reveal_pane_header(&mut self, cx: &mut Context<Self>) {
        if self.headers_docked() {
            return;
        }
        let focused = self
            .model()
            .view()
            .and_then(|v| v.active_window()?.focused_block_id.clone());
        if focused.is_some() && focused == self.reveal.headers.revealed {
            self.change_headers(|headers| headers.revealed = None, cx);
            return;
        }
        self.change_headers(|headers| headers.revealed = focused, cx);
        self.reveal.headers._timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REVEAL_FOR).await;
            let _ = this.update(cx, |ws, cx| {
                ws.change_headers(|headers| headers.revealed = None, cx);
            });
        }));
    }

    /// `header` over the top of its pane, fading in and out.
    pub(super) fn render_floating_header(
        &self,
        block: &str,
        header: AnyElement,
        window: &Window,
    ) -> AnyElement {
        let fade = self.reveal.headers.fades.get(block);
        let opacity = fade.filter(|fade| fade.running()).map_or(1., |fade| {
            window.request_animation_frame();
            let t = fade.started.elapsed().as_secs_f32() / fade.duration.as_secs_f32();
            let t = motion::easing(self.settings.interface.animation)(t.min(1.));
            if fade.showing { t } else { 1. - t }
        });
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            // An animation element would fade it too, but gives what's inside new
            // identities as it ends, which drops a tooltip or click under way.
            .opacity(opacity)
            .child(header)
            .into_any_element()
    }

    /// One of a header's islands. In a docked header it's a `tint` on the pane; over a
    /// terminal, given the frame's `spots`, it has the floating sidebar's surface and blur.
    pub(super) fn header_island(
        &self,
        block: &str,
        spots: Option<&Spots>,
        radius: Pixels,
        tint: Hsla,
        theme: &Theme,
    ) -> Div {
        let island = div().relative().flex().items_center().rounded(radius);
        let Some(spots) = spots else {
            return island.bg(tint);
        };
        island
            // The terminal under it still scrolls.
            .block_mouse_except_scroll()
            .children(backdrop_blur(
                self.settings.interface.sidebar_opacity(),
                Corners::all(radius),
            ))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(radius)
                    .bg(self.sidebar_surface(theme)),
            )
            .child(spots.header(block))
    }
}
