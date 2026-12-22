//! Workspaces: panes from any host's tabs side by side, laid out in this client alone.
//!
//! The rest of the window sees an open workspace as a host of its own, with one session of
//! one tab. Its model is composed here from the hosts the panes come from, whose streams
//! draw them, and calls about its layout are answered here. What's meant for a pane's
//! program goes on to its own host and session.
use super::{
    HostEntry, SIDEBAR_HOVER, SIDEBAR_SELECTED, Workspace,
    actions::{Outcome, Target},
    context_menu::{Command, ContextMenu, Item},
    dragging::Side as DropSide,
    overlay::{Confirm, ListKind, RenameTarget},
    preferences,
    sidebar::sidebar_list,
    sidebar_views::view_title,
    tab_icons,
};
use crate::{
    panes::{self, Side, Source},
    rex::{
        activity::ProgramState,
        data::TERMINAL_CREATOR,
        endpoint::Endpoint,
        host::{Connection, HostCommand, HostHandle, HostModel},
        view::{self, Block, SessionSummary, View},
    },
    settings::{HostConfig, SidebarView, State},
    ui::{
        components::{small_icon_button, title},
        fuzzy,
        icons::icon,
        theme::Theme,
        titles,
    },
};
use gpui::{
    AnyElement, Context, IntoElement, MouseButton, Pixels, Point, SharedString, Task, Window, div,
    prelude::*, px,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

/// How long a divider rests before its new place is saved.
const SAVE_DELAY: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WorkspaceCommand {
    Rename,
    AddPane,
    MoveUp,
    MoveDown,
    Delete,
}

/// The client's own host, and which workspace is open on it.
pub(super) struct Workspaces {
    entry: HostEntry,
    open: Option<String>,
    revision: u64,
    /// The blocks each host was last asked to stream, by its model's address.
    watched: HashMap<usize, HashSet<String>>,
    /// Where the pane picked in Add Pane goes.
    adding: Option<(String, Side)>,
    /// The pane Add to Workspace is about.
    source: Option<Source>,
    saving: Option<Task<()>>,
}

impl Workspaces {
    pub fn new(state: &State, window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let (handle, commands) = HostHandle::client_side(Endpoint::local());
        let task = cx.spawn_in(window, async move |this, cx| {
            while let Ok(command) = commands.recv_async().await {
                let handled = this.update_in(cx, |ws, window, cx| {
                    ws.workspace_host_command(command, window, cx)
                });
                if handled.is_err() {
                    break;
                }
            }
        });
        Self {
            entry: HostEntry {
                config: HostConfig {
                    id: "workspaces".into(),
                    label: "Workspaces".into(),
                    endpoint: String::new(),
                },
                handle,
                server_id: None,
                _wake: task,
                _frames: Task::ready(()),
            },
            open: state
                .last_workspace
                .clone()
                .filter(|open| state.workspaces.iter().any(|known| known.id == *open)),
            revision: 0,
            watched: HashMap::new(),
            adding: None,
            source: None,
            saving: None,
        }
    }

    pub fn open(&self) -> Option<&str> {
        self.open.as_deref()
    }

    pub fn host(&self) -> Option<&HostEntry> {
        self.open.is_some().then_some(&self.entry)
    }
}

/// Where the server's `direction` and `side` put a new or moved pane.
fn side_of(payload: &Value) -> Side {
    Side {
        stacked: payload["direction"] == "vertical",
        after: payload["side"] != "before",
    }
}

fn bounds_of(payload: &Value) -> Option<[f64; 4]> {
    let bounds = payload["bounds"].as_array()?;
    let bounds: Vec<f64> = bounds.iter().filter_map(Value::as_f64).collect();
    bounds.try_into().ok()
}

fn handle_key(handle: &HostHandle) -> usize {
    Arc::as_ptr(&handle.model) as usize
}

impl Workspace {
    /// A workspace is on screen, rather than a session.
    pub fn workspace_open(&self) -> bool {
        self.workspaces.open.is_some()
    }

    pub fn workspace_names(&self) -> Vec<String> {
        let workspaces = self.state.workspaces.iter();
        workspaces.map(|known| known.name.clone()).collect()
    }

    /// The workspace on screen.
    pub fn shown_workspace(&self) -> Option<&panes::Workspace> {
        self.saved_workspace(self.workspaces.open()?)
    }

    fn saved_workspace(&self, id: &str) -> Option<&panes::Workspace> {
        self.state.workspaces.iter().find(|known| known.id == id)
    }

    fn host_named(&self, id: &str) -> Option<usize> {
        self.hosts.iter().position(|host| host.config.id == id)
    }

    /// The host and session a pane on screen belongs to.
    pub(super) fn pane_home(&self, block: &str) -> (usize, String) {
        match self.shown_workspace() {
            Some(open) => open
                .source(block)
                .and_then(|source| Some((self.host_named(&source.host)?, source.session.clone())))
                .unwrap_or((self.active, String::new())),
            None => (
                self.active,
                self.session_host()
                    .handle
                    .snapshot()
                    .selected
                    .unwrap_or_default(),
            ),
        }
    }

    /// The host of the focused pane, or the active one.
    pub(super) fn focused_host(&self) -> &HostEntry {
        let focused = self.shown_workspace().and_then(|w| w.focused.as_deref());
        match focused {
            Some(block) => &self.hosts[self.pane_home(block).0],
            None => self.session_host(),
        }
    }

    /// The host, session and block of each pane in the open workspace.
    pub(super) fn workspace_panes(&self) -> Vec<(usize, String, String)> {
        let sources = self.shown_workspace().into_iter().flat_map(|w| &w.sources);
        sources
            .filter_map(|source| {
                let host = self.host_named(&source.host)?;
                Some((host, source.session.clone(), source.block.clone()))
            })
            .collect()
    }

    /// The hosts with something on screen: the active one, or those a workspace draws from.
    pub(super) fn hosts_on_screen(&self) -> Vec<usize> {
        if !self.workspace_open() {
            return vec![self.active];
        }
        let mut hosts: Vec<usize> = self.workspace_panes().iter().map(|p| p.0).collect();
        hosts.sort();
        hosts.dedup();
        hosts
    }

    /// Bring the client's own host up to date with the hosts its panes come from, and have
    /// those stream what the open workspace shows.
    pub(super) fn compose_workspaces(&mut self) {
        if let Some(open) = &self.workspaces.open
            && self.saved_workspace(open).is_none()
        {
            // Deleted, perhaps from another window.
            self.close_workspace_view();
        }
        if !self.state.workspaces.is_empty() {
            let models: Vec<HostModel> = self.hosts.iter().map(|h| h.handle.snapshot()).collect();
            self.follow_sources(&models);
            self.compose_model(&models);
        }
        self.watch_panes();
    }

    fn compose_model(&mut self, models: &[HostModel]) {
        self.workspaces.revision += 1;
        let focused = self.focused_host().handle.clone();
        let focused_model = focused.snapshot();
        let mut model = HostModel {
            connection: Connection::Connected,
            api_revision: focused_model.api_revision,
            server_revision: focused_model.server_revision,
            client_id: focused_model.client_id,
            keymap: focused_model.keymap,
            selected: self.workspaces.open.clone(),
            ..Default::default()
        };
        for workspace in &self.state.workspaces {
            let open = self.workspaces.open.as_ref() == Some(&workspace.id);
            let window = workspace.window(|source| {
                let block = self.host_named(&source.host).and_then(|host| {
                    let window = models[host].views.values();
                    let mut windows = window.filter_map(|view| view.window_of(&source.block));
                    windows.next()?.block(&source.block).cloned()
                });
                let mut block = block.unwrap_or_else(|| Block {
                    block_id: Some(source.block.clone()),
                    creator_name: TERMINAL_CREATOR.into(),
                    ..Default::default()
                });
                if let Some(label) = &source.label {
                    block.label = label.clone();
                }
                block
            });
            for source in &workspace.sources {
                let Some(host) = self.host_named(&source.host) else {
                    continue;
                };
                if let Some(state) = models[host].blocks.get(&source.block) {
                    model.blocks.insert(source.block.clone(), state.clone());
                }
                if open && let Some(pane) = models[host].panes.get(&source.block) {
                    model.panes.insert(source.block.clone(), pane.clone());
                }
            }
            model.sessions.push(SessionSummary {
                session_id: workspace.id.clone(),
                label: workspace.name.clone(),
            });
            model.views.insert(
                workspace.id.clone(),
                View {
                    revision: self.workspaces.revision,
                    session_id: Some(workspace.id.clone()),
                    label: workspace.name.clone(),
                    active_window_id: window.window_id.clone(),
                    windows: vec![window],
                },
            );
        }
        let entry = &mut self.workspaces.entry;
        entry.handle.endpoint = focused.endpoint.clone();
        *entry.handle.model.lock().expect("host model") = model;
    }

    /// Keep each pane's session current as tabs move between sessions, and drop panes that
    /// closed. One is gone only once every session on its host has been looked through.
    fn follow_sources(&mut self, models: &[HostModel]) {
        let mut moved = Vec::new();
        let mut gone = Vec::new();
        let mut load = Vec::new();
        for (index, workspace) in self.state.workspaces.iter().enumerate() {
            for source in &workspace.sources {
                let Some(host) = self.host_named(&source.host) else {
                    continue;
                };
                let model = &models[host];
                if model.connection != Connection::Connected {
                    continue;
                }
                if let Some(session) = model.session_of_block(&source.block) {
                    if session != source.session {
                        moved.push((index, source.block.clone(), session.to_owned()));
                    }
                    continue;
                }
                let sessions = model.sessions.iter().map(|s| &s.session_id);
                let unread: Vec<_> = sessions
                    .filter(|id| !model.views.contains_key(*id))
                    .cloned()
                    .collect();
                if unread.is_empty() {
                    gone.push((index, source.block.clone()));
                }
                load.extend(unread.into_iter().map(|session| (host, session)));
            }
        }
        for (host, session) in load {
            self.load_session(host, session);
        }
        if moved.is_empty() && gone.is_empty() {
            return;
        }
        for (index, block, session) in moved {
            let sources = &mut self.state.workspaces[index].sources;
            if let Some(source) = sources.iter_mut().find(|source| source.block == block) {
                source.session = session;
            }
        }
        for (index, block) in gone {
            self.state.workspaces[index].remove(&block);
        }
        self.save_state();
    }

    /// Load a session's tabs, once per connection.
    fn load_session(&mut self, host: usize, session: String) {
        let entry = &self.hosts[host];
        let key = (entry.config.id.clone(), session.clone());
        if self.loaded_sessions.insert(key) {
            entry.handle.send(HostCommand::LoadSession(session));
        }
    }

    fn load_every_session(&mut self) {
        for host in 0..self.hosts.len() {
            let model = self.hosts[host].handle.snapshot();
            if model.connection != Connection::Connected {
                continue;
            }
            for session in model.sessions {
                if !model.views.contains_key(&session.session_id) {
                    self.load_session(host, session.session_id);
                }
            }
        }
    }

    fn watch_panes(&mut self) {
        let mut wanted: HashMap<usize, HashSet<String>> = HashMap::new();
        for (host, _, block) in self.workspace_panes() {
            let key = handle_key(&self.hosts[host].handle);
            wanted.entry(key).or_default().insert(block);
        }
        for host in &self.hosts {
            let key = handle_key(&host.handle);
            let blocks = wanted.get(&key).cloned().unwrap_or_default();
            let known = self.workspaces.watched.get(&key);
            if known.map_or(!blocks.is_empty(), |known| *known != blocks) {
                host.handle.send(HostCommand::Watch(blocks.clone()));
            }
        }
        self.workspaces.watched = wanted;
    }

    /// Forget what was on screen, as when switching hosts.
    fn clear_view(&mut self) {
        self.new_window_session = None;
        self.panes.clear();
        self.focused = None;
        self.hover_asked = None;
        self.modes.clear();
        self.pending.clear();
    }

    /// Show a workspace. It opens once the host's queue gets to it.
    pub fn open_workspace(&self, id: &str) {
        let handle = &self.workspaces.entry.handle;
        handle.send(HostCommand::Select(id.to_owned()));
    }

    fn show_workspace(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.saved_workspace(&id).is_none() || self.workspaces.open.as_ref() == Some(&id) {
            return;
        }
        if !self.workspace_open() {
            self.session_host().handle.send(HostCommand::Visible(false));
        }
        self.clear_view();
        self.workspaces.open = Some(id.clone());
        self.state.last_workspace = Some(id);
        self.save_state();
        self.sync(window, cx);
    }

    /// Go back to the active host's session.
    pub(super) fn leave_workspace(&mut self, cx: &mut Context<Self>) {
        if self.workspace_open() {
            self.close_workspace_view();
            self.save_state();
            cx.notify();
        }
    }

    fn close_workspace_view(&mut self) {
        self.workspaces.open = None;
        self.state.last_workspace = None;
        self.clear_view();
        self.session_host().handle.send(HostCommand::Visible(true));
        self.watch_panes();
        self.refresh_keymap();
    }

    /// Make a workspace, called `name` or by the first number free, and show it.
    pub fn new_workspace(&mut self, name: Option<String>, cx: &mut Context<Self>) -> String {
        let name = name.unwrap_or_else(|| {
            let taken = self.workspace_names();
            (1..)
                .map(|n| format!("Workspace {n}"))
                .find(|name| !taken.contains(name))
                .expect("numbers don't run out")
        });
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let id = format!("workspace:{:x}", since.as_nanos());
        let made = panes::Workspace::new(id.clone(), name);
        self.update_state(|state| state.workspaces.push(made), cx);
        self.open_workspace(&id);
        id
    }

    pub(super) fn delete_workspace(&mut self, id: &str, cx: &mut Context<Self>) {
        self.update_state(|state| state.workspaces.retain(|w| w.id != id), cx);
        self.compose_workspaces();
    }

    /// Ask before deleting a workspace with panes in it.
    fn ask_delete_workspace(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(workspace) = self.saved_workspace(id) else {
            return;
        };
        if workspace.sources.is_empty() {
            return self.delete_workspace(id, cx);
        }
        self.open_confirm(
            format!("Delete {}?", workspace.name),
            "Its panes keep running in their own tabs.".into(),
            "Delete Workspace".into(),
            Confirm::DeleteWorkspace { id: id.to_owned() },
            cx,
        );
    }

    fn edit_workspace(
        &mut self,
        id: &str,
        change: impl FnOnce(&mut panes::Workspace),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(workspace) = self.state.workspaces.iter_mut().find(|w| w.id == id) {
            change(workspace);
            self.save_state();
            self.sync(window, cx);
        }
    }

    /// Add a pane to a workspace, beside `beside` or its focused pane, and show it.
    pub(super) fn add_to_workspace(
        &mut self,
        id: &str,
        source: Source,
        beside: Option<(String, Side)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let beside = beside.as_ref().map(|(anchor, side)| (&**anchor, *side));
        self.edit_workspace(id, |w| w.add(source, beside), window, cx);
        self.open_workspace(id);
    }

    pub(super) fn focus_workspace_pane(&self, block: &str) {
        self.call(
            "session.focus_block",
            json!({"session_id": self.workspaces.open, "block_id": block}),
        );
    }

    /// A command to the client's own host.
    fn workspace_host_command(
        &mut self,
        command: HostCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            HostCommand::Select(id) => self.show_workspace(id, window, cx),
            HostCommand::Call {
                method,
                payload,
                reply,
            } => {
                let Some(result) = self.workspace_call(&method, &payload, window, cx) else {
                    let (host, payload) = self.to_pane_host(payload);
                    self.hosts[host].handle.send(HostCommand::Call {
                        method,
                        payload,
                        reply,
                    });
                    return;
                };
                if let Some(reply) = reply {
                    let _ = reply.send(result);
                } else if let Err(reason) = result {
                    self.notice = Some(reason);
                    cx.notify();
                }
            }
            HostCommand::Input {
                block_id,
                method,
                payload,
                claim,
                ..
            } => {
                let (host, session_id) = self.pane_home(&block_id);
                let (_, payload) = self.to_pane_host(payload);
                self.hosts[host].handle.send(HostCommand::Input {
                    session_id,
                    block_id,
                    method,
                    payload,
                    claim,
                });
            }
            HostCommand::Reconnect => {
                for host in self.hosts_on_screen() {
                    self.hosts[host].handle.send(HostCommand::Reconnect);
                }
            }
            HostCommand::CreateSession {
                reply: Some(reply), ..
            }
            | HostCommand::CallAt { reply, .. }
            | HostCommand::TransferWindow { reply, .. } => {
                let _ = reply.send(Err("A workspace can't do that".into()));
            }
            _ => {}
        }
    }

    /// The host a call is for, by the pane it names or the focused one, and its payload with
    /// that pane's own session.
    fn to_pane_host(&self, mut payload: Value) -> (usize, Value) {
        let named = payload["block_id"].as_str().map(str::to_owned);
        let block = named.or_else(|| self.shown_workspace()?.focused.clone());
        let Some(block) = block else {
            return (self.active, payload);
        };
        let (host, session) = self.pane_home(&block);
        if payload.get("session_id").is_some() {
            payload["session_id"] = json!(session);
            payload["block_id"] = json!(block);
        }
        (host, payload)
    }

    /// Answer a call about a workspace's layout, or none for one that's for a pane's host.
    fn workspace_call(
        &mut self,
        method: &str,
        payload: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Result<Value, String>> {
        let text = |key: &str| payload[key].as_str().unwrap_or_default().to_owned();
        let id = text("session_id");
        let (block, layer) = (text("block_id"), text("layer_id"));
        let mut edit = |change: &mut dyn FnMut(&mut panes::Workspace)| {
            self.edit_workspace(&id, change, window, cx);
        };
        match method {
            "session.focus_block" => edit(&mut |w| w.focus(&block)),
            "session.focus_next_pane" => edit(&mut |w| w.step_focus(true)),
            "session.focus_previous_pane" => edit(&mut |w| w.step_focus(false)),
            "session.focus_direction" => {
                let model = self.workspaces.entry.handle.snapshot();
                let tab = model.views.get(&id)?.active_window()?;
                let from = tab.focused_block_id.as_deref().unwrap_or_default();
                let panes = tab.panes();
                if let Some(next) = view::neighbor(&panes, from, &text("direction")) {
                    self.edit_workspace(&id, |w| w.focus(&next.block_id), window, cx);
                }
            }
            "session.resize_pane" => {
                let (before, after) = (text("before_block_id"), text("after_block_id"));
                let ratio = payload["ratio"].as_f64().unwrap_or(0.5);
                let mut workspaces = self.state.workspaces.iter_mut();
                if let Some(workspace) = workspaces.find(|w| w.id == id) {
                    workspace.resize(&before, &after, ratio);
                }
                // A drag sends many of these.
                self.save_workspaces_later(cx);
                self.sync(window, cx);
            }
            "session.zoom_block" => edit(&mut |w| w.toggle_zoom(&block)),
            "session.move_block" => {
                let anchor = text("anchor_block_id");
                edit(&mut |w| w.move_beside(&block, &anchor, side_of(payload)));
            }
            "session.swap_blocks" => {
                let other = text("other_block_id");
                edit(&mut |w| w.swap(&block, &other));
            }
            "session.float_block" => {
                let bounds = bounds_of(payload).unwrap_or([0.15, 0.12, 0.7, 0.72]);
                edit(&mut |w| w.float(&block, bounds));
            }
            "session.resize_layer" => {
                if let Some(bounds) = bounds_of(payload) {
                    edit(&mut |w| w.set_layer_bounds(&layer, bounds));
                }
            }
            "session.set_layer_state" => {
                let minimized = payload["state"] == "minimized";
                let focus = payload["focus"] == true;
                edit(&mut |w| w.minimize_layer(&layer, minimized, focus));
            }
            "session.raise_layer" | "session.lower_layer" => {
                let beside = text("relative_layer_id");
                let lower = method == "session.lower_layer";
                edit(&mut |w| w.restack_layer(&layer, &beside, lower));
            }
            "block.close" => edit(&mut |w| w.remove(&block)),
            "session.close_layer" => edit(&mut |w| {
                for block in w.layer_blocks(&layer) {
                    w.remove(&block);
                }
            }),
            // Closing the last pane closes its tab, which here only empties the workspace.
            "session.destroy" | "session.close_window" => edit(&mut |w| {
                for block in w.blocks() {
                    w.remove(&block);
                }
            }),
            "session.set_label" | "session.set_window_label" => {
                let name = text("label");
                if !name.is_empty() {
                    edit(&mut |w| w.name = name.clone());
                }
            }
            "session.set_block_label" => {
                let label = Some(text("label")).filter(|label| !label.is_empty());
                edit(&mut |w| {
                    if let Some(source) = w.sources.iter_mut().find(|s| s.block == block) {
                        source.label = label.clone();
                    }
                });
            }
            // A new pane is one picked from the hosts' tabs.
            "session.new_split" | "session.new_layer" | "session.new_window" => {
                let anchor = Some(text("anchor_id")).filter(|anchor| !anchor.is_empty());
                let adding = anchor.map(|anchor| (anchor, side_of(payload)));
                self.pick_pane(adding, window, cx);
            }
            _ if method.starts_with("session.") => {
                return Some(Err("A workspace can't do that".into()));
            }
            _ => return None,
        }
        Some(Ok(Value::Null))
    }

    fn save_workspaces_later(&mut self, cx: &mut Context<Self>) {
        self.workspaces.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let _ = this.update(cx, |ws, cx| {
                ws.workspaces.saving = None;
                ws.save_state();
                cx.notify();
            });
        }));
    }

    /// Open Add Pane, for a pane to go beside `adding` or the focused one.
    fn pick_pane(
        &mut self,
        adding: Option<(String, Side)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.load_every_session();
        self.workspaces.adding = adding;
        self.open_list(ListKind::AddPane, window, cx);
    }

    /// Every terminal in the hosts' tabs that the open workspace doesn't have, by title,
    /// with where it is.
    pub(super) fn addable_panes(&self) -> Vec<(Source, String, String, &'static str)> {
        let here = self.shown_workspace();
        let mut found = Vec::new();
        for host in &self.hosts {
            let model = host.handle.snapshot();
            for session in &model.sessions {
                let view = model.views.get(&session.session_id);
                for block in view.into_iter().flat_map(View::terminal_blocks) {
                    let Some(id) = block.block_id.clone() else {
                        continue;
                    };
                    if here.is_some_and(|here| here.source(&id).is_some()) {
                        continue;
                    }
                    let state = model.blocks.get(&id);
                    let mut place = format!("{} · {}", host.config.label, session.label);
                    let directory = state.and_then(|s| s.pwd.clone().or(s.process.cwd.clone()));
                    if let Some(directory) = directory {
                        place.push_str(&format!(" · {directory}"));
                    }
                    let source = Source {
                        block: id,
                        host: host.config.id.clone(),
                        session: session.session_id.clone(),
                        label: None,
                    };
                    let title = titles::pane_title(block, state);
                    found.push((source, title, place, titles::program_icon(state)));
                }
            }
        }
        found
    }

    /// A pane was picked in Add Pane.
    pub(super) fn pane_picked(
        &mut self,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let beside = self.workspaces.adding.take();
        if let Some(open) = self.workspaces.open.clone() {
            self.add_to_workspace(&open, source, beside, window, cx);
        }
    }

    /// Ask which workspace `source` goes in.
    pub(super) fn choose_workspace_for(
        &mut self,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.workspaces.source = Some(source);
        self.open_list(ListKind::AddToWorkspace, window, cx);
    }

    /// A workspace was chosen for the pane, or a new one called `name`.
    pub(super) fn workspace_picked(
        &mut self,
        id: Option<String>,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self.workspaces.source.take() else {
            return;
        };
        let id = id.unwrap_or_else(|| self.new_workspace(name, cx));
        self.add_to_workspace(&id, source, None, window, cx);
    }

    fn pane_source(&self, host: usize, session: &str, block: &str) -> Option<Source> {
        let entry = self.hosts.get(host)?;
        let model = entry.handle.snapshot();
        let terminal = model.views.get(session)?.terminal_blocks();
        terminal
            .into_iter()
            .any(|known| known.block_id.as_deref() == Some(block))
            .then(|| Source {
                block: block.to_owned(),
                host: entry.config.id.clone(),
                session: session.to_owned(),
                label: None,
            })
    }

    /// The pane a tab stands for: its focused one, or its first.
    pub(super) fn tab_source(&self, host: usize, session: &str, tab: &str) -> Option<Source> {
        let model = self.hosts.get(host)?.handle.snapshot();
        let tab = model.views.get(session)?.window(tab)?;
        let focused = tab.focused_block_id.clone();
        let block = focused.or_else(|| tab.blocks().find_map(|b| b.block_id.clone()))?;
        self.pane_source(host, session, &block)
    }

    /// A sidebar tab dropped on the open workspace.
    pub(super) fn tab_dropped(
        &mut self,
        host: usize,
        session: &str,
        tab: &str,
        beside: Option<(String, DropSide)>,
        cx: &mut Context<Self>,
    ) {
        let (Some(open), Some(source)) = (
            self.workspaces.open.clone(),
            self.tab_source(host, session, tab),
        ) else {
            self.notice = Some("Only terminals can go in a workspace".into());
            return;
        };
        let beside = beside.map(|(anchor, side)| {
            let side = Side {
                stacked: matches!(side, DropSide::Top | DropSide::Bottom),
                after: matches!(side, DropSide::Right | DropSide::Bottom),
            };
            (anchor, side)
        });
        let window = self.window_handle.and_then(|w| w.downcast::<Workspace>());
        cx.defer(move |cx| {
            if let Some(window) = window {
                let _ = window.update(cx, |ws, window, cx| {
                    ws.add_to_workspace(&open, source, beside, window, cx)
                });
            }
        });
    }

    /// Actions that mean something else in a workspace, or nothing. None leaves the action
    /// to what it does in a tab.
    pub(super) fn perform_in_workspace(
        &mut self,
        name: &str,
        target: &Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Outcome> {
        let refused = |why: &str| Some(Err(("refused".to_owned(), why.to_owned())));
        match name {
            "client.workspace.new" => {
                self.new_workspace(None, cx);
                return Some(Ok(Value::Null));
            }
            "client.workspace.switch" => {
                self.open_list(ListKind::Workspaces, window, cx);
                return Some(Ok(Value::Null));
            }
            "client.sidebar.workspaces.toggle" => {
                let interface = &mut self.settings.interface;
                let shown = interface.view_shown(SidebarView::Workspaces);
                interface.show_view(SidebarView::Workspaces, !shown);
                self.save_settings();
                self.show_sidebar(cx);
                cx.notify();
                return Some(Ok(Value::Null));
            }
            _ => {}
        }
        let block = target.block_id.clone().or_else(|| self.focused_block());
        let Some(open) = self.workspaces.open.clone() else {
            return match name {
                "pane.add_to_workspace" => {
                    let source = block.and_then(|block| {
                        let session = self.model().selected?;
                        self.pane_source(self.active, &session, &block)
                    });
                    match source {
                        Some(source) => self.choose_workspace_for(source, window, cx),
                        None => return refused("Only terminals can go in a workspace"),
                    }
                    Some(Ok(Value::Null))
                }
                "client.workspace.add_pane" | "client.workspace.delete" | "pane.show_in_tab" => {
                    refused("No workspace is open")
                }
                _ => None,
            };
        };
        match name {
            "client.workspace.add_pane" | "client.tab.new" => self.pick_pane(None, window, cx),
            "client.workspace.delete" | "session.close" | "client.tab.close" => {
                self.ask_delete_workspace(&open, cx)
            }
            "client.tab.rename" | "session.rename" => {
                self.workspace_command(WorkspaceCommand::Rename, open, window, cx)
            }
            "client.close" => match block {
                Some(block) => self.close_pane(block),
                None => return refused("No pane is focused"),
            },
            "client.tab.next" | "client.tab.previous" => {
                let all = &self.state.workspaces;
                let at = all.iter().position(|w| w.id == open).unwrap_or(0);
                let step = if name == "client.tab.next" {
                    1
                } else {
                    all.len() - 1
                };
                self.open_workspace(&all[(at + step) % all.len()].id);
            }
            "pane.add_to_workspace" => {
                match block.and_then(|block| self.shown_workspace()?.source(&block).cloned()) {
                    Some(source) => self.choose_workspace_for(source, window, cx),
                    None => return refused("No pane is focused"),
                }
            }
            "pane.show_in_tab" => {
                let Some(block) = block else {
                    return refused("No pane is focused");
                };
                let (host, session) = self.pane_home(&block);
                self.select_session(host, session.clone(), cx);
                self.hosts[host].handle.call(
                    "session.focus_block",
                    json!({"session_id": session, "block_id": block}),
                );
            }
            "session.collapse"
            | "session.expand"
            | "session.collapse_others"
            | "client.tab.mute"
            | "client.tab.mute.toggle"
            | "client.tab.close_others"
            | "client.tab.goto"
            | "client.tab.move"
            | "client.tab.move.backward"
            | "client.tab.move.forward"
            | "client.tab.move_to_new_window"
            | "pane.move_to_new_tab"
            | "pane.move_to_tab"
            | "pane.go_to_directory" => {
                return refused("Workspaces don't have tabs");
            }
            _ => return None,
        }
        cx.notify();
        Some(Ok(Value::Null))
    }

    pub(super) fn workspace_command(
        &mut self,
        command: WorkspaceCommand,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = self.state.workspaces.iter().position(|w| w.id == id);
        let Some(place) = place else { return };
        match command {
            WorkspaceCommand::Rename => {
                let name = self.state.workspaces[place].name.clone();
                self.open_rename(RenameTarget::Workspace(id), name, window, cx);
            }
            WorkspaceCommand::AddPane => {
                self.show_workspace(id, window, cx);
                self.pick_pane(None, window, cx);
            }
            WorkspaceCommand::MoveUp if place > 0 => {
                self.update_state(|s| s.workspaces.swap(place, place - 1), cx)
            }
            WorkspaceCommand::MoveDown if place + 1 < self.state.workspaces.len() => {
                self.update_state(|s| s.workspaces.swap(place, place + 1), cx)
            }
            WorkspaceCommand::MoveUp | WorkspaceCommand::MoveDown => {}
            WorkspaceCommand::Delete => self.ask_delete_workspace(&id, cx),
        }
    }

    pub(super) fn rename_workspace(
        &mut self,
        id: &str,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !name.is_empty() {
            self.edit_workspace(id, |w| w.name = name, window, cx);
        }
    }

    pub fn open_workspace_menu(&mut self, id: String, at: Point<Pixels>, cx: &mut Context<Self>) {
        let place = self.state.workspaces.iter().position(|w| w.id == id);
        let last = self.state.workspaces.len().saturating_sub(1);
        let item = |label: &str, command, enabled| Item {
            label: label.to_owned(),
            command: Command::Workspace(command, id.clone()),
            enabled,
            shortcut: None,
        };
        let groups = vec![
            vec![
                item("Add Pane…", WorkspaceCommand::AddPane, true),
                item("Rename Workspace…", WorkspaceCommand::Rename, true),
            ],
            vec![
                item("Move Up", WorkspaceCommand::MoveUp, place > Some(0)),
                item("Move Down", WorkspaceCommand::MoveDown, place < Some(last)),
            ],
            vec![item("Delete Workspace…", WorkspaceCommand::Delete, true)],
        ];
        self.context_menu = Some(Box::new(ContextMenu::new(id.clone(), at, groups)));
        cx.notify();
    }

    fn workspace_mark(&self, workspace: &panes::Workspace) -> Option<ProgramState> {
        let marks = workspace.sources.iter().filter_map(|source| {
            let host = self.host_named(&source.host)?;
            let model = self.hosts[host].handle.snapshot();
            let mark = self.mark_for(host, &source.block, model.blocks.get(&source.block))?;
            Some(mark.0)
        });
        marks.max()
    }

    /// The sidebar's Workspaces view: each by name, with its panes' icons and their most
    /// urgent status. A filter leaves those it matches. Without a title to hold its button,
    /// New Workspace is a row at the end.
    pub(super) fn render_workspaces_view(
        &self,
        filter: Option<&str>,
        titled: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let horizontal = self.sidebar_horizontal();
        let create = cx.listener(|ws, _, _, cx| {
            ws.new_workspace(None, cx);
        });
        let bounds = self.track_bounds("workspace-new".into(), cx);
        let (heading, new_row) = if titled {
            let add = small_icon_button("workspace-new", "plus", theme.text_muted, theme, create)
                .relative()
                .child(bounds)
                .tooltip(self.tip("client.workspace.new", None));
            let view = SidebarView::Workspaces;
            let heading = view_title(view, Some(add.into_any_element()), horizontal, theme);
            (Some(heading), None)
        } else {
            let (_, text, height) = self.settings.interface.sidebar_text_size.metrics();
            let row = div()
                .id("workspace-new")
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .h(px(height))
                .rounded(theme.radius())
                .cursor_pointer()
                .hover(|d| d.bg(theme.overlay(SIDEBAR_HOVER)))
                .text_size(px(text))
                .text_color(theme.text_muted)
                .child(icon("plus").size(px(14.)).text_color(theme.text_muted))
                .child("New Workspace")
                .child(bounds)
                .on_click(create);
            (None, Some(row))
        };
        let model = self.workspaces.entry.handle.snapshot();
        let rows: Vec<_> = self
            .state
            .workspaces
            .iter()
            .filter(|w| filter.is_none_or(|query| fuzzy::score(query, &w.name).is_some()))
            .map(|workspace| self.workspace_row(workspace, &model, theme, cx))
            .collect();
        sidebar_list(horizontal, if horizontal { 6. } else { 2. })
            .relative()
            .flex_none()
            .child(self.track_bounds("workspaces-view".into(), cx))
            .children(heading)
            .children(rows)
            .children(new_row)
    }

    fn workspace_row(
        &self,
        workspace: &panes::Workspace,
        model: &HostModel,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = workspace.id.clone();
        let active = self.workspaces.open.as_ref() == Some(&id);
        let interface = &self.settings.interface;
        let (_, text, height) = interface.sidebar_text_size.metrics();
        let fill = theme.overlay(SIDEBAR_SELECTED);
        let surface = if active {
            theme.sidebar.blend(fill)
        } else {
            theme.sidebar
        };
        let tab = model.views.get(&id).and_then(View::active_window);
        let icons = tab.map(|tab| self.icons_for_tab(tab, model, active, true));
        let color = if active { theme.text } else { theme.text_muted };
        let shell = interface.shell_icon_theme;
        let icons = icons.unwrap_or_default();
        let icons = tab_icons::render_icons(&icons, shell, color, surface, 13., theme)
            // One without panes still shows what it is.
            .unwrap_or_else(|| {
                let own = icon("layout-grid").size(px(14.)).text_color(color);
                div().px(px(1.5)).child(own).into_any_element()
            });
        let icons = tab_icons::with_status(
            Some(icons),
            tab_icons::stack_width(13., tab_icons::icon_limit(interface, true)),
            13.,
            self.workspace_mark(workspace),
            surface,
            &self.status_motion(cx),
            theme,
        );
        let (opened, menu, closed) = (id.clone(), id.clone(), id.clone());
        div()
            .id(SharedString::from(format!("workspace-{id}")))
            .group("workspace-row")
            .relative()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(6.))
            .pr(px(4.))
            .h(px(height))
            .when(self.sidebar_horizontal(), |d| d.flex_none().max_w(px(200.)))
            .rounded(theme.radius())
            .border_1()
            .border_color(theme.text.opacity(0.))
            .cursor_pointer()
            .text_size(px(text))
            .when(active, |d| {
                d.bg(fill)
                    .border_color(theme.overlay(0.08))
                    .text_color(theme.text)
            })
            .when(!active, |d| {
                d.text_color(theme.text.opacity(0.85))
                    .hover(|d| d.bg(theme.overlay(SIDEBAR_HOVER)))
            })
            .child(self.track_bounds(format!("workspace:{id}"), cx))
            .child(icons)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(workspace.name.clone()),
            )
            .child(
                div()
                    .invisible()
                    .group_hover("workspace-row", |d| d.visible())
                    .child(
                        small_icon_button(
                            SharedString::from(format!("workspace-delete-{id}")),
                            "x",
                            theme.text_muted,
                            theme,
                            cx.listener(move |ws, _, _, cx| ws.ask_delete_workspace(&closed, cx)),
                        )
                        .tooltip(self.tip("client.workspace.delete", None)),
                    ),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |ws, event: &gpui::MouseDownEvent, _, cx| {
                    ws.open_workspace_menu(menu.clone(), event.position, cx);
                    cx.stop_propagation();
                }),
            )
            .on_click(
                cx.listener(move |ws, event: &gpui::ClickEvent, window, cx| {
                    if event.click_count() >= 2 {
                        let id = opened.clone();
                        ws.workspace_command(WorkspaceCommand::Rename, id, window, cx);
                    } else {
                        ws.open_workspace(&opened);
                    }
                }),
            )
            .into_any_element()
    }

    /// An open workspace without panes. `tracker` keeps the pane area's place.
    pub(super) fn render_empty_workspace(
        &self,
        tracker: impl IntoElement,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = self.shown_workspace().map(|w| w.name.clone());
        let add = preferences::button("workspace-add-pane", "Add Pane…", true, theme)
            .relative()
            .child(self.track_bounds("workspace-add-pane".into(), cx))
            .on_click(cx.listener(|ws, _, window, cx| ws.pick_pane(None, window, cx)));
        div()
            .flex_1()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .child(tracker)
            .child(title(name.unwrap_or_default(), theme))
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(theme.text_muted)
                    .child("Add a pane from any host, or drag a tab here from the sidebar."),
            )
            .child(add)
            .into_any_element()
    }

    /// A workspace's pane whose terminal isn't here: its host is away.
    pub(super) fn render_waiting_pane(&self, block: &str, theme: &Theme) -> AnyElement {
        let source = self.shown_workspace().and_then(|w| w.source(block));
        let host = source.and_then(|source| self.host_named(&source.host));
        let message = host.map(|host| &self.hosts[host]).map_or_else(
            || "This pane's host isn't in Rexia's list".to_owned(),
            |host| {
                let label = &host.config.label;
                match host.handle.snapshot().connection {
                    Connection::Connecting => format!("Connecting to {label}…"),
                    Connection::Connected => "Restoring…".into(),
                    Connection::Disconnected(reason) => format!("{label}: {reason}"),
                }
            },
        );
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .px(px(16.))
            .text_size(px(13.))
            .text_color(theme.text_muted)
            .child(message)
            .into_any_element()
    }

    /// In a workspace, the host a pane is on, beside its title.
    pub(super) fn pane_host_label(&self, block: &str, theme: &Theme) -> Option<AnyElement> {
        let source = self.shown_workspace()?.source(block)?;
        let host = &self.hosts[self.host_named(&source.host)?];
        Some(
            div()
                .flex_none()
                .text_color(theme.text_muted)
                .child(host.config.label.clone())
                .into_any_element(),
        )
    }
}
