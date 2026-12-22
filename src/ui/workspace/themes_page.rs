//! Settings › Themes: what the interface and the terminal take their colors from, each
//! Noctalia or a theme, chosen from strips of theme cards as in Rex. Each can take one theme
//! in dark mode and another in light mode. One search narrows every strip.
//! Ghostty and iTerm theme files import as custom themes.
use super::{
    Workspace,
    overlay::Overlay,
    preferences::{SettingsPage, button, row_with, settings_group},
};
use crate::{
    noctalia::{TerminalColors, palette::mix},
    settings::Settings,
    themes::{self, Theme as ColorTheme},
    ui::theme::{Theme, color},
};
use gpui::{
    AnyElement, Context, FontWeight, PathPromptOptions, ScrollDelta, ScrollEvent, ScrollHandle,
    SharedString, Stateful, Window, div, prelude::*, px,
};

/// Cards a strip shows at most; a search finds the rest.
const STRIP_LIMIT: usize = 60;

/// Which colors a strip chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Interface,
    LightInterface,
    Terminal,
    LightTerminal,
}

impl Target {
    fn key(self) -> &'static str {
        match self {
            Target::Interface => "interface",
            Target::LightInterface => "light-interface",
            Target::Terminal => "terminal",
            Target::LightTerminal => "light-terminal",
        }
    }

    fn chosen(self, choice: &themes::ThemeChoice) -> Option<&str> {
        match self {
            Target::Interface => choice.interface.as_deref(),
            Target::LightInterface => choice.light_interface.as_deref(),
            Target::Terminal => choice.terminal.as_deref(),
            Target::LightTerminal => choice.light_terminal.as_deref(),
        }
    }

    fn choose(self, choice: &mut themes::ThemeChoice, name: Option<String>) {
        match self {
            Target::Interface => choice.interface = name,
            Target::LightInterface => choice.light_interface = name,
            Target::Terminal => choice.terminal = name,
            Target::LightTerminal => choice.light_terminal = name,
        }
    }
}

/// A strip that can split by mode, for `mode_groups`. Turning the toggle on starts light
/// mode on the dark mode theme, so nothing changes until another is chosen.
struct ModeGroups {
    /// The heading, then the headings for dark and light mode.
    headings: [&'static str; 3],
    toggle: &'static str,
    get: fn(&Settings) -> bool,
    set: fn(&mut Settings, bool),
    dark: Target,
    light: Target,
    preview: Preview,
}

/// What a card shows of a theme: its background with its text, accent and palette.
#[derive(Clone, Copy)]
struct Preview {
    background: u32,
    foreground: u32,
    accent: u32,
    dots: [u32; 8],
}

impl Preview {
    fn of(colors: &TerminalColors) -> Self {
        let mut dots = [0; 8];
        dots.copy_from_slice(&colors.ansi[..8]);
        Self {
            background: colors.background,
            foreground: colors.foreground,
            accent: themes::accent(colors),
            dots,
        }
    }
}

/// The themes whose names contain every word of `query`, ignoring case.
fn matching<'a>(themes: &'a [ColorTheme], query: &str) -> Vec<&'a ColorTheme> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    themes
        .iter()
        .filter(|theme| {
            let name = theme.name.to_lowercase();
            words.iter().all(|word| name.contains(word.as_str()))
        })
        .collect()
}

fn theme_card(
    id: String,
    name: &str,
    preview: Preview,
    chosen: bool,
    theme: &Theme,
) -> Stateful<gpui::Div> {
    let background = color(preview.background);
    let foreground = color(preview.foreground);
    let swatch = div()
        .flex()
        .flex_col()
        .justify_between()
        .w(px(112.))
        .h(px(64.))
        .p(px(8.))
        .rounded(theme.radius())
        .bg(background)
        .border_1()
        .border_color(color(mix(preview.background, preview.foreground, 0.15)))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_size(px(17.)).text_color(foreground).child("Aa"))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .child(
                            div()
                                .px(px(4.))
                                .rounded(theme.radius_small())
                                .bg(color(mix(preview.background, preview.foreground, 0.16)))
                                .text_size(px(11.))
                                .text_color(foreground)
                                .child("~/"),
                        )
                        .child(
                            div()
                                .w(px(7.))
                                .h(px(16.))
                                .rounded(theme.radius_small())
                                .bg(color(preview.accent)),
                        ),
                ),
        )
        .child(
            div().flex().gap(px(3.)).children(
                preview
                    .dots
                    .iter()
                    .map(|dot| div().size(px(8.)).rounded_full().bg(color(*dot))),
            ),
        );
    div()
        .id(SharedString::from(id))
        .flex()
        .flex_none()
        .flex_col()
        .items_center()
        .gap(px(5.))
        .cursor_pointer()
        .child(
            div()
                .p(px(2.))
                .rounded(theme.radius_large())
                .border_2()
                .border_color(if chosen {
                    theme.primary
                } else {
                    gpui::transparent_black()
                })
                .hover(|d| {
                    if chosen {
                        d
                    } else {
                        d.border_color(theme.overlay(0.2))
                    }
                })
                .child(swatch),
        )
        .child(
            div()
                .w(px(116.))
                .text_center()
                .truncate()
                .text_size(px(11.5))
                .when(chosen, |d| {
                    d.font_weight(FontWeight::SEMIBOLD).text_color(theme.text)
                })
                .when(!chosen, |d| d.text_color(theme.text_muted))
                .child(name.to_owned()),
        )
}

