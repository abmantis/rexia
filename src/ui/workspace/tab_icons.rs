//! The stack of pane icons on each tab: which panes show, and how each is colored.
use super::{Workspace, status_motion::StatusMotion};
use crate::{
    rex::{activity::ProgramState, host::HostModel, view::Window},
    settings::{ActivityDotPosition, InterfaceSettings, ShellIconTheme, TabIconColor},
    ui::{
        icons::icon,
        theme::{Theme, color},
        titles::Program,
    },
};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, BoxShadow, Div, Hsla, IntoElement, ParentElement, Styled, Transformation, div, px,
};

/// Vertical tabs show up to three icons; horizontal tabs up to five.
pub const VERTICAL_MAX: u8 = 3;
pub const HORIZONTAL_MAX: u8 = 5;
/// Across a working program's donut.
const DONUT_SIZE: f32 = 8.;

/// One icon on a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabIcon {
    pub program: Program,
    /// Whether it draws in its program's colors.
    pub colored: bool,
    /// Current terminal foreground/background, including OSC color changes.
    pub terminal_colors: Option<(u32, u32)>,
}

/// How an icon draws: its glyph's color, and the tile behind it when colored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconLook {
    pub glyph: Hsla,
    pub tile: Option<Hsla>,
}

/// The icons a tab shows: its focused pane first, then the others in order, up to `limit`.
/// Whether each draws in color follows `mode`.
pub fn tab_icons(
    window: &Window,
    model: &HostModel,
    selected: bool,
    mode: TabIconColor,
    limit: u8,
) -> Vec<TabIcon> {
    let focused = window.focused_block_id.as_deref();
    let mut blocks: Vec<&str> = window
        .blocks()
        .filter_map(|b| b.block_id.as_deref())
        .collect();
    if let Some(index) = blocks.iter().position(|b| Some(*b) == focused) {
        let first = blocks.remove(index);
        blocks.insert(0, first);
    }
    blocks
        .into_iter()
        .take(usize::from(limit))
        .map(|block| {
            let pane_focused = Some(block) == focused;
            TabIcon {
                program: Program::of(model.blocks.get(block)),
                colored: match mode {
                    TabIconColor::Always => true,
                    TabIconColor::ActivePanes => pane_focused,
                    TabIconColor::ActiveTabs => selected,
                    TabIconColor::Never => false,
                },
                terminal_colors: crate::ui::program_icons::pane_colors(model, block),
            }
        })
        .collect()
}

/// How `item` draws on a tab whose text is `text`. Colored icons sit on a tile of their
/// program's color, so they read on any tab background; plain ones take the tab's text color.
pub fn icon_look(item: TabIcon, _shell: ShellIconTheme, text: Hsla, theme: &Theme) -> IconLook {
    if !item.colored {
        return IconLook {
            glyph: text,
            tile: None,
        };
    }
    let (fg, bg) =
        crate::ui::program_icons::colors(item.program.icon(), theme, item.terminal_colors)
            .unwrap_or_else(|| {
                let bg = theme.terminal.ansi[item.program.ansi()];
                (crate::ui::program_icons::tile::foreground(bg), bg)
            });
    IconLook {
        glyph: color(fg),
        tile: Some(color(bg)),
    }
}

/// The width of a stack of `count` icons of `size`. With a tab's icon limit, titles beside
/// stacks of different depths line up.
pub fn stack_width(size: f32, count: u8) -> f32 {
    let tile = size + 4.;
    tile + icon_offset(usize::from(count.max(1)) - 1, tile)
}

/// Split the visible status between the icon and the right side of the tab.
pub fn status_positions(
    status: Option<ProgramState>,
    position: ActivityDotPosition,
) -> (Option<ProgramState>, Option<ProgramState>) {
    match status {
        None | Some(ProgramState::Idle) => (None, None),
        Some(ProgramState::Working) => (status, None),
        _ if position == ActivityDotPosition::Right => (None, status),
        _ => (status, None),
    }
}

