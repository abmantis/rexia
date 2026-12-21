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
use crate::{settings::PaneHeaders, ui::theme::Theme};
use gpui::{
    AnyElement, Bounds, Context, Corners, DispatchPhase, Hitbox, HitboxBehavior, IntoElement,
    MouseExitEvent, MouseMoveEvent, Pixels, Point, Window, canvas, div, prelude::*,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Duration};

/// How long Reveal Pane Header shows the header.
const REVEAL_FOR: Duration = Duration::from_secs(4);
/// A pane header's height.
pub(super) const HEADER_HEIGHT: f32 = 28.;
/// How far past a header the pointer can stray before it goes.
const SLACK: f32 = 12.;

/// Which pane headers are showing over their panes.
#[derive(Default)]
pub struct HeaderReveal {
    /// The pane the pointer is near the top of.
    hovered: Option<String>,
    /// The pane whose header Reveal Pane Header is showing.
    revealed: Option<String>,
    /// Headers fading in or out, by pane.
    fades: HashMap<String, Slide>,
    /// The pointer is on a hover card, which may have come from a header.
    pub on_card: bool,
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

    /// Records the header it's a child of, which keeps the pointer from the card under it.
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
            if self.reveal.headers.hovered.is_none() {
                return;
            }
            // It may be on a hover card from the header, which hears of it after this.
            let workspace = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = workspace.update(cx, |ws, cx| {
                    if !ws.reveal.headers.on_card && ws.context_menu.is_none() {
                        ws.change_headers(|headers| headers.hovered = None, cx);
                    }
                });
            });
            return;
        };
        self.reveal.headers.on_card = false;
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

    /// `header` over the top of its pane, on the floating sidebar's surface and blur, with
    /// the pane's own top corners.
    pub(super) fn render_floating_header(
        &self,
        block: &str,
        header: AnyElement,
        radius: Pixels,
        spots: &Spots,
        window: &Window,
        theme: &Theme,
    ) -> AnyElement {
        let corners = Corners {
            top_left: radius,
            top_right: radius,
            ..Default::default()
        };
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
            // identities as it ends, which drops a hover card or click under way.
            .opacity(opacity)
            // The terminal under it still scrolls.
            .block_mouse_except_scroll()
            .children(backdrop_blur(
                self.settings.interface.sidebar_opacity(),
                corners,
            ))
            .child(
                div()
                    .relative()
                    .rounded_t(radius)
                    .bg(self.sidebar_surface(theme))
                    .child(spots.header(block))
                    .child(header),
            )
            .into_any_element()
    }
}
