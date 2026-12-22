//! Settings › Themes against a real Rex server named by REXIA_TEST_SERVER: the interface
//! and the terminal each follow Noctalia or a chosen theme, picked from their strip, and the
//! terminal can take another theme in light mode.
mod common;

use common::{Harness, Sessions};
use gpui::{
    Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, Point,
    ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point, px,
};
use rexia::{
    noctalia::{NoctaliaTheme, Palette},
    ui::{
        theme::{Theme, color},
        workspace::SettingsSection,
    },
};
use serde_json::Value;

/// Where a strip's cards are: Noctalia's first, then the themes in order.
fn card(h: &mut Harness, strip: &str, index: usize) -> Point<Pixels> {
    let key = format!("theme-strip:{strip}");
    let bounds = h.wait_ui(&key, |ws| ws.element_bounds(&key));
    // Cards are 120 px wide with 6 px between, inside 10 px of padding.
    bounds.origin + point(px(10. + 60. + 126. * index as f32), px(10. + 34.))
}

fn click(h: &mut Harness, at: Point<Pixels>) {
    h.input(PlatformInput::MouseDown(MouseDownEvent {
        position: at,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    }));
    h.input(PlatformInput::MouseUp(MouseUpEvent {
        position: at,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: 1,
    }));
}

/// Turn a mouse wheel toward the user by `lines`.
fn wheel(h: &mut Harness, at: Point<Pixels>, lines: f32) {
    h.input(PlatformInput::Scroll(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0., -lines)),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    }));
    h.pump();
}

fn theme(h: &mut Harness) -> Theme {
    h.cx.update(|cx| Theme::get(cx).clone())
}

#[test]
fn interface_and_terminal_each_follow_noctalia_or_a_theme() {
    let Some(address) = common::server() else {
        return;
    };
    let control = common::connect(&address);
    let sessions = Sessions::create(&control, "rexia-themes");
    let mut h = Harness::open(&address, &sessions.ids[0], 1280., 900.);
    h.cx.update(|cx| cx.set_global(Theme::from_noctalia(&NoctaliaTheme::default())));
    let noctalia = theme(&mut h);
    h.run("client.settings", Value::Null);
    let window = h.window;
    h.cx.update(|cx| {
        window
            .update(cx, |ws, window, cx| {
                ws.show_settings_section(SettingsSection::Themes, window, cx)
            })
            .unwrap()
    });
    h.pump();
    // The search starts focused: narrow both strips to Dracula.
    h.type_text("dracula");
    h.pump();
    h.screenshot("themes-search");

    let at = card(&mut h, "terminal", 1);
    click(&mut h, at);
    assert_eq!(
        h.workspace(|ws| ws.settings.themes.terminal.clone()),
        Some("Dracula".to_owned())
    );
    let themed = theme(&mut h);
    assert_eq!(
        themed.terminal.background, 0x282a36,
        "the terminal is Dracula"
    );
    assert_eq!(
        themed.background, noctalia.background,
        "the interface is still Noctalia"
    );

    let at = card(&mut h, "interface", 1);
    click(&mut h, at);
    let themed = theme(&mut h);
    assert_eq!(
        themed.background,
        color(0x282a36),
        "the interface is Dracula too"
    );
    h.screenshot("themes-dracula");

    for strip in ["interface", "terminal"] {
        let at = card(&mut h, strip, 0);
        click(&mut h, at);
    }
    assert_eq!(
        h.workspace(|ws| ws.settings.themes.clone()),
        Default::default()
    );
    assert_eq!(theme(&mut h), noctalia, "both follow Noctalia again");
}

#[test]
fn the_terminal_takes_another_theme_in_light_mode() {
    let Some(address) = common::server() else {
        return;
    };
    let control = common::connect(&address);
    let sessions = Sessions::create(&control, "rexia-light-mode");
    let mut h = Harness::open(&address, &sessions.ids[0], 1280., 1000.);
    let dark = NoctaliaTheme::default();
    let light = NoctaliaTheme {
        palette: Palette {
            dark: false,
            ..Default::default()
        },
        ..Default::default()
    };
    h.cx.update(|cx| cx.set_global(Theme::from_noctalia(&dark)));
    h.run("client.settings", Value::Null);
    let window = h.window;
    h.cx.update(|cx| {
        window
            .update(cx, |ws, window, cx| {
                ws.show_settings_section(SettingsSection::Themes, window, cx)
            })
            .unwrap()
    });
    h.pump();
    h.type_text("catppuccin");
    h.pump();
    // Catppuccin Frappé, Latte, Macchiato and Mocha, in order after Noctalia.
    let at = card(&mut h, "terminal", 4);
    click(&mut h, at);
    assert_eq!(
        h.workspace(|ws| ws.settings.themes.terminal.clone())
            .as_deref(),
        Some("Catppuccin Mocha")
    );
    assert!(
        h.workspace(|ws| ws.element_bounds("theme-strip:light-terminal"))
            .is_none(),
        "one terminal strip until light mode differs"
    );

    let toggle = h.wait_ui("the light mode toggle", |ws| {
        ws.element_bounds("setting:terminal-by-mode")
    });
    click(&mut h, toggle.center());
    h.pump();
    let themes = h.workspace(|ws| ws.settings.themes.clone());
    assert!(themes.terminal_by_mode);
    assert_eq!(
        themes.light_terminal, themes.terminal,
        "light mode starts on the same theme"
    );
    // A strip shows its chosen theme first: Noctalia, Mocha, Frappé, then Latte.
    let at = card(&mut h, "light-terminal", 3);
    click(&mut h, at);
    assert_eq!(
        h.workspace(|ws| ws.settings.themes.light_terminal.clone())
            .as_deref(),
        Some("Catppuccin Latte")
    );
    h.screenshot("themes-light-mode");
    let mocha = rexia::themes::find("Catppuccin Mocha").unwrap().colors;
    let latte = rexia::themes::find("Catppuccin Latte").unwrap().colors;
    assert_eq!(theme(&mut h).terminal, mocha, "Noctalia is dark");

    // Noctalia switching to light mode, as its watcher applies it.
    h.cx.update(|cx| {
        window
            .update(cx, |ws, _, cx| ws.apply_noctalia(light.clone(), cx))
            .unwrap()
    });
    h.pump();
    assert_eq!(theme(&mut h).terminal, latte, "and now it's light");
    assert_eq!(
        theme(&mut h).background,
        Theme::from_noctalia(&light).background,
        "the interface still follows Noctalia"
    );
}

