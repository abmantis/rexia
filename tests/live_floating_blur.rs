//! What's behind a translucent floating pane is blurred, against a real Rex server named by
//! REXIA_TEST_SERVER.
mod common;

use common::{Harness, Sessions, differing, focused_text};
use gpui::{point, px, size};
use serde_json::Value;

/// Screenshots with the blur and without it, of a window drawn anew for each.
fn shots(h: &mut Harness, name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    gpui_wgpu::set_backdrop_blur_style(Some(common::BLUR));
    let blurred = h.screenshot(&format!("{name}-blurred"));
    gpui_wgpu::set_backdrop_blur_style(None);
    (blurred, h.screenshot(&format!("{name}-clear")))
}

#[test]
fn a_translucent_floating_pane_blurs_the_panes_under_it() {
    let Some(address) = common::server() else {
        return;
    };
    let control = common::connect(&address);
    let sessions = Sessions::create(&control, "rexia-floating-blur");
    let mut settings = common::test_settings(&address);
    settings.interface.active_pane_opacity = 0.5;
    settings.interface.inactive_pane_opacity = 0.5;
    settings.interface.animation = rexia::settings::AnimationStyle::Off;
    let state = common::test_state(&sessions.ids[0]);
    let mut h = Harness::open_with(settings, state, 1100., 800.);
    h.wait("a prompt", |m| {
        (!focused_text(m).trim().is_empty()).then_some(())
    });
    h.type_text("sh -c 'for i in $(seq 999); do printf \"row %s of text \" $i; done'");
    h.press("enter");
    h.wait("text to blur", |m| {
        focused_text(m).contains("row 990 of").then_some(())
    });
    h.run("pane.new_floating", Value::Null);
    let floating = h.wait("the floating pane", |m| {
        let pane = m
            .view()?
            .active_window()?
            .panes()
            .into_iter()
            .find(|p| p.floating.is_some())?;
        let text = m.panes.get(&pane.block_id)?.snapshot().frame?.line_text(0);
        (!text.is_empty()).then_some(pane.block_id)
    });
    // Its shell settles, so only the blur tells the screenshots apart.
    std::thread::sleep(std::time::Duration::from_millis(500));
    h.pump();

    let pane = h.workspace(|ws| ws.pane_bounds(&floating)).unwrap();
    let area = h.workspace(|ws| ws.pane_area());
    let above = gpui::Bounds::new(
        area.origin,
        size(area.size.width, pane.top() - area.top() - px(4.)),
    );
    let inside = gpui::Bounds::new(
        pane.origin + point(px(12.), px(40.)),
        size(pane.size.width - px(24.), pane.size.height - px(52.)),
    );
    let (blurred, clear) = shots(&mut h, "floating-pane");
    let (behind, outside) = (
        differing(&blurred, &clear, inside),
        differing(&blurred, &clear, above),
    );
    println!("floating pane: {behind} pixels differ in it, {outside} outside it");
    assert!(behind > 5000, "the panes behind it are blurred");
    assert_eq!(outside, 0, "and nothing else");

    // Opaque, nothing behind it shows, so there's nothing to blur.
    let window = h.window;
    h.cx.update(|cx| {
        window
            .update(cx, |ws, _, cx| {
                ws.update_settings(
                    |s| {
                        s.interface.active_pane_opacity = 1.;
                        s.interface.inactive_pane_opacity = 1.;
                    },
                    cx,
                )
            })
            .unwrap()
    });
    let (blurred, clear) = shots(&mut h, "floating-pane-opaque");
    assert_eq!(differing(&blurred, &clear, pane), 0);
    drop(sessions);
}
