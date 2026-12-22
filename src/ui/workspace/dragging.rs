//! Dragging tabs, sessions and panes, as Rex for Mac does: a sidebar's tab or session dropped
//! between others moves there, down a side or across the top or bottom; a pane, picked up by
//! its header or with Ctrl held anywhere over it, drops beside another pane, onto a tab to
//! move there, or between tabs to become a tab of its own. Minimized windows' chips reorder
//! as the sidebar's rows do. A drag starts once the pointer moves a few pixels, shows where
//! it will land, and Escape cancels.
use super::{Drag, Workspace};
use crate::{
    rex::{
        host::{HostCommand, TRANSFER_WINDOW_REVISION, shell_layout_for},
        view,
    },
    settings::{MinimizedCorner, SidebarView},
    ui::{theme::Theme, titles},
};
use gpui::{
    AnyElement, Bounds, Context, CursorStyle, Div, Pixels, Point, canvas, deferred, div, point,
    prelude::*, px, size,
};
use serde_json::json;
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

/// How far the pointer moves before a press becomes a drag.
const THRESHOLD: f32 = 4.;
/// The space between sidebar rows when there's only one to measure from.
const ROW_GAP: Pixels = px(2.);

/// A temporary order based on the unshifted group bounds at the start of the drag.
pub(super) struct SessionPreview {
    list: SidebarList,
    /// The rows run across, along the top or bottom, rather than down.
    horizontal: bool,
    /// The space between rows, as drawn when the drag started.
    gap: Pixels,
    grabbed: String,
    grab_offset: Option<Pixels>,
    spots: Vec<(String, Bounds<Pixels>)>,
    order: Vec<String>,
    offsets: HashMap<String, Pixels>,
    /// How far off the list's line the grabbed row was dropped.
    drop_drift: Pixels,
    started: Instant,
    pending: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum SidebarList {
    Sessions(usize),
    Tabs(usize, String),
    /// The chips of a tab's minimized windows, which aren't in the sidebar but move alike.
    Minimized(String),
    /// The rows of the menu of the sidebar's views.
    Views,
}

pub(super) struct SessionPreviewRows<'a> {
    pub order: &'a [String],
    preview: &'a SessionPreview,
    remaining: f32,
    pub animating: bool,
}

impl SessionPreviewRows<'_> {
    pub fn placement(&self, id: &str, reduce_motion: bool) -> (Pixels, bool) {
        if id == self.preview.grabbed
            && let Some(offset) = self.preview.grab_offset
        {
            return (offset, true);
        }
        let remaining = if reduce_motion { 0. } else { self.remaining };
        (
            self.preview.offsets.get(id).copied().unwrap_or_default() * remaining,
            false,
        )
    }

    /// How far off the list's line `id` still is after it was dropped there.
    pub fn drift(&self, id: &str, reduce_motion: bool) -> Pixels {
        if reduce_motion || id != self.preview.grabbed {
            return Pixels::ZERO;
        }
        self.preview.drop_drift * self.remaining
    }
}

impl SessionPreview {
    /// Where each row starts along the list, with the rows in `order`.
    fn positions(&self, order: &[String]) -> HashMap<String, Pixels> {
        let mut at = Pixels::ZERO;
        order
            .iter()
            .map(|id| {
                let size = self.spots.iter().find(|(key, _)| key == id).unwrap().1.size;
                let length = if self.horizontal {
                    size.width
                } else {
                    size.height
                };
                let position = at;
                at += length + self.gap;
                (id.clone(), position)
            })
            .collect()
    }

    /// The pointer's position along the list.
    fn along(&self, at: Point<Pixels>) -> Pixels {
        if self.horizontal { at.x } else { at.y }
    }

    fn remaining(&self, style: crate::settings::AnimationStyle) -> f32 {
        style.duration().map_or(0., |duration| {
            let progress = (self.started.elapsed().as_secs_f32() / duration.as_secs_f32()).min(1.);
            1. - super::motion::easing(style)(progress)
        })
    }

    fn retarget(&mut self, order: Vec<String>, style: crate::settings::AnimationStyle) {
        if self.order == order {
            return;
        }
        let previous = self.positions(&self.order);
        let next = self.positions(&order);
        let remaining = self.remaining(style);
        self.offsets = order
            .iter()
            .map(|id| {
                let offset = if id == &self.grabbed
                    && let Some(offset) = self.grab_offset
                {
                    offset
                } else {
                    self.offsets.get(id).copied().unwrap_or_default() * remaining
                };
                (id.clone(), previous[id] + offset - next[id])
            })
            .collect();
        self.order = order;
        self.started = Instant::now();
    }

