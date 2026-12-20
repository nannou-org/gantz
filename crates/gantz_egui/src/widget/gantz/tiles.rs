//! The panes and the tile tree that lays them out, including its sizing.

use super::Gantz;
use super::state::{GantzState, GraphPlacement, ViewToggles};
use crate::{
    HeadAccess,
    widget::{self},
};
use gantz_core::node;

/// A pane within the outer tree.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub enum Pane {
    /// An application-supplied pane, identified by its provider's stable key.
    /// See [`ExtPane::key`][widget::ExtPane::key]. Renders a placeholder
    /// while no provider supplies the key.
    Ext(String),
    GraphConfig,
    /// The main graph, drawn across the scene with the open graphs' tabs
    /// floating over it.
    GraphScene,
    /// A graph in a pane of its own, beside the main graph. Its graph is kept
    /// in [`GraphPlacement`] under this id, so the pane follows the graph
    /// across identity changes.
    ///
    /// [`GraphPlacement`]: super::GraphPlacement
    Graph(u64),
    Graphs,
    GuiPerf,
    /// The focused head's GUI, rendered live through the
    /// [`ui_tree`][crate::ui_tree] interpreter from its `gui` marker tree.
    GuiPreview,
    /// The focused head's stored `gui` marker tree as scheme text, with its
    /// decode warnings.
    GuiTree,
    History,
    Logs,
    NodeInspector,
    /// A node detached from a graph via the "open view" action, rendered via
    /// [`NodeUi::view_ui`] for monitoring. Unlike the singleton variants it
    /// carries data, so any number can be opened and freely placed anywhere
    /// in the top-level tree.
    ///
    /// [`NodeUi::view_ui`]: crate::NodeUi::view_ui
    NodeView(NodeViewPane),
    /// Globally relevant configuration grouped into subtabs.
    Settings,
    Steel,
    /// The tracks of every timeline node of the focused head, on one time
    /// axis, as one group per node.
    Timeline,
    VmPerf,
}

/// The payload of a [`Pane::NodeView`]. One detached node view, identified by
/// its `head` and `path` within that head's graph. `ty_name` is the node's
/// type name from [`NodeUi::name`], cached at open time so the tab title is
/// stable while the head is closed. The node type never changes. Only its
/// index does, and `migrate_node_view_paths` migrates that.
///
/// [`NodeUi::name`]: crate::NodeUi::name
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct NodeViewPane {
    pub(super) head: gantz_ca::Head,
    pub(super) path: Vec<node::Id>,
    pub(super) ty_name: String,
}

/// A node view pane over the graph `head`, for tests.
#[cfg(test)]
pub(super) fn node_view(head: &str, path: &[node::Id]) -> Pane {
    Pane::NodeView(NodeViewPane {
        head: gantz_ca::Head::Branch(head.parse().unwrap()),
        path: path.to_vec(),
        ty_name: "plot".to_string(),
    })
}

/// Migrate the [`Pane::NodeView`] panes for `head` after a node removal
/// reindexed its graph. This mirrors the state, layout and selection
/// migration in [`crate::ops::remove_nodes`]. A view whose node was removed
/// is dropped. A view whose node was swapped to a new index has its path
/// rewritten. This keeps a detached view pointing at the same node across
/// deletions, with no staleness guard. Operates on the top-level `tree`,
/// where node views live as tiles.
pub(super) fn migrate_node_view_paths(
    tree: &mut egui_tiles::Tree<Pane>,
    head: &gantz_ca::Head,
    reindex: &crate::ops::Reindex,
) {
    if reindex.is_empty() {
        return;
    }
    let mut to_remove = Vec::new();
    for (id, tile) in tree.tiles.iter_mut() {
        let egui_tiles::Tile::Pane(Pane::NodeView(pane)) = tile else {
            continue;
        };
        if pane.head != *head {
            continue;
        }
        // Root-level node views have a single-element path.
        let [ix] = pane.path[..] else { continue };
        match reindex.apply_to_index(ix) {
            Some(new_ix) => pane.path = vec![new_ix],
            None => to_remove.push(*id),
        }
    }
    for id in to_remove {
        tree.tiles.remove(id);
    }
}

/// The tab title for a node-view pane. `<head>:<path>` with the final path
/// segment rendered as `<index>-<ty_name>`, for example `main:3-plot`.
/// Intermediate segments are shown as raw indices.
fn node_view_title(pane: &NodeViewPane) -> String {
    use std::fmt::Write;
    let mut s = format!("{}", pane.head);
    let last = pane.path.len().saturating_sub(1);
    for (i, seg) in pane.path.iter().enumerate() {
        if i == last {
            let _ = write!(s, ":{seg}-{}", pane.ty_name);
        } else {
            let _ = write!(s, ":{seg}");
        }
    }
    s
}

impl Pane {
    pub(super) fn key(&self) -> String {
        match self {
            Self::Ext(key) => format!("ext:{key}"),
            Self::GraphConfig => "graph-config".to_string(),
            Self::GraphScene => "graph-scene".to_string(),
            Self::Graph(id) => format!("graph-pane:{id}"),
            Self::Graphs => "graphs".to_string(),
            Self::GuiPreview => "gui-preview".to_string(),
            Self::GuiTree => "gui-tree".to_string(),
            Self::Timeline => "timeline".to_string(),
            Self::GuiPerf => "gui-perf".to_string(),
            Self::History => "history".to_string(),
            Self::Logs => "logs".to_string(),
            Self::NodeInspector => "node-inspector".to_string(),
            Self::Settings => "settings".to_string(),
            Self::Steel => "steel".to_string(),
            Self::VmPerf => "vm-perf".to_string(),
            Self::NodeView(p) => {
                use std::fmt::Write;
                let mut s = format!("node-view:{}", p.head);
                for seg in &p.path {
                    let _ = write!(s, ":{seg}");
                }
                s
            }
        }
    }

    /// The display title for a pane, shared by floating windows and the
    /// `windowed_panes` report. Panes tied to the focused head follow it with the
    /// head, for example `steel · main`. See [`Self::label`].
    pub(super) fn title<Access>(
        &self,
        gantz: &Gantz<'_>,
        access: &Access,
        graphs: &GraphPlacement,
        focused_head: usize,
    ) -> String
    where
        Access: HeadAccess,
    {
        match self.label(gantz, access, graphs, focused_head) {
            (title, Some(sub)) => format!("{title} · {sub}"),
            (title, None) => title,
        }
    }

