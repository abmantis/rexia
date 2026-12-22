//! Separate hosts into spaces, against a real Rex server named by REXIA_TEST_SERVER, added
//! as two hosts: one shows at a time, and its icon or a swipe on the sidebar goes to the
//! other.
mod common;

use common::{Harness, Sessions, focused_text};
use gpui::{
    Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, Point,
    ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px,
};
use rexia::settings::{HostConfig, Settings, SidebarBehavior, SidebarEdge};
use std::time::Duration;

fn settings(h: &mut Harness, change: impl FnOnce(&mut Settings) + 'static) {
    let window = h.window;
    h.cx.update(|cx| {
        window
            .update(cx, |ws, _, cx| ws.update_settings(change, cx))
            .unwrap()
    });
    // Let the sidebar slide in.
    h.pump();
    std::thread::sleep(Duration::from_millis(400));
    h.pump();
    h.pump();
}

/// Five touchpad scrolls of 30 px, moving what's under them right or left, then a pause.
fn swipe(h: &mut Harness, at: Point<Pixels>, right: bool, alt: bool) {
    for _ in 0..5 {
        h.input(PlatformInput::Scroll(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(if right { 30. } else { -30. }), px(2.))),
            modifiers: Modifiers {
                alt,
                ..Default::default()
            },
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        }));
    }
    std::thread::sleep(Duration::from_millis(300));
    h.pump();
}

fn click(h: &mut Harness, key: &str) {
    let position = h
        .workspace(|ws| ws.element_bounds(key))
        .unwrap_or_else(|| panic!("{key} isn't drawn"))
        .center();
    h.input(PlatformInput::MouseDown(MouseDownEvent {
        button: MouseButton::Left,
        position,
        click_count: 1,
        ..Default::default()
    }));
    h.input(PlatformInput::MouseUp(MouseUpEvent {
        button: MouseButton::Left,
        position,
        click_count: 1,
        ..Default::default()
    }));
    h.pump();
}

/// Run a program in the focused pane that reports `state` and stays.
fn report(h: &mut Harness, state: &str) {
    h.type_text(&format!(
        "sh -c 'printf \"\\033]7501;state={state}:app=claude\\033\\\\\\\\\"; sleep 120'"
    ));
    h.press("enter");
}

/// The active host, and which hosts have a row in the sidebar.
fn shown(h: &mut Harness) -> (usize, [bool; 2]) {
    h.workspace(|ws| {
        let row = |id| {
            ws.element_bounds(&format!("host-disclosure:{id}"))
                .is_some()
        };
        (ws.active, [row("test"), row("other")])
    })
}

