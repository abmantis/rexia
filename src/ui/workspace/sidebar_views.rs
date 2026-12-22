//! The sidebar's views, one after another in the order the user gives them: Workspaces,
//! Sessions and Activity. A menu in the sidebar's header shows, hides and reorders them.
use super::{
    Workspace,
    dragging::{Grab, SidebarList},
    sidebar::{checkbox, plain_menu_row, toggled},
};
use crate::{
    rex::host::HostModel,
    settings::{SidebarView, SidebarViewEntry},
    ui::{
        components::{self, SMALL_ICON_BUTTON_WIDTH},
        icons::icon,
        theme::Theme,
    },
};
use gpui::{
    AnyElement, Context, Div, MouseButton, MouseDownEvent, Pixels, Role, SharedString, Window, div,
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

/// A view's title, with its button beside it.
pub(super) fn view_title(
    view: SidebarView,
    button: Option<AnyElement>,
    horizontal: bool,
    theme: &Theme,
) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(if horizontal { 10. } else { 4. }))
        .px(px(6.))
        // As tall with a button as without.
        .min_h(px(SMALL_ICON_BUTTON_WIDTH))
        .child(
            div()
                .when(!horizontal, |d| d.flex_1())
                .child(components::title(view.title(), theme)),
        )
        .children(button)
}

impl Workspace {
    /// The views shown, in order. What the filter finds takes the place of Sessions, and
    /// comes first when that's hidden. A view on its own needs no title.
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
        let titled = views.len() > 1;
        let mut elements = Vec::new();
        for (place, view) in views.iter().enumerate() {
            let divided = place > 0;
            elements.push(match view {
                SidebarView::Workspaces => {
                    let filter = filtering.then(|| self.filter.query.trim());
                    let workspaces = self.render_workspaces_view(filter, titled, theme, cx);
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
                        .when(horizontal, |d| d.flex().items_center().gap(px(10.)))
                        .child(self.track_bounds("sessions-view".into(), cx))
                        .when(titled, |d| {
                            let title = view_title(*view, None, horizontal, theme);
                            d.child(
                                title
                                    .relative()
                                    .when(!horizontal, |d| d.mb(px(4.)))
                                    .child(self.track_bounds("sessions-title".into(), cx)),
                            )
                        })
                        .child(list);
                    divide(sessions, divided, horizontal, theme).into_any_element()
                }
                SidebarView::Activity => self.render_sidebar_activity(divided, titled, theme, cx),
            });
        }
        elements
    }

    /// The menu of views: each with a checkbox to show it, dragged to its place as the
    /// sidebar's own rows are.
    pub(super) fn render_views_menu(
        &self,
        window: &Window,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut views = self.settings.interface.sidebar_views();
        let titles: Vec<_> = views.iter().map(|entry| entry.view.title()).collect();
        let preview = self.sidebar_preview_rows(SidebarList::Views, titles.into_iter());
        if let Some(preview) = &preview {
            views.sort_by_key(|entry| {
                let title = entry.view.title();
                preview.order.iter().position(|id| id == title)
            });
            if preview.animating && !cx.reduce_motion() {
                window.request_animation_frame();
            }
        }
        let rows: Vec<_> = views
            .into_iter()
            .map(|entry| {
                let placement = preview.as_ref().map_or((px(0.), false), |preview| {
                    preview.placement(entry.view.title(), cx.reduce_motion())
                });
                self.views_menu_row(entry, placement, theme, cx)
            })
            .collect();
        self.header_menu_surface(
            "sidebar-views-menu",
            "sidebar-views",
            |ws| ws.views_menu_open = false,
            theme,
            cx,
        )
        .children(rows)
        .into_any_element()
    }

    fn views_menu_row(
        &self,
        entry: SidebarViewEntry,
        (offset, grabbed): (Pixels, bool),
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let SidebarViewEntry { view, shown } = entry;
        let title = view.title();
        let hover = self.dragging().is_none();
        plain_menu_row(SharedString::from(format!("sidebar-view-{title}")), theme)
            .top(offset)
            .role(Role::MenuItemCheckBox)
            .aria_label(title)
            .aria_toggled(toggled(shown))
            // While one is dragged, only it is lit.
            .when(hover, |d| d.hover(|d| d.bg(theme.overlay(0.08))))
            .when(grabbed, |d| {
                d.bg(theme.surface_high.blend(theme.overlay(0.16)))
                    .when(self.sidebar_drag_has_ghost(), |d| d.opacity(0.))
            })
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
            .child(checkbox(shown, theme))
            .child(self.track_bounds(format!("sidebar-views:{title}"), cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |ws, event: &MouseDownEvent, _, _| {
                    ws.press_sidebar_drag(Grab::View(view), String::new(), event.position);
                }),
            )
            .on_click(cx.listener(move |ws, _, _, cx| {
                if !ws.sidebar_drag_consumed {
                    ws.update_settings(|s| s.interface.show_view(view, !shown), cx);
                }
            }))
    }
}
