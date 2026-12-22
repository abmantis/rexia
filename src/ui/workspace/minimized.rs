//! Minimized floating windows, as chips in a corner of the panes: each has its program's
//! icon, title and status, centered until the pointer is over it, when they move aside for
//! the buttons to maximize, dock or close it. A click restores the window; dragging a chip
//! moves them all to another corner.
use super::{Drag, Workspace, activity_mark, close_guard::CloseTarget, header_reveal, motion};
use crate::{
    rex::{host::HostModel, view},
    ui::{
        components::{SMALL_ICON_BUTTON_WIDTH, small_icon_button},
        theme::Theme,
        titles,
    },
};
use gpui::{
    AnyElement, Context, IntoElement, MouseButton, MouseDownEvent, SharedString, Window, div,
    prelude::*, px,
};
use serde_json::json;
use std::time::{Duration, Instant};

const CHIP_HEIGHT: f32 = 34.;
const CHIP_LEFT: f32 = 8.;
const CHIP_RIGHT: f32 = 6.;
const CHIP_GAP: f32 = 8.;
const BUTTON_GAP: f32 = 2.;
/// How far right of its place beside the buttons a chip's title sits to be centered.
const CENTERING: f32 =
    (CHIP_GAP + 3. * SMALL_ICON_BUTTON_WIDTH + 2. * BUTTON_GAP + CHIP_RIGHT - CHIP_LEFT) / 2.;
const TITLE_MAX_WIDTH: f32 = 200.;
/// Between the chips and the panes' edges.
const MARGIN: f32 = 12.;

/// A chip's buttons coming up under the pointer, or going.
#[derive(Clone, Copy, Debug)]
pub(super) struct ChipHover {
    over: bool,
    /// How far up they were when the pointer came or went.
    from: f32,
    started: Instant,
}

impl ChipHover {
    /// How far up the buttons are, from 0 to 1, and whether they're still moving.
    fn shown(self, duration: Duration, curve: fn(f32) -> f32, now: Instant) -> (f32, bool) {
        let target = f32::from(u8::from(self.over));
        let elapsed = now.saturating_duration_since(self.started);
        if elapsed >= duration {
            return (target, false);
        }
        let t = curve(elapsed.as_secs_f32() / duration.as_secs_f32());
        (self.from + (target - self.from) * t, true)
    }
}

type LayerAction = fn(&mut Workspace, &str, &mut Context<Workspace>);

impl Workspace {
    pub(super) fn render_minimized(
        &mut self,
        tab: &view::Window,
        model: &HostModel,
        window: &Window,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let layers = tab.minimized_layers();
        // A chip that goes from under the pointer never hears it leave.
        self.chip_hovers.retain(|id, _| {
            layers
                .iter()
                .any(|layer| layer.layer_id.as_ref() == Some(id))
        });
        let chips: Vec<_> = layers
            .into_iter()
            .filter_map(|layer| self.minimized_chip(layer, model, window, theme, cx))
            .collect();
        if chips.is_empty() {
            return None;
        }
        let corner = self.settings.interface.minimized_corner;
        let header = if self.headers_docked() && self.focused.is_some() {
            header_reveal::HEADER_HEIGHT + 6.
        } else {
            0.
        };
        let chips = div()
            .absolute()
            .when(corner.top(), |d| d.top(px(MARGIN + header)))
            .when(!corner.top(), |d| d.bottom(px(MARGIN)))
            .when(corner.right(), |d| d.right(px(MARGIN)))
            .when(!corner.right(), |d| d.left(px(MARGIN)))
            .flex()
            .gap(px(6.))
            .children(chips);
        Some(chips.into_any_element())
    }

    fn minimized_chip(
        &self,
        layer: &view::Layer,
        model: &HostModel,
        window: &Window,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let layer_id = layer.layer_id.clone()?;
        let block = layer.blocks.first()?;
        let block_id = block.block_id.clone()?;
        let state = model.blocks.get(&block_id);
        let title = titles::pane_title(block, state);
        // The chip stands for the whole window, so any of its programs can call for attention.
        let status = layer
            .blocks
            .iter()
            .filter_map(|block| block.block_id.as_deref())
            .find_map(|id| self.mark_for(self.active, id, model.blocks.get(id)));
        let colors = self
            .panes
            .get(&block_id)
            .and_then(|pane| pane.read(cx).default_colors());

        let hover = self.chip_hovers.get(&layer_id).copied();
        let (shown, moving) = self.chip_shown(hover, cx);
        if moving {
            window.request_animation_frame();
        }

        let button = |name: &str, icon, tip: &'static str, act: LayerAction| {
            let layer = layer_id.clone();
            small_icon_button(
                SharedString::from(format!("{name}-{layer_id}")),
                icon,
                theme.text,
                theme,
                cx.listener(move |ws, _, _, cx| act(ws, &layer, cx)),
            )
            .rounded(theme.radius())
            .tooltip(crate::ui::components::tooltip(tip, None))
        };
        // They keep their space while hidden, so the chip doesn't grow under the pointer, and
        // take clicks as soon as it's over the chip.
        let buttons = div()
            .relative()
            .flex()
            .flex_none()
            .gap(px(BUTTON_GAP))
            // The title is mostly out of the way by the time they show.
            .opacity((shown * 2. - 1.).max(0.))
            .when(shown == 0. && !hover.is_some_and(|h| h.over), |d| {
                d.invisible()
            })
            .child(self.track_bounds(format!("minimized-buttons:{layer_id}"), cx))
            .child(button(
                "maximize",
                "arrows-maximize",
                "Maximize",
                Self::maximize_layer,
            ))
            .child(button(
                "dock",
                "picture-in-picture-off",
                "Dock",
                Self::dock_layer,
            ))
            .child(button("close", "x", "Close", |ws, layer, cx| {
                ws.request_close(CloseTarget::Layer(layer.to_owned()), cx)
            }));