#[test]
fn each_host_gets_a_space_reached_by_its_icon_or_a_swipe() {
    let Some(address) = common::server() else {
        return;
    };
    let sessions = Sessions::create(&common::connect(&address), "rexia-spaces");
    let mut config = common::test_settings(&address);
    config.hosts.push(HostConfig {
        id: "other".into(),
        label: "metagross".into(),
        endpoint: address.clone(),
    });
    let icons = tempfile::tempdir().unwrap();
    let path = icons.path().join("host.png");
    image::RgbaImage::from_fn(32, 32, |x, y| {
        image::Rgba(if (x / 8 + y / 8) % 2 == 0 {
            [220, 80, 200, 255]
        } else {
            [80, 200, 120, 255]
        })
    })
    .save(&path)
    .unwrap();
    for id in ["test", "other"] {
        config.host_icons.insert(id.into(), path.clone());
    }
    let mut h = Harness::open_with(config, common::test_state(&sessions.ids[0]), 1280., 800.);
    h.wait("a prompt", |m| {
        (!focused_text(m).trim().is_empty()).then_some(())
    });
    let over_sidebar = point(px(120.), px(300.));

    // Off, every host is in the sidebar, and a swipe there hides it as anywhere.
    assert_eq!(shown(&mut h), (0, [true, true]));
    assert!(h.workspace(|ws| ws.element_bounds("space:test").is_none()));
    swipe(&mut h, over_sidebar, true, false);
    assert!(!h.workspace(|ws| ws.settings.interface.sidebar));

    settings(&mut h, |s| {
        s.interface.sidebar = true;
        s.interface.host_spaces = true;
    });
    assert_eq!(shown(&mut h), (0, [true, false]));

    h.screenshot("host-spaces-idle");
    let (first, last) = h.workspace(|ws| {
        let icon = |key| ws.element_bounds(key).unwrap();
        (icon("space:test"), icon("space:other"))
    });
    let middle = f32::from(first.left() + last.right()) / 2.;
    let width = h.workspace(|ws| ws.settings.interface.sidebar_width);
    assert!((middle - width / 2.).abs() < 1., "centered: {middle}");
    let (new_session, add_host) = h.workspace(|ws| {
        let button = |key| ws.element_bounds(key).unwrap();
        (button("sidebar-new-session"), button("sidebar-add-host"))
    });
    assert!(new_session.right() <= first.left() && last.right() <= add_host.left());

    // Its icon, and swipes both ways, wrapping around.
    click(&mut h, "space:other");
    assert_eq!(shown(&mut h), (1, [false, true]));
    swipe(&mut h, over_sidebar, true, false);
    assert_eq!(shown(&mut h), (0, [true, false]), "back");
    swipe(&mut h, over_sidebar, false, false);
    assert_eq!(shown(&mut h), (1, [false, true]), "forward");
    swipe(&mut h, over_sidebar, false, false);
    assert_eq!(shown(&mut h), (0, [true, false]), "around");
    assert!(h.workspace(|ws| ws.settings.interface.sidebar));

    // Over the panes, a swipe still toggles the sidebar.
    swipe(&mut h, point(px(900.), px(400.)), true, false);
    assert!(!h.workspace(|ws| ws.settings.interface.sidebar));
    assert_eq!(h.workspace(|ws| ws.active), 0);
    settings(&mut h, |s| s.interface.sidebar = true);

    // A program's status shows on the icons, the most urgent winning.
    report(&mut h, "working");
    h.wait_ui("working marks", |ws| {
        (ws.host_marks() == [Some("Working"); 2]).then_some(())
    });
    h.screenshot("host-spaces-left");
    let turning = h.screenshot("host-spaces-turn-a");
    std::thread::sleep(Duration::from_millis(350));
    let turned = h.screenshot("host-spaces-turn-b");
    for key in ["space:test", "space:other"] {
        let area = h.workspace(|ws| ws.element_bounds(key)).unwrap();
        assert!(
            common::differing(&turning, &turned, area) > 0,
            "{key}'s donut turns"
        );
    }

    h.run("client.tab.new", serde_json::json!({}));
    h.wait("a second tab's prompt", |m| {
        let tabs = m.view()?.windows.len();
        (tabs == 2 && !focused_text(m).trim().is_empty()).then_some(())
    });
    report(&mut h, "blocked");
    h.wait_ui("waiting marks", |ws| {
        (ws.host_marks() == [Some("Needs input"); 2]).then_some(())
    });
    h.screenshot("host-spaces-waiting");

    // Along the top or bottom, and in a floating sidebar.
    for (edge, name, at) in [
        (SidebarEdge::Top, "host-spaces-top", (600., 15.)),
        (SidebarEdge::Bottom, "host-spaces-bottom", (600., 785.)),
    ] {
        settings(&mut h, move |s| s.interface.sidebar_edge = edge);
        assert_eq!(shown(&mut h), (0, [true, false]));
        h.screenshot(name);
        swipe(&mut h, point(px(at.0), px(at.1)), false, false);
        assert_eq!(shown(&mut h), (1, [false, true]), "{name}");
        click(&mut h, "space:test");
        assert_eq!(shown(&mut h), (0, [true, false]), "{name}");
    }
    settings(&mut h, |s| {
        s.interface.sidebar_edge = SidebarEdge::Left;
        s.interface.sidebar_behavior = SidebarBehavior::Hidden;
    });
    h.run("client.toolbar.reveal", serde_json::json!({}));
    std::thread::sleep(Duration::from_millis(400));
    h.pump();
    assert!(h.workspace(|ws| ws.sidebar_revealed()));
    h.screenshot("host-spaces-floating");
    swipe(&mut h, over_sidebar, false, false);
    assert_eq!(h.workspace(|ws| ws.active), 1, "a floating sidebar");
    drop(sessions);
}