pub fn right_status(state: ProgramState, motion: &StatusMotion, theme: &Theme) -> AnyElement {
    let mut mark = super::status_slot()
        .relative()
        .child(super::dot(super::state_color(state, theme), 5.));
    if matches!(state, ProgramState::Blocked | ProgramState::Error)
        && let Some(hop) = motion.hop()
    {
        mark = mark.top(px(-hop));
    }
    mark.into_any_element()
}

/// A tab's icons in a column `width` wide, marked with its programs' status.
#[allow(clippy::too_many_arguments)]
pub fn with_status(
    icons: Option<AnyElement>,
    width: f32,
    size: f32,
    status: Option<ProgramState>,
    ring: Hsla,
    motion: &StatusMotion,
    theme: &Theme,
) -> AnyElement {
    let column = div()
        .relative()
        .flex()
        .flex_none()
        .w(px(width))
        .children(icons);
    mark_icon(column, size + 4., status, ring, motion, theme).into_any_element()
}

/// Marks an icon `size` wide with a program's status on its corner: a turning donut while it
/// works, and a dot when it needs the user or has finished, with a hop now and then while it
/// waits. `ring` is the color behind the icon, which sets the mark off from it. `holder`
/// must be `relative`, with the icon at its top left.
pub fn mark_icon(
    holder: Div,
    size: f32,
    status: Option<ProgramState>,
    ring: Hsla,
    motion: &StatusMotion,
    theme: &Theme,
) -> Div {
    // Both marks share a center, just inside the icon's top right corner.
    let mark = |edge: f32| {
        div()
            .absolute()
            .top(px(1.5 - edge / 2.))
            .left(px(size - 1.5 - edge / 2.))
            .size(px(edge))
            .rounded_full()
    };
    match status {
        None | Some(ProgramState::Idle) => holder,
        Some(state @ ProgramState::Working) => {
            let turn = motion.donut_turn().unwrap_or_default();
            holder.child(
                mark(DONUT_SIZE + 3.)
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(ring)
                    .child(
                        icon("donut")
                            .flex_none()
                            .size(px(DONUT_SIZE))
                            .text_color(super::state_color(state, theme))
                            .with_transformation(Transformation::rotate(gpui::radians(
                                turn * std::f32::consts::TAU,
                            ))),
                    ),
            )
        }
        Some(state) => {
            let hop = matches!(state, ProgramState::Blocked | ProgramState::Error)
                .then(|| motion.hop())
                .flatten();
            holder
                .child(
                    mark(8.)
                        .bg(super::state_color(state, theme))
                        .border(px(1.5))
                        .border_color(ring),
                )
                .when_some(hop, |holder, hop| holder.top(px(-hop)))
        }
    }
}

fn icon_offset(index: usize, tile: f32) -> f32 {
    match index {
        0 => 0.,
        _ => tile * (0.125 + (index - 1) as f32 * 0.075),
    }
}

/// Full rounded tiles layered behind the focused icon, which paints last.
pub fn render_icons(
    items: &[TabIcon],
    shell: ShellIconTheme,
    text: Hsla,
    background: Hsla,
    size: f32,
    theme: &Theme,
) -> Option<AnyElement> {
    if items.is_empty() {
        return None;
    }
    let tile = size + 4.;
    let width = tile + icon_offset(items.len() - 1, tile);
    let icons = items.iter().enumerate().rev().map(|(index, item)| {
        let look = icon_look(*item, shell, text, theme);
        let scale = 1. - index as f32 * 0.1;
        let edge = tile * scale;
        div()
            .absolute()
            .top(px((tile - edge) / 2.))
            .left(px(tile + icon_offset(index, tile) - edge))
            .flex()
            .items_center()
            .justify_center()
            .size(px(edge))
            .rounded(px(edge * 0.24))
            .bg(look.tile.unwrap_or(background))
            .when(item.colored && index + 1 < items.len(), |tile| {
                tile.shadow(vec![
                    BoxShadow::new(px(0.75), px(0.5), theme.shadow.opacity(0.65))
                        .blur_radius(px(1.5)),
                ])
            })
            .child(
                icon(item.program.icon())
                    .size(px(if item.colored {
                        edge * 0.72
                    } else {
                        size * scale
                    }))
                    .text_color(look.glyph),
            )
    });
    Some(
        div()
            .relative()
            .flex_none()
            .w(px(width))
            .h(px(tile))
            .children(icons)
            .into_any_element(),
    )
}