    /// A pane's title, and the focused head's name for a pane tied to it. A tab
    /// shows the head as quieter text after the title. A graph pane's title is
    /// its graph's name.
    pub(super) fn label<Access>(
        &self,
        gantz: &Gantz<'_>,
        access: &Access,
        graphs: &GraphPlacement,
        focused_head: usize,
    ) -> (String, Option<String>)
    where
        Access: HeadAccess,
    {
        let head = access.heads().get(focused_head).map(|h| h.to_string());
        let with_head = |label: &str| (label.to_string(), head.clone());
        let plain = |label: &str| (label.to_string(), None);
        match self {
            Self::Ext(key) => match gantz.ext_panes.iter().find(|p| p.key() == *key) {
                Some(p) => with_head(&p.title().to_lowercase()),
                None => plain(key),
            },
            Self::GraphConfig => with_head("graph"),
            Self::GraphScene => plain("scene"),
            Self::Graph(id) => match graphs.panes.get(id) {
                Some(head) => plain(&head.to_string()),
                None => plain("graph"),
            },
            Self::Graphs => plain("graphs"),
            Self::GuiPerf => plain("gui perf"),
            Self::History => plain("history"),
            Self::Settings => plain("settings"),
            Self::Logs => match gantz.log_source {
                None => ("logs".to_string(), Some("no source".to_string())),
                Some(_) => plain("logs"),
            },
            Self::NodeInspector => with_head("inspector"),
            Self::NodeView(p) => plain(&node_view_title(p)),
            Self::Steel => with_head("steel"),
            Self::GuiPreview => with_head("gui preview"),
            Self::GuiTree => with_head("gui tree"),
            Self::Timeline => with_head("timeline"),
            Self::VmPerf => with_head("vm perf"),
        }
    }

    /// The minimum visible size in points.
    pub(super) fn min_size(&self) -> egui::Vec2 {
        match self {
            Self::Logs => egui::vec2(LOG_MIN_WIDTH, DEFAULT_PANE_MIN_SIZE),
            Self::GraphScene => egui::vec2(200.0, 150.0),
            Self::Graph(_) => egui::vec2(160.0, 120.0),
            _ => egui::Vec2::splat(DEFAULT_PANE_MIN_SIZE),
        }
    }

    /// Closing or popping out a transient pane removes its tile.
    pub(super) fn is_transient(&self) -> bool {
        matches!(self, Self::Graph(_) | Self::NodeView(_))
    }

    pub(super) fn is_poppable(&self) -> bool {
        !matches!(self, Self::GraphScene)
    }

    pub(super) fn is_hideable(&self) -> bool {
        self.is_poppable() && !self.is_transient()
    }

    pub(super) fn is_closable(&self) -> bool {
        self.is_poppable() && !self.in_sidebar() && !matches!(self, Self::Ext(_))
    }

    /// Whether closing the sidebar also hides this pane.
    fn in_sidebar(&self) -> bool {
        matches!(
            self,
            Self::Settings
                | Self::GraphConfig
                | Self::Graphs
                | Self::GuiPerf
                | Self::History
                | Self::NodeInspector
                | Self::VmPerf
        )
    }

    /// Set the visibility toggle if the pane has one.
    pub(super) fn set_enabled(&self, view: &mut ViewToggles, visible: bool) {
        match self {
            Self::Ext(key) => {
                view.ext.insert(key.clone(), visible);
            }
            Self::Graphs => view.graphs = visible,
            Self::History => view.history = visible,
            Self::Settings => view.settings = visible,
            Self::GraphConfig => view.graph_config = visible,
            Self::NodeInspector => view.node_inspector = visible,
            Self::VmPerf => view.perf_vm = visible,
            Self::GuiPerf => view.perf_gui = visible,
            Self::Logs => view.logs = visible,
            Self::Steel => view.steel = visible,
            Self::GuiPreview => view.gui_preview = visible,
            Self::GuiTree => view.gui_tree = visible,
            Self::Timeline => view.timeline = visible,
            Self::GraphScene | Self::Graph(_) | Self::NodeView(_) => {}
        }
    }

    /// Windowed panes re-dock when enabled, even while the sidebar is closed.
    pub(super) fn is_enabled(&self, view: &ViewToggles) -> bool {
        match self {
            Self::Ext(key) => view.ext.get(key).copied().unwrap_or(false),
            Self::Graphs => view.graphs,
            Self::History => view.history,
            Self::Settings => view.settings,
            Self::GraphConfig => view.graph_config,
            Self::NodeInspector => view.node_inspector,
            Self::VmPerf => view.perf_vm,
            Self::GuiPerf => view.perf_gui,
            Self::Logs => view.logs,
            Self::Steel => view.steel,
            Self::GuiPreview => view.gui_preview,
            Self::GuiTree => view.gui_tree,
            Self::Timeline => view.timeline,
            Self::GraphScene | Self::Graph(_) | Self::NodeView(_) => true,
        }
    }

    fn tile_visible(&self, view: &ViewToggles) -> bool {
        if !self.is_hideable() {
            return true;
        }
        !view.patch_only && (view.sidebar_open || !self.in_sidebar()) && self.is_enabled(view)
    }
}

/// Create the initial layout of the tree of tiles.
///
/// Roughly something like this:
///
/// ```text
/// -----------------------------------------
/// |grs/hist/settings |scene               |
/// |------------------|                     |
/// |vm/gui            |                     |
/// |------------------|---------------------|
/// |conf              |logs      |steel     |
/// |------------------|          |          |
/// |insp              |          |          |
/// -----------------------------------------
/// ```
///
/// The active tab of each tab container defaults to its first child. See
/// `egui_tiles::Tabs::new`. Child ordering picks the default tabs.
pub(super) fn create_tree() -> egui_tiles::Tree<Pane> {
    let mut tiles = egui_tiles::Tiles::default();

    // The leaf panes. The GUI Preview and GUI Tree panes are not created
    // here. They join the tray via `sync_singleton_pane`, the same path that
    // serves persisted trees predating them.
    let graph_config = tiles.insert_pane(Pane::GraphConfig);
    let graph_scene = tiles.insert_pane(Pane::GraphScene);
    let graphs = tiles.insert_pane(Pane::Graphs);
    let gui_perf = tiles.insert_pane(Pane::GuiPerf);
    let history = tiles.insert_pane(Pane::History);
    let logs = tiles.insert_pane(Pane::Logs);
    let node_inspector = tiles.insert_pane(Pane::NodeInspector);
    let settings = tiles.insert_pane(Pane::Settings);
    let steel = tiles.insert_pane(Pane::Steel);
    let vm_perf = tiles.insert_pane(Pane::VmPerf);

    // Sidebar tab containers. The first child is the default-active tab.
    let graphs_history_settings = tiles.insert_tab_tile(vec![graphs, history, settings]);
    // VM Perf and GUI Perf sit side by side rather than as tabs, so both plots
    // are visible at once.
    let perf = tiles.insert_horizontal_tile(vec![vm_perf, gui_perf]);

    // The sidebar column.
    let mut shares = egui_tiles::Shares::default();
    shares.set_share(graphs_history_settings, 0.30);
    shares.set_share(perf, 0.05);
    shares.set_share(graph_config, 0.13);
    shares.set_share(node_inspector, 0.25);
    let left_column = tiles.insert_container(egui_tiles::Linear {
        children: vec![graphs_history_settings, perf, graph_config, node_inspector],
        dir: egui_tiles::LinearDir::Vertical,
        shares,
    });

    // Logs and steel code in bottom "tray".
    let tray = tiles.insert_horizontal_tile(vec![logs, steel]);

    // The right column with the graph scene above the tray.
    let right_column = tiles.insert_container(egui_tiles::Linear::new_binary(
        egui_tiles::LinearDir::Vertical,
        [graph_scene, tray],
        0.7,
    ));

    // The root with both columns. The split here is only a fallback. The
    // sidebar normally has a fixed pixel width maintained across window
    // resizes. See `impose_fixed_sizes` and `default_sidebar_width`.
    let root = tiles.insert_container(egui_tiles::Linear::new_binary(
        egui_tiles::LinearDir::Horizontal,
        [left_column, right_column],
        0.18,
    ));

    egui_tiles::Tree::new("gantz-tiles-tree", root, tiles)
}

