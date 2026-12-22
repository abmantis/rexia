//! A segmented control: a few options side by side on a track, with a raised thumb behind
//! the chosen one that slides to each new choice.
use super::motion;
use crate::{
    settings::AnimationStyle,
    ui::{components::OnClick, theme::Theme},
};
use gpui::{
    App, Bounds, ClickEvent, Div, Pixels, SharedString, Stateful, Window, canvas, div, fill, point,
    prelude::*, px, size,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

const TRACK_PADDING: Pixels = px(2.);

/// The thumb's place along the track.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    left: Pixels,
    width: Pixels,
}

/// The thumb between frames: what it marks, where it was drawn, and the slide it's making.
#[derive(Default)]
struct Thumb {
    chosen: Option<usize>,
    drawn: Option<Span>,
    slide: Option<(Span, Instant)>,
}

impl Thumb {
    /// Mark `chosen`. A new choice slides from wherever the thumb is now, even mid-slide.
    fn choose(&mut self, chosen: Option<usize>, animate: bool, now: Instant) {
        if self.chosen != chosen {
            self.chosen = chosen;
            self.slide = self
                .drawn
                .take()
                .filter(|_| animate && chosen.is_some())
                .map(|from| (from, now));
        }
    }

    /// Where to draw the thumb on its way to `target`.
    fn place(
        &mut self,
        target: Span,
        duration: Duration,
        curve: fn(f32) -> f32,
        now: Instant,
    ) -> Span {
        let mut span = target;
        if let Some((from, started)) = self.slide {
            let elapsed = now.saturating_duration_since(started);
            if elapsed < duration {
                let t = curve(elapsed.as_secs_f32() / duration.as_secs_f32());
                span = Span {
                    left: from.left + (target.left - from.left) * t,
                    width: from.width + (target.width - from.width) * t,
                };
            } else {
                self.slide = None;
            }
        }
        self.drawn = Some(span);
        span
    }
}

/// One option's button. The thumb behind it, not the button, shows that it's chosen.
pub(super) fn segment(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    chosen: bool,
    theme: &Theme,
) -> Stateful<Div> {
    div()
        .id(gpui::ElementId::Name(id.into()))
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(24.))
        .px(px(10.))
        .rounded(thumb_radius(theme))
        .text_size(px(12.5))
        .cursor_pointer()
        .when(chosen, |d| d.text_color(theme.text))
        .when(!chosen, |d| {
            d.text_color(theme.text_muted)
                .hover(|d| d.bg(theme.overlay(0.06)).text_color(theme.text))
        })
        .child(label.into())
}

/// The track's radius less its padding, so the two curves share a center.
fn thumb_radius(theme: &Theme) -> Pixels {
    (theme.radius() - TRACK_PADDING).max(px(0.))
}

#[derive(IntoElement)]
pub(super) struct Segmented {
    id: SharedString,
    options: Vec<(SharedString, OnClick)>,
    chosen: Option<usize>,
    animation: AnimationStyle,
    theme: Theme,
}

impl Segmented {
    pub fn new(id: impl Into<SharedString>, animation: AnimationStyle, theme: &Theme) -> Self {
        Self {
            id: id.into(),
            options: Vec::new(),
            chosen: None,
            animation,
            theme: theme.clone(),
        }
    }

    pub fn option(
        mut self,
        label: impl Into<SharedString>,
        chosen: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        if chosen {
            self.chosen = Some(self.options.len());
        }
        self.options.push((label.into(), Box::new(on_click)));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            options,
            chosen,
            animation,
            theme,
        } = self;
        let duration = animation
            .duration()
            .filter(|_| !cx.reduce_motion())
            .unwrap_or_default();
        let thumb =
            window.use_keyed_state(SharedString::from(format!("{id}-thumb")), cx, |_, _| {
                Thumb::default()
            });
        let sliding = thumb.update(cx, |thumb, _| {
            thumb.choose(chosen, !duration.is_zero(), Instant::now());
            thumb.slide.is_some()
        });
        if sliding {
            window.request_animation_frame();
        }

        // Options take their labels' widths, so the thumb, painted under them, reads the
        // chosen one's bounds once they're laid out.
        let target: Rc<Cell<Option<Bounds<Pixels>>>> = Rc::default();
        let raised = theme.overlay(0.14);
        let radius = thumb_radius(&theme);
        let curve = motion::easing(animation);
        let paint_thumb = {
            let target = target.clone();
            move |track: Bounds<Pixels>, (), window: &mut Window, cx: &mut App| {
                let Some(target) = target.get() else {
                    return;
                };
                let span = Span {
                    left: target.left() - track.left(),
                    width: target.size.width,
                };
                let span = thumb.update(cx, |thumb, _| {
                    thumb.place(span, duration, curve, Instant::now())
                });
                let area = Bounds::new(
                    point(track.left() + span.left, target.top()),
                    size(span.width, target.size.height),
                );
                let radius = radius.min(area.size.width.min(area.size.height) / 2.);
                window.paint_quad(fill(area, raised).corner_radii(radius));
            }
        };
        let segments = options
            .into_iter()
            .enumerate()
            .map(|(index, (label, on_click))| {
                let is_chosen = chosen == Some(index);
                let target = target.clone();
                segment(format!("{id}-{index}"), label, is_chosen, &theme)
                    .when(is_chosen, |d| {
                        d.child(
                            canvas(
                                move |bounds, _, _| target.set(Some(bounds)),
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                        )
                    })
                    .on_click(on_click)
            })
            .collect::<Vec<_>>();
        div()
            .relative()
            .flex()
            .flex_none()
            .gap(px(2.))
            .p(TRACK_PADDING)
            .rounded(theme.radius())
            .bg(theme.overlay(0.06))
            .child(
                canvas(|_, _, _| {}, paint_thumb)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
            .children(segments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DURATION: Duration = Duration::from_millis(100);

    fn span(left: f32, width: f32) -> Span {
        Span {
            left: px(left),
            width: px(width),
        }
    }

    #[test]
    fn the_thumb_slides_from_where_it_is() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let linear: fn(f32) -> f32 = |t| t;
        let (first, second) = (span(0., 40.), span(40., 80.));
        let mut thumb = Thumb::default();

        // The first choice shown is just there.
        thumb.choose(Some(0), true, at(0));
        assert_eq!(thumb.place(first, DURATION, linear, at(0)), first);

        thumb.choose(Some(1), true, at(0));
        assert_eq!(thumb.place(second, DURATION, linear, at(0)), first);
        let halfway = span(20., 60.);
        assert_eq!(thumb.place(second, DURATION, linear, at(50)), halfway);

        // Going back mid-slide starts from there rather than jumping to an end.
        thumb.choose(Some(0), true, at(50));
        assert_eq!(thumb.place(first, DURATION, linear, at(50)), halfway);
        assert_eq!(thumb.place(first, DURATION, linear, at(150)), first);
        assert!(thumb.slide.is_none());

        // Without animation it moves at once.
        thumb.choose(Some(1), false, at(150));
        assert_eq!(thumb.place(second, DURATION, linear, at(150)), second);
    }

    #[test]
    fn the_thumb_appears_in_place_after_no_choice() {
        let now = Instant::now();
        let mut thumb = Thumb::default();
        thumb.choose(Some(0), true, now);
        thumb.place(span(0., 40.), DURATION, |t| t, now);
        thumb.choose(None, true, now);
        thumb.choose(Some(1), true, now);
        let target = span(40., 80.);
        assert_eq!(thumb.place(target, DURATION, |t| t, now), target);
    }
}
