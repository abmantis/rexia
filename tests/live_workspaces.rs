//! Workspaces against real Rex servers: panes from two hosts side by side, sized to fit,
//! typed into, rearranged and removed, while the tabs they come from stay as they were.
//! REXIA_TEST_SERVER names one server and REXIA_TEST_SERVER_B another; without the second,
//! the first stands in for both hosts.
mod common;

use common::{Harness, Sessions, focused_text};
use gpui::{
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput,
    Point, point, px,
};
use rexia::{
    rex::{
        host::{HostHandle, HostModel},
        view::Window,
    },
    settings::{HostConfig, SidebarBehavior, State},
    ui::workspace::ListKind,
};
use serde_json::json;
use std::time::Duration;

fn event(h: &mut Harness, down: bool, at: Point<Pixels>, clicks: usize) {
    h.input(if down {
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: clicks,
            first_mouse: false,
        })
    } else {
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: clicks,
        })
    });
}

fn click_at(h: &mut Harness, at: Point<Pixels>) {
    event(h, true, at, 1);
    event(h, false, at, 1);
    h.pump();
}

fn click(h: &mut Harness, key: &str) {
    let at = h.wait_ui(key, |ws| ws.element_bounds(key)).center();
    click_at(h, at);
}

fn drag(h: &mut Harness, from: Point<Pixels>, to: Point<Pixels>, shot: Option<&str>) {
    event(h, true, from, 1);
    for at in [from + point(px(12.), px(6.)), to] {
        h.input(PlatformInput::MouseMove(MouseMoveEvent {
            position: at,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        }));
    }
    if let Some(shot) = shot {
        h.screenshot(shot);
    }
    event(h, false, to, 1);
    h.pump();
}

/// The panes of the open workspace, as the window sees them.
fn blocks(h: &mut Harness) -> Vec<String> {
    h.workspace(|ws| ws.shown_workspace().map(|w| w.blocks()).unwrap_or_default())
}

/// Wait for something about a host's own model, which `h.host` isn't while a workspace shows.
fn wait_host<T>(
    h: &mut Harness,
    host: usize,
    what: &str,
    mut check: impl FnMut(&HostModel) -> Option<T>,
) -> T {
    h.wait_ui(what, |ws| check(&ws.hosts[host].handle.snapshot()))
}

fn screen(model: &HostModel, block: &str) -> Option<(u16, u16, String)> {
    let frame = model.panes.get(block)?.snapshot().frame?;
    let text = (0..frame.rows as usize).map(|row| frame.line_text(row));
    let text = text.collect::<Vec<_>>().join("\n");
    Some((frame.cols, frame.rows, text))
}

/// A tab as its server has it, seen by another client: what a workspace mustn't change.
fn tab(control: &HostHandle, session: &str) -> Window {
    let view = common::request(control, "session.view", json!({"session_id": session})).unwrap();
    let view: rexia::rex::view::View = serde_json::from_value(view).unwrap();
    let mut tab = view.active_window().unwrap().clone();
    // Which client sizes a pane isn't part of its layout.
    for layer in &mut tab.layers {
        for block in &mut layer.blocks {
            block.owner = None;
        }
    }
    tab
}