/// Insert a [`Pane::NodeView`] for `(head, path)` into the top-level `tree`, or
/// activate the existing one. Views are deduped by head and path. `ty_name`
/// is the node's type name used for the tab title. New views land in the
/// tray, a layout-safe default. The user can then drag them anywhere in the
/// tree.
pub(super) fn add_node_view_pane(
    tree: &mut egui_tiles::Tree<Pane>,
    head: gantz_ca::Head,
    path: Vec<node::Id>,
    ty_name: String,
) {
    // If a view for this head and path already exists, focus it.
    let existing = tree.tiles.iter().find_map(|(id, tile)| match tile {
        egui_tiles::Tile::Pane(Pane::NodeView(p)) if p.head == head && p.path == path => Some(*id),
        _ => None,
    });
    if let Some(id) = existing {
        tree.make_active(|tile_id, _| tile_id == id);
        return;
    }
    let pane = Pane::NodeView(NodeViewPane {
        head,
        path,
        ty_name,
    });
    insert_tray_pane(tree, pane);
}

/// Insert the graph pane `id` into the top-level `tree`, or activate it if it
/// is there. A new pane joins the tabs of an existing graph pane. Otherwise
/// it opens beside the scene, which then shares its column with it.
pub(super) fn add_graph_pane(tree: &mut egui_tiles::Tree<Pane>, id: u64) {
    let pane = Pane::Graph(id);
    if let Some(existing) = tree.tiles.find_pane(&pane) {
        tree.make_active(|tile_id, _| tile_id == existing);
        return;
    }
    let sibling_tabs = tree
        .tiles
        .iter()
        .find_map(|(tile_id, tile)| match tile {
            egui_tiles::Tile::Pane(Pane::Graph(_)) => Some(*tile_id),
            _ => None,
        })
        .and_then(|t| tree.tiles.parent_of(t))
        .filter(|&p| {
            matches!(
                tree.tiles.get(p),
                Some(egui_tiles::Tile::Container(egui_tiles::Container::Tabs(_)))
            )
        });
    if let Some(tabs) = sibling_tabs {
        let pane_id = tree.tiles.insert_pane(pane);
        tree.move_tile_to_container(pane_id, tabs, usize::MAX, true);
        return;
    }
    let Some(scene) = tree.tiles.find_pane(&Pane::GraphScene) else {
        insert_tray_pane(tree, pane);
        return;
    };
    let pane_id = tree.tiles.insert_pane(pane);
    let tabs = tree.tiles.insert_tab_tile(vec![pane_id]);
    let parent = tree.tiles.parent_of(scene);
    let split = tree.tiles.insert_container(egui_tiles::Linear::new_binary(
        egui_tiles::LinearDir::Horizontal,
        [scene, tabs],
        GRAPH_PANE_SPLIT,
    ));
    match parent.and_then(|p| tree.tiles.get_mut(p)) {
        Some(egui_tiles::Tile::Container(container)) => {
            replace_child(container, scene, split);
        }
        _ => tree.root = Some(split),
    }
}

/// Put `new` in place of the child `old` of `container`, keeping its share.
pub(super) fn replace_child(
    container: &mut egui_tiles::Container,
    old: egui_tiles::TileId,
    new: egui_tiles::TileId,
) {
    match container {
        egui_tiles::Container::Linear(linear) => {
            for child in linear.children.iter_mut().filter(|c| **c == old) {
                *child = new;
            }
            linear.shares.replace_with(old, new);
        }
        egui_tiles::Container::Tabs(tabs) => {
            for child in tabs.children.iter_mut().filter(|c| **c == old) {
                *child = new;
            }
            if tabs.active == Some(old) {
                tabs.active = Some(new);
            }
        }
        egui_tiles::Container::Grid(grid) => {
            let found = grid.children().position(|&c| c == old);
            if let Some(i) = found {
                let _ = grid.replace_at(i, new);
            }
        }
    }
}

/// Insert a new tile for `pane`, defaulting to the tray. If the layout has no
/// tray, for example the tray was moved above the graph scene, dock beside
/// the graph scene so the pane joins the main area. Never fall back to the
/// root, since its split holds the fixed sidebar.
fn insert_tray_pane(tree: &mut egui_tiles::Tree<Pane>, pane: Pane) {
    let pane_id = tree.tiles.insert_pane(pane);
    let container = tray_split(tree)
        .map(|split| split.fixed)
        .or_else(|| {
            tree.tiles
                .find_pane(&Pane::GraphScene)
                .and_then(|scene| tree.tiles.parent_of(scene))
        })
        .or_else(|| tree.root());
    match container {
        Some(c) => {
            // Match the siblings' share units. A container can hold
            // pixel-sized shares, so the default `1.0` share would leave the
            // new pane a sliver next to them.
            let share = sibling_share(tree, c);
            tree.move_tile_to_container(pane_id, c, usize::MAX, true);
            if let Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(l))) =
                tree.tiles.get_mut(c)
            {
                l.shares.set_share(pane_id, share);
            }
        }
        None => tree.root = Some(pane_id),
    }
}

/// The average share of a container's current children, or `1.0` when it has
/// none. Used to give an inserted pane a starting size in the same units as
/// its siblings.
fn sibling_share(tree: &egui_tiles::Tree<Pane>, container: egui_tiles::TileId) -> f32 {
    let Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(l))) =
        tree.tiles.get(container)
    else {
        return 1.0;
    };
    let children = visible_children(tree, l);
    if children.is_empty() {
        return 1.0;
    }
    children.iter().map(|&c| l.shares[c]).sum::<f32>() / children.len() as f32
}

/// Ensure a [`Pane::Ext`] tile exists for each supplied provider key, adding
/// missing ones to the tray. They stay hidden until toggled, like Logs and
/// Steel. Tiles whose provider is absent are left in place. They render a
/// placeholder and keep their spot in the layout for when the provider
/// returns.
pub(super) fn sync_ext_panes(tree: &mut egui_tiles::Tree<Pane>, keys: &[&str]) {
    for &key in keys {
        let exists = tree
            .tiles
            .iter()
            .any(|(_, tile)| matches!(tile, egui_tiles::Tile::Pane(Pane::Ext(k)) if k == key));
        if !exists {
            insert_tray_pane(tree, Pane::Ext(key.to_string()));
        }
    }
}

