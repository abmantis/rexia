//! When the sidebar shows, along whichever edge it lies: always, beside the panes; when the
//! pointer comes near that edge, floating over the panes, with a glow on the edge that swells
//! toward the pointer as it approaches; or only after Reveal Sidebar.
use super::{Workspace, edge_glow::EdgeGlow, header_reveal::HeaderReveal, motion};
use crate::{
    settings::{PaneStyle, SidebarBehavior, SidebarEdge},
    ui::theme::Theme,
};
use gpui::{
    AnimationExt as _, AnyElement, BorderStyle, Bounds, Context, Corners, Edges, Pixels, Point,
    Size, Window, canvas, div, prelude::*, px, quad,
};
use std::time::{Duration, Instant};

/// How long a revealed sidebar stays without the pointer on it.
const REVEAL_FOR: Duration = Duration::from_secs(4);
/// How far past the floating sidebar the pointer can stray before it hides.
const SLACK: f32 = 12.;
/// The least room the glow has to brighten in before the sidebar floats in.
const GLOW_ROOM: f32 = 8.;
/// How far the pointer moves along the edge before the glow is aimed again.
pub(super) const GLOW_STEP: f32 = 2.;
/// How far a floating sidebar's shadow reaches, and how far below it that falls.
const SHADOW_REACH: f32 = 140.;
const SHADOW_DROP: f32 = 12.;

/// The floating sidebar sliding in from its edge or back out to it.
#[derive(Clone, Copy, Debug)]
pub struct Slide {
    pub showing: bool,
    pub started: Instant,
    pub duration: Duration,
    /// Tells one slide from the next, so each animates from its start.
    pub key: u64,
}

impl Slide {
    pub(super) fn running(&self) -> bool {
        self.started.elapsed() < self.duration
    }
}

/// What the floating sidebar, tab strip and pane headers are doing right now.
#[derive(Default)]
pub struct Reveal {
    /// A sidebar that isn't always shown is floating over the panes.
    pub sidebar: bool,
    /// The floating sidebar's last slide in or out, while it runs.
    pub slide: Option<Slide>,
    slides: u64,
    /// With the tabs above the panes on hover, their strip is floating over the panes.
    pub strip: bool,
    /// The tab strip's last slide in or out, while it runs.
    pub strip_slide: Option<Slide>,
    /// The glow along the panes' top as the pointer nears it, for a strip shown on hover:
    /// how strong it should be, where it was last aimed, and its motion.
    pub strip_glow: f32,
    pub strip_glow_along: f32,
    pub strip_edge_glow: EdgeGlow,
    /// The reveal keeps it until this moment, whatever the pointer does.
    pub until: Option<Instant>,
    /// How strongly the edge's swell should glow, from the pointer's nearness, 0 to 1.
    pub glow: f32,
    /// The glow has gone while the pointer is on a pane's header, for the sidebar's edge and
    /// for the panes' top.
    glow_yields: bool,
    pub strip_glow_yields: bool,
    /// Where along the edge the glow was last aimed.
    pub glow_along: f32,
    /// The glow's motion as it chases those.
    pub edge_glow: EdgeGlow,
    /// The pane headers showing over their panes.
    pub headers: HeaderReveal,
    pub pointer: Point<Pixels>,
    /// The window's size at the last draw, for the distance to the right and bottom edges.
    pub window: Size<Pixels>,
    _sidebar_timer: Option<gpui::Task<()>>,
}

impl Workspace {
    /// The sidebar floats over the panes instead of moving them, so showing it doesn't
    /// resize every terminal.
    pub(super) fn sidebar_floats(&self) -> bool {
        self.settings.interface.sidebar_behavior != SidebarBehavior::Always
    }

    /// The panes' area in window coordinates, from the last paint.
    pub fn pane_area(&self) -> Bounds<Pixels> {
        self.area
    }

    /// Whether the floating sidebar is showing, for tests.
    pub fn sidebar_revealed(&self) -> bool {
        self.reveal.sidebar
    }

