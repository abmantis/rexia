//! The sidebar's views, against a real Rex server named by REXIA_TEST_SERVER: the header's
//! menu shows, hides and reorders them, down a side and along the top.
mod common;

use common::{Harness, Sessions, focused_text};
use gpui::{
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput,
    Point, point, px,
};
use rexia::{
    settings::{SidebarEdge, SidebarView},
    ui::workspace::dragging::Landing,
};
use std::time::Duration;

fn center(h: &mut Harness, key: &str) -> Point<Pixels> {
    h.wait_ui(key, |ws| ws.element_bounds(key)).center()
}

fn press(h: &mut Harness, at: Point<Pixels>) {
    h.input(PlatformInput::MouseDown(MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    }));
}

fn release(h: &mut Harness, at: Point<Pixels>) {
    h.input(PlatformInput::MouseUp(MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        click_count: 1,
    }));
    h.pump();
}

fn click(h: &mut Harness, key: &str) {
    let at = center(h, key);
    press(h, at);
    release(h, at);
}

fn move_to(h: &mut Harness, at: Point<Pixels>) {
    h.input(PlatformInput::MouseMove(MouseMoveEvent {
        position: at,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::default(),
    }));
    h.pump();
}

/// Let a dropped row settle into its place.
fn settle(h: &mut Harness) {
    std::thread::sleep(Duration::from_millis(400));
    h.pump();
    h.pump();
}

fn shown(h: &mut Harness) -> Vec<SidebarView> {
    h.workspace(|ws| {
        let views = ws.settings.interface.sidebar_views().into_iter();
        views.filter(|e| e.shown).map(|e| e.view).collect()
    })
}

#[test]
fn the_header_menu_shows_hides_and_reorders_views() {
    let Some(address) = common::server() else {
        return;
    };
    let sessions = Sessions::create(&common::connect(&address), "rexia-views");
    let mut h = Harness::open(&address, &sessions.ids[0], 1280., 800.);
    h.wait("a prompt", |m| {
        (!focused_text(m).trim().is_empty()).then_some(())
    });
    let drawn =
        |h: &mut Harness, key: &'static str| h.workspace(|ws| ws.element_bounds(key).is_some());
    assert!(drawn(&mut h, "sessions-view") && !drawn(&mut h, "activity-view"));

    click(&mut h, "sidebar-views");
    click(&mut h, "sidebar-views:Activity");
    assert!(drawn(&mut h, "sessions-view") && drawn(&mut h, "activity-view"));
    h.screenshot("sidebar-views-menu");
    let top = |h: &mut Harness, key| h.workspace(|ws| ws.element_bounds(key).unwrap().origin);
    let (sessions_at, activity_at) = (top(&mut h, "sessions-view"), top(&mut h, "activity-view"));
    assert!(sessions_at.y < activity_at.y);

    // Dragged up past Sessions, it follows the pointer and Sessions makes room, as rows in
    // the sidebar do; nothing changes until it's dropped.
    let before = shown(&mut h);
    let from = center(&mut h, "sidebar-views:Activity");
    let to = center(&mut h, "sidebar-views:Sessions") - point(px(0.), px(8.));
    press(&mut h, from);
    move_to(&mut h, from - point(px(0.), px(6.)));
    move_to(&mut h, to);
    std::thread::sleep(Duration::from_millis(400));
    h.pump();
    h.pump();
    assert_eq!(
        h.workspace(|ws| ws.drag_landing()),
        Some(Landing::ViewBefore(Some("Sessions".into())))
    );
    let held = center(&mut h, "sidebar-views:Activity");
    assert!((held.y - to.y).abs() < px(2.), "{held:?} follows {to:?}");
    let aside = center(&mut h, "sidebar-views:Sessions");
    assert!((aside.y - from.y).abs() < px(2.), "{aside:?} makes room");
    assert_eq!(shown(&mut h), before);
    h.screenshot("sidebar-views-drag");
    release(&mut h, to);
    settle(&mut h);
    let order = shown(&mut h);
    let place = |view| order.iter().position(|v| *v == view);
    assert!(
        place(SidebarView::Activity).unwrap() < place(SidebarView::Sessions).unwrap(),
        "{order:?}: a drag moves, not toggles"
    );
    let (sessions_at, activity_at) = (top(&mut h, "sessions-view"), top(&mut h, "activity-view"));
    assert!(activity_at.y < sessions_at.y);

    // Escape puts a dragged one back.
    let from = center(&mut h, "sidebar-views:Activity");
    let to = center(&mut h, "sidebar-views:Sessions") + point(px(0.), px(8.));
    press(&mut h, from);
    move_to(&mut h, to);
    h.press("escape");
    release(&mut h, to);
    settle(&mut h);
    assert_eq!(shown(&mut h), order);

    // And back down.
    press(&mut h, from);
    move_to(&mut h, to);
    release(&mut h, to);
    settle(&mut h);
    let order = shown(&mut h);
    assert_eq!(order.last(), Some(&SidebarView::Activity), "{order:?}");

    // Several views have titles; one alone doesn't.
    assert!(drawn(&mut h, "sessions-title"));
    click(&mut h, "sidebar-views:Activity");
    click(&mut h, "sidebar-views:Workspaces");
    h.pump();
    assert_eq!(shown(&mut h), [SidebarView::Sessions]);
    assert!(!drawn(&mut h, "sessions-title"));
    h.screenshot("sidebar-one-view");
    click(&mut h, "sidebar-views:Activity");
    click(&mut h, "sidebar-views:Workspaces");
    h.pump();
    assert!(drawn(&mut h, "sessions-title"));

    // Hidden, Sessions isn't drawn, and it comes back where it was.
    click(&mut h, "sidebar-views:Sessions");
    h.pump();
    assert!(!drawn(&mut h, "sessions-view") && drawn(&mut h, "activity-view"));
    click(&mut h, "sidebar-views:Sessions");
    assert_eq!(shown(&mut h), order);

    // Workspaces alone keeps a way to make one.
    click(&mut h, "sidebar-views:Sessions");
    click(&mut h, "sidebar-views:Activity");
    h.pump();
    assert_eq!(shown(&mut h), [SidebarView::Workspaces]);
    assert!(drawn(&mut h, "workspace-new"));
    h.screenshot("sidebar-workspaces-alone");
    click(&mut h, "sidebar-views:Sessions");
    click(&mut h, "sidebar-views:Activity");

    // Along the top, the views run across.
    let window = h.window;
    h.cx.update(|cx| {
        window
            .update(cx, |ws, _, cx| {
                ws.update_settings(|s| s.interface.sidebar_edge = SidebarEdge::Top, cx)
            })
            .unwrap()
    });
    h.pump();
    h.pump();
    let (sessions_at, activity_at) = (top(&mut h, "sessions-view"), top(&mut h, "activity-view"));
    assert!(sessions_at.x < activity_at.x);
    h.screenshot("sidebar-views-top");
    drop(sessions);
}