/// Choosing a card: `name`'s theme, or Noctalia for `None`.
fn pick(
    target: Target,
    name: Option<String>,
    cx: &mut Context<Workspace>,
) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |ws, _, _, cx| {
        let name = name.clone();
        ws.update_settings(|s| target.choose(&mut s.themes, name), cx)
    })
}

impl Workspace {
    /// Read the themes again, for the page's strips.
    pub(super) fn reload_themes(&mut self) {
        if let Some(Overlay::Settings(page)) = &mut self.overlay {
            page.themes = themes::all();
        }
    }

    pub(super) fn themes_section(
        &self,
        page: &SettingsPage,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let query = page.theme_filter.read(cx).text().to_owned();
        let found = matching(&page.themes, &query);
        let noctalia = &theme.noctalia.palette;
        let mut rows = vec![
            div()
                .pt(px(10.))
                .child(page.theme_filter.clone())
                .into_any_element(),
        ];
        let interface_preview = Preview {
            background: noctalia.surface,
            foreground: noctalia.on_surface,
            accent: noctalia.primary,
            dots: Preview::of(&noctalia.terminal_colors()).dots,
        };
        let terminal_preview = Preview::of(&noctalia.terminal_colors());
        rows.extend(self.mode_groups(
            ModeGroups {
                headings: [
                    "Interface",
                    "Interface in Dark Mode",
                    "Interface in Light Mode",
                ],
                toggle: "interface-by-mode",
                get: |s| s.themes.interface_by_mode,
                set: |s, on| {
                    if on && !s.themes.interface_by_mode {
                        s.themes.light_interface = s.themes.interface.clone();
                    }
                    s.themes.interface_by_mode = on;
                },
                dark: Target::Interface,
                light: Target::LightInterface,
                preview: interface_preview,
            },
            &found,
            page,
            theme,
            cx,
        ));
        rows.extend(self.mode_groups(
            ModeGroups {
                headings: [
                    "Terminal",
                    "Terminal in Dark Mode",
                    "Terminal in Light Mode",
                ],
                toggle: "terminal-by-mode",
                get: |s| s.themes.terminal_by_mode,
                set: |s, on| {
                    if on && !s.themes.terminal_by_mode {
                        s.themes.light_terminal = s.themes.terminal.clone();
                    }
                    s.themes.terminal_by_mode = on;
                },
                dark: Target::Terminal,
                light: Target::LightTerminal,
                preview: terminal_preview,
            },
            &found,
            page,
            theme,
            cx,
        ));
        rows.push(settings_group(
            Some("Import Theme"),
            vec![
                row_with(
                    "theme-import",
                    None,
                    "Import a Ghostty or iTerm theme file",
                    "",
                    theme,
                )
                .child(
                    button("theme-import-button", "Import", false, theme)
                        .on_click(cx.listener(|ws, _, window, cx| ws.import_theme(window, cx))),
                )
                .into_any_element(),
            ],
            theme,
        ));
        let custom: Vec<AnyElement> = page
            .themes
            .iter()
            .filter(|t| t.custom)
            .map(|custom| {
                let name = custom.name.clone();
                let dots = div()
                    .flex()
                    .gap(px(2.))
                    .p(px(4.))
                    .rounded(theme.radius_small())
                    .bg(color(custom.colors.background))
                    .children(
                        custom.colors.ansi[..8]
                            .iter()
                            .map(|dot| div().size(px(7.)).rounded_full().bg(color(*dot))),
                    )
                    .into_any_element();
                row_with(format!("theme-custom-{name}"), Some(dots), &name, "", theme)
                    .child(
                        button(format!("theme-remove-{name}"), "Remove", false, theme)
                            .on_click(cx.listener(move |ws, _, _, cx| ws.remove_theme(&name, cx))),
                    )
                    .into_any_element()
            })
            .collect();
        if !custom.is_empty() {
            rows.push(settings_group(Some("Custom Themes"), custom, theme));
        }
        rows
    }

    /// The interface's or the terminal's strip, with a toggle that splits it into one for
    /// dark mode and one for light mode.
    fn mode_groups(
        &self,
        groups: ModeGroups,
        found: &[&ColorTheme],
        page: &SettingsPage,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let ModeGroups {
            headings: [heading, dark_heading, light_heading],
            toggle,
            get,
            set,
            dark,
            light,
            preview,
        } = groups;
        let by_mode = get(&self.settings);
        let toggle = self.toggle_row(
            toggle,
            "Different theme in light mode",
            "",
            get,
            set,
            theme,
            cx,
        );
        let dark_strip = self.theme_strip(dark, preview, found, page, theme, cx);
        if !by_mode {
            return vec![settings_group(
                Some(heading),
                vec![toggle, dark_strip],
                theme,
            )];
        }
        let light_strip = self.theme_strip(light, preview, found, page, theme, cx);
        vec![
            settings_group(Some(dark_heading), vec![toggle, dark_strip], theme),
            settings_group(Some(light_heading), vec![light_strip], theme),
        ]
    }

