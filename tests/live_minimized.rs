//! The chips of minimized floating windows, against a real Rex server named by
//! REXIA_TEST_SERVER: each shows its program's status, and on hover makes way for the
//! buttons that maximize, dock or close it, without changing size.
mod common;

use common::{Harness, Sessions, differing, focused_text};
use gpui::{
    Bounds, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, point, px,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn pointer(h: &mut Harness, position: Point<Pixels>) {
    h.input(PlatformInput::MouseMove(MouseMoveEvent {
        position,
        pressed_button: None,
        modifiers: Modifiers::default(),
    }));
    h.pump();
}

fn click(h: &mut Harness, position: Point<Pixels>) {
    pointer(h, position);
    h.input(PlatformInput::MouseDown(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    }));
    h.input(PlatformInput::MouseUp(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
    }));
}

/// Open a floating window, split in two if `split`, and minimize it. Its layer and panes.
fn minimized(h: &mut Harness, split: bool) -> (String, Vec<String>) {
    h.run("pane.new_floating", Value::Null);
    let (layer, block) = h.wait("a floating window", |m| {
        let panes = m.view()?.active_window()?.panes();
        let pane = panes.into_iter().find(|p| p.floating.is_some())?;
        Some((pane.floating?, pane.block_id))
    });
    if split {
        h.run("pane.split.right", json!({"block_id": block}));
    }
    let blocks = h.wait("its panes", |m| {
        let blocks = &m.view()?.active_window()?.layer_of(&block)?.blocks;
        let blocks: Vec<_> = blocks.iter().filter_map(|b| b.block_id.clone()).collect();
        (blocks.len() == 1 + usize::from(split)).then_some(blocks)
    });
    h.run("pane.minimize_floating", json!({"block_id": block}));
    h.wait("it minimized", |m| {
        (m.view()?.active_window()?.minimized_layers().len() == 1).then_some(())
    });
    (layer, blocks)
}

fn bounds(h: &mut Harness, part: &str, layer: &str) -> Bounds<Pixels> {
    let key = format!("{part}:{layer}");
    h.wait_ui(&key, |ws| ws.element_bounds(&key))
}

/// Click a chip's button: 0 maximizes, 1 docks and 2 closes.
fn press_button(h: &mut Harness, layer: &str, index: u8) {
    let buttons = bounds(h, "minimized-buttons", layer);
    let x = buttons.left() + px(11. + 24. * f32::from(index));
    click(h, point(x, buttons.center().y));
}

#[test]
fn chips_show_status_and_maximize_dock_or_close() {
    let Some(address) = common::server() else {
        return;
    };
    let control = common::connect(&address);
    let sessions = Sessions::create(&control, "rexia-minimized");
    let mut h = Harness::open(&address, &sessions.ids[0], 1000., 600.);
    h.wait("a prompt", |m| {
        (!focused_text(m).trim().is_empty()).then_some(())
    });
    let tiled = h.wait("the tiled pane", |m| {
        m.view()?.active_window()?.focused_block_id.clone()
    });

    // The buttons come up under the pointer without moving anything.
    let (layer, blocks) = minimized(&mut h, false);
    let chip = bounds(&mut h, "minimized", &layer);
    let buttons = bounds(&mut h, "minimized-buttons", &layer);
    pointer(&mut h, point(px(500.), px(200.)));
    let resting = h.screenshot("minimized");
    pointer(&mut h, chip.center());
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(400) {
        std::thread::sleep(Duration::from_millis(16));
        h.pump();
    }
    let hovered = h.screenshot("minimized-hover");
    assert!(differing(&resting, &hovered, buttons) > 50);
    assert_eq!(bounds(&mut h, "minimized", &layer), chip);

    press_button(&mut h, &layer, 0);
    h.wait("it maximized", |m| {
        let window = m.view()?.active_window()?;
        (window.zoomed_block_id.as_ref() == Some(&blocks[0])
            && window.minimized_layers().is_empty())
        .then_some(())
    });
    h.run("pane.zoom", json!({"block_id": blocks[0]}));
    h.run("pane.minimize_floating", json!({"block_id": blocks[0]}));
    h.wait("it minimized again", |m| {
        let window = m.view()?.active_window()?;
        (window.zoomed_block_id.is_none() && window.minimized_layers().len() == 1).then_some(())
    });

    press_button(&mut h, &layer, 2);
    h.wait("it closed, leaving the tiled pane", |m| {
        let window = m.view()?.active_window()?;
        (window.blocks().count() == 1 && window.block(&tiled).is_some()).then_some(())
    });

    // Docking and closing take every pane of a split window.
    let (layer, blocks) = minimized(&mut h, true);
    press_button(&mut h, &layer, 1);
    h.wait("both panes docked", |m| {
        let window = m.view()?.active_window()?;
        let docked = |block: &String| window.layer_of(block).is_some_and(|l| l.kind == "tiled");
        (blocks.iter().all(docked) && window.panes().len() == 3).then_some(())
    });
    let (layer, _) = minimized(&mut h, true);
    press_button(&mut h, &layer, 2);
    h.wait("both panes closed", |m| {
        (m.view()?.active_window()?.blocks().count() == 3).then_some(())
    });

    // A program that reports it's working is marked, and closing it asks first.
    let directory = tempfile::tempdir().unwrap();
    let script = directory.path().join("deploy.sh");
    std::fs::write(
        &script,
        "printf '\\033]7501;state=working:app=deploy\\033\\\\'\nsleep 120\n",
    )
    .unwrap();
    let (layer, blocks) = minimized(&mut h, false);
    let quiet = bounds(&mut h, "minimized", &layer);
    h.run("pane.minimize_floating", json!({"block_id": blocks[0]}));
    h.wait("it restored and focused", |m| {
        let window = m.view()?.active_window()?;
        (window.minimized_layers().is_empty()
            && window.focused_block_id.as_ref() == Some(&blocks[0])
            && !focused_text(m).trim().is_empty())
        .then_some(())
    });
    h.type_text(&format!("sh {}", script.display()));
    h.press("enter");
    h.wait("its status", |m| {
        m.blocks.get(&blocks[0])?.status().map(|_| ())
    });
    h.run("pane.minimize_floating", json!({"block_id": blocks[0]}));
    h.wait("it minimized while working", |m| {
        (m.view()?.active_window()?.minimized_layers().len() == 1).then_some(())
    });
    h.wait_ui("the chip drawn with its mark", |ws| {
        let chip = ws.element_bounds(&format!("minimized:{layer}"))?;
        (chip != quiet).then_some(())
    });
    h.screenshot("minimized-working");
    press_button(&mut h, &layer, 2);
    let busy = h.wait_ui("the question before closing", |ws| ws.confirm_programs());
    assert_eq!(busy.len(), 1);
    drop(sessions);
}
