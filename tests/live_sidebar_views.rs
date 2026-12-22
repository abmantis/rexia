//! The sidebar's views, against a real Rex server named by REXIA_TEST_SERVER: the header's
//! menu shows, hides and reorders them, down a side and along the top.
mod common;

use common::{Harness, Sessions, focused_text};
use gpui::{
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput,
    Point,
};
use rexia::settings::{SidebarEdge, SidebarView};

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

fn drag(h: &mut Harness, from: &str, to: &str) {
    let (from, to) = (center(h, from), center(h, to));
    press(h, from);
    h.input(PlatformInput::MouseMove(MouseMoveEvent {
        position: to,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::default(),
    }));
    h.pump();
    release(h, to);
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

    // Dragged above Sessions, it's drawn first; its arrow puts it back.
    drag(&mut h, "sidebar-views:Activity", "sidebar-views:Sessions");
    let order = shown(&mut h);
    let activity = order.iter().position(|v| *v == SidebarView::Activity);
    let sessions_place = order.iter().position(|v| *v == SidebarView::Sessions);
    assert!(
        activity < sessions_place,
        "{order:?}: a drag moves, not toggles"
    );
    let (sessions_at, activity_at) = (top(&mut h, "sessions-view"), top(&mut h, "activity-view"));
    assert!(activity_at.y < sessions_at.y);
    click(&mut h, "sidebar-views:chevron-down:Activity");
    let order = shown(&mut h);
    assert_eq!(order.last(), Some(&SidebarView::Activity), "{order:?}");

    // Hidden, Sessions isn't drawn, and it comes back where it was.
    click(&mut h, "sidebar-views:Sessions");
    assert!(!drawn(&mut h, "sessions-view") && drawn(&mut h, "activity-view"));
    click(&mut h, "sidebar-views:Sessions");
    assert_eq!(shown(&mut h), order);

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
