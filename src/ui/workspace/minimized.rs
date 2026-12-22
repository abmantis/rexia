//! Minimized floating windows, as chips in a corner of the panes: each has its program's
//! icon, title and status, and on hover the buttons to maximize, dock or close it. A click
//! restores the window; dragging a chip moves them all to another corner.
use super::{Drag, Workspace, activity_mark, close_guard::CloseTarget, header_reveal};
use crate::{
    rex::{host::HostModel, view},
    ui::{components::small_icon_button, theme::Theme, titles},
};
use gpui::{
    AnyElement, Context, IntoElement, MouseButton, MouseDownEvent, SharedString, div, prelude::*,
    px,
};
use serde_json::json;

const CHIP_HEIGHT: f32 = 34.;
const TITLE_MAX_WIDTH: f32 = 200.;
/// Between the chips and the panes' edges.
const MARGIN: f32 = 12.;

type LayerAction = fn(&mut Workspace, &str, &mut Context<Workspace>);

impl Workspace {
    pub(super) fn render_minimized(
        &self,
        window: &view::Window,
        model: &HostModel,
        theme: &Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let chips: Vec<_> = window
            .minimized_layers()
            .into_iter()
            .filter_map(|layer| self.minimized_chip(layer, model, theme, cx))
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

        let group = SharedString::from(format!("minimized-{layer_id}"));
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
        // They keep their space while hidden, so the chip doesn't grow under the pointer.
        let buttons = div()
            .relative()
            .flex()
            .flex_none()
            .gap(px(2.))
            .invisible()
            .group_hover(group.clone(), |d| d.visible())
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

        let chip =
            div()
                .id(SharedString::from(format!("restore-{layer_id}")))
                .group(group)
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .h(px(CHIP_HEIGHT))
                .pl(px(8.))
                .pr(px(6.))
                .rounded(theme.radius())
                .bg(theme.surface_high)
                .border(theme.border_width)
                .border_color(theme.border)
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(theme.text)
                .child(self.track_bounds(format!("minimized:{layer_id}"), cx))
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
                }))
                .child(buttons)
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