    /// How strongly the sidebar's edge glows, for tests.
    pub fn sidebar_glow(&self) -> f32 {
        self.reveal.glow
    }

    /// How strong the glow's swell is as drawn, for tests.
    pub fn sidebar_swell(&self) -> f32 {
        self.reveal.edge_glow.swell()
    }

    /// Where `at` is along the edge the sidebar lies along.
    fn edge_along(&self, at: Point<Pixels>) -> f32 {
        f32::from(if self.settings.interface.sidebar_edge.horizontal() {
            at.x
        } else {
            at.y
        })
    }

    /// How far `at` is from the edge the sidebar lies along.
    fn edge_distance(&self, at: Point<Pixels>) -> f32 {
        let window = self.reveal.window;
        f32::from(match self.settings.interface.sidebar_edge {
            SidebarEdge::Left => at.x,
            SidebarEdge::Right => window.width - at.x,
            SidebarEdge::Top => at.y,
            SidebarEdge::Bottom => window.height - at.y,
        })
    }

    /// Something in the floating sidebar is in use, so it stays while the pointer is away.
    fn sidebar_held(&self) -> bool {
        let sliding_in = self
            .reveal
            .slide
            .is_some_and(|slide| slide.showing && slide.running());
        sliding_in
            || self.host_filter_open
            || self.moving.is_some()
            || self.sidebar_resizing.is_some()
            || self.context_menu.is_some()
            || (self.settings.interface.sidebar_filter && !self.filter.query.trim().is_empty())
            || self
                .reveal
                .until
                .is_some_and(|until| Instant::now() < until)
    }

    /// Where the floating sidebar rests, with the gap between it and the window's edge:
    /// left, top, right, bottom. It's where the sidebar will be, not where a slide has it
    /// now, so moving the pointer while it slides in doesn't hide it.
    fn sidebar_rest(&self) -> (f32, f32, f32, f32) {
        let window = self.reveal.window;
        let (width, height) = (f32::from(window.width), f32::from(window.height));
        let side = self.float_margin() + self.sidebar_width();
        let bar = self.float_margin() + self.sidebar_bar_height();
        match self.settings.interface.sidebar_edge {
            SidebarEdge::Left => (0., 0., side, height),
            SidebarEdge::Right => (width - side, 0., width, height),
            SidebarEdge::Top => (0., 0., width, bar),
            SidebarEdge::Bottom => (0., height - bar, width, height),
        }
    }

    pub(super) fn pointer_on_sidebar(&self, at: Point<Pixels>) -> bool {
        let (left, top, right, bottom) = self.sidebar_rest();
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        x >= left - SLACK && x <= right + SLACK && y >= top - SLACK && y <= bottom + SLACK
    }

    /// The pointer moved: near the edge, a hover sidebar glows and then floats in; once
    /// the pointer leaves it, it hides.
    pub(super) fn track_pointer(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.reveal.pointer = at;
        self.track_strip_pointer(at, cx);
        let interface = &self.settings.interface;
        if interface.sidebar_behavior == SidebarBehavior::Always {
            return;
        }
        if self.reveal.sidebar {
            if !self.pointer_on_sidebar(at) && !self.sidebar_held() {
                self.set_floating(false, cx);
            }
            return;
        }
        if interface.sidebar_behavior != SidebarBehavior::Hover {
            return;
        }
        // A floating tab strip under the pointer keeps it: one floats at a time.
        if self.reveal.strip && self.pointer_on_strip(at) {
            return;
        }
        let reach = interface.reveal_distance.max(1.);
        let distance = self.edge_distance(at);
        let glow = glow_at(distance, reach, interface.glow_distance);
        // Going for a pane's header, the glow dissipates as it does under the sidebar.
        let on_header = self.pointer_near_header(interface.sidebar_edge, at);
        if on_header != self.reveal.glow_yields {
            self.reveal.glow_yields = on_header;
            self.reveal.glow = 0.;
            if on_header {
                self.reveal.edge_glow.dissipate();
            } else {
                self.reveal.edge_glow.restore();
            }
            cx.notify();
        }
        if on_header {
            return;
        }
        if distance <= reach {
            self.set_floating(true, cx);
            return;
        }
        let along = self.edge_along(at);
        let followed = glow > 0. && (along - self.reveal.glow_along).abs() >= GLOW_STEP;
        if glow != self.reveal.glow || followed {
            self.reveal.glow = glow;
            self.reveal.glow_along = along;
            self.reveal.edge_glow.aim(along, glow);
            cx.notify();
        }
    }

