//! The tabs above the panes, when the sidebar down a side lists sessions only, as herdr
//! lays them out: the selected session's tabs across one row that scrolls sideways, all
//! one width, and New Tab. While the sidebar isn't beside the panes, the session's name
//! comes first, and opens Switch Session. The tabs are the sidebar's own tab rows, so
//! they select, close, drag and open their menus and hover cards the same way. The strip is
//! always there, or, on hover, floats down over the panes when the pointer nears their top,
//! as the sidebar does at its edge: the top glows and bends toward the pointer first, and
//! a translucent strip blurs the panes behind it.
use super::{
    SIDEBAR_HOVER, Workspace,
    edge_glow::Distortion,
    motion, overlay,
    reveal::{GLOW_STEP, Slide, backdrop_blur, glow_at},
};
use crate::{
    rex::host::HostModel,
    settings::{SidebarBehavior, SidebarEdge},
    ui::{components::small_icon_button, theme::Theme},
};
use gpui::{AnimationExt as _, AnyElement, Context, Pixels, Point, Window, div, prelude::*, px};
use std::time::Duration;

/// How far past the floating strip the pointer can stray before it hides.
const SLACK: f32 = 12.;
/// The room above and below the tabs, each.
const PADDING: f32 = 3.;

impl Workspace {
    /// The strip's height: a row of tabs with a little room around it.
    fn tab_strip_height(&self) -> f32 {
        let (_, _, tab_height) = self.settings.interface.sidebar_text_size.metrics();
        tab_height + PADDING * 2.
    }

    /// The sidebar is beside the panes, showing the selected session, so the strip
    /// needn't name it too.
    fn sidebar_names_the_session(&self) -> bool {
        !self.sidebar_floats() && self.settings.interface.sidebar
    }

    /// The tab strip floats over the panes, shown when the pointer nears their top.
    pub(super) fn tab_strip_floats(&self) -> bool {
        self.tabs_above() && self.settings.interface.tab_strip_behavior != SidebarBehavior::Always
    }

    /// How strongly the panes' top glows for a strip shown on hover, for tests.
    pub fn tab_strip_glow(&self) -> f32 {
        self.reveal.strip_glow
    }

    /// How strong the swell at the panes' top is as drawn, for tests.
    pub fn tab_strip_swell(&self) -> f32 {
        self.reveal.strip_edge_glow.swell()
    }

    /// Whether the floating tab strip is showing, for tests.
    pub fn tab_strip_revealed(&self) -> bool {
        self.reveal.strip
    }

    /// The floating strip is drawn: showing, or still sliding away.
    pub(super) fn tab_strip_drawn(&self) -> bool {
        self.reveal.strip
            || self
                .reveal
                .strip_slide
                .is_some_and(|slide| !slide.showing && slide.running())
    }

    /// The pointer is where the floating strip rests, or near it.
    pub(super) fn pointer_on_strip(&self, at: Point<Pixels>) -> bool {
        let area = self.area;
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        let top = f32::from(area.top());
        let (left, right) = (f32::from(area.left()), f32::from(area.right()));
        x >= left && x <= right && y >= top - SLACK && y <= top + self.tab_strip_height() + SLACK
    }

    /// Something in the floating strip is in use, so it stays while the pointer is away.
    fn strip_held(&self) -> bool {
        self.moving.is_some()
            || self.context_menu.is_some()
            || self
                .reveal
                .strip_slide
                .is_some_and(|slide| slide.showing && slide.running())
    }

    /// The pointer moved: near the panes' top, a strip shown on hover floats in; once the
    /// pointer leaves it, it goes.
    pub(super) fn track_strip_pointer(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.tab_strip_floats() {
            if self.reveal.strip {
                self.reveal.strip = false;
                self.reveal.strip_slide = None;
                cx.notify();
            }
            return;
        }
        if self.reveal.strip {
            if !self.pointer_on_strip(at) && !self.strip_held() {
                self.set_strip(false, cx);
            }
            return;
        }
        let area = self.area;
        let interface = &self.settings.interface;
        let reach = interface.reveal_distance.max(1.);
        let across = at.x >= area.left() && at.x <= area.right();
        // A floating sidebar under the pointer keeps it: one floats at a time.
        if self.reveal.sidebar && self.pointer_on_sidebar(at) {
            return;
        }
        let near = f32::from(at.y - area.top());
        let on_header = self.pointer_near_header(SidebarEdge::Top, at);
        if on_header != self.reveal.strip_glow_yields {
            self.reveal.strip_glow_yields = on_header;
            self.reveal.strip_glow = 0.;
            if on_header {
                self.reveal.strip_edge_glow.dissipate();
            } else {
                self.reveal.strip_edge_glow.restore();
            }
            cx.notify();
        }
        if on_header {
            return;
        }
        if across && (0. ..=reach).contains(&near) {
            self.set_strip(true, cx);
            return;
        }
        // Nearing the top, it glows there first, gathered where the pointer is.
        let glow = if across && near >= 0. {
            glow_at(near, reach, interface.glow_distance)
        } else {
            0.
        };
        let along = f32::from(at.x - area.left());
        let followed = glow > 0. && (along - self.reveal.strip_glow_along).abs() >= GLOW_STEP;
        if glow != self.reveal.strip_glow || followed {
            self.reveal.strip_glow = glow;
            self.reveal.strip_glow_along = along;
            self.reveal.strip_edge_glow.aim(along, glow);
            cx.notify();
        }
    }