    /// Noctalia's card, then the chosen theme's, then the rest that match the search.
    fn theme_strip(
        &self,
        target: Target,
        noctalia: Preview,
        found: &[&ColorTheme],
        page: &SettingsPage,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chosen = target.chosen(&self.settings.themes);
        let key = target.key();
        let mut cards = vec![
            theme_card(
                format!("theme-{key}-noctalia"),
                "Noctalia",
                noctalia,
                chosen.is_none(),
                theme,
            )
            .on_click(pick(target, None, cx))
            .into_any_element(),
        ];
        let mut shown: Vec<&ColorTheme> = Vec::new();
        if let Some(current) = found.iter().find(|t| Some(t.name.as_str()) == chosen) {
            shown.push(current);
        }
        shown.extend(
            found
                .iter()
                .filter(|t| Some(t.name.as_str()) != chosen)
                .take(STRIP_LIMIT.saturating_sub(shown.len())),
        );
        for (index, each) in shown.iter().enumerate() {
            cards.push(
                theme_card(
                    format!("theme-{key}-{index}"),
                    &each.name,
                    Preview::of(&each.colors),
                    Some(each.name.as_str()) == chosen,
                    theme,
                )
                .on_click(pick(target, Some(each.name.clone()), cx))
                .into_any_element(),
            );
        }
        let hidden = found.len().saturating_sub(shown.len());
        let scroll = page.theme_strips[target as usize].clone();
        div()
            .relative()
            .flex()
            .flex_col()
            .child(self.track_bounds(format!("theme-strip:{key}"), cx))
            .child(
                div()
                    .id(SharedString::from(format!("theme-strip-{key}")))
                    .flex()
                    .gap(px(6.))
                    .px(px(10.))
                    .py(px(10.))
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .track_scroll(&scroll)
                    .on_scroll(cx.listener(move |_, event, window, cx| {
                        if scroll_strip_with_wheel(&scroll, event, window) {
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))
                    .children(cards),
            )
            .when(hidden > 0, |d| {
                d.child(
                    div()
                        .px(px(12.))
                        .pb(px(8.))
                        .text_size(px(11.5))
                        .text_color(theme.text_muted)
                        .child(format!(
                            "Showing {} of {} themes. Search to find the rest.",
                            shown.len(),
                            found.len()
                        )),
                )
            })
            .into_any_element()
    }

    fn import_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import Theme".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let path = match picker.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |ws, cx| {
                        ws.notice = Some(format!("Couldn't open the file picker: {error}"));
                        cx.notify();
                    });
                    return;
                }
            };
            let Some(path) = path else {
                return;
            };
            let _ = this.update(cx, |ws, cx| {
                match themes::import(&path) {
                    Ok(name) => {
                        ws.reload_themes();
                        if let Some(Overlay::Settings(page)) = &ws.overlay {
                            page.theme_filter
                                .update(cx, |input, cx| input.set_text(name, cx));
                        }
                    }
                    Err(error) => ws.notice = Some(format!("Couldn't import the theme: {error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn remove_theme(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Err(error) = themes::remove(name) {
            self.notice = Some(format!("Couldn't remove {name}: {error:#}"));
        }
        self.reload_themes();
        // A removed theme that was in use leaves its built-in namesake or Noctalia.
        let theme = Theme::get(cx).with_choice(&self.settings.themes);
        self.apply_theme(theme, cx);
        cx.notify();
    }
}

/// A mouse wheel only turns one way, so over a strip it moves the cards sideways. Returns
/// false when the strip has no further to go, which leaves the wheel to the page. Touchpads
/// scroll both ways and keep their own axis.
fn scroll_strip_with_wheel(scroll: &ScrollHandle, event: &ScrollEvent, window: &Window) -> bool {
    let ScrollDelta::Lines(lines) = event.delta else {
        return false;
    };
    if lines.x != 0. {
        return false;
    }
    let mut offset = scroll.offset();
    let before = offset.x;
    offset.x = (before + window.line_height() * lines.y).clamp(-scroll.max_offset().x, px(0.));
    if offset.x == before {
        return false;
    }
    scroll.set_offset(offset);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_matches_every_word() {
        let named = |name: &str| ColorTheme {
            name: name.into(),
            colors: themes::parse_ghostty("background = #000000\nforeground = #ffffff\n").unwrap(),
            custom: false,
        };
        let all = [
            named("Tokyo Night"),
            named("Tokyo Night Storm"),
            named("Night Owl"),
        ];
        let names = |query| {
            matching(&all, query)
                .iter()
                .map(|t| t.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names("night"),
            ["Tokyo Night", "Tokyo Night Storm", "Night Owl"]
        );
        assert_eq!(names("STORM tokyo"), ["Tokyo Night Storm"]);
        assert_eq!(names(""), names("night"));
    }
}