/// Ensure a tile exists for the given singleton pane, adding it to the tray
/// when missing. A tree persisted before the pane existed lacks it.
pub(super) fn sync_singleton_pane(tree: &mut egui_tiles::Tree<Pane>, pane: Pane) {
    let exists = tree
        .tiles
        .iter()
        .any(|(_, tile)| matches!(tile, egui_tiles::Tile::Pane(p) if *p == pane));
    if !exists {
        insert_tray_pane(tree, pane);
    }
}

/// All panes should have tab bars besides the main graph scene.
///
/// In the case that a tile is being dragged, even the graph scene should show a
/// tab bar in case the user wants to add a tab there.
pub(super) fn simplify_tree(tree: &mut egui_tiles::Tree<Pane>, ctx: &egui::Context) {
    // Default options, but ensure panes have tabs.
    tree.simplify(&egui_tiles::SimplificationOptions {
        all_panes_must_have_tabs: true,
        ..Default::default()
    });
    // If a tile is being dragged, show all tab bars.
    if tree.dragged_id(ctx).is_some() {
        return;
    }
    let Some(graph_scene_id) = tree.tiles.find_pane(&Pane::GraphScene) else {
        return;
    };
    // Find its parent. This must be `Tabs` after the `simplify` pass above.
    let Some(parent_id) = tree.tiles.parent_of(graph_scene_id) else {
        return;
    };
    // If the parent has one child, replace it with the graph scene.
    let Some(parent) = tree.tiles.get_container(parent_id) else {
        return;
    };
    if parent.num_children() == 1 {
        tree.tiles.remove(graph_scene_id);
        tree.tiles
            .insert(parent_id, egui_tiles::Tile::Pane(Pane::GraphScene));
    }
}

/// The minimum sidebar width and tray height, in points.
const MIN_PANE_SIZE: f32 = 80.0;

/// The default minimum visible size of a pane, in points. Small enough not to
/// disturb the default layout, large enough that a pane never collapses to a
/// sliver.
const DEFAULT_PANE_MIN_SIZE: f32 = 32.0;

/// The share of its row that the scene keeps when a first graph pane opens
/// beside it.
const GRAPH_PANE_SPLIT: f32 = 0.6;

/// The minimum width of the log pane, in points. The log table needs room for
/// its time, level and message columns.
const LOG_MIN_WIDTH: f32 = 200.0;

/// The id under which the context keeps the pane that [`reveal_pane`] asked
/// for.
const REVEAL_ID: &str = "gantz-reveal-pane";

/// A child of a Linear container that keeps its size in points as the window
/// resizes, such as the sidebar or the tray. The child that holds the graph
/// scene takes the change.
struct FixedSplit {
    /// The Linear container.
    container: egui_tiles::TileId,
    /// The child with the fixed size.
    fixed: egui_tiles::TileId,
    /// The child that is the graph scene or holds it.
    main: egui_tiles::TileId,
}

/// The split of the sidebar, the first column that does not hold the graph
/// scene in the outermost horizontal split on the path to the scene. See
/// [`outer_split`].
fn sidebar_split(tree: &egui_tiles::Tree<Pane>) -> Option<FixedSplit> {
    let (container, columns) = outer_split(tree, egui_tiles::LinearDir::Horizontal)?;
    let main = scene_child(tree, container)?;
    let fixed = columns.into_iter().find(|&c| c != main)?;
    Some(FixedSplit {
        container,
        fixed,
        main,
    })
}

/// The split of the tray, the last row that does not hold the graph scene in
/// the outermost vertical split on the path to the scene. See
/// [`outer_split`].
fn tray_split(tree: &egui_tiles::Tree<Pane>) -> Option<FixedSplit> {
    let (container, rows) = outer_split(tree, egui_tiles::LinearDir::Vertical)?;
    let main = scene_child(tree, container)?;
    let fixed = rows.into_iter().rev().find(|&r| r != main)?;
    Some(FixedSplit {
        container,
        fixed,
        main,
    })
}

/// The outermost Linear with direction `dir` on the path from the root to the
/// graph scene, and its children.
///
/// Only Linears of the other direction lie above it, so it spans the full
/// extent of the area along `dir`. `None` when a tile that is not a Linear
/// comes first.
fn outer_split(
    tree: &egui_tiles::Tree<Pane>,
    dir: egui_tiles::LinearDir,
) -> Option<(egui_tiles::TileId, Vec<egui_tiles::TileId>)> {
    let mut id = tree.root()?;
    loop {
        match tree.tiles.get_container(id)? {
            egui_tiles::Container::Linear(l) if l.dir == dir => {
                return Some((id, l.children.clone()));
            }
            egui_tiles::Container::Linear(_) => id = scene_child(tree, id)?,
            _ => return None,
        }
    }
}

/// The child of `container` that is the graph scene or holds it.
fn scene_child(
    tree: &egui_tiles::Tree<Pane>,
    container: egui_tiles::TileId,
) -> Option<egui_tiles::TileId> {
    let mut id = tree.tiles.find_pane(&Pane::GraphScene)?;
    loop {
        let parent = tree.tiles.parent_of(id)?;
        if parent == container {
            return Some(id);
        }
        id = parent;
    }
}

/// The visible children of `linear`.
fn visible_children(
    tree: &egui_tiles::Tree<Pane>,
    linear: &egui_tiles::Linear,
) -> Vec<egui_tiles::TileId> {
    linear
        .children
        .iter()
        .copied()
        .filter(|&c| tree.is_visible(c))
        .collect()
}

/// Impose the stored sidebar width and tray height in points on the tree's
/// share splits so they stay fixed as the window resizes. Call after
/// `simplify_tree` and before `tree.ui`.
pub(super) fn impose_fixed_sizes(
    tree: &mut egui_tiles::Tree<Pane>,
    state: &GantzState,
    area: egui::Rect,
) {
    // The sidebar spans the full width and the tray's column the full height.
    // The gap must be the one the layout uses, or the imposed sizes shift with
    // the window size.
    let gap = state.style.shape.separator_width;
    if state.view_toggles.sidebar_open {
        if let Some(split) = sidebar_split(tree) {
            impose_split(tree, &split, state.sidebar_width, area.width(), gap);
        }
    }
    if let Some(split) = tray_split(tree) {
        impose_split(tree, &split, state.tray_height, area.height(), gap);
    }
}

