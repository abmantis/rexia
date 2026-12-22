//! Minimized floating windows, as chips in a corner of the panes: each has its program's
//! icon, then its title and status, centered until the pointer is over it, when they move
//! aside for the buttons to maximize, dock or close it. A click restores the window. A
//! dragged chip moves among the others, which make room as the sidebar's rows do, or takes
//! them all to another corner.
use super::{
    Workspace, activity_mark,
    close_guard::CloseTarget,
    dragging::{Grab, SessionPreviewRows, SidebarList},
    header_reveal, motion,
};
use crate::{
    rex::{host::HostModel, view},
    ui::{
        components::{SMALL_ICON_BUTTON_WIDTH, small_icon_button},
        theme::Theme,
        titles,
    },
};
use gpui::{
    AnyElement, Context, Div, IntoElement, MouseButton, MouseDownEvent, SharedString, Window, div,
    prelude::*, px,
};
use serde_json::json;
use std::time::{Duration, Instant};

const CHIP_HEIGHT: f32 = 34.;
const CHIP_LEFT: f32 = 8.;
const CHIP_RIGHT: f32 = 6.;
const CHIP_GAP: f32 = 8.;
const BUTTON_GAP: f32 = 2.;
const ICON_SIZE: f32 = 18.;
/// How far right of its place beside the icon a chip's title sits to be centered.
const CENTERING: f32 =
    (3. * SMALL_ICON_BUTTON_WIDTH + 2. * BUTTON_GAP + CHIP_RIGHT - CHIP_LEFT - ICON_SIZE) / 2.;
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
        let mut layers = tab.minimized_layers();
        // A chip that goes from under the pointer never hears it leave.
        self.chip_hovers.retain(|id, _| {
            layers
                .iter()
                .any(|layer| layer.layer_id.as_ref() == Some(id))
        });
        let preview = self.sidebar_preview_rows(
            SidebarList::Minimized(tab.id().to_owned()),
            layers.iter().filter_map(|layer| layer.layer_id.as_deref()),
        );
        if let Some(preview) = &preview {
            layers.sort_by_key(|layer| {
                let id = layer.layer_id.as_ref();
                preview.order.iter().position(|each| Some(each) == id)
            });
            if preview.animating && !cx.reduce_motion() {
                window.request_animation_frame();
            }
        }
        let chips: Vec<_> = layers
            .into_iter()
            .filter_map(|layer| {
                self.minimized_chip(tab.id(), layer, preview.as_ref(), model, window, theme, cx)
            })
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

    #[allow(clippy::too_many_arguments)]
    fn minimized_chip(
        &self,
        tab: &str,
        layer: &view::Layer,
        preview: Option<&SessionPreviewRows>,
        model: &HostModel,
        window: &Window,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let id = layer.layer_id.clone()?;
        if self.chip_shown(&id, cx).1 {
            window.request_animation_frame();
        }
        let grab = Grab::Minimized(tab.to_owned(), id.clone());
        let still = cx.reduce_motion();
        let (offset, drift) = preview.map_or_else(Default::default, |preview| {
            (preview.placement(&id, still).0, preview.drift(&id, still))
        });
        let (hovered, restored) = (id.clone(), id.clone());
        let chip = self
            .chip_face(layer, model, theme, cx)?
            .id(SharedString::from(format!("restore-{id}")))
            .relative()
            .left(offset)
            .top(drift)
            // While it's dragged, the one under the pointer stands for it.
            .when(self.dragging().as_ref() == Some(&grab), |d| d.opacity(0.))
            .cursor_pointer()
            // A press here isn't for the terminal under it.
            .block_mouse_except_scroll()
            .child(self.track_bounds(format!("minimized:{id}"), cx))
            .on_hover(cx.listener(move |ws, over: &bool, _, cx| {
                let hover = ChipHover {
                    over: *over,
                    from: ws.chip_shown(&hovered, cx).0,
                    started: Instant::now(),
                };
                ws.chip_hovers.insert(hovered.clone(), hover);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |ws, event: &MouseDownEvent, _, _| {
                    if let Some(session) = ws.session_id() {
                        ws.press_sidebar_drag(grab.clone(), session, event.position);
                    }
                }),
            )
            .on_click(cx.listener(move |ws, _, _, _| {
                if !ws.sidebar_drag_consumed {
                    ws.restore_layer(restored.clone());
                }
            }));
        Some(chip.into_any_element())
    }

    /// The chip of `layer` as it's dragged, to draw under the pointer.
    pub(super) fn dragged_chip(
        &self,
        layer: &str,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let model = self.model();
        let tab = model.view()?.active_window()?;
        let layers = tab.minimized_layers();
        let layer = layers
            .into_iter()
            .find(|each| each.layer_id.as_deref() == Some(layer))?;
        self.chip_face(layer, &model, theme, cx)
    }

    /// What a chip looks like, buttons included.
    fn chip_face(
        &self,
        layer: &view::Layer,
        model: &HostModel,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Option<Div> {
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
        let mark = status
            .map(|(state, badge)| activity_mark(state, badge, &self.status_motion(cx), theme));
        let colors = self
            .panes
            .get(&block_id)
            .and_then(|pane| pane.read(cx).default_colors());
        let icon = crate::ui::program_icons::render_icon(
            titles::program_icon(state),
            ICON_SIZE,
            theme.text,
            theme,
            colors,
        );

        let (shown, _) = self.chip_shown(&layer_id, cx);
        let over = self.chip_hovers.get(&layer_id).is_some_and(|h| h.over);
        let button = |name: &str, icon, tip: &'static str, act: LayerAction| {
            let layer = layer_id.clone();
            small_icon_button(
                SharedString::from(format!("{name}-{layer_id}")),
                icon,
                theme.text,
                theme,
                cx.listener(move |ws, _, _, cx| {
                    if !ws.sidebar_drag_consumed {
                        act(ws, &layer, cx)
                    }
                }),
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
            .when(shown == 0. && !over, |d| d.invisible())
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

        let title = div()
            .max_w(px(TITLE_MAX_WIDTH))
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .child(title);
        let contents = div()
            .relative()
            .left(px(CENTERING * (1. - shown)))
            .flex()
            .items_center()
            .gap(px(CHIP_GAP))
            .child(title)
            .children(mark);
        let face = div()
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
            .font_family(theme.ui_font.clone())
            .text_size(px(12.))
            .text_color(theme.text)
            .child(icon)
            .child(contents)
            .child(buttons);
        Some(face)
    }

    /// How far up `layer`'s buttons are, and whether they're still moving.
    fn chip_shown(&self, layer: &str, cx: &Context<Self>) -> (f32, bool) {
        let style = self.settings.interface.animation;
        let duration = style.duration().filter(|_| !cx.reduce_motion());
        self.chip_hovers.get(layer).map_or((0., false), |hover| {
            hover.shown(
                duration.unwrap_or_default(),
                motion::easing(style),
                Instant::now(),
            )
        })
    }

    /// The minimized windows of `tab`, in the order their chips are shown.
    pub(super) fn minimized_order(&self, tab: &str) -> Vec<String> {
        let model = self.model();
        let Some(tab) = model.view().and_then(|view| view.window(tab)) else {
            return Vec::new();
        };
        let layers = tab.minimized_layers();
        layers
            .into_iter()
            .filter_map(|layer| layer.layer_id.clone())
            .collect()
    }

    /// Move `layer` just before another of the tab's minimized windows, or after them all.
    /// Chips follow the windows' stacking order, which the server keeps.
    pub(super) fn place_minimized(
        &self,
        session: &str,
        tab: &str,
        layer: &str,
        before: Option<String>,
    ) {
        let order = self.minimized_order(tab);
        let last = || order.iter().rev().find(|id| *id != layer).cloned();
        let (method, beside) = match before {
            Some(before) => ("session.lower_layer", Some(before)),
            None => ("session.raise_layer", last()),
        };
        if let Some(beside) = beside {
            self.call(
                method,
                json!({"session_id": session, "layer_id": layer, "relative_layer_id": beside}),
            );
        }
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