        let contents =
            div()
                .relative()
                .left(px(CENTERING * (1. - shown)))
                .flex()
                .items_center()
                .gap(px(CHIP_GAP))
                .child(crate::ui::program_icons::render_icon(
                    titles::program_icon(state),
                    18.,
                    theme.text,
                    theme,
                    colors,
                ))
                .child(
                    div()
                        .max_w(px(TITLE_MAX_WIDTH))
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(title),
                )
                .children(status.map(|(state, badge)| {
                    activity_mark(state, badge, &self.status_motion(cx), theme)
                }));

        let hovered = layer_id.clone();
        let chip = div()
            .id(SharedString::from(format!("restore-{layer_id}")))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(CHIP_GAP))
            .h(px(CHIP_HEIGHT))
            .pl(px(CHIP_LEFT))
            .pr(px(CHIP_RIGHT))
            .rounded(theme.radius())
            .bg(theme.surface_high)
            .border(theme.border_width)
            .border_color(theme.border)
            .cursor_pointer()
            .text_size(px(12.))
            .text_color(theme.text)
            .child(self.track_bounds(format!("minimized:{layer_id}"), cx))
            .child(contents)
            .child(buttons)
            .on_hover(cx.listener(move |ws, over: &bool, _, cx| {
                let before = ws.chip_hovers.get(&hovered).copied();
                let (from, _) = ws.chip_shown(before, cx);
                let hover = ChipHover {
                    over: *over,
                    from,
                    started: Instant::now(),
                };
                ws.chip_hovers.insert(hovered.clone(), hover);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|ws, event: &MouseDownEvent, _, _| {
                    ws.drag = Some(Drag::Minimized {
                        start: event.position,
                        moved: false,
                    });
                }),
            )
            .on_click(cx.listener(move |ws, _, _, _| {
                if !matches!(ws.drag, Some(Drag::Minimized { moved: true, .. })) {
                    ws.restore_layer(layer_id.clone());
                }
            }));
        Some(chip.into_any_element())
    }

    fn chip_shown(&self, hover: Option<ChipHover>, cx: &Context<Self>) -> (f32, bool) {
        let style = self.settings.interface.animation;
        let duration = style.duration().filter(|_| !cx.reduce_motion());
        hover.map_or((0., false), |hover| {
            hover.shown(
                duration.unwrap_or_default(),
                motion::easing(style),
                Instant::now(),
            )
        })
    }

    /// The panes of `layer`, in the tab on screen.
    pub(super) fn layer_blocks(&self, layer: &str) -> Vec<String> {
        let model = self.model();
        model
            .view()
            .and_then(view::View::active_window)
            .and_then(|window| {
                let layer = window
                    .layers
                    .iter()
                    .find(|each| each.layer_id.as_deref() == Some(layer))?;
                let blocks = layer.blocks.iter();
                Some(blocks.filter_map(|b| b.block_id.clone()).collect())
            })
            .unwrap_or_default()
    }

    /// Restore a minimized window with its first pane filling the tab.
    fn maximize_layer(&mut self, layer: &str, _: &mut Context<Self>) {
        let Some(block) = self.layer_blocks(layer).into_iter().next() else {
            return;
        };
        self.restore_layer(layer.to_owned());
        self.toggle_zoom(block);
    }

    /// Dock every pane of a floating window, each beside the one before.
    fn dock_layer(&mut self, layer: &str, _: &mut Context<Self>) {
        let model = self.model();
        let window = model.view().and_then(view::View::active_window);
        let anchor = window.and_then(|window| window.first_tiled().map(str::to_owned));
        let Some(mut anchor) = anchor else {
            self.notice = Some("There's no tiled pane to dock beside".into());
            return;
        };
        for block in self.layer_blocks(layer) {
            self.call(
                "session.move_block",
                json!({
                    "session_id": model.selected, "block_id": block, "anchor_block_id": anchor,
                }),
            );
            anchor = block;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_a_chip_midway_turns_back_from_there() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let shown = |hover: ChipHover, now| hover.shown(Duration::from_millis(100), |t| t, now);
        let over = ChipHover {
            over: true,
            from: 0.,
            started: start,
        };
        assert_eq!(shown(over, start), (0., true));
        assert_eq!(shown(over, at(50)), (0.5, true));
        assert_eq!(shown(over, at(100)), (1., false));

        let left = ChipHover {
            over: false,
            from: 0.5,
            started: at(50),
        };
        assert_eq!(shown(left, at(50)), (0.5, true));
        assert_eq!(shown(left, at(150)), (0., false));
    }
}