/// Give the fixed child of `split` `size` points of its container's `extent`.
/// The other children keep the points their shares give them, and the main
/// child takes the rest. All shares are then in points. Nothing changes while
/// the fixed child is hidden.
fn impose_split(
    tree: &mut egui_tiles::Tree<Pane>,
    split: &FixedSplit,
    size: f32,
    extent: f32,
    gap: f32,
) {
    let Some(egui_tiles::Container::Linear(l)) = tree.tiles.get_container(split.container) else {
        return;
    };
    let visible = visible_children(tree, l);
    let total: f32 = visible.iter().map(|&c| l.shares[c]).sum();
    if !visible.contains(&split.fixed) || total <= 0.0 {
        return;
    }
    let avail = linear_avail(extent, gap, visible.len());
    let others: Vec<_> = visible
        .into_iter()
        .filter(|&c| c != split.fixed && c != split.main)
        .map(|c| (c, avail * l.shares[c] / total))
        .collect();
    let free = avail - others.iter().map(|&(_, points)| points).sum::<f32>();
    let size = size.clamp(MIN_PANE_SIZE, (free - MIN_PANE_SIZE).max(MIN_PANE_SIZE));
    if let Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(l))) =
        tree.tiles.get_mut(split.container)
    {
        l.shares.set_share(split.fixed, size);
        l.shares.set_share(split.main, (free - size).max(1.0));
        for (c, points) in others {
            l.shares.set_share(c, points);
        }
    }
}

/// Capture the sidebar width and tray height in points from the laid-out
/// tree, so they can be re-imposed next frame, including after manual divider
/// drags. Call after `tree.ui`.
///
/// This reads the post-layout shares rather than the cached rects. A resize
/// drag updates the shares during `tree.ui`, but the rects it computes
/// reflect the pre-drag split, so reading rects would never see the drag.
pub(super) fn capture_fixed_sizes(
    tree: &egui_tiles::Tree<Pane>,
    state: &mut GantzState,
    area: egui::Rect,
) {
    let gap = state.style.shape.separator_width;
    let width = sidebar_split(tree).and_then(|split| fixed_points(tree, &split, area.width(), gap));
    if let Some(width) = width.filter(|&w| w > 1.0) {
        state.sidebar_width = width;
    }
    let height = tray_split(tree).and_then(|split| fixed_points(tree, &split, area.height(), gap));
    if let Some(height) = height.filter(|&h| h > 1.0) {
        state.tray_height = height;
    }
}

/// The points the fixed child of `split` occupies of its container's
/// `extent`, mirroring `egui_tiles::Shares::split`.
///
/// `None` while the child is laid out hidden. Gate on the laid-out
/// visibility, not `sidebar_open`. The hamburger can flip `sidebar_open`
/// mid-frame, but `set_tile_visibility` only runs at the frame start, so the
/// layout and the captured share reflect the visibility from frame start.
/// Capturing against a stale layout would compute the child's size against the
/// wrong set of visible siblings.
fn fixed_points(
    tree: &egui_tiles::Tree<Pane>,
    split: &FixedSplit,
    extent: f32,
    gap: f32,
) -> Option<f32> {
    let egui_tiles::Container::Linear(l) = tree.tiles.get_container(split.container)? else {
        return None;
    };
    let visible = visible_children(tree, l);
    let total: f32 = visible.iter().map(|&c| l.shares[c]).sum();
    let avail = linear_avail(extent, gap, visible.len());
    (visible.contains(&split.fixed) && total > 0.0).then(|| avail * l.shares[split.fixed] / total)
}

/// The points that `n` children of a Linear container share of its `extent`,
/// less the gaps between them.
fn linear_avail(extent: f32, gap: f32, n: usize) -> f32 {
    extent - gap * n.saturating_sub(1) as f32
}

/// The minimum extent of `id` along `dir`, in points.
///
/// A linear container sums its children along `dir` and takes the largest
/// across it, gaps included. Tabs report the active child, since only that
/// child is laid out. Grids are not created by gantz, so they report no
/// minimum.
fn min_extent(
    tree: &egui_tiles::Tree<Pane>,
    id: egui_tiles::TileId,
    dir: egui_tiles::LinearDir,
    gap: f32,
) -> f32 {
    let Some(tile) = tree.tiles.get(id) else {
        return 0.0;
    };
    match tile {
        egui_tiles::Tile::Pane(pane) => {
            let min = pane.min_size();
            match dir {
                egui_tiles::LinearDir::Horizontal => min.x,
                egui_tiles::LinearDir::Vertical => min.y,
            }
        }
        egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs)) => tabs
            .next_active(&tree.tiles)
            .map(|child| min_extent(tree, child, dir, gap))
            .unwrap_or(0.0),
        egui_tiles::Tile::Container(egui_tiles::Container::Linear(l)) => {
            let children = visible_children(tree, l);
            if children.is_empty() {
                return 0.0;
            }
            let extents: Vec<f32> = children
                .iter()
                .map(|&c| min_extent(tree, c, dir, gap))
                .collect();
            if l.dir == dir {
                extents.iter().sum::<f32>() + gap * (children.len() as f32 - 1.0)
            } else {
                extents.into_iter().fold(0.0, f32::max)
            }
        }
        egui_tiles::Tile::Container(egui_tiles::Container::Grid(_)) => 0.0,
    }
}

/// Ensure every visible pane keeps at least its minimum size.
///
/// `egui_tiles` only enforces a minimum while a divider is dragged. A pane can
/// still be laid out with a tiny share, for example a pane appended to a
/// container whose other children hold pixel-sized shares. This pass walks the
/// tree, recomputes each container's inner rect from the current shares and
/// raises any child below its minimum by taking the difference from siblings
/// that have spare. Call before `tree.ui` and `impose_fixed_sizes`.
///
/// A container whose children already meet their minimums is left untouched,
/// so proportional containers keep scaling with the window. A container too
/// small to fit every minimum splits proportionally to the minimums, so the
/// result still sums to the available extent.
pub(super) fn impose_min_sizes(tree: &mut egui_tiles::Tree<Pane>, gap: f32, area: egui::Rect) {
    if let Some(root) = tree.root() {
        impose_min_sizes_tile(tree, gap, root, area);
    }
}

fn impose_min_sizes_tile(
    tree: &mut egui_tiles::Tree<Pane>,
    gap: f32,
    id: egui_tiles::TileId,
    rect: egui::Rect,
) {
    enum Next {
        None,
        Linear,
        Tabs(egui_tiles::TileId),
    }
    let next = match tree.tiles.get(id) {
        Some(egui_tiles::Tile::Pane(_)) | None => Next::None,
        Some(egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs))) => {
            match tabs.next_active(&tree.tiles) {
                Some(child) => Next::Tabs(child),
                None => Next::None,
            }
        }
        Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(_))) => Next::Linear,
        Some(egui_tiles::Tile::Container(egui_tiles::Container::Grid(_))) => Next::None,
    };
    match next {
        Next::None => {}
        Next::Linear => impose_linear_min(tree, gap, id, rect),
        Next::Tabs(child) => impose_min_sizes_tile(tree, gap, child, rect),
    }
}

