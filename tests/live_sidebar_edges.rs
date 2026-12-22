//! The sidebar along each edge of the window and its behaviors, against a real Rex server
//! named by REXIA_TEST_SERVER. Where the panes are drawn shows where the sidebar went.
mod common;

use common::{Harness, Sessions, focused_text};
use gpui::{AnyWindowHandle, Modifiers, MouseMoveEvent, PlatformInput, point, px};
use rexia::settings::{PaneHeaders, Settings, SidebarBehavior, SidebarEdge};
use serde_json::Value;

const WIDTH: f32 = 1280.;
const HEIGHT: f32 = 800.;

fn settings(h: &mut Harness, change: impl FnOnce(&mut Settings) + 'static) {
    let window = h.window;
    h.cx.update(|cx| {
        window
            .update(cx, |ws, _, cx| ws.update_settings(change, cx))
            .unwrap()
    });
    h.pump();
}

/// The panes' area once it has settled after a change: (left, top, right, bottom).
fn panes(
    h: &mut Harness,
    what: &str,
    check: impl Fn(f32, f32, f32, f32) -> bool,
) -> (f32, f32, f32, f32) {
    h.wait_ui(what, |ws| {
        let area = ws.pane_area();
        let (x, y) = (f32::from(area.origin.x), f32::from(area.origin.y));
        let right = x + f32::from(area.size.width);
        let bottom = y + f32::from(area.size.height);
        check(x, y, right, bottom).then_some((x, y, right, bottom))
    })
}

fn pointer(h: &mut Harness, x: f32, y: f32) {
    let handle: AnyWindowHandle = h.window.into();
    h.cx.update_window(handle, |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(x), px(y)),
                pressed_button: None,
                modifiers: Modifiers::default(),
            }),
            cx,
        );
    })
    .unwrap();
    h.pump();
}

/// Let the glow's springs run for about `ms` milliseconds of frames.
fn frames(h: &mut Harness, ms: u64) {
    for _ in 0..ms / 16 {
        std::thread::sleep(std::time::Duration::from_millis(16));
        h.pump();
    }
}

/// How many pixels clearly differ between two screenshots inside `area`, given in window
/// coordinates as x, y, width, height.
fn differing(a: &std::path::Path, b: &std::path::Path, area: (f32, f32, f32, f32)) -> usize {
    let (a, b) = (
        image::open(a).unwrap().to_rgba8(),
        image::open(b).unwrap().to_rgba8(),
    );
    let scale = a.width() as f32 / WIDTH;
    let (x, y, w, h) = area;
    let pixels = |v: f32| (v * scale) as u32;
    let mut count = 0;
    for py in pixels(y)..pixels(y + h) {
        for px in pixels(x)..pixels(x + w) {
            // Copying the strip and drawing it back may round a channel by one.
            let (pa, pb) = (a.get_pixel(px, py).0, b.get_pixel(px, py).0);
            if pa.iter().zip(pb).any(|(x, y)| x.abs_diff(y) > 8) {
                count += 1;
            }
        }
    }
    count
}

fn revealed(h: &mut Harness) -> bool {
    h.workspace(|ws| ws.sidebar_revealed())
}

/// The selected session's tabs, as the sidebar draws them.
fn tab_bounds(h: &mut Harness, what: &str) -> Vec<gpui::Bounds<gpui::Pixels>> {
    h.wait_ui(what, |ws| {
        let model = ws.model();
        let view = model.view()?;
        let bounds: Option<Vec<_>> = view
            .windows
            .iter()
            .map(|w| ws.element_bounds(&format!("side-tab:{}", w.id())))
            .collect();
        bounds.filter(|b| b.len() > 1)
    })
}

