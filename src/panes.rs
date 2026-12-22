//! Workspaces: layouts of panes picked from any session on any host. They live only in this
//! client's state. A workspace arranges panes its own way and never moves, closes or
//! rearranges them in the tabs they come from.
use crate::rex::view::{self, Block, Layer, Node, Rect, Split, Window};
use serde::{Deserialize, Serialize};

/// The least share of a split either side keeps.
const LEAST: f64 = 0.05;

/// A pane from a host's tab.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub block: String,
    /// The host's ID in the settings or on the home server.
    pub host: String,
    /// The session it was last seen in.
    pub session: String,
    /// What the workspace calls it, instead of its title.
    pub label: Option<String>,
}

/// Panes side by side or stacked: one pane, or a split of two layouts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    Pane(String),
    Split(Box<Halves>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Halves {
    pub id: String,
    /// One above the other, rather than side by side.
    pub stacked: bool,
    /// The first half's share.
    pub ratio: f64,
    pub before: Layout,
    pub after: Layout,
}

/// Panes floating over the others.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Floating {
    pub id: String,
    /// x, y, width and height, as fractions of the pane area.
    pub bounds: [f64; 4],
    pub minimized: bool,
    pub layout: Layout,
}

/// The side of a pane another goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Side {
    pub stacked: bool,
    pub after: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub focused: Option<String>,
    pub zoomed: Option<String>,
    /// Counts the splits and floating windows made here, for their IDs.
    pub made: u64,
    pub sources: Vec<Source>,
    pub tiled: Option<Layout>,
    pub floating: Vec<Floating>,
}

impl Layout {
    fn blocks<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Self::Pane(block) => out.push(block),
            Self::Split(halves) => {
                halves.before.blocks(out);
                halves.after.blocks(out);
            }
        }
    }

    fn contains(&self, block: &str) -> bool {
        match self {
            Self::Pane(own) => own == block,
            Self::Split(halves) => halves.before.contains(block) || halves.after.contains(block),
        }
    }

    /// The layout without `block`, whose neighbor takes its place; none if that was all.
    fn without(self, block: &str) -> Option<Self> {
        match self {
            Self::Pane(own) => (own != block).then_some(Self::Pane(own)),
            Self::Split(halves) => {
                let Halves {
                    id,
                    stacked,
                    ratio,
                    before,
                    after,
                } = *halves;
                match (before.without(block), after.without(block)) {
                    (Some(before), Some(after)) => Some(Self::Split(Box::new(Halves {
                        id,
                        stacked,
                        ratio,
                        before,
                        after,
                    }))),
                    (one, other) => one.or(other),
                }
            }
        }
    }

    /// Split `anchor`'s place in two, for `block` to take one half.
    fn insert(&mut self, block: &str, anchor: &str, side: Side, id: &str) -> bool {
        match self {
            Self::Pane(own) if own == anchor => {
                let (new, old) = (Self::Pane(block.to_owned()), Self::Pane(own.clone()));
                let (before, after) = if side.after { (old, new) } else { (new, old) };
                *self = Self::Split(Box::new(Halves {
                    id: id.to_owned(),
                    stacked: side.stacked,
                    ratio: 0.5,
                    before,
                    after,
                }));
                true
            }
            Self::Pane(_) => false,
            Self::Split(halves) => {
                halves.before.insert(block, anchor, side, id)
                    || halves.after.insert(block, anchor, side, id)
            }
        }
    }

    fn rename(&mut self, change: &impl Fn(&str) -> Option<String>) {
        match self {
            Self::Pane(own) => {
                if let Some(new) = change(own) {
                    *own = new;
                }
            }
            Self::Split(halves) => {
                halves.before.rename(change);
                halves.after.rename(change);
            }
        }
    }

    /// Set the ratio of the split whose border lies between these two panes.
    fn resize(&mut self, before: &str, after: &str, ratio: f64) -> bool {
        let Self::Split(halves) = self else {
            return false;
        };
        let (mut first, mut second) = (Vec::new(), Vec::new());
        halves.before.blocks(&mut first);
        halves.after.blocks(&mut second);
        if first.last() == Some(&before) && second.first() == Some(&after) {
            halves.ratio = ratio.clamp(LEAST, 1. - LEAST);
            return true;
        }
        halves.before.resize(before, after, ratio) || halves.after.resize(before, after, ratio)
    }

    /// The layout as a server describes a tab's, each part with its place in `rect`.
    fn node(&self, rect: Rect) -> Node {
        let place = vec![rect.x, rect.y, rect.w, rect.h];
        match self {
            Self::Pane(block) => Node {
                rect: place,
                block_id: Some(block.clone()),
                split: None,
            },
            Self::Split(halves) => {
                let mut split = Split {
                    split_id: Some(halves.id.clone()),
                    direction: if halves.stacked {
                        "vertical"
                    } else {
                        "horizontal"
                    }
                    .into(),
                    ratio: halves.ratio,
                    ..Default::default()
                };
                let (before, after) = view::split_rects(&split, rect);
                split.before = halves.before.node(before);
                split.after = halves.after.node(after);
                Node {
                    rect: place,
                    block_id: None,
                    split: Some(Box::new(split)),
                }
            }
        }
    }
}

