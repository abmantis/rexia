//! Pane headers shown on hover float over their panes, against a real Rex server named by
//! REXIA_TEST_SERVER.
mod common;

use common::{Harness, Sessions, focused_text};
use gpui::{Bounds, Modifiers, MouseExitEvent, MouseMoveEvent, Pixels, PlatformInput, point, px};
use rexia::settings::{PaneHeaders, SidebarBehavior};
use serde_json::Value;

const WIDTH: f32 = 1280.;
const HEIGHT: f32 = 800.;

fn pointer(h: &mut Harness, x: f32, y: f32) {
    h.input(PlatformInput::MouseMove(MouseMoveEvent {
        position: point(px(x), px(y)),
        pressed_button: None,
        modifiers: Modifiers::default(),
    }));
}

fn frames(h: &mut Harness, ms: u64) {
    for _ in 0..ms / 16 {
        std::thread::sleep(std::time::Duration::from_millis(16));
        h.pump();
    }
}

fn shown(h: &mut Harness, block: &str) -> bool {
    h.workspace(|ws| ws.header_shown(block))
}

/// The focused pane's terminal size, in columns and rows.
fn grid(h: &mut Harness, block: &str) -> (u16, u16) {
    h.wait("the terminal's frame", |m| {
        let frame = m.panes.get(block)?.snapshot().frame?;
        Some((frame.cols, frame.rows))
    })
}

/// How many pixels clearly differ between two screenshots inside `area`.
fn differing(a: &std::path::Path, b: &std::path::Path, area: Bounds<Pixels>) -> usize {
    let (a, b) = (
        image::open(a).unwrap().to_rgba8(),
        image::open(b).unwrap().to_rgba8(),
    );
    let scale = a.width() as f32 / WIDTH;
    let at = |v: Pixels| (f32::from(v) * scale) as u32;
    let columns = at(area.left())..at(area.right());
    (at(area.top())..at(area.bottom()))
        .flat_map(|y| columns.clone().map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let (a, b) = (a.get_pixel(x, y), b.get_pixel(x, y));
            (0..3).any(|c| a[c].abs_diff(b[c]) > 2)
        })
        .count()
}