    fn settle(&mut self, style: crate::settings::AnimationStyle) {
        let remaining = self.remaining(style);
        for offset in self.offsets.values_mut() {
            *offset *= remaining;
        }
        if let Some(offset) = self.grab_offset.take() {
            self.offsets.insert(self.grabbed.clone(), offset);
        }
        self.pending = true;
        self.started = Instant::now();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Grab {
    /// A pane, by its block ID.
    Pane(String),
    /// A session in the sidebar: its host and ID.
    Session(usize, String),
    SidebarTab(usize, String, String),
    /// A minimized window's chip: its tab and layer.
    Minimized(String, String),
    /// One of the sidebar's views, in their menu.
    View(SidebarView),
}

impl Grab {
    fn sidebar(&self) -> Option<(SidebarList, &str)> {
        match self {
            Self::Session(host, id) => Some((SidebarList::Sessions(*host), id)),
            Self::SidebarTab(host, session, id) => {
                Some((SidebarList::Tabs(*host, session.clone()), id))
            }
            Self::Minimized(tab, layer) => Some((SidebarList::Minimized(tab.clone()), layer)),
            Self::View(view) => Some((SidebarList::Views, view.title())),
            Self::Pane(_) => None,
        }
    }
}

pub(super) struct Moving {
    pub grab: Grab,
    pub session: String,
    start: Point<Pixels>,
    pub at: Point<Pixels>,
    /// Past the threshold: a drag rather than a click.
    pub active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// Where a drag would land.
#[derive(Clone, Debug, PartialEq)]
pub enum Landing {
    /// The tab goes just before this one, or last.
    TabBefore(Option<String>),
    /// The tab goes before another session's tab, or at the end of its list.
    TransferTab {
        host: usize,
        session: String,
        before: Option<String>,
    },
    /// The pane moves into this tab.
    IntoTab(String),
    /// The pane becomes a new tab, just before this one, or last.
    NewTab(Option<String>),
    /// The pane goes beside this one, on this side.
    Beside { anchor: String, side: Side },
    /// The tab's pane goes in the open workspace, on this side of this pane.
    IntoWorkspace(Option<(String, Side)>),
    /// The session goes just before this one of its host's, or last.
    SessionBefore(Option<String>),
    /// The minimized window's chip goes just before this one, or last.
    ChipBefore(Option<String>),
    /// The sidebar's view goes just before this one, or last.
    ViewBefore(Option<String>),
    /// The chips of minimized windows all move to this corner.
    Corner(MinimizedCorner),
}

impl Landing {
    /// For a row moving within its own list, the row it goes before, or `None` for last.
    fn within_list(&self) -> Option<&Option<String>> {
        match self {
            Self::SessionBefore(before)
            | Self::TabBefore(before)
            | Self::ChipBefore(before)
            | Self::ViewBefore(before) => Some(before),
            _ => None,
        }
    }
}

/// A tab on screen and where it's drawn, in order.
struct TabSpot {
    id: String,
    bounds: Bounds<Pixels>,
    /// Tabs listed down the sidebar rather than across the top or bottom.
    vertical: bool,
}

/// The side of `bounds` that `at`, inside it, is nearest.
fn nearest_side(bounds: Bounds<Pixels>, at: Point<Pixels>) -> Side {
    let x = (at.x - bounds.left()) / bounds.size.width.max(px(1.));
    let y = (at.y - bounds.top()) / bounds.size.height.max(px(1.));
    let sides = [
        (1. - x, Side::Right),
        (y, Side::Top),
        (1. - y, Side::Bottom),
    ];
    let nearest =
        sides.into_iter().fold(
            (x, Side::Left),
            |best, side| {
                if side.0 < best.0 { side } else { best }
            },
        );
    nearest.1
}

/// The half of `bounds` on `side`, where a pane dropped there goes.
fn half(b: Bounds<Pixels>, side: Side) -> Bounds<Pixels> {
    match side {
        Side::Left => Bounds::new(b.origin, size(b.size.width / 2., b.size.height)),
        Side::Right => Bounds::new(
            point(b.origin.x + b.size.width / 2., b.origin.y),
            size(b.size.width / 2., b.size.height),
        ),
        Side::Top => Bounds::new(b.origin, size(b.size.width, b.size.height / 2.)),
        Side::Bottom => Bounds::new(
            point(b.origin.x, b.origin.y + b.size.height / 2.),
            size(b.size.width, b.size.height / 2.),
        ),
    }
}

impl Moving {
    /// How far off its row's line a chip is let go, for it to settle from there.
    fn drop_drift(&self) -> Pixels {
        match self.grab {
            Grab::Minimized(..) => self.at.y - self.start.y,
            _ => Pixels::ZERO,
        }
    }
}

/// Keeps the closed hand while a pane moves, whatever the pointer passes over.
pub(super) fn grabbing_cursor() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, _, window, _| window.set_window_cursor_style(CursorStyle::ClosedHand),
    )
    .absolute()
}

impl Workspace {
    /// A pane is being dragged: a tiled one to a new place, a floating one around, or a
    /// minimized one's chip.
    pub(super) fn moving_pane(&self) -> bool {
        matches!(self.dragging(), Some(Grab::Pane(_) | Grab::Minimized(..)))
            || matches!(self.drag, Some(Drag::Layer { resize: None, .. }))
    }

    /// Whether a list runs across: everything along the top or bottom, and a session's
    /// tabs above the panes when the sidebar down a side lists sessions only.
    fn list_horizontal(&self, list: &SidebarList) -> bool {
        match list {
            SidebarList::Sessions(_) => self.sidebar_horizontal(),
            SidebarList::Tabs(..) => self.sidebar_horizontal() || self.tabs_above(),
            SidebarList::Minimized(_) => true,
            SidebarList::Views => false,
        }
    }

