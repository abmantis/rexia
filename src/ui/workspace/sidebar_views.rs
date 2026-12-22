//! The sidebar's views, one after another in the order the user gives them: Workspaces,
//! Sessions and Activity. A menu in the sidebar's header shows, hides and reorders them.
use super::{
    Workspace,
    sidebar::{checkbox, menu_row, toggled},
};
use crate::{
    rex::host::HostModel,
    settings::{SidebarView, SidebarViewEntry},
    ui::{components::small_icon_button, icons::icon, theme::Theme},
};
use gpui::{
    AnyElement, Context, Div, MouseButton, MouseMoveEvent, Role, SharedString, Window, div,
    prelude::*, px, relative,
};

fn view_icon(view: SidebarView) -> &'static str {
    match view {
        SidebarView::Workspaces => "layout-grid",
        SidebarView::Sessions => "layout-sidebar",
        SidebarView::Activity => "activity",
    }
}

/// Sets a view off from the one before it, down the sidebar or across it.
pub(super) fn divide(view: Div, divided: bool, horizontal: bool, theme: &Theme) -> Div {
    let line = theme.overlay(0.12);
    match (divided, horizontal) {
        (false, _) => view,
        (true, true) => view.pl(px(12.)).border_l_1().border_color(line),
        (true, false) => view.pt(px(10.)).border_t_1().border_color(line),
    }
}

impl Workspace {
    /// The views shown, in order. What the filter finds takes the place of Sessions, and
    /// comes first when that's hidden.
    pub(super) fn render_sidebar_views(
        &self,
        model: &HostModel,
        window: &Window,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let interface = &self.settings.interface;
        let horizontal = self.sidebar_horizontal();
        let filtering = interface.sidebar_filter && !self.filter.query.trim().is_empty();
        let mut views: Vec<SidebarView> = interface
            .sidebar_views()
            .into_iter()
            .filter(|entry| entry.shown)
            .map(|entry| entry.view)
            .collect();
        if filtering && !views.contains(&SidebarView::Sessions) {
            views.insert(0, SidebarView::Sessions);
        }
        let mut elements = Vec::new();
        for (place, view) in views.iter().enumerate() {
            let divided = place > 0;
            elements.push(match view {
                SidebarView::Workspaces => {
                    let filter = filtering.then(|| self.filter.query.trim());
                    let workspaces = self.render_workspaces_view(filter, theme, cx);
                    divide(workspaces, divided, horizontal, theme).into_any_element()
                }
                SidebarView::Sessions => {
                    let list = if filtering {
                        self.render_filter_results(theme, cx)
                    } else {
                        self.slide_space(self.sidebar_tree(model, window, theme, cx), cx)
                    };
                    // Activity under a short list starts halfway down.
                    let half = !horizontal && views.get(place + 1) == Some(&SidebarView::Activity);
                    let sessions = div()
                        .relative()
                        .flex_none()
                        .when(half, |d| d.min_h(relative(0.5)).pb(px(14.)))
                        .child(self.track_bounds("sessions-view".into(), cx))
                        .child(list);
                    divide(sessions, divided, horizontal, theme).into_any_element()
                }
                SidebarView::Activity => self.render_sidebar_activity(divided, theme, cx),
            });
        }
        elements
    }

    /// The menu of views: each with a checkbox to show it, and its place, changed by
    /// dragging it or with its arrows.
    pub(super) fn render_views_menu(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let views = self.settings.interface.sidebar_views();
        let last = views.len() - 1;
        let rows: Vec<_> = views
            .into_iter()
            .enumerate()
            .map(|(place, entry)| self.views_menu_row(place, last, entry, theme, cx))
            .collect();
        self.header_menu_surface(
            "sidebar-views-menu",
            "sidebar-views",
            |ws| {
                ws.views_menu_open = false;
                ws.view_drag = None;
            },
            theme,
            cx,
        )
        .children(rows)
        .into_any_element()
    }

    fn views_menu_row(
        &self,
        place: usize,
        last: usize,
        entry: SidebarViewEntry,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let SidebarViewEntry { view, shown } = entry;
        let title = view.title();
        let dragged = self
            .view_drag
            .is_some_and(|(dragged, moved)| moved && dragged == view);
        let arrow = |name: &'static str, label: &str, to: Option<usize>| {
            small_icon_button(
                SharedString::from(format!("{name}-{title}")),
                name,
                theme.text_muted,
                theme,
                cx.listener(move |ws, _, _, cx| {
                    if let Some(to) = to {
                        ws.update_settings(|s| s.interface.move_view(view, to), cx);
                    }
                }),
            )
            .relative()
            .role(Role::Button)
            .aria_label(format!("{label} {title}"))
            .child(self.track_bounds(format!("sidebar-views:{name}:{title}"), cx))
            // A press here isn't the start of a drag.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(to.is_none(), |d| d.invisible())
        };
        let up = arrow("chevron-up", "Move Up", place.checked_sub(1));
        let down = arrow(
            "chevron-down",
            "Move Down",
            (place < last).then_some(place + 1),
        );
        menu_row(SharedString::from(format!("sidebar-view-{title}")), theme)
            .role(Role::MenuItemCheckBox)
            .aria_label(title)
            .aria_toggled(toggled(shown))
            .when(dragged, |d| d.bg(theme.overlay(0.12)))
            .child(
                icon("grip-vertical")
                    .flex_none()
                    .size(px(13.))
                    .text_color(theme.text_muted.opacity(0.7)),
            )
            .child(
                icon(view_icon(view))
                    .flex_none()
                    .size(px(15.))
                    .text_color(theme.text_muted),
            )
            .child(div().flex_1().child(title))
            .child(div().flex().child(up).child(down))
            .child(checkbox(shown, theme))
            .child(self.track_bounds(format!("sidebar-views:{title}"), cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |ws, _, _, _| ws.view_drag = Some((view, false))),
            )
            .on_mouse_move(cx.listener(move |ws, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    ws.view_drag = None;
                } else if let Some((dragged, _)) = ws.view_drag
                    && dragged != view
                {
                    ws.view_drag = Some((dragged, true));
                    ws.update_settings(|s| s.interface.move_view(dragged, place), cx);
                }
            }))
            .on_click(cx.listener(move |ws, _, _, cx| {
                // The press that ended here moved the view instead.
                if ws.view_drag.take().is_some_and(|(_, moved)| moved) {
                    cx.notify();
                    return;
                }
                ws.update_settings(|s| s.interface.show_view(view, !shown), cx);
            }))
    }
}