#[test]
fn the_sidebar_lies_along_any_edge_and_shows_three_ways() {
    let Some(address) = common::server() else {
        return;
    };
    let control = common::connect(&address);
    let sessions = Sessions::create(&control, "rexia-sidebar-edges");
    let session = sessions.ids[0].clone();
    let mut h = Harness::open(&address, &session, WIDTH, HEIGHT);
    h.wait("a prompt", |m| {
        (!focused_text(m).trim().is_empty()).then_some(())
    });
    h.run("client.tab.new", Value::Null);
    h.wait("two tabs", |m| (m.view()?.windows.len() == 2).then_some(()));

    // Left: the sidebar beside the panes, which reach the window's top; no toolbar.
    let left = panes(&mut h, "panes beside a left sidebar", |x, y, _, _| {
        y < 10. && x >= 260.
    });
    println!("left: panes at {left:?}");
    assert!(h.workspace(|ws| ws.element_bounds("toolbar-session-label").is_none()));
    let tabs = tab_bounds(&mut h, "tabs down the sidebar");
    assert!(tabs[1].top() > tabs[0].top(), "tabs run down a side");
    h.screenshot("sidebar-left");

    settings(&mut h, |s| s.interface.sidebar_edge = SidebarEdge::Right);
    let right = panes(&mut h, "panes beside a right sidebar", |x, y, r, _| {
        y < 10. && x < 10. && r <= WIDTH - 260.
    });
    println!("right: panes at {right:?}");

    // Top: one row across, the panes below it, and the tabs side by side.
    settings(&mut h, |s| s.interface.sidebar_edge = SidebarEdge::Top);
    let top = panes(&mut h, "panes under a top sidebar", |x, y, r, _| {
        x < 10. && r > WIDTH - 10. && (30. ..80.).contains(&y)
    });
    println!("top: panes at {top:?}");
    let tabs = tab_bounds(&mut h, "tabs across the top");
    assert!(tabs[1].left() > tabs[0].right() - px(1.), "tabs run across");
    assert_eq!(tabs[1].top(), tabs[0].top());
    assert!(
        tabs[0].bottom() < px(top.1 + 1.),
        "the tabs are above the panes"
    );
    h.screenshot("sidebar-top");

    settings(&mut h, |s| s.interface.sidebar_edge = SidebarEdge::Bottom);
    let bottom = panes(&mut h, "panes over a bottom sidebar", |_, y, _, b| {
        y < 10. && (HEIGHT - 80.0..HEIGHT - 30.).contains(&b)
    });
    println!("bottom: panes at {bottom:?}");
    let tabs = tab_bounds(&mut h, "tabs along the bottom");
    assert!(
        tabs[0].top() > px(bottom.3 - 1.),
        "the tabs are below the panes"
    );
    h.screenshot("sidebar-bottom");

    // Toggle Sidebar Position crosses to a side and back to the edge it came from.
    h.run("client.tab_style.toggle", Value::Null);
    let side = h.workspace(|ws| ws.settings.interface.sidebar_edge);
    assert!(!side.horizontal(), "toggled to a side: {side:?}");
    h.run("client.tab_style.toggle", Value::Null);
    assert_eq!(
        h.workspace(|ws| ws.settings.interface.sidebar_edge),
        SidebarEdge::Bottom
    );

    // On hover, along the left: the panes take the whole window, the edge glows as the
    // pointer nears it, and the sidebar floats in once it's within the reveal distance.
    settings(&mut h, |s| {
        s.interface.sidebar_edge = SidebarEdge::Left;
        s.interface.sidebar_behavior = SidebarBehavior::Hover;
        s.interface.reveal_distance = 24.;
    });
    panes(&mut h, "panes across the window", |x, y, _, _| {
        x < 10. && y < 10.
    });
    // Text all down the pane, so the panes bending under the glow shows.
    h.type_text("cat /etc/services");
    h.press("enter");
    h.wait("text down the pane", |m| {
        (focused_text(m)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .count()
            > 30)
            .then_some(())
    });
    pointer(&mut h, 600., 400.);
    assert!(!revealed(&mut h));
    assert_eq!(h.workspace(|ws| ws.sidebar_glow()), 0., "no glow far away");
    // Where the glow starts is a setting.
    pointer(&mut h, 250., 400.);
    assert_eq!(h.workspace(|ws| ws.sidebar_glow()), 0., "not yet at 250 px");
    settings(&mut h, |s| s.interface.glow_distance = 300.);
    pointer(&mut h, 251., 400.);
    assert!(
        h.workspace(|ws| ws.sidebar_glow()) > 0.,
        "a farther glow distance reaches it"
    );
    settings(&mut h, |s| s.interface.glow_distance = 96.);
    pointer(&mut h, 600., 400.);
    pointer(&mut h, 60., 400.);
    let glow = h.workspace(|ws| ws.sidebar_glow());
    assert!(glow > 0. && glow < 1., "a glow nearer the edge: {glow}");
    assert!(!revealed(&mut h));
    frames(&mut h, 600);
    let bent = h.screenshot("sidebar-glow");
    settings(&mut h, |s| s.interface.bend_under_glow = false);
    frames(&mut h, 100);
    let flat = h.screenshot("sidebar-glow-flat");
    let under = differing(&bent, &flat, (0., 340., 80., 120.));
    // The swell's tail reaches about 330 px either side of the pointer at this strength.
    let away = differing(&bent, &flat, (0., 745., 80., 45.));
    let elsewhere = differing(&bent, &flat, (600., 300., 200., 200.));
    // The colors split without the bend as well as with it, and only under the swell.
    settings(&mut h, |s| s.interface.aberration_under_glow = false);
    frames(&mut h, 100);
    let plain = h.screenshot("sidebar-glow-plain");
    let split = differing(&flat, &plain, (0., 340., 80., 120.));
    let split_away = differing(&flat, &plain, (0., 745., 80., 45.))
        + differing(&flat, &plain, (80., 0., WIDTH - 80., HEIGHT));
    println!("aberration: {split} pixels differ under the swell, {split_away} away from it");
    assert!(split > 200, "colors split under the swell");
    assert_eq!(split_away, 0, "and nowhere else");
    settings(&mut h, |s| s.interface.bend_under_glow = true);
    frames(&mut h, 100);
    h.screenshot("sidebar-glow-bent-only");
    settings(&mut h, |s| s.interface.aberration_under_glow = true);
    println!(
        "bend: {under} pixels differ under the swell, {away} away from it, {elsewhere} elsewhere"
    );
    assert!(under > 200, "the panes bend under the swell");
    assert_eq!(away, 0, "and nowhere else");
    // Down the edge, the light changes from one row to the next without steps.
    let image = image::open(&plain).unwrap().to_rgba8();
    let light: Vec<i32> = (500..1100)
        .map(|y| {
            image.get_pixel(1, y).0[..3]
                .iter()
                .map(|c| i32::from(*c))
                .sum()
        })
        .collect();
    let brightest = light.iter().max().unwrap() - light.iter().min().unwrap();
    let step = light.windows(2).map(|w| (w[1] - w[0]).abs()).max().unwrap();
    println!("glow: {brightest} levels brighter at the swell, {step} at most between rows");
    assert!(brightest > 60 && step <= 5);
    // Sliding along the edge, the swell trails the pointer, stretched out behind it.
    for y in [440., 480., 520., 560.] {
        pointer(&mut h, 60., y);
        frames(&mut h, 16);
    }
    h.screenshot("sidebar-glow-moving");
    frames(&mut h, 800);
    h.screenshot("sidebar-glow-settled");
    pointer(&mut h, 20., 400.);
    assert!(revealed(&mut h), "within the reveal distance it floats in");
    // It slides in from the edge, starting past it, and settles inset from it.
    frames(&mut h, 32);
    let sliding = h.wait_ui("the sliding sidebar", |ws| {
        ws.element_bounds("sidebar-float")
    });
    h.screenshot("sidebar-sliding-in");
    assert!(
        sliding.left() < px(0.),
        "it starts past the edge: {sliding:?}"
    );
    frames(&mut h, 500);
    let float = h.wait_ui("the floating sidebar", |ws| {
        ws.element_bounds("sidebar-float")
    });
    assert!(float.left() > px(0.), "it floats inset from the edge");
    panes(&mut h, "panes still across the window", |x, _, _, _| {
        x < 10.
    });
    h.screenshot("sidebar-hover");
    pointer(&mut h, 150., 400.);
    assert!(revealed(&mut h), "it stays while the pointer is on it");

    // Translucent, it shows the panes behind it blurred, as the compositor would.
    settings(&mut h, |s| s.interface.sidebar_opacity = 0.5);
    gpui_wgpu::set_backdrop_blur_style(Some(gpui_wgpu::BlurStyle {
        passes: 3,
        offset: 3.,
        noise: 0.,
        saturation: 1.,
        brightness: 1.,
        contrast: 1.,
    }));
    frames(&mut h, 100);
    let blurred = h.screenshot("sidebar-hover-blurred");
    gpui_wgpu::set_backdrop_blur_style(None);
    // Settings applying again draws the window anew.
    settings(&mut h, |s| s.interface.sidebar_opacity = 0.5);
    frames(&mut h, 100);
    let clear = h.screenshot("sidebar-hover-unblurred");
    let panel = differing(&blurred, &clear, (40., 300., 200., 300.));
    let outside = differing(&blurred, &clear, (400., 100., 600., 600.));
    println!("blur: {panel} pixels differ in the panel, {outside} outside it");
    assert!(panel > 1000, "the panes behind the panel are blurred");
    assert_eq!(outside, 0, "and nothing else");
    settings(&mut h, |s| s.interface.sidebar_opacity = 1.);
    pointer(&mut h, 800., 400.);
    assert!(!revealed(&mut h), "leaving it hides it");
    frames(&mut h, 32);
    assert!(
        h.workspace(|ws| ws.element_bounds("sidebar-float"))
            .is_some(),
        "it slides out rather than vanishing"
    );
    frames(&mut h, 600);
    let swell = h.workspace(|ws| ws.sidebar_swell());
    assert!(swell < 0.01, "no swell is left behind: {swell}");

    // Moving while it slides in doesn't make it flicker: onto where it will rest, it
    // stays; away from it, it stays until it's in, then hides once.
    pointer(&mut h, 20., 400.);
    assert!(revealed(&mut h));
    for x in [60., 120., 180.] {
        pointer(&mut h, x, 400.);
        frames(&mut h, 16);
        assert!(revealed(&mut h), "moving onto it as it slides in, at {x}");
    }
    frames(&mut h, 500);
    pointer(&mut h, 800., 400.);
    assert!(!revealed(&mut h));
    frames(&mut h, 500);
    pointer(&mut h, 20., 400.);
    assert!(revealed(&mut h));
    pointer(&mut h, 800., 400.);
    frames(&mut h, 16);
    assert!(
        revealed(&mut h),
        "it finishes sliding in rather than turning back"
    );
    frames(&mut h, 600);
    // Timers run on the test's clock, which only moves when told to.
    h.cx.advance_clock(std::time::Duration::from_millis(600));
    h.pump();
    assert!(!revealed(&mut h), "then hides, the pointer having left");
    frames(&mut h, 500);

    // Along the bottom, the distance is from the bottom edge.
    settings(&mut h, |s| s.interface.sidebar_edge = SidebarEdge::Bottom);
    pointer(&mut h, 600., 20.);
    assert!(!revealed(&mut h), "the top edge isn't the sidebar's");
    pointer(&mut h, 600., HEIGHT - 10.);
    assert!(revealed(&mut h), "the bottom edge reveals it");
    h.screenshot("sidebar-hover-bottom");
    pointer(&mut h, 600., 300.);
    assert!(!revealed(&mut h));

    // Hidden: only Reveal Sidebar shows it, and it holds for a moment wherever the pointer is.
    settings(&mut h, |s| {
        s.interface.sidebar_behavior = SidebarBehavior::Hidden
    });
    pointer(&mut h, 600., HEIGHT - 2.);
    assert!(
        !revealed(&mut h),
        "the edge doesn't reveal a hidden sidebar"
    );
    h.run("client.toolbar.reveal", Value::Null);
    assert!(revealed(&mut h));
    pointer(&mut h, 600., 300.);
    assert!(revealed(&mut h), "a revealed sidebar holds for a moment");
    h.press("ctrl-alt-shift-t");
    assert!(!revealed(&mut h), "revealing again hides it");

    // The Sidebar behavior shortcut: from Hidden to Always, and back.
    let behavior = |h: &mut Harness| h.workspace(|ws| ws.settings.interface.sidebar_behavior);
    let shortcut = "client.setting.interface.sidebar_behavior";
    h.run(shortcut, Value::Null);
    assert_eq!(behavior(&mut h), SidebarBehavior::Always);
    h.run(shortcut, Value::Null);
    assert_eq!(behavior(&mut h), SidebarBehavior::Hidden);
    // Always by choice, it goes to what Shortcut switches to says.
    settings(&mut h, |s| {
        s.interface.set_sidebar_behavior(SidebarBehavior::Always);
        s.interface.sidebar_toggle_behavior = SidebarBehavior::Hover;
    });
    h.run(shortcut, Value::Null);
    assert_eq!(behavior(&mut h), SidebarBehavior::Hover);
    h.run(shortcut, Value::Null);
    assert_eq!(behavior(&mut h), SidebarBehavior::Always);

    // Pane headers: a hidden header shows for the focused pane on Reveal Pane Header.
    settings(&mut h, |s| {
        s.interface.sidebar_behavior = SidebarBehavior::Always;
        s.interface.pane_headers = PaneHeaders::Hidden;
    });
    let block = h.wait("the focused pane", |m| {
        m.view()?.active_window()?.focused_block_id.clone()
    });
    assert!(!h.workspace(|ws| ws.header_shown(&block)));
    h.press("ctrl-alt-shift-h");
    assert!(h.workspace(|ws| ws.header_shown(&block)));
    println!("pane header: hidden, then revealed for {block}");
    drop(sessions);
}