    /// How far a sidebar drag has strayed across its list, off the line its rows lie on.
    fn sidebar_drift(&self, moving: &Moving) -> Pixels {
        let delta = moving.at - moving.start;
        let horizontal = moving
            .grab
            .sidebar()
            .map_or(self.sidebar_horizontal(), |(list, _)| {
                self.list_horizontal(&list)
            });
        if horizontal {
            delta.y.abs()
        } else {
            delta.x.abs()
        }
    }

    pub(super) fn sidebar_drag_has_ghost(&self) -> bool {
        self.moving.as_ref().is_some_and(|moving| {
            moving.active && moving.grab.sidebar().is_some() && self.sidebar_drift(moving) >= px(1.)
        })
    }

    /// A press on a pane that may become a drag.
    pub(super) fn press_for_drag(&mut self, grab: Grab, at: Point<Pixels>) {
        let Some(session) = self.model().selected else {
            return;
        };
        self.moving = Some(Moving {
            grab,
            session,
            start: at,
            at,
            active: false,
        });
    }

    /// A press on a session row that may become a drag to reorder it.
    pub(super) fn press_session_for_drag(&mut self, host: usize, id: String, at: Point<Pixels>) {
        self.press_sidebar_drag(Grab::Session(host, id.clone()), id, at);
    }

    pub(super) fn press_sidebar_drag(&mut self, grab: Grab, session: String, at: Point<Pixels>) {
        self.sidebar_drag_consumed = false;
        if self
            .session_preview
            .as_ref()
            .is_some_and(|preview| preview.pending)
        {
            return;
        }
        self.moving = Some(Moving {
            grab,
            session,
            start: at,
            at,
            active: false,
        });
    }

    /// The session rows of `host` where they're drawn, in order.
    fn sidebar_order(&self, list: &SidebarList) -> Vec<String> {
        match list {
            SidebarList::Sessions(host) => self.session_order(*host),
            SidebarList::Tabs(host, id) => self
                .hosts
                .get(*host)
                .and_then(|host| {
                    host.handle.snapshot().views.get(id).map(|view| {
                        view.windows
                            .iter()
                            .map(|window| window.id().to_owned())
                            .collect()
                    })
                })
                .unwrap_or_default(),
            SidebarList::Minimized(tab) => self.minimized_order(tab),
            SidebarList::Views => {
                let views = self.settings.interface.sidebar_views().into_iter();
                views.map(|entry| entry.view.title().to_owned()).collect()
            }
        }
    }

    fn sidebar_spots(&self, list: &SidebarList) -> Vec<(String, Bounds<Pixels>)> {
        self.sidebar_order(list)
            .into_iter()
            .filter_map(|id| {
                let key = match list {
                    SidebarList::Sessions(host) => format!("session-group:{host}:{id}"),
                    SidebarList::Tabs(..) => format!("side-tab:{id}"),
                    SidebarList::Minimized(_) => format!("minimized:{id}"),
                    SidebarList::Views => format!("sidebar-views:{id}"),
                };
                let bounds = self.element_bounds(&key)?;
                Some((id, bounds))
            })
            .collect()
    }

    /// Where a dragged session would go: before the first row whose middle is past the
    /// pointer, among its own host's rows.
    fn sidebar_landing(&self, list: &SidebarList, id: &str, at: Point<Pixels>) -> Option<Landing> {
        if matches!(list, SidebarList::Tabs(..))
            && self.workspace_open()
            && self.area.contains(&at)
            && !(self.reveal.sidebar && self.pointer_on_sidebar(at))
        {
            let mut panes = self.pane_rects().into_iter().rev();
            let beside = panes.find(|(_, bounds)| bounds.contains(&at));
            let beside = beside.map(|(anchor, bounds)| (anchor, nearest_side(bounds, at)));
            return Some(Landing::IntoWorkspace(beside));
        }
        if let SidebarList::Tabs(host, source) = list
            && !self.tabs_above()
        {
            let model = self.hosts.get(*host)?.handle.snapshot();
            let horizontal = self.sidebar_horizontal();
            let along = |point: Point<Pixels>| if horizontal { point.x } else { point.y };
            for target in &model.sessions {
                let session = &target.session_id;
                if session == source {
                    continue;
                }
                let Some(header) = self.element_bounds(&format!("session:{host}:{session}")) else {
                    continue;
                };
                let before = if header.contains(&at) {
                    None
                } else {
                    let Some(group) =
                        self.element_bounds(&format!("session-group:{host}:{session}"))
                    else {
                        continue;
                    };
                    let mut area = group;
                    if horizontal {
                        area.size.width += ROW_GAP;
                    } else {
                        area.size.height += ROW_GAP;
                    }
                    if !area.contains(&at) {
                        continue;
                    }
                    model.views.get(session).and_then(|view| {
                        view.windows.iter().find_map(|window| {
                            let bounds =
                                self.element_bounds(&format!("side-tab:{}", window.id()))?;
                            (along(at) < along(bounds.center())).then(|| window.id().to_owned())
                        })
                    })
                };
                return (!self.tab_transfer_pending
                    && model.server_revision >= TRANSFER_WINDOW_REVISION)
                    .then(|| Landing::TransferTab {
                        host: *host,
                        session: session.clone(),
                        before,
                    });
            }
        }
        let preview = self
            .session_preview
            .as_ref()
            .filter(|preview| &preview.list == list)?;
        let spots = &preview.spots;
        let first = spots.first()?.1;
        let last = spots.last()?.1;
        let slack = px(16.);
        let (start, end) = if preview.horizontal {
            (first.left(), last.right())
        } else {
            (first.top(), last.bottom())
        };
        let along = preview.along(at);
        let past_ends = along < start - slack || along > end + slack;
        if let SidebarList::Minimized(_) = list {
            // Chips have nowhere else to go but another corner, once clear of the row.
            let (x, y) = self.fraction(at);
            let corner = MinimizedCorner::from_position(x, y);
            let height = first.size.height;
            let off_row = at.y < first.top() - height || at.y > first.bottom() + height;
            if (past_ends || off_row) && corner != self.settings.interface.minimized_corner {
                return Some(Landing::Corner(corner));
            }
        } else if past_ends {
            return None;
        }
        let middle = |b: &Bounds<Pixels>| preview.along(b.center());
        let before = spots
            .iter()
            .find(|(other, b)| other != id && along < middle(b))
            .map(|(id, _)| id.clone());
        Some(match list {
            SidebarList::Sessions(_) => Landing::SessionBefore(before),
            SidebarList::Tabs(..) => Landing::TabBefore(before),
            SidebarList::Minimized(_) => Landing::ChipBefore(before),
            SidebarList::Views => Landing::ViewBefore(before),
        })
    }