    /// `client.toolbar.reveal`: float the sidebar in for a moment, or hide it again.
    pub fn reveal_sidebar(&mut self, cx: &mut Context<Self>) {
        if !self.sidebar_floats() {
            return;
        }
        if self.reveal.sidebar {
            self.set_floating(false, cx);
            return;
        }
        self.reveal_sidebar_for(REVEAL_FOR, cx);
    }

    /// Float the sidebar in or out, sliding from or to its edge unless motion is off.
    pub(super) fn set_floating(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.reveal.sidebar == shown {
            return;
        }
        // One floats at a time: the tab strip goes as the sidebar comes, and the panes' top
        // stops glowing until the sidebar goes.
        if shown {
            self.set_strip(false, cx);
            self.reveal.strip_glow = 0.;
            self.reveal.strip_edge_glow.dissipate();
        } else {
            self.reveal.strip_edge_glow.restore();
        }
        self.reveal.sidebar = shown;
        // The glow dissipates slowly under the sidebar, and comes back faint after it.
        self.reveal.glow = 0.;
        if shown {
            self.reveal.edge_glow.dissipate();
        } else {
            self.reveal.until = None;
            self.reveal.edge_glow.restore();
        }
        self.reveal.slide = self.next_slide(shown, cx);
        if let Some(slide) = self.reveal.slide {
            // Once it's in place or out of sight, draw it settled, or not at all.
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(slide.duration + Duration::from_millis(20))
                    .await;
                let _ = this.update(cx, |ws, cx| {
                    if ws.reveal.slide.is_some_and(|s| s.key == slide.key) {
                        ws.reveal.slide = None;
                        cx.notify();
                    }
                    // A pointer that left while it slid in, and stayed away, hides it now.
                    let pointer = ws.reveal.pointer;
                    if slide.showing
                        && ws.reveal.sidebar
                        && !ws.pointer_on_sidebar(pointer)
                        && !ws.sidebar_held()
                    {
                        ws.set_floating(false, cx);
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// A slide in or out with the Animation setting's timing, or none when motion is off.
    pub(super) fn next_slide(&mut self, showing: bool, cx: &Context<Self>) -> Option<Slide> {
        let duration = (!cx.reduce_motion())
            .then(|| self.settings.interface.animation.duration())
            .flatten()?;
        self.reveal.slides += 1;
        Some(Slide {
            showing,
            started: Instant::now(),
            duration,
            key: self.reveal.slides,
        })
    }

    /// The floating sidebar is still sliding out, so it's drawn until it's gone.
    pub(super) fn sidebar_sliding_out(&self) -> bool {
        self.reveal
            .slide
            .is_some_and(|slide| !slide.showing && slide.running())
    }

    fn reveal_sidebar_for(&mut self, time: Duration, cx: &mut Context<Self>) {
        self.set_floating(true, cx);
        self.reveal.until = Some(Instant::now() + time);
        self.reveal._sidebar_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(time).await;
            let _ = this.update(cx, |ws, cx| {
                ws.reveal.until = None;
                // Still showing while the pointer is on it or something in it is in use.
                let pointer = ws.reveal.pointer;
                if !ws.pointer_on_sidebar(pointer) && !ws.sidebar_held() {
                    ws.set_floating(false, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Show the sidebar for something in it, such as its filter: turned on when it's always
    /// shown, floated in otherwise.
    pub(super) fn show_sidebar(&mut self, cx: &mut Context<Self>) {
        if self.sidebar_floats() {
            if !self.reveal.sidebar {
                self.reveal_sidebar_for(REVEAL_FOR, cx);
            }
        } else if !self.settings.interface.sidebar {
            self.settings.interface.sidebar = true;
            self.save_settings();
        }
    }

    /// `client.sidebar.toggle`: show or hide the sidebar; one that floats floats in or out.
    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        if self.sidebar_floats() {
            self.reveal_sidebar(cx);
            return;
        }
        self.settings.interface.sidebar = !self.settings.interface.sidebar;
        self.save_settings();
        cx.notify();
    }

    /// The sidebar's height along the top or bottom: a row of tabs with room around it.
    pub(super) fn sidebar_bar_height(&self) -> f32 {
        let (_, _, tab_height) = self.settings.interface.sidebar_text_size.metrics();
        tab_height + 16.
    }

    /// The space between a floating sidebar and the window's edges: a pixel less than leaves
    /// it right over the panes' borders, or their headers where the panes nearly reach the
    /// window's edge. Those would show through the soft pixels around its corners.
    fn float_margin(&self) -> f32 {
        match self.settings.interface.pane_style {
            PaneStyle::Comfortable => self.pane_gap() - 1.,
            PaneStyle::Compact => self.pane_gap() + super::HEADER_INSET - 1.,
        }
    }

    /// The floating sidebar's radius, for its corners to share a center with those of the
    /// panes under it, whichever of them is nearer the window's edge.
    fn float_radius(&self, theme: &Theme) -> Pixels {
        if theme.radius() == px(0.) {
            return px(0.);
        }
        let inside = px(self.float_margin() - self.pane_gap());
        (theme.radius() - inside).max(theme.radius_small())
    }

    /// The sidebar floating over the panes, inset from its edge, as a panel. It slides in
    /// from the edge fading in, and back out fading away; the blur behind it fades too.
    pub(super) fn render_floating_sidebar(
        &self,
        content: AnyElement,
        width: f32,
        bar_height: f32,
        window: &Window,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let margin = px(self.float_margin());
        let edge = self.settings.interface.sidebar_edge;
        let radius = self.float_radius(theme);
        let panel = div()
            .id("sidebar-float")
            .occlude()
            .size_full()
            .flex()
            .when(!edge.horizontal(), |d| d.flex_col())
            .overflow_hidden()
            .rounded(radius)
            .bg(self.sidebar_surface(theme))
            .border_1()
            .border_color(if theme.popup_borders {
                theme.border
            } else {
                theme.overlay(0.14)
            })
            .child(self.track_bounds("sidebar-float".into(), cx))
            .child(content);
        let blur = backdrop_blur(
            self.settings.interface.sidebar_opacity(),
            Corners::all(radius),
        );
        // Always shadowed, whatever popups do: it's what shows the sidebar floats.
        let shade = gpui::black().opacity(if theme.dark { 0.8 } else { 0.35 });
        let shadow = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                window.paint_quad(gpui_wgpu::outer_shadow(
                    bounds,
                    radius,
                    px(SHADOW_DROP),
                    px(SHADOW_REACH),
                    shade,
                ));
            },
        )
        .absolute()
        .inset_0();
        let panel = div()
            .absolute()
            .map(|d| match edge {
                SidebarEdge::Left => d.top(margin).bottom(margin).left(margin).w(px(width)),
                SidebarEdge::Right => d.top(margin).bottom(margin).right(margin).w(px(width)),
                SidebarEdge::Top => d.left(margin).right(margin).top(margin).h(px(bar_height)),
                SidebarEdge::Bottom => d
                    .left(margin)
                    .right(margin)
                    .bottom(margin)
                    .h(px(bar_height)),
            })
            .children(blur)
            .child(shadow)
            .child(panel)
            .children(self.render_floating_edge(edge, radius, window, theme, cx));
        let Some(slide) = self.reveal.slide.filter(Slide::running) else {
            return panel.into_any_element();
        };
        // Fully out, it sits just past the window's edge, shadow and all.
        let size = if edge.horizontal() { bar_height } else { width };
        let out = size + self.float_margin() * 2.;
        let style = self.settings.interface.animation;
        panel
            .with_animation(
                ("sidebar-float-slide", slide.key as usize),
                gpui::Animation::new(slide.duration).with_easing(motion::easing(style)),
                move |el, t| {
                    let shown = if slide.showing { t } else { 1. - t };
                    let inset = margin - px(out * (1. - shown));
                    let el = el.opacity(shown);
                    match edge {
                        SidebarEdge::Left => el.left(inset),
                        SidebarEdge::Right => el.right(inset),
                        SidebarEdge::Top => el.top(inset),
                        SidebarEdge::Bottom => el.bottom(inset),
                    }
                },
            )
            .into_any_element()
    }

    /// The glow on a hover sidebar's edge, moved on to this frame; while it's still moving,
    /// another frame is asked for.
    pub(super) fn render_sidebar_glow(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.settings.interface.sidebar_behavior != SidebarBehavior::Hover {
            return None;
        }
        let instant = cx.reduce_motion() || self.settings.interface.animation.duration().is_none();
        if self
            .reveal
            .edge_glow
            .advance(std::time::Instant::now(), instant)
        {
            window.request_animation_frame();
        }
        if self.reveal.edge_glow.gone() {
            return None;
        }
        let edge = self.settings.interface.sidebar_edge;
        let bend = self.settings.interface.bend_under_glow;
        Some(self.reveal.edge_glow.render(edge, bend, theme))
    }

    /// `client.tab_style.toggle`: the sidebar moves from a side to the top or bottom, or
    /// back.
    pub fn toggle_sidebar_edge(&mut self, cx: &mut Context<Self>) {
        self.settings.interface.toggle_sidebar_edge();
        self.save_settings();
        cx.notify();
    }
}

/// Behind something floating over the panes with a surface of `opacity`, below 1 the panes
/// show blurred, as the compositor blurs what's behind a translucent window. Placed before
/// that surface, it asks the renderer to blur what's under it first; `corners` round it as
/// the surface is, with one radius for the top and one for the bottom.
pub(super) fn backdrop_blur(opacity: f32, corners: Corners<Pixels>) -> Option<AnyElement> {
    (opacity < 1.).then(|| {
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                window.paint_quad(quad(
                    bounds,
                    corners,
                    gpui::black(),
                    Edges::default(),
                    gpui_wgpu::backdrop_blur_marker(),
                    BorderStyle::Solid,
                ));
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    })
}

/// The edge's glow with the pointer `distance` from it: none from `start` out, growing to
/// full at the reveal distance `reach`, in steps of 5% so small moves don't redraw.
pub(super) fn glow_at(distance: f32, reach: f32, start: f32) -> f32 {
    let outer = start.max(reach + GLOW_ROOM);
    let glow = ((outer - distance) / (outer - reach)).clamp(0., 1.);
    (glow * 20.).round() / 20.
}

#[cfg(test)]
mod tests {
    use super::glow_at;

    #[test]
    fn the_glow_brightens_toward_the_reveal_distance() {
        assert_eq!(glow_at(200., 24., 96.), 0.);
        assert_eq!(glow_at(96., 24., 96.), 0.);
        assert_eq!(glow_at(60., 24., 96.), 0.5);
        assert_eq!(glow_at(24., 24., 96.), 1.);
        assert!(glow_at(50., 24., 96.) > glow_at(70., 24., 96.));
        // A farther start brings the glow on sooner.
        assert!(glow_at(150., 24., 300.) > 0.);
        // One inside the reveal distance still leaves room to brighten.
        assert_eq!(glow_at(30., 24., 10.), 0.25);
    }
}