impl Workspace {
    pub fn new(id: String, name: String) -> Self {
        Self {
            id,
            name,
            ..Default::default()
        }
    }

    pub fn source(&self, block: &str) -> Option<&Source> {
        self.sources.iter().find(|source| source.block == block)
    }

    fn next_id(&mut self, kind: &str) -> String {
        self.made += 1;
        format!("{}:{kind}:{}", self.id, self.made)
    }

    fn floating_with(&mut self, block: &str) -> Option<&mut Floating> {
        self.floating
            .iter_mut()
            .find(|floating| floating.layout.contains(block))
    }

    /// Add a pane beside `anchor`, or beside the focused one. One already here is moved.
    /// It takes focus.
    pub fn add(&mut self, source: Source, beside: Option<(&str, Side)>) {
        let block = source.block.clone();
        let beside = beside
            .map(|(anchor, side)| (anchor.to_owned(), side))
            .filter(|(anchor, _)| self.source(anchor).is_some());
        if beside.as_ref().is_some_and(|(anchor, _)| *anchor == block) {
            return;
        }
        self.unplace(&block);
        self.sources.retain(|known| known.block != block);
        self.sources.push(source);
        self.place(&block, beside);
        self.zoomed = None;
        self.focused = Some(block);
    }

    fn place(&mut self, block: &str, beside: Option<(String, Side)>) {
        let id = self.next_id("split");
        let (anchor, side) = beside.unwrap_or_else(|| {
            let anchor = self.focused.clone().unwrap_or_default();
            let right = Side {
                stacked: false,
                after: true,
            };
            (anchor, right)
        });
        if let Some(floating) = self.floating_with(&anchor) {
            floating.layout.insert(block, &anchor, side, &id);
            return;
        }
        match &mut self.tiled {
            None => self.tiled = Some(Layout::Pane(block.to_owned())),
            Some(tiled) => {
                if !tiled.insert(block, &anchor, side, &id) {
                    // Nothing to go beside: after everything else.
                    let mut last = Vec::new();
                    tiled.blocks(&mut last);
                    let last = last.last().map(|last| (*last).to_owned());
                    tiled.insert(block, &last.unwrap_or_default(), side, &id);
                }
            }
        }
    }

    /// Take a pane out of the layout, keeping what's known of it.
    fn unplace(&mut self, block: &str) {
        self.tiled = self.tiled.take().and_then(|tiled| tiled.without(block));
        self.floating = std::mem::take(&mut self.floating)
            .into_iter()
            .filter_map(|floating| {
                Some(Floating {
                    layout: floating.layout.without(block)?,
                    ..floating
                })
            })
            .collect();
    }