#[test]
fn a_floating_sidebar_covers_the_border_of_the_pane_under_it() {
    let Some(address) = common::server() else {
        return;
    };
    let control = common::connect(&address);
    let sessions = Sessions::create(&control, "rexia-sidebar-corner");
    let mut h = Harness::open(&address, &sessions.ids[0], WIDTH, HEIGHT);
    h.wait("a prompt", |m| {
        (!focused_text(m).trim().is_empty()).then_some(())
    });
    settings(&mut h, |s| {
        s.interface.sidebar_edge = SidebarEdge::Left;
        s.interface.sidebar_behavior = SidebarBehavior::Hover;
        s.interface.highlight_animation = rexia::settings::HighlightAnimation::Instant;
        // Only the terminal is under the sidebar's corner.
        s.interface.pane_headers = PaneHeaders::Hidden;
    });
    // The pane on the left has the highlight, along the edge the sidebar floats over.
    h.run("pane.split.right", Value::Null);
    h.wait("two panes", |m| {
        (m.view()?.active_window()?.panes().len() == 2).then_some(())
    });
    h.run("pane.focus.left", Value::Null);
    h.wait("the left one focused", |m| {
        let window = m.view()?.active_window()?;
        let panes = window.panes();
        let focused = panes
            .iter()
            .find(|p| window.focused_block_id.as_ref() == Some(&p.block_id))?;
        (focused.rect.x < 0.1).then_some(())
    });
    for style in [
        rexia::settings::PaneStyle::Comfortable,
        rexia::settings::PaneStyle::Compact,
    ] {
        settings(&mut h, move |s| s.interface.pane_style = style);
        pointer(&mut h, 600., 400.);
        frames(&mut h, 600);
        pointer(&mut h, 4., 400.);
        frames(&mut h, 600);
        assert!(revealed(&mut h));
        let float = h.wait_ui("the floating sidebar", |ws| {
            ws.element_bounds("sidebar-float")
        });
        let lit = h.screenshot("sidebar-corner");
        settings(&mut h, |s| s.interface.highlight_active_pane = false);
        frames(&mut h, 100);
        let unlit = h.screenshot("sidebar-corner-unlit");
        settings(&mut h, |s| s.interface.highlight_active_pane = true);
        let (left, top) = (f32::from(float.left()), f32::from(float.top()));
        let shows = differing(&lit, &unlit, (left, top, 40., 40.));
        println!("{style:?}: {shows} pixels of the highlight show at the sidebar's corner");
        assert_eq!(shows, 0);
        if style == rexia::settings::PaneStyle::Compact {
            // Here the corner lies over the black terminal, which nothing in the sidebar
            // should square off.
            let image = image::open(&lit).unwrap().to_rgba8();
            let scale = image.width() as f32 / WIDTH;
            let at = |v: f32| ((v + 2.) * scale) as u32;
            let outside = image.get_pixel(at(left), at(top)).0;
            assert!(outside[..3].iter().all(|c| *c < 12), "{outside:?}");
        }
    }
    drop(sessions);
}

