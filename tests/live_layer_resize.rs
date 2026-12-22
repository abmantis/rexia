//! Floating windows resize by their edges and corners, against a real Rex server named by
//! REXIA_TEST_SERVER. The border glows near the pointer while it's on one.
mod common;

use common::{Harness, Sessions, differing, focused_text};
use gpui::{
    Bounds, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, point, px, size,
};
use rexia::rex::view::Rect;
use serde_json::Value;
use std::time::{Duration, Instant};

fn pointer(h: &mut Harness, position: Point<Pixels>, pressed: bool) {
    h.input(PlatformInput::MouseMove(MouseMoveEvent {
        position,
        pressed_button: pressed.then_some(MouseButton::Left),
        modifiers: Modifiers::default(),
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

fn drag(h: &mut Harness, from: Point<Pixels>, by: Point<Pixels>) {
    pointer(h, from, false);
    h.input(PlatformInput::MouseDown(MouseDownEvent {
        button: MouseButton::Left,
        position: from,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    }));
    for step in 1..=4 {
        pointer(h, from + by * (step as f32 / 4.), true);
    }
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

/// Where the window is drawn, its gap included.
fn frame(h: &mut Harness, layer: &str) -> Bounds<Pixels> {
    let key = format!("layer:{layer}");
    h.wait_ui(&key, |ws| ws.element_bounds(&key))
}

/// Wait for the server to have the window about where it's drawn.
fn agreed(h: &mut Harness, layer: &str, drawn: Bounds<Pixels>) -> Rect {
    let area = h.workspace(|ws| ws.pane_area());
    h.wait("the server to take the bounds", |m| {
        let window = m.view()?.active_window()?;
        let layer = window
            .layers
            .iter()
            .find(|each| each.layer_id.as_deref() == Some(layer))?;
        let rect = layer.rect();
        let width = area.size.width * rect.w as f32;
        let height = area.size.height * rect.h as f32;
        let close = |a: Pixels, b: Pixels| (a - b).abs() < px(1.);
        (close(width, drawn.size.width) && close(height, drawn.size.height)).then_some(rect)
    })
}

#[test]
fn floating_windows_resize_by_edges_and_corners() {
    let Some(address) = common::server() else {
        return;
    };
    let control = common::connect(&address);
    let sessions = Sessions::create(&control, "rexia-layer-resize");
    let mut h = Harness::open(&address, &sessions.ids[0], 1200., 800.);
    h.wait("a prompt", |m| {
        (!focused_text(m).trim().is_empty()).then_some(())
    });
    h.run("pane.new_floating", Value::Null);
    let layer = h.wait("a floating window", |m| {
        let panes = m.view()?.active_window()?.panes();
        panes.into_iter().find_map(|pane| pane.floating)
    });
    frames(&mut h, 500);
    let start = frame(&mut h, &layer);

    // On an edge, the border near the pointer lights up, and the light follows it.
    pointer(&mut h, start.center(), false);
    frames(&mut h, 400);
    let dark = h.screenshot("layer-resize-away");
    let edge = point(start.right() - px(4.), start.center().y);
    let around = |at: Point<Pixels>| Bounds::centered_at(at, size(px(40.), px(40.)));
    let upper = edge - point(px(0.), start.size.height / 2. - px(40.));
    pointer(&mut h, edge, false);
    frames(&mut h, 400);
    let glowing = h.screenshot("layer-resize-glow");
    let near = differing(&dark, &glowing, around(edge));
    assert!(near > 1000);
    assert!(differing(&dark, &glowing, around(upper)) < near / 10);
    let mut far_side = start;
    far_side.size.width = px(12.);
    assert_eq!(differing(&dark, &glowing, far_side), 0);
    pointer(&mut h, upper, false);
    let followed = h.screenshot("layer-resize-followed");
    assert!(differing(&dark, &followed, around(upper)) > 1000);
    assert!(differing(&dark, &followed, around(edge)) < near / 10);

    // Clear of the edge, it goes dark again.
    pointer(&mut h, start.center(), false);
    frames(&mut h, 400);
    let after = h.screenshot("layer-resize-left");
    assert_eq!(differing(&dark, &after, around(upper)), 0);

    // The right edge moves alone.
    drag(&mut h, edge, point(px(-120.), px(50.)));
    let drawn = frame(&mut h, &layer);
    assert!((drawn.size.width - (start.size.width - px(120.))).abs() < px(1.));
    assert_eq!(drawn.origin, start.origin);
    assert_eq!(drawn.size.height, start.size.height);
    release(&mut h, edge + point(px(-120.), px(50.)));
    // Waiting on the server, it doesn't go back.
    assert_eq!(frame(&mut h, &layer), drawn);
    agreed(&mut h, &layer, drawn);

    // A corner moves two edges and leaves the far corner be.
    let corner = drawn.origin + point(px(5.), px(5.));
    let by = point(px(-40.), px(30.));
    drag(&mut h, corner, by);
    release(&mut h, corner + by);
    let moved = frame(&mut h, &layer);
    assert!((moved.left() - (drawn.left() - px(40.))).abs() < px(1.));
    assert!((moved.top() - (drawn.top() + px(30.))).abs() < px(1.));
    assert!((moved.bottom_right() - drawn.bottom_right()).magnitude() < 1.5);
    agreed(&mut h, &layer, moved);

    // However far it's dragged, it keeps a usable size.
    let corner = moved.bottom_right() - point(px(5.), px(5.));
    let by = point(px(-900.), px(-700.));
    drag(&mut h, corner, by);
    h.screenshot("layer-resize-least");
    release(&mut h, corner + by);
    let least = frame(&mut h, &layer);
    assert!((least.origin - moved.origin).magnitude() < 1.5);
    assert!(least.size.width > px(150.) && least.size.height > px(100.));
    agreed(&mut h, &layer, least);
    drop(sessions);
}