    /// Take a pane out of the workspace. Its neighbor takes focus.
    pub fn remove(&mut self, block: &str) {
        let order = self.blocks();
        self.unplace(block);
        self.sources.retain(|source| source.block != block);
        if self.zoomed.as_deref() == Some(block) {
            self.zoomed = None;
        }
        if self.focused.as_deref() == Some(block) {
            let at = order.iter().position(|b| b == block).unwrap_or(0);
            let next = order.get(at + 1).or(at.checked_sub(1).map(|i| &order[i]));
            self.focused = next.cloned();
        }
    }

    pub fn move_beside(&mut self, block: &str, anchor: &str, side: Side) {
        if block == anchor || self.source(block).is_none() || self.source(anchor).is_none() {
            return;
        }
        self.unplace(block);
        self.place(block, Some((anchor.to_owned(), side)));
        self.focus(block);
    }

    pub fn swap(&mut self, one: &str, other: &str) {
        let change = |block: &str| {
            if block == one {
                Some(other.to_owned())
            } else {
                (block == other).then(|| one.to_owned())
            }
        };
        if let Some(tiled) = &mut self.tiled {
            tiled.rename(&change);
        }
        for floating in &mut self.floating {
            floating.layout.rename(&change);
        }
    }

    pub fn resize(&mut self, before: &str, after: &str, ratio: f64) {
        let tiled = self.tiled.iter_mut();
        let floating = self
            .floating
            .iter_mut()
            .map(|floating| &mut floating.layout);
        for layout in tiled.chain(floating) {
            if layout.resize(before, after, ratio) {
                return;
            }
        }
    }

    /// Focus a pane, bringing it into view if something hides it.
    pub fn focus(&mut self, block: &str) {
        if self.source(block).is_none() {
            return;
        }
        if self.zoomed.as_deref().is_some_and(|zoomed| zoomed != block) {
            self.zoomed = None;
        }
        if let Some(at) = self
            .floating
            .iter()
            .position(|floating| floating.layout.contains(block))
        {
            let mut floating = self.floating.remove(at);
            floating.minimized = false;
            self.floating.push(floating);
        }
        self.focused = Some(block.to_owned());
    }

    pub fn toggle_zoom(&mut self, block: &str) {
        if self.zoomed.is_some() {
            self.zoomed = None;
        } else if self.source(block).is_some() {
            self.focus(block);
            self.zoomed = Some(block.to_owned());
        }
    }

    pub fn float(&mut self, block: &str, bounds: [f64; 4]) {
        if self.source(block).is_none() {
            return;
        }
        self.unplace(block);
        let id = self.next_id("layer");
        self.floating.push(Floating {
            id,
            bounds,
            minimized: false,
            layout: Layout::Pane(block.to_owned()),
        });
        self.focus(block);
    }

    pub fn set_layer_bounds(&mut self, layer: &str, bounds: [f64; 4]) {
        if let Some(floating) = self.floating.iter_mut().find(|f| f.id == layer) {
            floating.bounds = bounds;
        }
    }

    pub fn minimize_layer(&mut self, layer: &str, minimized: bool, focus: bool) {
        let Some(floating) = self.floating.iter_mut().find(|f| f.id == layer) else {
            return;
        };
        floating.minimized = minimized;
        let mut blocks = Vec::new();
        floating.layout.blocks(&mut blocks);
        let first = blocks[0].to_owned();
        if focus && !minimized {
            self.focus(&first);
        } else if minimized && blocks.iter().any(|b| self.focused.as_deref() == Some(*b)) {
            self.focused = self.shown().into_iter().next();
        }
    }

    /// Restack a floating window just behind (`lower`) or in front of another.
    pub fn restack_layer(&mut self, layer: &str, relative: &str, lower: bool) {
        let Some(from) = self.floating.iter().position(|f| f.id == layer) else {
            return;
        };
        let floating = self.floating.remove(from);
        let to = self
            .floating
            .iter()
            .position(|f| f.id == relative)
            .map_or(self.floating.len(), |at| at + usize::from(!lower));
        self.floating.insert(to, floating);
    }