#[test]
fn panes_from_two_hosts_share_a_workspace_and_their_tabs_stay_as_they_were() {
    let Some(address) = common::server() else {
        return;
    };
    let second = std::env::var("REXIA_TEST_SERVER_B").unwrap_or_else(|_| address.clone());
    let here = common::connect(&address);
    let there = common::connect(&second);
    let (ours, theirs) = (
        Sessions::create(&here, "rexia-ours"),
        Sessions::create(&there, "rexia-theirs"),
    );
    let (our_session, their_session) = (ours.ids[0].clone(), theirs.ids[0].clone());

    let mut config = common::test_settings(&address);
    config.hosts.push(HostConfig {
        id: "other".into(),
        label: "metagross".into(),
        endpoint: second,
    });
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("settings.toml");
    let mut h = Harness::open_with_path(
        config.clone(),
        common::test_state(&our_session),
        Some(path.clone()),
        1280.,
        800.,
    );
    let ours_first = h.wait("a prompt", |m| {
        let block = m.view()?.active_window()?.focused_block_id.clone()?;
        (!focused_text(m).trim().is_empty()).then_some(block)
    });
    // Our tab has two panes; only one goes in the workspace.
    common::request(
        &here,
        "session.new_split",
        json!({"session_id": our_session, "anchor_id": ours_first, "direction": "horizontal",
            "side": "after", "focus": false, "layout": rexia::rex::host::shell_layout()}),
    )
    .unwrap();
    h.wait("two panes", |m| {
        (m.view()?.active_window()?.panes().len() == 2).then_some(())
    });
    std::thread::sleep(Duration::from_millis(400));
    h.pump();
    let (our_tab, their_tab) = (tab(&here, &our_session), tab(&there, &their_session));
    let in_tab = wait_host(&mut h, 0, "the pane in its tab", |m| screen(m, &ours_first)).0;

    // A new workspace starts empty, over the session.
    click(&mut h, "workspace-new");
    h.wait_ui("the workspace", |ws| ws.workspace_open().then_some(()));
    assert_eq!(h.workspace(|ws| ws.workspace_names()), ["Workspace 1"]);
    h.screenshot("workspace-empty");

    // Add Pane lists every host's panes. Pick ours, then theirs by its host.
    click(&mut h, "workspace-add-pane");
    assert_eq!(h.workspace(|ws| ws.list_kind()), Some(ListKind::AddPane));
    h.wait_ui("panes from both hosts", |ws| {
        (ws.list_titles().len() >= 3).then_some(())
    });
    h.screenshot("workspace-add-pane");
    h.type_text("ours");
    h.press("enter");
    h.wait_ui("our pane", |ws| {
        (ws.shown_workspace()?.blocks().len() == 1).then_some(())
    });
    h.run("pane.split.right", json!({}));
    h.wait_ui("Add Pane", |ws| ws.list_kind());
    h.type_text("theirs");
    h.press("enter");
    let shown = h.wait_ui("both panes", |ws| {
        let blocks = ws.shown_workspace()?.blocks();
        (blocks.len() == 2).then_some(blocks)
    });
    let (our_block, their_block) = (shown[0].clone(), shown[1].clone());
    assert!(our_tab.block(&our_block).is_some());
    assert!(their_tab.block(&their_block).is_some());

    // Both stream at the size their place here gives them.
    let half = wait_host(&mut h, 1, "their pane at half width", |m| {
        screen(m, &their_block)
            .filter(|(cols, _, text)| (40..80).contains(cols) && !text.trim().is_empty())
    });
    println!("their pane: {}x{}", half.0, half.1);
    let ours_here = wait_host(&mut h, 0, "our pane", |m| screen(m, &our_block));
    println!(
        "our pane: {} columns in its tab, {} here",
        in_tab, ours_here.0
    );

    // Typing goes to the focused pane's own host.
    h.type_text("echo typed-$((40+2))there");
    h.press("enter");
    let echoed = |m: &HostModel, block: &str| {
        screen(m, block).filter(|(_, _, text)| text.contains("echo typed-"))
    };
    wait_host(&mut h, 1, "typing in their pane", |m| {
        echoed(m, &their_block)
    });
    let ours_text = h.workspace(|ws| echoed(&ws.hosts[0].handle.snapshot(), &our_block));
    assert!(ours_text.is_none(), "only the focused pane hears it");

    // A click focuses here and nowhere else.
    let ours_at = h
        .workspace(|ws| ws.pane_bounds(&our_block))
        .unwrap()
        .center();
    click_at(&mut h, ours_at);
    h.wait_ui("focus on our pane", |ws| {
        (ws.shown_workspace()?.focused.as_ref() == Some(&our_block)).then_some(())
    });
    h.screenshot("workspace-two-hosts");

    // Dragging the divider gives ours more room, and its terminal follows.
    let theirs_at = h.workspace(|ws| ws.pane_bounds(&their_block)).unwrap();
    let divider = point(theirs_at.left(), theirs_at.center().y);
    drag(&mut h, divider, divider + point(px(200.), px(0.)), None);
    wait_host(&mut h, 1, "their pane narrower", |m| {
        screen(m, &their_block).filter(|now| now.0 + 10 < half.0)
    });

    // Zoomed, ours fills the workspace; its tab isn't zoomed.
    h.run("pane.zoom", json!({}));
    let wide = wait_host(&mut h, 0, "our pane zoomed", |m| {
        screen(m, &our_block).filter(|now| now.0 > 100)
    });
    println!("zoomed: {} columns", wide.0);
    h.run("pane.zoom", json!({}));

    // Swapped, floated and docked, all in the workspace.
    h.run("pane.move.right", json!({}));
    let flipped = [their_block.clone(), our_block.clone()];
    h.wait_ui("the panes swapped", |ws| {
        (ws.shown_workspace()?.blocks() == flipped).then_some(())
    });
    h.run("pane.float", json!({}));
    h.wait_ui("a floating pane", |ws| {
        (ws.shown_workspace()?.floating.len() == 1).then_some(())
    });
    h.screenshot("workspace-floating");
    h.run("pane.float", json!({}));
    h.wait_ui("it docked", |ws| {
        ws.shown_workspace()?.floating.is_empty().then_some(())
    });

    // Through all of that the servers' tabs kept their layout, focus and zoom.
    assert_eq!(tab(&here, &our_session), our_tab);
    assert_eq!(tab(&there, &their_session), their_tab);

    // Removing a pane leaves its program running in its tab.
    h.run("pane.close", json!({}));
    h.wait_ui("one pane", |ws| {
        (ws.shown_workspace()?.blocks().len() == 1).then_some(())
    });
    assert_eq!(tab(&here, &our_session), our_tab);

    // A tab dragged from the sidebar goes in where it's dropped.
    let from = h
        .wait_ui("our tab", |ws| {
            ws.element_bounds(&format!("side-tab:{}", our_tab.id()))
        })
        .center();
    let theirs_at = h.workspace(|ws| ws.pane_bounds(&their_block)).unwrap();
    let bottom = point(theirs_at.center().x, theirs_at.bottom() - px(60.));
    drag(&mut h, from, bottom, Some("workspace-drop"));
    h.wait_ui("the tab's pane below", |ws| {
        (ws.shown_workspace()?.blocks().len() == 2).then_some(())
    });
    let dropped = blocks(&mut h)[1].clone();
    let below = h.workspace(|ws| ws.pane_bounds(&dropped)).unwrap();
    assert!(below.top() > theirs_at.center().y - px(10.), "{below:?}");
    assert_eq!(tab(&here, &our_session), our_tab);

    // The saved workspace is what the next launch shows.
    std::thread::sleep(Duration::from_millis(600));
    h.pump();
    let saved = State::load(&path.with_file_name("state.toml")).unwrap();
    assert_eq!(saved.workspaces[0].blocks(), blocks(&mut h));
    let mut again = Harness::open_with(config.clone(), saved, 1280., 800.);
    again.wait_ui("the workspace restored", |ws| {
        let open = ws.shown_workspace()?.blocks();
        let live = |host: usize, block| screen(&ws.hosts[host].handle.snapshot(), block);
        live(1, &open[0])?;
        live(0, &open[1])
    });
    drop(again);

    // Clicking a session goes back to it, at the size its tab gives it.
    h.run("pane.show_in_tab", json!({}));
    h.wait_ui("the session", |ws| (!ws.workspace_open()).then_some(()));
    wait_host(&mut h, 0, "the pane back at its size", |m| {
        screen(m, &ours_first).filter(|now| now.0.abs_diff(in_tab) <= 1)
    });
    h.screenshot("workspace-back-in-tab");

    // From a tab, Add to Workspace puts the focused pane in one.
    h.run("pane.add_to_workspace", json!({}));
    h.wait_ui("the list", |ws| ws.list_kind());
    h.type_text("Deploys");
    h.press("enter");
    h.wait_ui("the new workspace", |ws| {
        let open = ws.shown_workspace()?;
        (open.name == "Deploys" && open.blocks().len() == 1).then_some(())
    });

    // A pane whose program ends leaves every workspace it was in.
    let lone = blocks(&mut h)[0].clone();
    common::request(
        &here,
        "block.close",
        json!({"session_id": our_session, "block_id": lone}),
    )
    .unwrap();
    h.wait_ui("the pane gone", |ws| {
        ws.shown_workspace()?.blocks().is_empty().then_some(())
    });

    // Deleted, the session it was opened over comes back.
    h.run("client.workspace.delete", json!({}));
    h.wait_ui("the session again", |ws| {
        (!ws.workspace_open()).then_some(())
    });
    assert_eq!(h.workspace(|ws| ws.workspace_names()), ["Workspace 1"]);
    drop((ours, theirs));
}