impl Workspace {
    /// The icons tab `window_id` of the current session shows, horizontal or vertical.
    pub fn tab_icon_list(
        &self,
        window_id: &str,
        vertical: bool,
        model: &HostModel,
    ) -> Vec<TabIcon> {
        let Some(view) = model.view() else {
            return Vec::new();
        };
        let Some(window) = view.windows.iter().find(|w| w.id() == window_id) else {
            return Vec::new();
        };
        let selected = view.active_window_id.as_deref() == Some(window_id);
        self.icons_for_tab(window, model, selected, vertical)
    }

    pub(super) fn icons_for_tab(
        &self,
        window: &Window,
        model: &HostModel,
        selected: bool,
        vertical: bool,
    ) -> Vec<TabIcon> {
        let interface = &self.settings.interface;
        tab_icons(
            window,
            model,
            selected,
            interface.tab_icon_color,
            icon_limit(interface, vertical),
        )
    }
}

/// How many icons a tab shows in the given orientation.
pub fn icon_limit(interface: &InterfaceSettings, vertical: bool) -> u8 {
    interface.tab_icons.min(if vertical {
        VERTICAL_MAX
    } else {
        HORIZONTAL_MAX
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_attention_and_done_dots_move() {
        use ActivityDotPosition::{OnIcon, Right};
        use ProgramState::*;
        for position in [OnIcon, Right] {
            assert_eq!(status_positions(None, position), (None, None));
            assert_eq!(status_positions(Some(Idle), position), (None, None));
            assert_eq!(
                status_positions(Some(Working), position),
                (Some(Working), None)
            );
        }
        for state in [Blocked, Error, Done] {
            assert_eq!(status_positions(Some(state), OnIcon), (Some(state), None));
            assert_eq!(status_positions(Some(state), Right), (None, Some(state)));
        }
    }

    #[test]
    fn colored_icons_take_program_and_shell_colors() {
        let theme = Theme::from_noctalia(&Default::default());
        let text = theme.text;
        let shell = |colored| TabIcon {
            program: Program::Shell,
            colored,
            terminal_colors: Some((0xaabbcc, 0x112233)),
        };
        assert_eq!(
            icon_look(shell(false), ShellIconTheme::Accent, text, &theme),
            IconLook {
                glyph: text,
                tile: None
            }
        );
        let accent = icon_look(shell(true), ShellIconTheme::Accent, text, &theme);
        assert_eq!(accent.tile, Some(color(0x112233)));
        assert_eq!(accent.glyph, color(0xaabbcc));
        let themed = icon_look(shell(true), ShellIconTheme::Theme, text, &theme);
        assert_eq!(themed.tile, Some(color(0x112233)));
        assert_eq!(themed.glyph, color(0xaabbcc));
        let artwork = icon_look(shell(true), ShellIconTheme::Default, text, &theme);
        assert_eq!(artwork.tile, Some(color(0x112233)));
        let git = TabIcon {
            program: Program::Git,
            colored: true,
            terminal_colors: None,
        };
        let git = icon_look(git, ShellIconTheme::Accent, text, &theme);
        assert_eq!(git.tile, Some(color(0xc03d2c)));
    }

    #[test]
    fn limits_follow_orientation() {
        let mut interface = InterfaceSettings {
            tab_icons: 5,
            ..Default::default()
        };
        assert_eq!(icon_limit(&interface, true), 3);
        assert_eq!(icon_limit(&interface, false), 5);
        interface.tab_icons = 0;
        assert_eq!(icon_limit(&interface, false), 0);
    }
}