    pub fn layer_blocks(&self, layer: &str) -> Vec<String> {
        let mut blocks = Vec::new();
        if let Some(floating) = self.floating.iter().find(|f| f.id == layer) {
            floating.layout.blocks(&mut blocks);
        }
        blocks.into_iter().map(str::to_owned).collect()
    }

    /// Every pane, tiled ones first.
    pub fn blocks(&self) -> Vec<String> {
        let mut blocks = Vec::new();
        for layout in self
            .tiled
            .iter()
            .chain(self.floating.iter().map(|floating| &floating.layout))
        {
            layout.blocks(&mut blocks);
        }
        blocks.into_iter().map(str::to_owned).collect()
    }

    /// The panes that aren't minimized.
    fn shown(&self) -> Vec<String> {
        let mut blocks = Vec::new();
        for layout in self.tiled.iter().chain(
            self.floating
                .iter()
                .filter(|floating| !floating.minimized)
                .map(|floating| &floating.layout),
        ) {
            layout.blocks(&mut blocks);
        }
        blocks.into_iter().map(str::to_owned).collect()
    }

    /// Focus the next or previous pane that shows, wrapping around.
    pub fn step_focus(&mut self, forward: bool) {
        let shown = self.shown();
        if shown.is_empty() {
            return;
        }
        let at = shown
            .iter()
            .position(|block| self.focused.as_ref() == Some(block));
        let next = match at {
            Some(at) if forward => (at + 1) % shown.len(),
            Some(at) => (at + shown.len() - 1) % shown.len(),
            None => 0,
        };
        self.focus(&shown[next]);
    }