    /// The glow along the panes' top for a strip shown on hover, moved on to this frame;
    /// while it's still moving, another frame is asked for.
    pub(super) fn render_strip_glow(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.tab_strip_floats() {
            return None;
        }
        let instant = cx.reduce_motion() || self.settings.interface.animation.duration().is_none();
        if self
            .reveal
            .strip_edge_glow
            .advance(std::time::Instant::now(), instant)
        {
            window.request_animation_frame();
        }
        if self.reveal.strip_edge_glow.gone() {
            return None;
        }
        let distortion = Distortion::of(&self.settings.interface);
        Some(
            self.reveal
                .strip_edge_glow
                .render(SidebarEdge::Top, distortion, theme),
        )
    }

    /// Float the strip in or out, sliding from or to the panes' top.
    pub(super) fn set_strip(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.reveal.strip == shown {
            return;
        }
        // One floats at a time: the sidebar goes as the strip comes, and its edge's glow
        // dissipates until the strip goes.
        if shown {
            self.set_floating(false, cx);
            self.reveal.glow = 0.;
            self.reveal.edge_glow.dissipate();
        } else {
            self.reveal.edge_glow.restore();
        }
        self.reveal.strip = shown;
        // The glow dissipates slowly under the strip, and comes back faint after it.
        self.reveal.strip_glow = 0.;
        if shown {
            self.reveal.strip_edge_glow.dissipate();
        } else {
            self.reveal.strip_edge_glow.restore();
        }
        self.reveal.strip_slide = self.next_slide(shown, cx);
        if let Some(slide) = self.reveal.strip_slide {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(slide.duration + Duration::from_millis(20))
                    .await;
                let _ = this.update(cx, |ws, cx| {
                    if ws.reveal.strip_slide.is_some_and(|s| s.key == slide.key) {
                        ws.reveal.strip_slide = None;
                        cx.notify();
                    }
                    // A pointer that left while it slid in, and stayed away, hides it now.
                    let pointer = ws.reveal.pointer;
                    if slide.showing
                        && ws.reveal.strip
                        && !ws.pointer_on_strip(pointer)
                        && !ws.strip_held()
                    {
                        ws.set_strip(false, cx);
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// The strip floating over the top of the panes, sliding down into place and fading in.
    pub(super) fn render_floating_tab_strip(
        &self,
        model: &HostModel,
        window: &Window,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let surface = div()
            .id("tab-strip-float")
            .occlude()
            .w_full()
            .bg(self.sidebar_surface(theme))
            .border_b_1()
            .border_color(theme.overlay(0.14))
            .shadow_lg()
            .child(self.render_tab_strip(model, window, theme, cx));
        // Over the panes' top, in the window, drawn after the edges' glows so their bend
        // never reaches it. The blur goes first, so the strip's surface is drawn over what
        // it blurred.
        let area = self.area;
        let strip = div()
            .absolute()
            .top(area.top())
            .left(area.left())
            .w(area.size.width)
            .children(backdrop_blur(
                self.settings.interface.sidebar_opacity(),
                Default::default(),
            ))
            .child(surface);
        let Some(slide) = self.reveal.strip_slide.filter(Slide::running) else {
            return strip.into_any_element();
        };
        let height = self.tab_strip_height();
        let top = f32::from(area.top());
        let style = self.settings.interface.animation;
        strip
            .with_animation(
                ("tab-strip-slide", slide.key as usize),
                gpui::Animation::new(slide.duration).with_easing(motion::easing(style)),
                move |el, t| {
                    let shown = if slide.showing { t } else { 1. - t };
                    el.top(px(top - height * (1. - shown))).opacity(shown)
                },
            )
            .into_any_element()
    }

    pub(super) fn render_tab_strip(
        &self,
        model: &HostModel,
        window: &Window,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (session_text, _, tab_height) = self.settings.interface.sidebar_text_size.metrics();
        let label = model
            .view()
            .map(|view| view.label.clone())
            .filter(|label| !label.is_empty())
            .unwrap_or_else(|| "No session".into());
        let tabs = match (&model.selected, model.view()) {
            (Some(session), Some(view)) if !self.workspace_open() => self.tab_rows(
                self.active,
                session,
                view,
                model,
                true,
                true,
                window,
                theme,
                cx,
            ),
            _ => Vec::new(),
        };
        // Named only when the sidebar isn't there to show which session this is.
        let session = (self.workspace_open() || !self.sidebar_names_the_session()).then(|| {
            div()
                .id("tab-strip-session")
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .max_w(px(200.))
                .h(px(tab_height))
                .px(px(8.))
                .rounded(theme.radius())
                .cursor_pointer()
                .hover(|d| d.bg(theme.overlay(SIDEBAR_HOVER)))
                .text_size(px(session_text))
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(self.track_bounds("tab-strip-session".into(), cx))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(label),
                )
                .tooltip(self.tip("session.switch", None))
                .on_click(cx.listener(|ws, _, window, cx| {
                    ws.open_list(overlay::ListKind::Sessions, window, cx)
                }))
        });
        let new_tab = small_icon_button(
            "tab-strip-new-tab",
            "plus",
            theme.text_muted,
            theme,
            cx.listener(|ws, _, _, cx| ws.new_tab(cx)),
        )
        .flex_none()
        .relative()
        .child(self.track_bounds("tab-strip-new-tab".into(), cx))
        .tooltip(self.tip(
            "client.tab.new",
            self.workspace_open().then_some("Add Pane"),
        ));
        div()
            .id("tab-strip")
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h(px(self.tab_strip_height()))
            .px(px(10.))
            .child(self.track_bounds("tab-strip".into(), cx))
            .children(session)
            .child(
                div()
                    .id("tab-strip-tabs")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(2.))
                    .overflow_x_scroll()
                    .children(tabs)
                    .child(new_tab),
            )
            .into_any_element()
    }
}