    fn update_session_preview(&mut self, list: SidebarList, id: &str, at: Point<Pixels>) {
        if self.session_preview.is_none() {
            let spots = self.sidebar_spots(&list);
            let horizontal = self.list_horizontal(&list);
            let gap = match spots.as_slice() {
                [(_, first), (_, second), ..] if horizontal => second.left() - first.right(),
                [(_, first), (_, second), ..] => second.top() - first.bottom(),
                _ => ROW_GAP,
            };
            self.session_preview = Some(SessionPreview {
                list: list.clone(),
                horizontal,
                gap: gap.max(Pixels::ZERO),
                grabbed: id.to_owned(),
                grab_offset: None,
                order: spots.iter().map(|(id, _)| id.clone()).collect(),
                spots,
                offsets: HashMap::new(),
                drop_drift: Pixels::ZERO,
                started: Instant::now(),
                pending: false,
            });
        }
        let landing = self.sidebar_landing(&list, id, at);
        let before = landing.as_ref().and_then(Landing::within_list);
        let preview = self.session_preview.as_mut().unwrap();
        let start = self
            .moving
            .as_ref()
            .map_or(preview.along(at), |moving| preview.along(moving.start));
        let mut order: Vec<_> = preview.spots.iter().map(|(key, _)| key.clone()).collect();
        if let Some(before) = before
            && let Some(from) = order.iter().position(|key| key == id)
        {
            let key = order.remove(from);
            let to = before
                .as_ref()
                .and_then(|before| order.iter().position(|key| key == before));
            order.insert(to.unwrap_or(order.len()), key);
        }
        preview.retarget(order, self.settings.interface.animation);
        preview.grab_offset = if before.is_some() {
            let base: Vec<_> = preview.spots.iter().map(|(id, _)| id.clone()).collect();
            preview.positions(&base).get(id).map(|origin| {
                *origin + (preview.along(at) - start) - preview.positions(&preview.order)[id]
            })
        } else {
            None
        };
    }