#[test]
fn a_header_on_hover_floats_over_the_top_of_its_pane() {
    let Some(address) = common::server() else {
        return;
    };
    let control = common::connect(&address);
    let sessions = Sessions::create(&control, "rexia-pane-headers");
    let mut settings = common::test_settings(&address);
    settings.interface.pane_headers = PaneHeaders::Hover;
    settings.interface.sidebar_opacity = 0.5;
    settings
        .interface
        .set_sidebar_behavior(SidebarBehavior::Hover);
    let state = common::test_state(&sessions.ids[0]);
    let mut h = Harness::open_with(settings, state, WIDTH, HEIGHT);
    h.wait("a prompt", |m| {
        (!focused_text(m).trim().is_empty()).then_some(())
    });
    let focused =
        |m: &rexia::rex::host::HostModel| m.view()?.active_window()?.focused_block_id.clone();
    let left = h.wait("the first pane", focused);
    h.run("pane.split.right", Value::Null);
    let right = h.wait("the second pane", |m| focused(m).filter(|f| *f != left));
    h.wait("its prompt", |m| {
        (!focused_text(m).trim().is_empty()).then_some(())
    });
    // Rows of text for the header to blur.
    h.type_text("sh -c 'for i in $(seq 99); do echo row $i of some text to blur; done'");
    h.press("enter");
    h.wait("text at the pane's top", |m| {
        focused_text(m).contains("row 99 of").then_some(())
    });
    let area = h.workspace(|ws| ws.pane_area());
    let (top, x) = (f32::from(area.top()), f32::from(area.left()) + 960.);

    // Over the pane, but not near its top: nothing, and no room is kept for the header.
    pointer(&mut h, x, top + 300.);
    frames(&mut h, 300);
    assert!(!shown(&mut h, &right));
    let size = grid(&mut h, &right);
    let without = h.screenshot("pane-header-away");

    // Near the top, only that pane's shows, and the terminal keeps its size.
    pointer(&mut h, x, top + 10.);
    assert!(shown(&mut h, &right));
    assert!(!shown(&mut h, &left));
    frames(&mut h, 300);
    assert_eq!(grid(&mut h, &right), size, "it doesn't resize the terminal");
    gpui_wgpu::set_backdrop_blur_style(Some(gpui_wgpu::BlurStyle {
        passes: 3,
        offset: 3.,
        noise: 0.,
        saturation: 1.,
        brightness: 1.,
        contrast: 1.,
    }));
    let blurred = h.screenshot("pane-header-near");
    let title = h
        .workspace(|ws| ws.element_bounds(&format!("header:{right}")))
        .unwrap();
    gpui_wgpu::set_backdrop_blur_style(None);
    let clear = h.screenshot("pane-header-unblurred");
    assert!(
        differing(&blurred, &clear, title) > 500,
        "it blurs the pane"
    );
    let mut below = title;
    below.origin.y = title.bottom() + px(4.);
    below.size.height = px(500.);
    assert_eq!(
        differing(&blurred, &without, below),
        0,
        "the terminal under it doesn't move"
    );

    // Typing leaves it there, though GPUI's hover styles stop at a key press.
    h.type_text("echo typed");
    frames(&mut h, 300);
    assert!(shown(&mut h, &right), "typing doesn't hide it");
    assert!(differing(&h.screenshot("pane-header-typing"), &without, title) > 500);

    // It stays while the pointer is on it or just past it, and goes once it's clear.
    pointer(&mut h, x, top + 34.);
    assert!(shown(&mut h, &right));
    pointer(&mut h, x, top + 60.);
    assert!(!shown(&mut h, &right));
    // Across to the other pane's top, and out of the window.
    pointer(&mut h, f32::from(area.left()) + 300., top + 10.);
    assert!(shown(&mut h, &left));
    h.input(PlatformInput::MouseExited(MouseExitEvent {
        position: point(px(300.), px(-1.)),
        pressed_button: None,
        modifiers: Modifiers::default(),
    }));
    assert!(!shown(&mut h, &left), "leaving the window hides it");

    // Resting on the title opens the pane's card, and moving onto the card keeps both.
    // The card opens below and right of the pointer, where there's room for it.
    let x = x - 100.;
    pointer(&mut h, x, top + 14.);
    pointer(&mut h, x + 1., top + 14.);
    // GPUI's test clock moves only when told to.
    h.cx.advance_clock(std::time::Duration::from_millis(700));
    h.pump();
    let card = h.cx.update(|cx| {
        cx.try_global::<rexia::ui::workspace::hover_card::ShownCard>()
            .is_some_and(|card| card.target.is_some())
    });
    assert!(card, "the header's hover card");
    pointer(&mut h, x + 40., top + 28.);
    frames(&mut h, 200);
    h.screenshot("pane-header-card");
    assert!(shown(&mut h, &right), "the card keeps its header");
    pointer(&mut h, x, top + 500.);
    frames(&mut h, 300);
    assert!(!shown(&mut h, &right));

    // Reveal Pane Header floats it too, and a frame can blur both it and the sidebar.
    pointer(&mut h, 4., 400.);
    h.run("client.pane_header.reveal", Value::Null);
    frames(&mut h, 300);
    assert!(shown(&mut h, &right) || shown(&mut h, &left));
    assert_eq!(grid(&mut h, &right), size);
    assert!(h.workspace(|ws| ws.sidebar_revealed()));
    let block = if shown(&mut h, &right) { &right } else { &left };
    let title = h
        .workspace(|ws| ws.element_bounds(&format!("header:{block}")))
        .unwrap();
    let sidebar = h
        .workspace(|ws| ws.element_bounds("sidebar-float"))
        .unwrap();
    let clear = h.screenshot("pane-header-sidebar-unblurred");
    gpui_wgpu::set_backdrop_blur_style(Some(gpui_wgpu::BlurStyle {
        passes: 3,
        offset: 3.,
        noise: 0.,
        saturation: 1.,
        brightness: 1.,
        contrast: 1.,
    }));
    let blurred = h.screenshot("pane-header-sidebar");
    gpui_wgpu::set_backdrop_blur_style(None);
    let (header, panel) = (
        differing(&blurred, &clear, title),
        differing(&blurred, &clear, sidebar),
    );
    println!("both blurred: {header} pixels in the header, {panel} in the sidebar");
    assert!(header > 100 && panel > 100);
    drop(sessions);
}
