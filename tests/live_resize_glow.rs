//! The glow on what the pointer can resize, against a real Rex server named by
//! REXIA_TEST_SERVER: the space between panes, and the sidebar's edge beside them and
//! floating over them, which resizes there too.
mod common;

use common::{Harness, Sessions, differing, focused_text};
use gpui::{
    Bounds, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, point, px, size,
};
use rexia::settings::{Settings, SidebarBehavior};
use serde_json::Value;
use std::time::{Duration, Instant};

const WIDTH: f32 = 1200.;
const HEIGHT: f32 = 800.;

fn pointer(h: &mut Harness, position: Point<Pixels>, pressed: bool) {
    h.input(PlatformInput::MouseMove(MouseMoveEvent {
        position,
        pressed_button: pressed.then_some(MouseButton::Left),
        modifiers: Modifiers::default(),
    }));
    h.pump();
}

fn press(h: &mut Harness, position: Point<Pixels>) {
    h.input(PlatformInput::MouseDown(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    }));
}

fn release(h: &mut Harness, position: Point<Pixels>) {
    h.input(PlatformInput::MouseUp(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
    }));
    h.pump();
}

fn frames(h: &mut Harness, ms: u64) {
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(ms) {
        std::thread::sleep(Duration::from_millis(16));
        h.pump();
    }
}

fn settings(h: &mut Harness, change: impl FnOnce(&mut Settings) + 'static) {
    let window = h.window;
    h.cx.update(|cx| {
        window
            .update(cx, |ws, _, cx| ws.update_settings(change, cx))
            .unwrap()
    });
    h.pump();
}

/// With the pointer on an edge at `at`, light shows there, not 300 pixels along it, and goes
/// once the pointer is `away`.
fn glows(h: &mut Harness, name: &str, at: Point<Pixels>, away: Point<Pixels>) {
    let around = |at: Point<Pixels>| Bounds::centered_at(at, size(px(16.), px(40.)));
    pointer(h, away, false);
    frames(h, 800);
    let dark = h.screenshot(&format!("{name}-dark"));
    pointer(h, at, false);
    frames(h, 400);
    let lit = h.screenshot(name);
    let near = differing(&dark, &lit, around(at));
    let far = differing(&dark, &lit, around(at + point(px(0.), px(300.))));
    println!("{name}: {near} pixels lit beside the pointer, {far} further along");
    assert!(near > 300, "{name}");
    assert_eq!(far, 0, "{name}");
    pointer(h, away, false);
    frames(h, 800);
    let after = h.screenshot(&format!("{name}-after"));
    assert_eq!(differing(&dark, &after, around(at)), 0, "{name}");
}

#[test]
fn dividers_and_the_sidebar_glow_as_they_resize() {
    let Some(address) = common::server() else {
        return;
    };
    let control = common::connect(&address);
    let sessions = Sessions::create(&control, "rexia-resize-glow");
    let mut h = Harness::open(&address, &sessions.ids[0], WIDTH, HEIGHT);
    h.wait("a prompt", |m| {
        (!focused_text(m).trim().is_empty()).then_some(())
    });
    h.run("pane.split.right", Value::Null);
    let ratio = |h: &mut Harness| {
        h.wait("two panes", |m| {
            Some(m.view()?.active_window()?.dividers().first()?.ratio)
        })
    };
    let before = ratio(&mut h);
    let area = h.workspace(|ws| ws.pane_area());
    let away = point(area.left() + px(150.), px(500.));

    // Between the panes.
    let divider = point(area.left() + area.size.width * before as f32, px(300.));
    glows(&mut h, "glow-divider", divider, away);
    pointer(&mut h, divider, false);
    press(&mut h, divider);
    let to = divider + point(px(-100.), px(20.));
    pointer(&mut h, to, true);
    frames(&mut h, 100);
    pointer(&mut h, to, true);
    h.screenshot("glow-divider-dragged");
    release(&mut h, to);
    let expected = before - f64::from(100. / f32::from(area.size.width));
    h.wait("the panes resized", |m| {
        let ratio = m.view()?.active_window()?.dividers().first()?.ratio;
        ((ratio - expected).abs() < 0.02).then_some(())
    });

    // The docked sidebar's edge.
    let edge = point(area.left(), px(300.));
    glows(&mut h, "glow-sidebar", edge, away);

    // Floating, its own border glows, and it resizes there.
    settings(&mut h, |s| {
        s.interface.sidebar_behavior = SidebarBehavior::Hover;
    });
    pointer(&mut h, point(px(4.), px(500.)), false);
    frames(&mut h, 600);
    let float = |h: &mut Harness| {
        h.wait_ui("the floating sidebar", |ws| {
            ws.element_bounds("sidebar-float")
        })
    };
    let start = float(&mut h);
    let edge = point(start.right(), px(300.));
    glows(&mut h, "glow-floating", edge, point(px(100.), px(700.)));
    pointer(&mut h, edge, false);
    press(&mut h, edge);
    pointer(&mut h, edge + point(px(30.), px(0.)), true);
    pointer(&mut h, edge + point(px(60.), px(0.)), true);
    let wider = float(&mut h);
    assert!((wider.size.width - start.size.width - px(60.)).abs() < px(2.));
    // Past its widest, it stays while it's held.
    pointer(&mut h, edge + point(px(600.), px(0.)), true);
    frames(&mut h, 100);
    assert!(h.workspace(|ws| ws.sidebar_revealed()));
    let to = edge + point(px(60.), px(0.));
    pointer(&mut h, to, true);
    release(&mut h, to);
    let kept = h.workspace(|ws| ws.settings.interface.sidebar_width);
    assert!((kept - 320.).abs() < 2., "{kept}");
    drop(sessions);
}