#[test]
fn a_workspace_waits_for_a_host_that_is_away() {
    let Some(address) = common::server() else {
        return;
    };
    let control = common::connect(&address);
    let sessions = Sessions::create(&control, "rexia-away");
    let mut h = Harness::open(&address, &sessions.ids[0], 1280., 800.);
    let block = h.wait("a prompt", |m| {
        let block = m.view()?.active_window()?.focused_block_id.clone()?;
        (!focused_text(m).trim().is_empty()).then_some(block)
    });
    let mut workspace = rexia::panes::Workspace::new("workspace:1".into(), "Mixed".into());
    for (host, block) in [("test", block.as_str()), ("away", "block:elsewhere")] {
        workspace.add(
            rexia::panes::Source {
                block: block.into(),
                host: host.into(),
                session: sessions.ids[0].clone(),
                label: None,
            },
            None,
        );
    }
    let mut config = common::test_settings(&address);
    config.hosts.push(HostConfig {
        id: "away".into(),
        label: "klang".into(),
        endpoint: "unix:///nonexistent/rex.sock".into(),
    });
    config.interface.sidebar_behavior = SidebarBehavior::Always;
    let state = State {
        workspaces: vec![workspace],
        last_workspace: Some("workspace:1".into()),
        ..common::test_state(&sessions.ids[0])
    };
    let mut again = Harness::open_with(config, state, 1280., 800.);
    again.wait_ui("the pane that's here", |ws| {
        screen(&ws.hosts[0].handle.snapshot(), &block)
    });
    std::thread::sleep(Duration::from_millis(500));
    again.pump();
    // The other keeps its place until its host answers.
    assert_eq!(blocks(&mut again), [block.as_str(), "block:elsewhere"]);
    again.screenshot("workspace-host-away");
    drop(sessions);
}