#[test]
fn the_interface_takes_another_theme_in_light_mode() {
    let Some(address) = common::server() else {
        return;
    };
    let control = common::connect(&address);
    let sessions = Sessions::create(&control, "rexia-light-interface");
    let mut h = Harness::open(&address, &sessions.ids[0], 1280., 1000.);
    let dark = NoctaliaTheme::default();
    let light = NoctaliaTheme {
        palette: Palette {
            dark: false,
            ..Default::default()
        },
        ..Default::default()
    };
    h.cx.update(|cx| cx.set_global(Theme::from_noctalia(&dark)));
    h.run("client.settings", Value::Null);
    let window = h.window;
    h.cx.update(|cx| {
        window
            .update(cx, |ws, window, cx| {
                ws.show_settings_section(SettingsSection::Themes, window, cx)
            })
            .unwrap()
    });
    h.pump();
    h.type_text("catppuccin");
    h.pump();
    // Catppuccin Frappé, Latte, Macchiato and Mocha, in order after Noctalia.
    let at = card(&mut h, "interface", 4);
    click(&mut h, at);
    let toggle = h.wait_ui("the interface's light mode toggle", |ws| {
        ws.element_bounds("setting:interface-by-mode")
    });
    click(&mut h, toggle.center());
    h.pump();
    let themes = h.workspace(|ws| ws.settings.themes.clone());
    assert!(themes.interface_by_mode);
    assert!(
        !themes.terminal_by_mode,
        "the terminal's toggle is separate"
    );
    assert_eq!(themes.light_interface.as_deref(), Some("Catppuccin Mocha"));
    // A strip shows its chosen theme first: Noctalia, Mocha, Frappé, then Latte.
    let at = card(&mut h, "light-interface", 3);
    click(&mut h, at);
    assert_eq!(
        h.workspace(|ws| ws.settings.themes.light_interface.clone())
            .as_deref(),
        Some("Catppuccin Latte")
    );
    h.screenshot("themes-light-interface");
    let background = |name: &str| {
        let colors = rexia::themes::find(name).unwrap().colors;
        Theme::from_noctalia(&NoctaliaTheme {
            palette: rexia::themes::interface_palette(&colors),
            ..Default::default()
        })
        .background
    };
    assert_eq!(theme(&mut h).background, background("Catppuccin Mocha"));

    // Noctalia switching to light mode, as its watcher applies it.
    h.cx.update(|cx| {
        window
            .update(cx, |ws, _, cx| ws.apply_noctalia(light.clone(), cx))
            .unwrap()
    });
    h.pump();
    assert_eq!(theme(&mut h).background, background("Catppuccin Latte"));
    assert!(!theme(&mut h).dark);
}

#[test]
fn a_mouse_wheel_scrolls_a_strip_then_the_page() {
    let Some(address) = common::server() else {
        return;
    };
    let control = common::connect(&address);
    let sessions = Sessions::create(&control, "rexia-theme-wheel");
    // Short enough that the page scrolls too.
    let mut h = Harness::open(&address, &sessions.ids[0], 1280., 420.);
    h.run("client.settings", Value::Null);
    let window = h.window;
    h.cx.update(|cx| {
        window
            .update(cx, |ws, window, cx| {
                ws.show_settings_section(SettingsSection::Themes, window, cx)
            })
            .unwrap()
    });
    h.pump();
    let strip = |ws: &rexia::ui::workspace::Workspace| ws.element_bounds("theme-strip:interface");
    let chosen = |h: &mut Harness| h.workspace(|ws| ws.settings.themes.interface.clone());

    let first = card(&mut h, "interface", 0);
    let before = h.wait_ui("the strip", strip);
    wheel(&mut h, first, 1000.);
    h.screenshot("themes-wheel");
    assert_eq!(h.wait_ui("the strip", strip), before, "the page stays put");
    // Noctalia's card has scrolled away, so its place holds a theme.
    click(&mut h, first);
    assert!(chosen(&mut h).is_some(), "the strip scrolled");

    // At the strip's end, the wheel goes on to the page.
    wheel(&mut h, first, 3.);
    let after = h.wait_ui("the strip", strip);
    assert!(after.top() < before.top(), "the page scrolled");

    // Back the other way, the strip returns to its start.
    let first = card(&mut h, "interface", 0);
    wheel(&mut h, first, -1000.);
    click(&mut h, first);
    assert_eq!(chosen(&mut h), None, "Noctalia's card is back");
}
