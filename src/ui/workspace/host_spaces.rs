//! Interface › Separate hosts into spaces: the sidebar shows the active host alone, as
//! Zen's workspaces do. A row of the hosts' icons, each marked with its most urgent program
//! status, switches between them, and so does a sideways swipe on the sidebar.
use super::{SIDEBAR_HOVER, SIDEBAR_SELECTED, Workspace, gestures::Swipe, motion, tab_icons};
use crate::{
    rex::{
        activity::ProgramState,
        host::{Connection, HostModel},
    },
    ui::theme::Theme,
};
use gpui::{
    AnimationExt as _, AnyElement, Context, Div, Role, ScrollDelta, ScrollEvent, SharedString, div,
    prelude::*, px,
};
use std::time::Instant;

/// How far a space slides as it comes in.
const SLIDE_DISTANCE: f32 = 48.;
/// The most room the switcher takes in a sidebar along the top or bottom.
const BAR_WIDTH: f32 = 240.;
const BUTTON_SIZE: f32 = 26.;
const ICON_SIZE: f32 = 18.;

/// The space that last came in, and from which side.
#[derive(Clone, Copy)]
pub(super) struct SpaceSlide {
    forward: bool,
    started: Instant,
    key: usize,
}

/// The space `forward` or back from `active` among `spaces`, wrapping around at the ends.
fn neighbor(spaces: &[usize], active: usize, forward: bool) -> Option<usize> {
    if spaces.len() < 2 {
        return None;
    }
    let at = spaces.iter().position(|space| *space == active)?;
    let step = if forward { 1 } else { spaces.len() - 1 };
    Some(spaces[(at + step) % spaces.len()])
}

impl Workspace {
    pub(super) fn host_spaces(&self) -> bool {
        self.settings.interface.host_spaces
    }

    /// The host has a place in the sidebar: the host filter shows it, or it's the active one,
    /// whose space is on screen whatever the filter says.
    pub(super) fn host_in_sidebar(&self, index: usize, connection: &Connection) -> bool {
        self.show_sidebar_host(&self.hosts[index].config.id, connection)
            || (self.host_spaces() && index == self.active)
    }

    fn spaces(&self) -> Vec<usize> {
        (0..self.hosts.len())
            .filter(|&index| {
                let connection = self.hosts[index].handle.snapshot().connection;
                self.host_in_sidebar(index, &connection)
            })
            .collect()
    }

    /// The active host changed from `previous`: its space comes in from the side it's on.
    pub(super) fn enter_space(&mut self, previous: usize) {
        if !self.host_spaces() {
            return;
        }
        self.space_slide = Some(SpaceSlide {
            forward: self.active > previous,
            started: Instant::now(),
            key: self.space_slide.map_or(0, |slide| slide.key + 1),
        });
        self.sessions_scroll.set_offset(Default::default());
        if let Some(at) = self.spaces().iter().position(|space| *space == self.active) {
            self.spaces_scroll.scroll_to_item(at);
        }
    }

    fn step_space(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(next) = neighbor(&self.spaces(), self.active, forward) else {
            return;
        };
        self.switch_host(next, cx);
        // Wrapping around still moves the way the fingers did.
        if let Some(slide) = &mut self.space_slide {
            slide.forward = forward;
        }
    }

    /// A scroll on the sidebar: a touchpad swipe sideways goes to the next or previous space.
    /// With Alt held, or without other spaces, it's left to the window's own swipe.
    pub(super) fn on_space_swipe(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if !self.host_spaces()
            || !self.settings.interface.trackpad_gestures
            || event.modifiers.alt
            || self.spaces().len() < 2
        {
            return;
        }
        let ScrollDelta::Pixels(delta) = event.delta else {
            return;
        };
        cx.stop_propagation();
        let now = Instant::now();
        // Along the top or bottom the same swipe scrolls the list, so only one that starts at
        // the list's end switches. The list has already moved by `delta` here.
        if self.sidebar_horizontal() && delta.x != px(0.) {
            let offset = self.sessions_scroll.offset().x;
            let room = if delta.x < px(0.) {
                offset > -self.sessions_scroll.max_offset().x
            } else {
                offset < px(0.)
            };
            if room {
                self.swipe.ignore(now);
                return;
            }
        }
        if let Some(swipe) = self.swipe.feed(f32::from(delta.x), f32::from(delta.y), now) {
            self.step_space(swipe == Swipe::Left, cx);
        }
    }

    /// The most urgent status among all of a host's programs.
    fn host_mark(&self, host: usize, model: &HostModel) -> Option<(ProgramState, &'static str)> {
        model
            .blocks
            .iter()
            .filter_map(|(id, block)| self.mark_for(host, id, Some(block)))
            .max_by_key(|(state, _)| *state)
    }