    pub(super) fn sidebar_preview_rows<'a>(
        &self,
        list: SidebarList,
        ids: impl Iterator<Item = &'a str> + Clone,
    ) -> Option<SessionPreviewRows<'_>> {
        let preview = self
            .session_preview
            .as_ref()
            .filter(|preview| preview.list == list)?;
        if !(ids
            .clone()
            .eq(preview.spots.iter().map(|(id, _)| id.as_str()))
            || preview.pending && ids.eq(preview.order.iter().map(String::as_str)))
        {
            return None;
        }
        let remaining = preview.remaining(self.settings.interface.animation);
        Some(SessionPreviewRows {
            order: &preview.order,
            preview,
            remaining,
            animating: remaining > 0.,
        })
    }

    pub(super) fn settle_session_preview(&mut self) {
        if let Some(preview) = &self.session_preview
            && preview.pending
        {
            let order = self.sidebar_order(&preview.list);
            let at_target = order == preview.order;
            let at_source = order.iter().eq(preview.spots.iter().map(|(id, _)| id));
            if (at_target && preview.remaining(self.settings.interface.animation) == 0.)
                || (!at_source && !at_target)
            {
                self.session_preview = None;
            }
        }
    }

    /// The pointer moved with a press held: the drag starts or follows it. Returns whether a
    /// drag is under way.
    pub(super) fn drag_moved(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(moving) = &mut self.moving else {
            return false;
        };
        moving.at = at;
        if !moving.active {
            let d = at - moving.start;
            let (dx, dy) = (f32::from(d.x), f32::from(d.y));
            if dx * dx + dy * dy < THRESHOLD * THRESHOLD {
                return false;
            }
            moving.active = true;
            if cx.try_global::<super::hover_card::ShownCard>().is_some() {
                cx.set_global(super::hover_card::ShownCard::default());
            }
        }
        if let Some((list, id)) = moving.grab.sidebar() {
            let id = id.to_owned();
            self.sidebar_drag_consumed = true;
            self.update_session_preview(list, &id, at);
        }
        cx.notify();
        true
    }

    /// Escape: drop the drag without doing anything.
    pub fn cancel_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let dragging = self.moving.take().is_some_and(|m| {
            if m.grab.sidebar().is_some()
                && let Some(preview) = &mut self.session_preview
            {
                let original = preview.spots.iter().map(|(id, _)| id.clone()).collect();
                let style = self.settings.interface.animation;
                preview.drop_drift = m.drop_drift();
                if preview.order != original {
                    preview.retarget(original, style);
                    preview.grab_offset = None;
                    preview.pending = true;
                } else {
                    preview.settle(style);
                }
            }
            m.active
        });
        if dragging {
            cx.notify();
        }
        dragging
    }

    /// What's being dragged, once a drag is under way.
    pub fn dragging(&self) -> Option<Grab> {
        self.moving
            .as_ref()
            .filter(|m| m.active)
            .map(|m| m.grab.clone())
    }

    /// Where the drag would land if released now.
    pub fn drag_landing(&self) -> Option<Landing> {
        let moving = self.moving.as_ref().filter(|m| m.active)?;
        self.landing(&moving.grab, moving.at)
    }

    /// The tabs of the shown session where the sidebar draws them, when it shows them all.
    fn tab_spots(&self) -> Vec<TabSpot> {
        let model = self.model();
        let Some(view) = model.view() else {
            return Vec::new();
        };
        let vertical = !(self.sidebar_horizontal() || self.tabs_above());
        let spots: Vec<TabSpot> = view
            .windows
            .iter()
            .filter_map(|w| {
                let bounds = self.element_bounds(&format!("side-tab:{}", w.id()))?;
                Some(TabSpot {
                    id: w.id().to_owned(),
                    bounds,
                    vertical,
                })
            })
            .collect();
        if spots.len() == view.windows.len() {
            spots
        } else {
            Vec::new()
        }
    }

    fn landing(&self, grab: &Grab, at: Point<Pixels>) -> Option<Landing> {
        if let Some((list, id)) = grab.sidebar() {
            return self.sidebar_landing(&list, id, at);
        }
        let spots = self.tab_spots();
        // Over the tab strip: its row (or column), with some room either side.
        let over_strip = spots.first().is_some_and(|first| {
            let last = &spots[spots.len() - 1];
            let slack = px(12.);
            if first.vertical {
                at.x >= first.bounds.left() - slack
                    && at.x <= first.bounds.right() + slack
                    && at.y >= first.bounds.top() - slack
                    && at.y <= last.bounds.bottom() + px(40.)
            } else {
                at.y >= first.bounds.top() - slack
                    && at.y <= first.bounds.bottom() + slack
                    && at.x >= first.bounds.left() - slack
                    && at.x <= last.bounds.right() + px(80.)
            }
        });
        // How far along a tab the pointer is, from 0 at its start to 1 at its end.
        let along = |b: &Bounds<Pixels>, vertical: bool| -> f32 {
            if vertical {
                (at.y - b.top()) / b.size.height.max(px(1.))
            } else {
                (at.x - b.left()) / b.size.width.max(px(1.))
            }
        };
        match grab {
            // Handled above, among their own rows.
            Grab::Session(..) | Grab::SidebarTab(..) | Grab::Minimized(..) | Grab::View(_) => None,
            Grab::Pane(block) => {
                if over_strip {
                    let model = self.model();
                    let current = model.view().and_then(|v| v.active_window_id.clone());
                    for spot in &spots {
                        let t = along(&spot.bounds, spot.vertical);
                        if !(0.0..=1.0).contains(&t) {
                            continue;
                        }
                        return if (0.25..=0.75).contains(&t) {
                            (current.as_deref() != Some(spot.id.as_str()))
                                .then(|| Landing::IntoTab(spot.id.clone()))
                        } else if t < 0.25 {
                            Some(Landing::NewTab(Some(spot.id.clone())))
                        } else {
                            let index = spots.iter().position(|s| s.id == spot.id)?;
                            Some(Landing::NewTab(spots.get(index + 1).map(|s| s.id.clone())))
                        };
                    }
                    return Some(Landing::NewTab(None));
                }
                let (anchor, rect) = self
                    .pane_rects()
                    .into_iter()
                    .rev()
                    .find(|(_, b)| b.contains(&at))?;
                if anchor == *block {
                    return None;
                }
                let side = nearest_side(rect, at);
                Some(Landing::Beside { anchor, side })
            }
        }
    }

    /// Each pane of the tab on screen and where it's drawn, in window coordinates, floating
    /// panes last.
    fn pane_rects(&self) -> Vec<(String, Bounds<Pixels>)> {
        let model = self.model();
        let Some(window) = model.view().and_then(view::View::active_window) else {
            return Vec::new();
        };
        let area = self.area;
        let mut panes = window.panes();
        panes.sort_by_key(|p| p.floating.is_some());
        panes
            .into_iter()
            .map(|p| {
                let origin = point(
                    area.origin.x + area.size.width * p.rect.x as f32,
                    area.origin.y + area.size.height * p.rect.y as f32,
                );
                let extent = size(
                    area.size.width * p.rect.w as f32,
                    area.size.height * p.rect.h as f32,
                );
                (p.block_id, Bounds::new(origin, extent))
            })
            .collect()
    }

    /// Where a pane of the tab on screen is drawn, in window coordinates.
    pub fn pane_bounds(&self, block: &str) -> Option<Bounds<Pixels>> {
        self.pane_rects()
            .into_iter()
            .find(|(id, _)| id == block)
            .map(|(_, b)| b)
    }

    /// The press ended: a drag lands where it shows; a press that never moved is a click.
    /// Returns whether a drag ended.
    pub(super) fn drag_released(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(moving) = self.moving.take() else {
            return false;
        };
        if !moving.active {
            return false;
        }
        cx.notify();
        if let Some((list, _)) = moving.grab.sidebar()
            && let Some(preview) = &self.session_preview
            && !self
                .sidebar_order(&list)
                .iter()
                .eq(preview.spots.iter().map(|(id, _)| id))
        {
            self.session_preview = None;
            return true;
        }
        let Some(landing) = self.landing(&moving.grab, moving.at) else {
            if moving.grab.sidebar().is_some() {
                self.session_preview = None;
            }
            return true;
        };
        if let Some(preview) = &mut self.session_preview {
            preview.drop_drift = moving.drop_drift();
        }
        let session = moving.session;
        match (moving.grab, landing) {
            (Grab::Minimized(..), Landing::Corner(corner)) => {
                self.session_preview = None;
                self.update_settings(|s| s.interface.minimized_corner = corner, cx);
            }
            (
                grab @ (Grab::Session(..)
                | Grab::SidebarTab(..)
                | Grab::Minimized(..)
                | Grab::View(_)),
                Landing::SessionBefore(before)
                | Landing::TabBefore(before)
                | Landing::ChipBefore(before)
                | Landing::ViewBefore(before),
            ) => {
                if let Some(preview) = &mut self.session_preview
                    && !preview
                        .order
                        .iter()
                        .eq(preview.spots.iter().map(|(id, _)| id))
                {
                    preview.settle(self.settings.interface.animation);
                    let started = preview.started;
                    match grab {
                        Grab::Session(host, id) => self.place_session(host, &id, before),
                        Grab::SidebarTab(host, session, id) => {
                            let mut payload = json!({"session_id": session, "window_id": id});
                            if let Some(before) = before {
                                payload["before_window_id"] = json!(before);
                            }
                            self.hosts[host].handle.call("session.move_window", payload);
                        }
                        Grab::Minimized(tab, layer) => {
                            self.place_minimized(&session, &tab, &layer, before)
                        }
                        Grab::View(view) => {
                            let interface = |s: &mut crate::settings::Settings| {
                                s.interface.move_view_before(view, before.as_deref())
                            };
                            self.update_settings(interface, cx)
                        }
                        _ => unreachable!(),
                    }
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_secs(2)).await;
                        let _ = this.update(cx, |ws, cx| {
                            if ws
                                .session_preview
                                .as_ref()
                                .is_some_and(|p| p.pending && p.started == started)
                            {
                                ws.session_preview = None;
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                } else if let Some(preview) = &mut self.session_preview {
                    preview.settle(self.settings.interface.animation);
                    if preview.drop_drift == Pixels::ZERO
                        && preview
                            .offsets
                            .values()
                            .all(|offset| *offset == Pixels::ZERO)
                    {
                        self.session_preview = None;
                    }
                }
            }
            (Grab::SidebarTab(host, session, tab), Landing::IntoWorkspace(beside)) => {
                self.session_preview = None;
                self.tab_dropped(host, &session, &tab, beside, cx);
            }
            (
                Grab::SidebarTab(_, source, window),
                Landing::TransferTab {
                    host,
                    session,
                    before,
                },
            ) => {
                self.session_preview = None;
                let handle = self.hosts[host].handle.clone();
                self.tab_transfer_pending = true;
                // An empty New Window workspace normally restores its previous session.
                // Suspend that fallback while the transfer may empty the source.
                let mut fallback = None;
                if self.active == host
                    && self
                        .new_window_session
                        .as_ref()
                        .is_some_and(|(created, _)| *created == source)
                {
                    fallback = self.new_window_session.take();
                }
                cx.spawn(async move |this, cx| {
                    let (reply, answer) = tokio::sync::oneshot::channel();
                    handle.send(HostCommand::TransferWindow {
                        source: source.clone(),
                        destination: session.clone(),
                        window: window.clone(),
                        before,
                        reply,
                    });
                    let result = answer
                        .await
                        .unwrap_or_else(|_| Err("the host stopped".into()));
                    let _ = this.update(cx, |ws, cx| {
                        ws.tab_transfer_pending = false;
                        let Some(host) = ws
                            .hosts
                            .iter()
                            .position(|entry| Arc::ptr_eq(&entry.handle.model, &handle.model))
                        else {
                            return;
                        };
                        let source_survives = result.is_err()
                            || handle
                                .snapshot()
                                .views
                                .get(&source)
                                .is_some_and(|view| !view.windows.is_empty());
                        if fallback.is_some()
                            && ws.active == host
                            && ws.new_window_session.is_none()
                            && source_survives
                        {
                            ws.new_window_session = fallback;
                        }
                        if let Err(error) = result {
                            ws.notice = Some(format!("Couldn't move the tab: {error}"));
                            cx.notify();
                        } else {
                            // Transfer already focused the tab on Rex; only the local pin needs updating.
                            if ws.pinned(host, &session) {
                                handle.send(HostCommand::Pin {
                                    session: session.clone(),
                                    window: Some(window),
                                });
                            }
                            ws.select_session(host, session, cx);
                        }
                    });
                })
                .detach();
            }
            (Grab::Pane(block), Landing::IntoTab(tab)) => {
                let model = self.model();
                let anchor = model.view().and_then(|v| v.window(&tab)).and_then(|w| {
                    w.focused_block_id
                        .clone()
                        .or_else(|| w.blocks().find_map(|b| b.block_id.clone()))
                });
                if let Some(anchor) = anchor {
                    self.call(
                        "session.move_block",
                        json!({"session_id": session, "block_id": block, "anchor_block_id": anchor}),
                    );
                }
            }
            (Grab::Pane(block), Landing::NewTab(before)) => {
                self.move_pane_to_new_tab(session, block, before, cx)
            }
            (Grab::Pane(block), Landing::Beside { anchor, side }) => {
                let (direction, place) = match side {
                    Side::Left => ("horizontal", "before"),
                    Side::Right => ("horizontal", "after"),
                    Side::Top => ("vertical", "before"),
                    Side::Bottom => ("vertical", "after"),
                };
                self.call(
                    "session.move_block",
                    json!({"session_id": session, "block_id": block, "anchor_block_id": anchor,
                        "direction": direction, "side": place}),
                );
            }
            _ => {}
        }
        true
    }

    /// Move a pane into a new tab of its own, placed before `before` (or last). A new tab
    /// starts with a shell; the pane moves in beside it and the shell closes.
    pub(super) fn move_pane_to_new_tab(
        &mut self,
        session: String,
        block: String,
        before: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let local = self.host().handle.endpoint.is_local();
        let host = self.host().handle.clone();
        cx.spawn(async move |_, _| {
            let Ok(created) = host
                .request(
                    "session.new_window",
                    json!({"session_id": session, "layout": shell_layout_for(local, None), "focus": true}),
                )
                .await
            else {
                return;
            };
            let Some(placeholder) = created["block_ids"][0].as_str().map(str::to_owned) else {
                return;
            };
            let window = created["window_id"].as_str().map(str::to_owned);
            if host
                .request(
                    "session.move_block",
                    json!({"session_id": session, "block_id": block, "anchor_block_id": placeholder}),
                )
                .await
                .is_err()
            {
                return;
            }
            let _ = host
                .request(
                    "block.close",
                    json!({"session_id": session, "block_id": placeholder}),
                )
                .await;
            let _ = host
                .request(
                    "session.focus_block",
                    json!({"session_id": session, "block_id": block}),
                )
                .await;
            if let (Some(window), Some(before)) = (window, before) {
                let _ = host
                    .request(
                        "session.move_window",
                        json!({"session_id": session, "window_id": window, "before_window_id": before}),
                    )
                    .await;
            }
        })
        .detach();
    }

    /// Where a dropped pane will go.
    fn drop_mark(&self, bounds: Bounds<Pixels>, theme: &Theme) -> AnyElement {
        div()
            .absolute()
            .left(bounds.left())
            .top(bounds.top())
            .w(bounds.size.width)
            .h(bounds.size.height)
            .rounded(theme.radius())
            .border_2()
            .border_color(theme.primary)
            .bg(theme.primary.opacity(0.18))
            .into_any_element()
    }

    /// The dragged thing under the pointer, and where it would land.
    pub(super) fn render_drag(&self, theme: &Theme, cx: &Context<Self>) -> Option<AnyElement> {
        let moving = self.moving.as_ref().filter(|m| m.active)?;
        if let Some((list, id)) = moving.grab.sidebar() {
            if matches!(list, SidebarList::Minimized(_)) {
                let face = self.dragged_chip(id, theme, cx)?;
                return self.under_pointer(id, moving, face);
            }
            if matches!(
                self.sidebar_landing(&list, id, moving.at),
                Some(Landing::SessionBefore(_) | Landing::TabBefore(_) | Landing::ViewBefore(_))
            ) && self.sidebar_drift(moving) < px(1.)
            {
                return None;
            }
            let dragged = self.render_sidebar_drag(&list, id, moving, theme)?;
            let into = match self.sidebar_landing(&list, id, moving.at) {
                Some(Landing::IntoWorkspace(beside)) => Some(self.drop_mark(
                    beside.map_or(self.area, |(anchor, side)| {
                        half(self.pane_bounds(&anchor).unwrap_or(self.area), side)
                    }),
                    theme,
                )),
                _ => None,
            };
            let drag = div().absolute().top_0().left_0().size_full();
            return Some(drag.children(into).child(dragged).into_any_element());
        }
        let model = self.model();
        let view = model.view()?;
        let title = match &moving.grab {
            Grab::Session(..) | Grab::SidebarTab(..) | Grab::Minimized(..) | Grab::View(_) => {
                String::new()
            }
            Grab::Pane(block) => view
                .window_of(block)
                .and_then(|w| w.block(block))
                .map(|b| titles::pane_title(b, model.blocks.get(block)))
                .unwrap_or_default(),
        };
        let spots = self.tab_spots();
        let mark = |bounds: Bounds<Pixels>| {
            div()
                .absolute()
                .left(bounds.left())
                .top(bounds.top())
                .w(bounds.size.width)
                .h(bounds.size.height)
        };
        let bar = |before: &Option<String>| -> Option<AnyElement> {
            let (bounds, after) = match before {
                Some(id) => (spots.iter().find(|s| s.id == *id)?.bounds, false),
                None => (spots.last()?.bounds, true),
            };
            let vertical = spots.first()?.vertical;
            let line = if vertical {
                let y = if after { bounds.bottom() } else { bounds.top() };
                Bounds::new(
                    point(bounds.left(), y - px(2.)),
                    size(bounds.size.width, px(3.)),
                )
            } else {
                let x = if after { bounds.right() } else { bounds.left() };
                Bounds::new(
                    point(x - px(4.), bounds.top()),
                    size(px(3.), bounds.size.height),
                )
            };
            Some(
                mark(line)
                    .bg(theme.primary)
                    .rounded_full()
                    .into_any_element(),
            )
        };
        let indicator = match self.landing(&moving.grab, moving.at) {
            Some(Landing::TabBefore(before) | Landing::NewTab(before)) => bar(&before),
            Some(Landing::IntoTab(tab)) => spots.iter().find(|s| s.id == tab).map(|s| {
                mark(s.bounds)
                    .rounded(theme.radius_small())
                    .border_2()
                    .border_color(theme.primary)
                    .bg(theme.primary.opacity(0.15))
                    .into_any_element()
            }),
            Some(Landing::Beside { anchor, side }) => self
                .pane_rects()
                .into_iter()
                .find(|(id, _)| *id == anchor)
                .map(|(_, bounds)| self.drop_mark(half(bounds, side), theme)),
            Some(
                Landing::SessionBefore(_)
                | Landing::ChipBefore(_)
                | Landing::ViewBefore(_)
                | Landing::Corner(_)
                | Landing::IntoWorkspace(_)
                | Landing::TransferTab { .. },
            )
            | None => None,
        };
        let chip = div()
            .absolute()
            .left(moving.at.x + px(12.))
            .top(moving.at.y + px(10.))
            .max_w(px(260.))
            .px(px(10.))
            .py(px(5.))
            .rounded(theme.radius_small())
            .bg(theme.surface_high)
            .when(theme.popup_borders, |d| {
                d.border(theme.border_width).border_color(theme.border)
            })
            .when(theme.popup_shadows, |d| d.shadow_md())
            .font_family(theme.ui_font.clone())
            .text_size(px(12.))
            .text_color(theme.text)
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .child(title);
        Some(
            deferred(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .children(indicator)
                    .child(chip),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    /// A session dragged outside its host's list: its name follows the pointer.
    fn render_sidebar_drag(
        &self,
        list: &SidebarList,
        id: &str,
        moving: &Moving,
        theme: &Theme,
    ) -> Option<AnyElement> {
        let label = match list {
            SidebarList::Sessions(host) => self
                .hosts
                .get(*host)?
                .handle
                .snapshot()
                .session(id)?
                .label
                .clone(),
            SidebarList::Tabs(host, session) => {
                let model = self.hosts.get(*host)?.handle.snapshot();
                titles::tab_title(model.views.get(session)?.window(id)?, &model)
            }
            SidebarList::Views => id.to_owned(),
            SidebarList::Minimized(_) => return None,
        };
        let chip = div()
            .px(px(10.))
            .py(px(5.))
            .rounded(theme.radius_small())
            .bg(theme.surface_high)
            .when(theme.popup_borders, |d| {
                d.border(theme.border_width).border_color(theme.border)
            })
            .when(theme.popup_shadows, |d| d.shadow_md())
            .font_family(theme.ui_font.clone())
            .text_size(px(12.))
            .text_color(theme.text)
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .child(label);
        self.under_pointer(id, moving, chip)
    }

    /// `row`, as wide as `id` was in its list, moved from there as far as the pointer has.
    fn under_pointer(&self, id: &str, moving: &Moving, row: Div) -> Option<AnyElement> {
        let spots = &self.session_preview.as_ref()?.spots;
        let bounds = spots.iter().find(|(key, _)| key == id)?.1;
        let delta = moving.at - moving.start;
        let row = row
            .absolute()
            .left(bounds.left() + delta.x)
            .top(bounds.top() + delta.y)
            .w(bounds.size.width);
        Some(
            deferred(div().absolute().top_0().left_0().size_full().child(row))
                .with_priority(3)
                .into_any_element(),
        )
    }
}