#[test]
fn pane_headers_keep_the_pointer_from_a_hover_sidebar() {
    let Some(address) = common::server() else {
        return;
    };
    let control = common::connect(&address);
    let sessions = Sessions::create(&control, "rexia-sidebar-header");
    let mut h = Harness::open(&address, &sessions.ids[0], WIDTH, HEIGHT);
    let block = h.wait("the pane", |m| {
        m.view()?.active_window()?.focused_block_id.clone()
    });
    for (edge, island) in [
        (SidebarEdge::Left, "header"),
        (SidebarEdge::Right, "header-buttons"),
    ] {
        settings(&mut h, move |s| {
            s.interface.sidebar_edge = edge;
            s.interface.sidebar_behavior = SidebarBehavior::Hover;
            s.interface.reveal_distance = 24.;
        });
        pointer(&mut h, 600., 400.);
        frames(&mut h, 600);
        let key = format!("{island}:{block}");
        let island = h.wait_ui(&key, |ws| ws.element_bounds(&key));
        // On the island, and between it and the window's edge.
        let at_edge = if edge == SidebarEdge::Left {
            2.
        } else {
            WIDTH - 2.
        };
        let y = f32::from(island.center().y);
        for x in [f32::from(island.center().x), at_edge] {
            pointer(&mut h, x, y);
            assert!(!revealed(&mut h), "{edge:?} at {x}");
            assert_eq!(h.workspace(|ws| ws.sidebar_glow()), 0., "{edge:?} at {x}");
        }
        // Coming from the edge below, its glow goes too, slowly, rather than staying. A header
        // shown on hover keeps the pointer from the panes, but not from this.
        settings(&mut h, |s| s.interface.pane_headers = PaneHeaders::Hover);
        let near = if edge == SidebarEdge::Left {
            45.
        } else {
            WIDTH - 45.
        };
        pointer(&mut h, near, y + 40.);
        frames(&mut h, 400);
        assert!(h.workspace(|ws| ws.sidebar_swell()) > 0.2, "{edge:?}");
        pointer(&mut h, near, y);
        frames(&mut h, 48);
        pointer(&mut h, near, y - 1.);
        assert_eq!(h.workspace(|ws| ws.sidebar_glow()), 0., "{edge:?}");
        frames(&mut h, 1500);
        let swell = h.workspace(|ws| ws.sidebar_swell());
        assert!(swell < 0.01, "{edge:?}: {swell}");
        settings(&mut h, |s| s.interface.pane_headers = PaneHeaders::Always);
        // Further down, the edge glows and then brings the sidebar in as ever.
        let inward = if edge == SidebarEdge::Left { 58. } else { -58. };
        pointer(&mut h, at_edge + inward, y + 60.);
        assert!(h.workspace(|ws| ws.sidebar_glow()) > 0.);
        pointer(&mut h, at_edge, y + 60.);
        assert!(revealed(&mut h), "{edge:?}");
        frames(&mut h, 600);
        pointer(&mut h, 600., 400.);
        frames(&mut h, 600);
        assert!(!revealed(&mut h), "{edge:?}");
    }
    drop(sessions);
}