fn impose_linear_min(
    tree: &mut egui_tiles::Tree<Pane>,
    gap: f32,
    id: egui_tiles::TileId,
    rect: egui::Rect,
) {
    // Read the direction, visible children and their points from the current
    // shares. The borrow ends before the tree is mutated.
    let (dir, children, points, available) = match tree.tiles.get(id) {
        Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(l))) => {
            let children = visible_children(tree, l);
            let axis_extent = match l.dir {
                egui_tiles::LinearDir::Horizontal => rect.width(),
                egui_tiles::LinearDir::Vertical => rect.height(),
            };
            let available = (axis_extent - gap * (children.len() as f32 - 1.0)).max(0.0);
            let points = l.shares.split(&children, available);
            (l.dir, children, points, available)
        }
        _ => return,
    };
    if children.is_empty() {
        return;
    }

    let mins: Vec<f32> = children
        .iter()
        .map(|&c| min_extent(tree, c, dir, gap))
        .collect();

    let min_sum: f32 = mins.iter().sum();
    let deficit: f32 = points
        .iter()
        .zip(&mins)
        .map(|(p, m)| (m - p).max(0.0))
        .sum();
    let undersized = min_sum > available || deficit > f32::EPSILON;

    let new_points: Vec<f32> = if min_sum > available {
        let denom = if min_sum > 0.0 { min_sum } else { 1.0 };
        mins.iter().map(|&m| available * m / denom).collect()
    } else {
        let slack: f32 = points
            .iter()
            .zip(&mins)
            .map(|(p, m)| (p - m).max(0.0))
            .sum();
        let take = if slack > 0.0 { deficit / slack } else { 0.0 };
        points
            .iter()
            .zip(&mins)
            .map(|(p, m)| if p < m { *m } else { *p - (*p - *m) * take })
            .collect()
    };

    if undersized {
        if let Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(l))) =
            tree.tiles.get_mut(id)
        {
            for (&child, &share) in children.iter().zip(&new_points) {
                l.shares.set_share(child, share);
            }
        }
    }

    // Recurse with the laid-out rects.
    let mut cursor = match dir {
        egui_tiles::LinearDir::Horizontal => rect.min.x,
        egui_tiles::LinearDir::Vertical => rect.min.y,
    };
    for (&child, &extent) in children.iter().zip(&new_points) {
        let child_rect = match dir {
            egui_tiles::LinearDir::Horizontal => egui::Rect::from_min_size(
                egui::pos2(cursor, rect.min.y),
                egui::vec2(extent, rect.height()),
            ),
            egui_tiles::LinearDir::Vertical => egui::Rect::from_min_size(
                egui::pos2(rect.min.x, cursor),
                egui::vec2(rect.width(), extent),
            ),
        };
        impose_min_sizes_tile(tree, gap, child, child_rect);
        cursor += extent + gap;
    }
}

/// The supplied extension panes' checkbox entries. Both pane-toggle UIs
/// render from this single source, so a new pane cannot appear in one and
/// not the other.
pub(super) fn ext_pane_entries(gantz: &Gantz) -> Vec<widget::ExtPaneEntry> {
    gantz
        .ext_panes
        .iter()
        .map(|p| widget::ExtPaneEntry {
            key: p.key().to_string(),
            title: p.title().to_string(),
            description: p.description().to_string(),
        })
        .collect()
}

/// Ensure the view toggles match the pane visibility.
pub(super) fn set_tile_visibility(tree: &mut egui_tiles::Tree<Pane>, view: &ViewToggles) {
    let ids: Vec<_> = tree.tiles.tile_ids().collect();
    for id in ids {
        if let Some(pane) = tree.tiles.get_pane(&id) {
            tree.set_visible(id, pane.tile_visible(view));
        }
    }
    if let Some(root) = tree.root() {
        set_container_visibility(tree, root);
    }
}

/// Make each container at or under `id` visible when any of its children is.
/// Children go first, so a container never reads a stale visibility of a child.
/// Returns whether `id` is visible.
fn set_container_visibility(tree: &mut egui_tiles::Tree<Pane>, id: egui_tiles::TileId) -> bool {
    let Some(container) = tree.tiles.get_container(id) else {
        return tree.is_visible(id);
    };
    let children: Vec<_> = container.children().copied().collect();
    let mut visible = false;
    for child in children {
        visible |= set_container_visibility(tree, child);
    }
    tree.set_visible(id, visible);
    visible
}

/// Show `pane` and bring its tab to the front on the next pass. Patch-only
/// ends, and the sidebar opens for a pane that lives in it.
pub(super) fn reveal_pane(ctx: &egui::Context, view: &mut ViewToggles, pane: Pane) {
    view.patch_only = false;
    if pane.in_sidebar() {
        view.sidebar_open = true;
    }
    pane.set_enabled(view, true);
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(REVEAL_ID), pane));
}