    /// The word for each host's most urgent status, for tests.
    pub fn host_marks(&self) -> Vec<Option<&'static str>> {
        (0..self.hosts.len())
            .map(|index| {
                let model = self.hosts[index].handle.snapshot();
                self.host_mark(index, &model).map(|(_, badge)| badge)
            })
            .collect()
    }

    /// The hosts' icons in a row, the active one in color; none without another to go to.
    pub(super) fn render_space_switcher(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.host_spaces() {
            return None;
        }
        let spaces = self.spaces();
        if spaces.len() < 2 {
            return None;
        }
        let buttons: Vec<_> = spaces
            .into_iter()
            .map(|index| self.space_button(index, theme, cx))
            .collect();
        let horizontal = self.sidebar_horizontal();
        Some(
            div()
                .id("space-switcher")
                .role(Role::TabList)
                .aria_label("Hosts")
                .flex()
                .items_center()
                .gap(px(4.))
                // Room for a waiting mark's hop.
                .py(px(4.))
                .map(|d| {
                    if horizontal {
                        d.flex_none().max_w(px(BAR_WIDTH))
                    } else {
                        d.flex_1().min_w_0()
                    }
                })
                .overflow_x_scroll()
                .track_scroll(&self.spaces_scroll)
                .children(buttons)
                .into_any_element(),
        )
    }

    fn space_button(
        &self,
        index: usize,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let config = &self.hosts[index].config;
        let model = self.hosts[index].handle.snapshot();
        let active = index == self.active;
        let online = model.connection == Connection::Connected;
        let mark = self.host_mark(index, &model);
        let label = match mark {
            _ if !online => format!("{}: Offline", config.label),
            Some((_, badge)) => format!("{}: {badge}", config.label),
            None => config.label.clone(),
        };
        // Hosts without an image show their initial, which tells them apart.
        let face = match self.host_image(&config.id, active) {
            Some(image) => image.grayscale(!active).into_any_element(),
            None => div()
                .text_size(px(13.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .child(
                    config
                        .label
                        .chars()
                        .take(1)
                        .collect::<String>()
                        .to_uppercase(),
                )
                .into_any_element(),
        };
        let face = div()
            .flex()
            .size_full()
            .items_center()
            .justify_center()
            .opacity(match (active, online) {
                (true, _) => 1.,
                (false, true) => 0.6,
                (false, false) => 0.3,
            })
            .child(face);
        let fill = theme.overlay(SIDEBAR_SELECTED);
        let ring = if active {
            theme.sidebar.blend(fill)
        } else {
            theme.sidebar
        };
        let marked = tab_icons::mark_icon(
            div().relative().flex_none().size(px(ICON_SIZE)).child(face),
            ICON_SIZE,
            mark.map(|(state, _)| state),
            ring,
            &self.status_motion(cx),
            theme,
        );
        div()
            .id(SharedString::from(format!("space-{}", config.id)))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(BUTTON_SIZE))
            .rounded(theme.radius_small())
            .cursor_pointer()
            .when(active, |d| d.bg(fill))
            .when(!active, |d| d.hover(|d| d.bg(theme.overlay(SIDEBAR_HOVER))))
            .focusable()
            .tab_index(0)
            .border_1()
            .border_color(theme.text.opacity(0.))
            .focus_visible(|d| d.border_color(theme.primary))
            .role(Role::Tab)
            .aria_label(label.clone())
            .aria_selected(active)
            .tooltip(crate::ui::components::tooltip(label, None))
            .child(marked)
            .child(self.track_bounds(format!("space:{}", config.id), cx))
            .on_click(cx.listener(move |ws, _, _, cx| ws.switch_host(index, cx)))
    }

    /// `tree`, sliding in while its space is new.
    pub(super) fn slide_space(&self, tree: Div, cx: &Context<Self>) -> AnyElement {
        let style = self.settings.interface.animation;
        let slide = self.space_slide.filter(|_| self.host_spaces());
        let (Some(slide), Some(duration)) = (slide, style.duration()) else {
            return tree.into_any_element();
        };
        if cx.reduce_motion() || slide.started.elapsed() >= duration {
            return tree.into_any_element();
        }
        let from = if slide.forward {
            SLIDE_DISTANCE
        } else {
            -SLIDE_DISTANCE
        };
        div()
            .overflow_hidden()
            .child(tree.relative().with_animation(
                ("space-slide", slide.key),
                gpui::Animation::new(duration).with_easing(motion::easing(style)),
                move |el, t| el.left(px(from * (1. - t))).opacity(t),
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::neighbor;

    #[test]
    fn spaces_wrap_around_and_skip_hidden_hosts() {
        let spaces = [0, 2, 3];
        assert_eq!(neighbor(&spaces, 0, true), Some(2));
        assert_eq!(neighbor(&spaces, 3, true), Some(0));
        assert_eq!(neighbor(&spaces, 0, false), Some(3));
        assert_eq!(neighbor(&[1], 1, true), None);
    }
}