    /// The workspace as a tab, with `describe` giving each pane's block.
    pub fn window(&self, describe: impl Fn(&Source) -> Block) -> Window {
        let blocks = |layout: &Layout| {
            let mut ids = Vec::new();
            layout.blocks(&mut ids);
            ids.into_iter()
                .filter_map(|id| self.source(id).map(&describe))
                .collect()
        };
        let tiled = self.tiled.iter().map(|tiled| Layer {
            layer_id: Some(format!("{}:tiled", self.id)),
            kind: "tiled".into(),
            bounds: vec![0., 0., 1., 1.],
            state: None,
            layout: Some(tiled.node(Rect::FULL)),
            blocks: blocks(tiled),
        });
        let floating = self.floating.iter().map(|floating| {
            let [x, y, w, h] = floating.bounds;
            Layer {
                layer_id: Some(floating.id.clone()),
                kind: "floating".into(),
                bounds: floating.bounds.to_vec(),
                state: Some(
                    if floating.minimized {
                        "minimized"
                    } else {
                        "normal"
                    }
                    .into(),
                ),
                layout: Some(floating.layout.node(Rect { x, y, w, h })),
                blocks: blocks(&floating.layout),
            }
        });
        Window {
            window_id: Some(format!("{}:tab", self.id)),
            label: self.name.clone(),
            focused_block_id: self
                .focused
                .clone()
                .or_else(|| self.shown().first().cloned()),
            zoomed_block_id: self.zoomed.clone(),
            layers: tiled.chain(floating).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIGHT: Side = Side {
        stacked: false,
        after: true,
    };
    const BELOW: Side = Side {
        stacked: true,
        after: true,
    };

    fn source(block: &str) -> Source {
        Source {
            block: block.into(),
            host: format!("host-of-{block}"),
            session: "s".into(),
            label: None,
        }
    }

    fn block(source: &Source) -> Block {
        Block {
            block_id: Some(source.block.clone()),
            ..Default::default()
        }
    }

    fn rects(workspace: &Workspace) -> Vec<(String, [f64; 4])> {
        let panes = workspace.window(block).panes().into_iter();
        panes
            .map(|p| (p.block_id, [p.rect.x, p.rect.y, p.rect.w, p.rect.h]))
            .collect()
    }

    /// a on the left, b over c on the right.
    fn three() -> Workspace {
        let mut workspace = Workspace::new("w".into(), "Three".into());
        workspace.add(source("a"), None);
        workspace.add(source("b"), None);
        workspace.add(source("c"), Some(("b", BELOW)));
        workspace
    }

    #[test]
    fn panes_split_the_space_and_give_it_back() {
        let mut workspace = three();
        assert_eq!(
            rects(&workspace),
            [
                ("a".into(), [0., 0., 0.5, 1.]),
                ("b".into(), [0.5, 0., 0.5, 0.5]),
                ("c".into(), [0.5, 0.5, 0.5, 0.5]),
            ]
        );
        assert_eq!(workspace.focused.as_deref(), Some("c"));
        // The dividers name the panes beside them, as a server's do.
        let dividers = workspace.window(block).dividers();
        let outer = &dividers[0];
        assert_eq!((&*outer.before_block, &*outer.after_block), ("a", "b"));
        workspace.resize("a", "b", 0.3);
        workspace.resize("b", "c", 2.);
        assert_eq!(rects(&workspace)[0].1, [0., 0., 0.3, 1.]);
        assert!((rects(&workspace)[1].1[3] - 0.95).abs() < 1e-9);

        workspace.remove("c");
        assert_eq!(workspace.focused.as_deref(), Some("b"));
        assert_eq!(rects(&workspace)[1].1, [0.3, 0., 0.7, 1.]);
        workspace.remove("b");
        workspace.remove("a");
        assert_eq!((workspace.tiled, workspace.focused), (None, None));
    }

    #[test]
    fn panes_move_swap_and_step() {
        let mut workspace = three();
        workspace.move_beside("a", "c", RIGHT);
        assert_eq!(workspace.blocks(), ["b", "c", "a"]);
        workspace.swap("b", "a");
        assert_eq!(workspace.blocks(), ["a", "c", "b"]);
        assert_eq!(workspace.focused.as_deref(), Some("a"));
        workspace.step_focus(false);
        assert_eq!(workspace.focused.as_deref(), Some("b"));
        workspace.step_focus(true);
        assert_eq!(workspace.focused.as_deref(), Some("a"));
        // Adding one that's here moves it rather than showing it twice.
        workspace.add(source("b"), Some(("a", BELOW)));
        assert_eq!(workspace.blocks(), ["a", "b", "c"]);
        assert_eq!(workspace.sources.len(), 3);
    }

    #[test]
    fn floating_panes_minimize_restack_and_dock() {
        let mut workspace = three();
        workspace.float("a", [0.1, 0.1, 0.5, 0.5]);
        workspace.float("b", [0.2, 0.2, 0.5, 0.5]);
        assert_eq!(workspace.blocks(), ["c", "a", "b"]);
        let layer = |workspace: &Workspace, i: usize| workspace.floating[i].id.clone();
        let (a, b) = (layer(&workspace, 0), layer(&workspace, 1));
        workspace.minimize_layer(&b, true, false);
        assert_eq!(workspace.window(block).minimized_layers().len(), 1);
        assert_eq!(
            workspace.focused.as_deref(),
            Some("c"),
            "focus stays in view"
        );
        workspace.restack_layer(&b, &a, true);
        assert_eq!(layer(&workspace, 0), b);
        workspace.minimize_layer(&b, false, true);
        assert_eq!(workspace.focused.as_deref(), Some("b"));
        workspace.move_beside("b", "c", RIGHT);
        assert_eq!(workspace.floating.len(), 1);
        workspace.toggle_zoom("a");
        assert_eq!(rects(&workspace), [("a".into(), [0., 0., 1., 1.])]);
        workspace.focus("c");
        assert_eq!(workspace.zoomed, None);
    }

    #[test]
    fn workspaces_survive_the_state_file() {
        let mut workspace = three();
        workspace.float("a", [0.1, 0.1, 0.5, 0.5]);
        let state = crate::settings::State {
            workspaces: vec![workspace],
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.toml");
        state.save(&path).unwrap();
        assert_eq!(crate::settings::State::load(&path).unwrap(), state);
    }
}