/// Bring the pane that [`reveal_pane`] asked for to the front of its tabs.
pub(super) fn apply_reveal(ctx: &egui::Context, tree: &mut egui_tiles::Tree<Pane>) {
    let id = egui::Id::new(REVEAL_ID);
    let Some(pane) = ctx.data_mut(|d| {
        let pane = d.get_temp::<Pane>(id);
        d.remove::<Pane>(id);
        pane
    }) else {
        return;
    };
    if let Some(id) = tree.tiles.find_pane(&pane) {
        tree.make_active(|tile_id, _| tile_id == id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_toggles_control_tiles_and_respect_the_sidebar() {
        let sidebar = [
            Pane::Graphs,
            Pane::History,
            Pane::Settings,
            Pane::GraphConfig,
            Pane::NodeInspector,
            Pane::VmPerf,
            Pane::GuiPerf,
        ];
        let tray = [
            Pane::Logs,
            Pane::Steel,
            Pane::GuiPreview,
            Pane::GuiTree,
            Pane::Timeline,
            Pane::Ext("scope".into()),
        ];
        let mut view = ViewToggles::default();
        for pane in sidebar.iter().chain(&tray) {
            assert!(pane.is_hideable());
            assert!(pane.is_poppable());
            pane.set_enabled(&mut view, false);
            assert!(!pane.is_enabled(&view), "{pane:?}");
            pane.set_enabled(&mut view, true);
            assert!(pane.is_enabled(&view), "{pane:?}");
            assert_eq!(pane.tile_visible(&view), tray.contains(pane), "{pane:?}");
        }
        view.sidebar_open = true;
        assert!(sidebar.iter().all(|pane| pane.tile_visible(&view)));
        view.patch_only = true;
        assert!(
            sidebar
                .iter()
                .chain(&tray)
                .all(|pane| !pane.tile_visible(&view))
        );
    }

    #[test]
    fn patch_only_hides_every_toggled_pane() {
        let mut tree = create_tree();
        let mut state = GantzState::new();
        state.view_toggles.sidebar_open = true;
        state.view_toggles.logs = true;
        state.view_toggles.patch_only = true;
        let id = state
            .graphs
            .open_pane(gantz_ca::Head::Branch("pane".parse().unwrap()));
        add_graph_pane(&mut tree, id);
        let node = node_view("main", &[1]);
        insert_tray_pane(&mut tree, node.clone());
        set_tile_visibility(&mut tree, &state.view_toggles);
        let visible = |pane: &Pane| {
            let id = tree.tiles.find_pane(pane).unwrap();
            tree.is_visible(id)
        };
        assert!(visible(&Pane::GraphScene));
        assert!(visible(&Pane::Graph(id)));
        assert!(visible(&node));
        assert!(!visible(&Pane::Graphs));
        assert!(!visible(&Pane::Logs));
        // Ending patch-only brings the toggled panes back.
        state.view_toggles.patch_only = false;
        set_tile_visibility(&mut tree, &state.view_toggles);
        assert!(tree.is_visible(tree.tiles.find_pane(&Pane::Graphs).unwrap()));
        assert!(tree.is_visible(tree.tiles.find_pane(&Pane::Logs).unwrap()));
    }

    /// A closed sidebar hides its column on the first pass over a fresh tree,
    /// whatever order the tiles are stored in. A column shown for one frame
    /// would lay out at its default share, and that size would be captured as
    /// the sidebar width.
    #[test]
    fn closed_sidebar_column_hides_on_a_fresh_tree() {
        for _ in 0..32 {
            let mut tree = create_tree();
            let sidebar = sidebar_split(&tree).unwrap();
            set_tile_visibility(&mut tree, &ViewToggles::default());
            assert!(!tree.is_visible(sidebar.fixed));
        }
    }

    /// The fixed sidebar width must be imposed on the sidebar, not the main
    /// area. The anchors must identify the sidebar as the column that does
    /// not contain the graph scene.
    #[test]
    fn impose_sets_sidebar_width_on_left_column() {
        let mut tree = create_tree();
        let split = sidebar_split(&tree).expect("the default tree has a sidebar");

        let graph_scene = tree.tiles.find_pane(&Pane::GraphScene).unwrap();
        assert_ne!(split.fixed, split.main);
        assert_eq!(tree.tiles.parent_of(graph_scene), Some(split.main));

        let mut state = GantzState::new();
        state.view_toggles.sidebar_open = true;
        state.sidebar_width = 240.0;
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0));
        impose_fixed_sizes(&mut tree, &state, area);

        let Some(egui_tiles::Container::Linear(root)) = tree.tiles.get_container(split.container)
        else {
            panic!("root is not a linear container");
        };
        let avail = 1000.0 - state.style.shape.separator_width;
        // The sidebar gets the fixed width. The main area gets the remainder.
        assert!((root.shares[split.fixed] - 240.0).abs() < 0.01);
        assert!((root.shares[split.main] - (avail - 240.0)).abs() < 0.01);
    }

    /// `capture_fixed_sizes` must recover the same width `impose_fixed_sizes`
    /// set, so a sidebar that is not dragged does not drift frame to frame.
    #[test]
    fn capture_round_trips_imposed_sidebar_width() {
        let mut tree = create_tree();
        let mut state = GantzState::new();
        state.view_toggles.sidebar_open = true;
        state.sidebar_width = 240.0;
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0));
        impose_fixed_sizes(&mut tree, &state, area);
        capture_fixed_sizes(&tree, &mut state, area);
        assert!((state.sidebar_width - 240.0).abs() < 0.01);
    }

    /// The sidebar lays out at the stored width at any window width. The split
    /// below is the one `egui_tiles` makes, less the gap of the style.
    #[test]
    fn imposed_sidebar_width_holds_as_the_window_resizes() {
        let mut tree = create_tree();
        let split = sidebar_split(&tree).unwrap();
        let mut state = GantzState::new();
        state.view_toggles.sidebar_open = true;
        state.sidebar_width = 240.0;
        let gap = state.style.shape.separator_width;
        for width in [800.0, 1000.0, 1600.0] {
            let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 800.0));
            impose_fixed_sizes(&mut tree, &state, area);
            let Some(egui_tiles::Container::Linear(root)) =
                tree.tiles.get_container(split.container)
            else {
                panic!("root is not a linear container");
            };
            let columns = [split.fixed, split.main];
            let widths = root.shares.split(&columns, width - gap);
            assert!((widths[0] - 240.0).abs() < 0.01, "{width}: {widths:?}");
        }
    }

    /// The points that `child` of the Linear `container` lays out at, as
    /// `egui_tiles` splits the container's `extent`.
    fn laid_out_points(
        tree: &egui_tiles::Tree<Pane>,
        container: egui_tiles::TileId,
        child: egui_tiles::TileId,
        extent: f32,
        gap: f32,
    ) -> f32 {
        let Some(egui_tiles::Container::Linear(l)) = tree.tiles.get_container(container) else {
            panic!("not a linear container");
        };
        let visible = visible_children(tree, l);
        let points = l
            .shares
            .split(&visible, linear_avail(extent, gap, visible.len()));
        let ix = visible.iter().position(|&c| c == child).expect("visible");
        points[ix]
    }

    #[test]
    fn tray_height_holds_with_only_an_extension_or_node_view() {
        for pane in [Pane::Ext("scope".into()), node_view("main", &[1])] {
            let mut tree = create_tree();
            let mut state = GantzState::new();
            state.tray_height = 200.0;
            insert_tray_pane(&mut tree, pane.clone());
            pane.set_enabled(&mut state.view_toggles, true);
            set_tile_visibility(&mut tree, &state.view_toggles);

            let tray = tray_split(&tree).unwrap();
            let gap = state.style.shape.separator_width;
            for h in [600.0, 1000.0] {
                let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, h));
                impose_fixed_sizes(&mut tree, &state, area);
                let height = laid_out_points(&tree, tray.container, tray.fixed, h, gap);
                assert!((height - 200.0).abs() < 0.01, "{pane:?} at {h}: {height}");
            }
        }
    }

    /// A pane dropped between the scene and the tray adds a row to their
    /// column. The sidebar width and the tray height must still hold.
    #[test]
    fn fixed_sizes_hold_with_a_row_between_scene_and_tray() {
        let mut tree = create_tree();
        let sidebar = sidebar_split(&tree).unwrap();
        let tray = tray_split(&tree).unwrap();
        let pane = tree.tiles.insert_pane(node_view("main", &[1]));
        tree.move_tile_to_container(pane, tray.container, 1, true);
        assert_eq!(tray_split(&tree).map(|s| s.fixed), Some(tray.fixed));
        let mut state = GantzState::new();
        state.view_toggles.sidebar_open = true;
        state.view_toggles.logs = true;
        state.sidebar_width = 240.0;
        state.tray_height = 200.0;
        let gap = state.style.shape.separator_width;
        for [w, h] in [[800.0, 600.0], [1000.0, 800.0], [1600.0, 1000.0]] {
            let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
            impose_fixed_sizes(&mut tree, &state, area);
            let width = laid_out_points(&tree, sidebar.container, sidebar.fixed, w, gap);
            let height = laid_out_points(&tree, tray.container, tray.fixed, h, gap);
            assert!((width - 240.0).abs() < 0.01, "{w}: {width}");
            assert!((height - 200.0).abs() < 0.01, "{h}: {height}");
        }
    }

    /// A pane dropped beside the main column adds a column to the root. The
    /// sidebar width must still hold, and the new column keeps a share.
    #[test]
    fn sidebar_width_holds_beside_a_third_column() {
        let mut tree = create_tree();
        let sidebar = sidebar_split(&tree).unwrap();
        let pane = tree.tiles.insert_pane(node_view("main", &[1]));
        tree.move_tile_to_container(pane, sidebar.container, usize::MAX, true);
        assert_eq!(sidebar_split(&tree).map(|s| s.fixed), Some(sidebar.fixed));
        let mut state = GantzState::new();
        state.view_toggles.sidebar_open = true;
        state.sidebar_width = 240.0;
        let gap = state.style.shape.separator_width;
        for w in [800.0, 1000.0, 1600.0] {
            let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, 800.0));
            impose_fixed_sizes(&mut tree, &state, area);
            let width = laid_out_points(&tree, sidebar.container, sidebar.fixed, w, gap);
            let column = laid_out_points(&tree, sidebar.container, pane, w, gap);
            assert!((width - 240.0).abs() < 0.01, "{w}: {width}");
            assert!(column > MIN_PANE_SIZE, "{w}: {column}");
        }
    }

    /// A pane dropped below the whole layout wraps the root in a vertical split.
    /// The sidebar is then no child of the root, and its width must still hold.
    /// The new row is the outermost bottom row, so it takes the tray height.
    #[test]
    fn fixed_sizes_hold_above_a_full_width_row() {
        let mut tree = create_tree();
        let sidebar = sidebar_split(&tree).unwrap();
        let pane = tree.tiles.insert_pane(node_view("main", &[1]));
        let root = tree
            .tiles
            .insert_vertical_tile(vec![sidebar.container, pane]);
        tree.root = Some(root);
        assert_eq!(sidebar_split(&tree).map(|s| s.fixed), Some(sidebar.fixed));
        assert_eq!(tray_split(&tree).map(|s| s.fixed), Some(pane));
        let mut state = GantzState::new();
        state.view_toggles.sidebar_open = true;
        state.view_toggles.logs = true;
        state.sidebar_width = 240.0;
        state.tray_height = 200.0;
        let gap = state.style.shape.separator_width;
        for [w, h] in [[800.0, 600.0], [1000.0, 800.0], [1600.0, 1000.0]] {
            let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
            impose_fixed_sizes(&mut tree, &state, area);
            let width = laid_out_points(&tree, sidebar.container, sidebar.fixed, w, gap);
            let height = laid_out_points(&tree, root, pane, h, gap);
            assert!((width - 240.0).abs() < 0.01, "{w}: {width}");
            assert!((height - 200.0).abs() < 0.01, "{h}: {height}");
        }
    }

    /// Reopening the sidebar must not inflate its width. On the open-transition
    /// frame `sidebar_open` is already true but the layout still has the left
    /// column hidden. Capturing then would size it against the wrong siblings.
    #[test]
    fn capture_skips_while_sidebar_laid_out_hidden() {
        let mut tree = create_tree();
        let split = sidebar_split(&tree).unwrap();
        // The layout has the sidebar hidden, as at frame start.
        tree.set_visible(split.fixed, false);
        let mut state = GantzState::new();
        // `sidebar_open` was just toggled on mid-frame.
        state.view_toggles.sidebar_open = true;
        state.sidebar_width = 240.0;
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0));
        capture_fixed_sizes(&tree, &mut state, area);
        assert!((state.sidebar_width - 240.0).abs() < 0.01);
    }

    /// A pane left at the default share next to siblings with pixel-sized
    /// shares used to lay out as a sliver. The minimum pass must raise it.
    #[test]
    fn impose_min_sizes_raises_tiny_pane() {
        let mut tiles = egui_tiles::Tiles::default();
        let left = tiles.insert_pane(Pane::Graphs);
        let right = tiles.insert_pane(Pane::GraphScene);
        // The default share of a newly inserted pane is 1.0.
        let target = tiles.insert_pane(node_view("main", &[1]));
        let mut shares = egui_tiles::Shares::default();
        shares.set_share(left, 270.0);
        shares.set_share(right, 730.0);
        let root = tiles.insert_container(egui_tiles::Linear {
            children: vec![left, right, target],
            dir: egui_tiles::LinearDir::Horizontal,
            shares,
        });
        let mut tree = egui_tiles::Tree::new("test", root, tiles);
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 800.0));
        impose_min_sizes(
            &mut tree,
            GantzState::new().style.shape.separator_width,
            area,
        );

        let Some(egui_tiles::Container::Linear(l)) = tree.tiles.get_container(root) else {
            panic!("root is not a linear container");
        };
        assert!(
            l.shares[target] >= DEFAULT_PANE_MIN_SIZE - 0.01,
            "target share {}",
            l.shares[target]
        );
    }

    /// The log pane has a larger minimum width than the default, so its table
    /// stays readable when the tray is narrow.
    #[test]
    fn impose_min_sizes_keeps_log_width() {
        let mut tree = create_tree();
        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 800.0));
        impose_min_sizes(
            &mut tree,
            GantzState::new().style.shape.separator_width,
            area,
        );

        let logs = tree.tiles.find_pane(&Pane::Logs).unwrap();
        let parent = tree.tiles.parent_of(logs).unwrap();
        let Some(egui_tiles::Container::Linear(l)) = tree.tiles.get_container(parent) else {
            panic!("the tray is not a linear container");
        };
        assert!(
            l.shares[logs] >= LOG_MIN_WIDTH - 0.01,
            "log share {}",
            l.shares[logs]
        );
    }

    /// When every pane already meets its minimum, the pass must leave the
    /// shares untouched so proportional containers keep scaling.
    #[test]
    fn impose_min_sizes_leaves_proportional_layout() {
        let mut tree = create_tree();
        let split = sidebar_split(&tree).unwrap();
        let Some(egui_tiles::Container::Linear(before)) = tree.tiles.get_container(split.fixed)
        else {
            panic!("the left column is not a linear container");
        };
        let before = before.shares.clone();

        let area = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0));
        impose_min_sizes(
            &mut tree,
            GantzState::new().style.shape.separator_width,
            area,
        );

        let Some(egui_tiles::Container::Linear(after)) = tree.tiles.get_container(split.fixed)
        else {
            panic!("the left column is not a linear container");
        };
        assert_eq!(before, after.shares);
    }

    /// With no tray, a new pane must not fall back to the root and land as a
    /// sliver. It must dock beside the graph scene instead.
    #[test]
    fn insert_tray_pane_avoids_root_without_a_tray() {
        let mut tree = create_tree();
        let tray = tray_split(&tree).unwrap();
        tree.remove_recursively(tray.fixed);
        assert!(tray_split(&tree).is_none());

        let pane = node_view("main", &[1]);
        insert_tray_pane(&mut tree, pane.clone());

        let id = tree
            .tiles
            .iter()
            .find_map(|(id, tile)| match tile {
                egui_tiles::Tile::Pane(p) if *p == pane => Some(*id),
                _ => None,
            })
            .expect("new pane is in the tree");
        assert_eq!(tree.tiles.parent_of(id), Some(tray.container));
        assert_ne!(tree.tiles.parent_of(id), tree.root());
    }
}
