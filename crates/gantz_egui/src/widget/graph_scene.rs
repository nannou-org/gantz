use super::kit;
use crate::{
    CopyNodes, Env, InspectEdge, NestNodes, NodeUi, OpenHead, OpenNodePalette, OpenNodeView,
    OpenReplacePalette, Paste, PastePos, ResetTilesLayout, SocketDoc,
    node::{NodeCodec, NodeInstances},
    response::DynResponse,
};
use egui_graph::{self, SocketKind, node::EdgeEvent};
use gantz_ca::{DataGraph, NodeData};
use gantz_core::{Edge, Node, node};
use petgraph::{
    self,
    visit::{EdgeRef, IntoNodeIdentifiers, NodeIndexable},
};
use std::collections::{HashMap, HashSet};
use steel::steel_vm::engine::Engine;

/// Response from the [`GraphScene`] widget.
pub struct GraphSceneResponse {
    /// The response from the underlying scene widget.
    pub scene: egui::Response,
    /// Responses from each node, keyed by node index.
    pub nodes: Vec<(NodeIndex, NodeResponse)>,
    /// Whether any node reported a change. See the `changed` contract on
    /// [`crate::NodeUi`]. Also set when the scene itself edited the graph
    /// structure.
    pub changed: bool,
    /// Whether the user edited the node layout this pass. That is a drag that
    /// moved nodes, an auto-layout or an align. Never set for an immutable
    /// scene. The layout also shifts without an edit, for example when the
    /// scene snaps positions to the grid, so a host commits a layout change
    /// only after an edit.
    pub layout_edited: bool,
    /// Dynamic payloads emitted within the scene, for the application to
    /// handle after the pass.
    pub responses: Vec<DynResponse>,
    /// The index changes from any node deletions this frame, so callers can
    /// migrate their own index-keyed data, for example detached node views.
    pub reindex: crate::ops::Reindex,
}

/// An alias for the node response type returned from gantz nodes.
pub type NodeResponse = egui_graph::node::NodeResponse<egui::Response>;

impl GraphSceneResponse {
    /// Returns true if any node was clicked.
    pub fn any_node_clicked(&self) -> bool {
        self.nodes.iter().any(|(_, r)| r.clicked())
    }

    /// Returns true if any node was clicked, dragged or changed.
    pub fn any_node_interacted(&self) -> bool {
        self.nodes
            .iter()
            .any(|(_, r)| r.clicked() || r.dragged() || r.changed())
    }
}

pub type EdgeIndex = petgraph::graph::EdgeIndex<usize>;
pub type NodeIndex = petgraph::graph::NodeIndex<usize>;

/// A widget used for presenting a graph scene for viewing and manipulating a
/// gantz graph.
///
/// Operates on the graph's stored data form. Each node weight is reified to
/// a typed [`crate::node::NodeUiInstance`] through the `codec` for the
/// duration of its UI pass and erased back only when a response marks a
/// CA-affecting change. Instances are retained between passes in the head's
/// [`NodeInstances`] cache, so a steady-state pass pays an equality check
/// per node rather than a reify. Weights whose tag is unknown to the codec
/// render as opaque placeholders whose data round-trips untouched.
pub struct GraphScene<'a> {
    registry: &'a Env<'a>,
    codec: &'a NodeCodec,
    graph: &'a mut DataGraph,
    instances: &'a mut NodeInstances,
    id: egui::Id,
    layout_params: egui_graph::LayoutParams,
    /// Global dot-grid, snapping and snap-align options, applied to the
    /// underlying `egui_graph::Graph` builder.
    scene_config: crate::widget::gantz::SceneConfig,
    immutable: bool,
    /// When set, nodes whose responses were all unchanged this pass are
    /// erased anyway and their address compared against the stored weight.
    /// This makes unmarked weight mutations loud instead of dropping them
    /// silently. See [`GraphScene::validate_change_tracking`].
    validate: bool,
    /// When set, the background context menu gains a "Panes" submenu of
    /// pane-visibility checkboxes.
    view_toggles: Option<&'a mut crate::widget::gantz::ViewToggles>,
    /// The supplied extension panes, for the "Panes" submenu's checkboxes.
    /// See [`panes_config`][super::panes_config()].
    ext_panes: &'a [crate::widget::ExtPaneEntry],
    /// The supplied domain edge stylers along with the viewed head they key
    /// their styling by. See [`EdgeStyle`][crate::widget::EdgeStyle].
    edge_styles: Option<(&'a gantz_ca::Head, &'a [&'a dyn crate::widget::EdgeStyle])>,
}

/// State associated with the [`GraphScene`] widget that can be useful to access
/// outside the widget.
#[derive(Default, serde::Deserialize, serde::Serialize)]
pub struct GraphSceneState {
    pub interaction: Interaction,
    /// One-shot request to auto-layout, set by a button or context menu and
    /// consumed by [`GraphScene::show`] on the next pass. Applies to the
    /// current selection, or the whole graph when nothing is selected.
    #[serde(default, skip)]
    pub pending_auto_layout: bool,
    /// One-shot request to center the view, consumed by [`GraphScene::show`].
    #[serde(default, skip)]
    pub pending_center_view: bool,
    /// One-shot request to align the current selection, set by the node context
    /// menu and consumed by [`GraphScene::show`] on the next pass. `AlignBy`
    /// chooses the min edge, centre or max edge. Orientation is inferred.
    #[serde(default, skip)]
    pub pending_align: Option<egui_graph::AlignBy>,
    /// One-shot request to place the nodes at once, without easing toward
    /// their places, consumed by [`GraphScene::show`]. A scene that comes to
    /// show another graph sets it. Its nodes share egui ids with the last
    /// graph's nodes, and would ease from their places.
    #[serde(default, skip)]
    pub pending_jump: bool,
}

#[derive(Default, serde::Deserialize, serde::Serialize)]
pub struct Interaction {
    pub selection: Selection,
    #[serde(default, skip)]
    pub edge_in_progress: Option<(NodeIndex, SocketKind, usize)>,
    /// The position in graph coordinates where an edge context menu opened.
    #[serde(default, skip)]
    pub edge_context_menu_pos: Option<egui::Pos2>,
    /// Latest pointer position over the scene, in graph coordinates. Updated
    /// each frame the scene is hovered. Used to place palette-created nodes
    /// under the pointer.
    #[serde(default, skip)]
    pub last_pointer_pos: Option<egui::Pos2>,
    /// The pointer position over the scene this frame, in graph coordinates.
    /// `None` whenever the pointer is elsewhere, unlike
    /// [`last_pointer_pos`][Self::last_pointer_pos], which is retained.
    /// Presence layers such as collab peer cursors read it.
    #[serde(default, skip)]
    pub live_pointer: Option<egui::Pos2>,
}

#[derive(Default, serde::Deserialize, serde::Serialize)]
pub struct Selection {
    pub nodes: HashSet<NodeIndex>,
    pub edges: HashSet<EdgeIndex>,
}

/// A socket and its doc, gathered over a pass so that only the socket
/// nearest the pointer shows its doc. See [`show_socket_doc`].
pub(crate) struct SocketHover {
    /// The socket's hover response. Its rect centres on the socket.
    pub resp: egui::Response,
    pub kind: SocketKind,
    pub ix: usize,
    pub doc: Option<SocketDoc>,
}

/// How near the pointer must come to a socket to show its doc, as a share of
/// the interact height.
const SOCKET_REACH: f32 = 0.6;

/// The radii of a hovered socket's highlight and of the faint halo around it.
const SOCKET_LIT: f32 = 5.0;
const SOCKET_HALO: f32 = 10.0;

impl<'a> GraphScene<'a> {
    /// Create a graph scene for the given graph and its cache of reified node
    /// instances. The graph is a head's root graph. Nested graphs are
    /// separate heads.
    pub fn new(
        registry: &'a Env<'a>,
        codec: &'a NodeCodec,
        graph: &'a mut DataGraph,
        instances: &'a mut NodeInstances,
    ) -> Self {
        Self {
            registry,
            codec,
            graph,
            instances,
            id: egui::Id::new("gantz-graph-scene"),
            layout_params: egui_graph::LayoutParams::new(egui::Direction::TopDown),
            scene_config: Default::default(),
            immutable: false,
            validate: false,
            view_toggles: None,
            ext_panes: &[],
            edge_styles: None,
        }
    }

    /// Enable the per-node change-tracking validator. Nodes whose responses
    /// were all unchanged are erased anyway and warn when their content
    /// address differs from the stored weight's. Such a node mutated
    /// CA-affecting state without marking its response changed, so the edit
    /// drops rather than committing. See the `changed` contract on
    /// [`crate::NodeUi`].
    ///
    /// Defaults to `false`.
    pub fn validate_change_tracking(mut self, validate: bool) -> Self {
        self.validate = validate;
        self
    }

    /// Use the given ID for the graph scene.
    ///
    /// Defaults to `egui::Id::new("gantz-graph-scene")`.
    pub fn with_id(mut self, id: egui::Id) -> Self {
        self.id = id;
        self
    }

    /// The parameters used when a one-shot auto-layout runs via the pending
    /// request flags on [`GraphSceneState`].
    ///
    /// Defaults to [`egui_graph::LayoutParams::new`] with
    /// [`egui::Direction::TopDown`].
    pub fn layout_params(mut self, params: egui_graph::LayoutParams) -> Self {
        self.layout_params = params;
        self
    }

    /// The global dot-grid, snapping and snap-align options to apply.
    ///
    /// Defaults to [`crate::widget::gantz::SceneConfig::default`].
    pub fn scene_config(mut self, scene_config: crate::widget::gantz::SceneConfig) -> Self {
        self.scene_config = scene_config;
        self
    }

    /// Set immutable mode.
    ///
    /// When `true`, structural changes such as node dragging, edge edits,
    /// node deletion and content editing are prevented. Navigation and
    /// selection still work.
    ///
    /// Defaults to `false`.
    pub fn immutable(mut self, immutable: bool) -> Self {
        self.immutable = immutable;
        self
    }

    /// Provide the pane-visibility toggles, adding a "Panes" submenu to the
    /// background context menu. Available even in immutable mode.
    pub fn view_toggles(mut self, view_toggles: &'a mut crate::widget::gantz::ViewToggles) -> Self {
        self.view_toggles = Some(view_toggles);
        self
    }

    /// Provide the extension-pane entries so the "Panes" context submenu
    /// lists them alongside the built-in panes, matching the Settings Panes
    /// subtab.
    pub fn ext_panes(mut self, ext_panes: &'a [crate::widget::ExtPaneEntry]) -> Self {
        self.ext_panes = ext_panes;
        self
    }

    /// Provide the domain edge stylers, along with the viewed head whose
    /// root graph this scene shows. The stylers key their styling by it.
    ///
    /// The first styler returning `Some` styles each edge. See
    /// [`EdgeStyle`][crate::widget::EdgeStyle]. Edges no styler claims keep
    /// the default egui-visuals styling.
    pub fn edge_styles(
        mut self,
        head: &'a gantz_ca::Head,
        styles: &'a [&'a dyn crate::widget::EdgeStyle],
    ) -> Self {
        self.edge_styles = Some((head, styles));
        self
    }

    /// Show the graph scene.
    ///
    /// Returns a response containing both the scene response and all node responses.
    pub fn show(
        self,
        scene_view: &mut gantz_edit::SceneView,
        state: &mut GraphSceneState,
        vm: &mut Engine,
        ui: &mut egui::Ui,
    ) -> GraphSceneResponse {
        // egui_graph rounds each node with the window corner radius and takes
        // twice that from a node's minimum size, which is the interact height.
        let node_radius = crate::style::shape(ui.ctx()).node_corner(ui.spacing().interact_size.y);
        ui.style_mut().visuals.window_corner_radius =
            egui::CornerRadius::same(node_radius.round() as u8);
        // Nodes take their own fill and outline, opaque over the scene, and
        // egui_graph draws a node's outline as wide as the selection outline.
        let scene = crate::style::color(ui, crate::style::Role::Scene);
        let fill = crate::style::over(crate::style::color(ui, crate::style::Role::Node), scene);
        let border = crate::style::color(ui, crate::style::Role::NodeBorder);
        let visuals = &mut ui.style_mut().visuals;
        visuals.window_fill = fill;
        visuals.window_stroke.color = crate::style::over(border, fill);
        visuals.selection.stroke.width = kit::OUTLINE;

        // Materialise the viewport-dependent `egui_graph::View` from the
        // viewport-independent camera. The viewport must match the size
        // `egui_graph` reads from `available_rect_before_wrap` so the fit
        // reproduces the camera's zoom exactly. `restore_egui` recovers the
        // camera after the pass.
        // A right-drag on the background pans the scene, as a middle-drag does.
        // It pans before the scene shows, so the nodes and the ground's dots
        // keep up with the pointer. A right-click without a drag still opens
        // the scene's menu.
        let background_id = self.id.with("background");
        let background = ui.data(|d| d.get_temp::<egui::Id>(background_id));
        let panning = background.is_some_and(|id| ui.ctx().is_being_dragged(id))
            && ui.input(|i| i.pointer.button_down(egui::PointerButton::Secondary));
        if panning && scene_view.camera.zoom > 0.0 {
            let delta = ui.input(|i| i.pointer.delta());
            scene_view.camera.center -= delta / scene_view.camera.zoom;
        }
        let viewport = ui.available_rect_before_wrap().size();
        let mut egui_view = crate::view::take_egui(scene_view, viewport);
        let view = &mut egui_view;
        // Consume one-shot layout and center requests. A request raised
        // during this pass applies on the next pass.
        let do_layout = std::mem::take(&mut state.pending_auto_layout);
        let do_center = std::mem::take(&mut state.pending_center_view);
        let jump = std::mem::take(&mut state.pending_jump);
        if do_layout {
            // Lay out the selection, or the whole graph when nothing is
            // selected. The whole-graph case centers at the origin. A subset
            // is aligned to its prior bounding-box centre.
            let target: HashSet<NodeIndex> = if state.interaction.selection.nodes.is_empty() {
                self.graph.node_indices().collect()
            } else {
                state.interaction.selection.nodes.clone()
            };
            let whole = state.interaction.selection.nodes.is_empty();
            apply_auto_layout(
                self.registry,
                self.codec,
                &*self.graph,
                self.id,
                &self.layout_params,
                ui.ctx(),
                view,
                &target,
                whole,
            );
        }
        // One-shot align of the current selection. Only the selected nodes
        // move. Orientation is inferred from their spread. It needs at least
        // two nodes.
        let mut layout_edited = do_layout;
        if let Some(by) = std::mem::take(&mut state.pending_align) {
            let target = &state.interaction.selection.nodes;
            if target.len() > 1 {
                apply_align(self.id, ui.ctx(), view, target, by);
                layout_edited = true;
            }
        }
        let mut node_responses = Vec::new();
        let mut responses: Vec<DynResponse> = Vec::new();
        // Deferred node deletes, applied after the scene releases its `view`
        // borrow, since removal must migrate index-keyed state and layout.
        let mut to_delete: Vec<NodeIndex> = Vec::new();
        // Set if a node or the scene makes a CA-affecting edit this pass.
        let mut changed = false;
        let selected: HashSet<egui_graph::NodeId> = state
            .interaction
            .selection
            .nodes
            .iter()
            .map(|ix| egui_graph::NodeId::from_u64(ix.index() as u64))
            .collect();
        let graph_response = self
            .scene_config
            .apply(
                egui_graph::Graph::from_id(self.id)
                    .center_view(do_center)
                    .selected_nodes(selected)
                    .immutable(self.immutable),
            )
            .show(view, ui, |ui, show| {
                let immutable = self.immutable;
                let validate = self.validate;
                show.nodes(ui, |nctx, ui| {
                    node_responses = nodes(
                        self.registry,
                        self.codec,
                        self.graph,
                        self.instances,
                        nctx,
                        state,
                        &mut responses,
                        &mut changed,
                        vm,
                        &mut to_delete,
                        immutable,
                        validate,
                        jump,
                        ui,
                    );
                })
                .edges(ui, |ectx, ui| {
                    edges(
                        self.graph,
                        ectx,
                        state,
                        &mut responses,
                        &mut changed,
                        self.edge_styles,
                        self.scene_config.edge.shape(),
                        ui,
                    )
                });
            });

        // Sync selection when egui_graph reports a change.
        if let Some(selected) = graph_response.selection_changed {
            state.interaction.selection.nodes = selected
                .into_iter()
                .map(|id| NodeIndex::new(id.value() as usize))
                .collect();
        }

        // Track the latest pointer position over the scene in graph space so a
        // node added via the node palette lands under the pointer. While the
        // palette window covers the scene, `contains_pointer` is false, so this
        // retains the pre-open position. `live_pointer` is the un-retained
        // counterpart for presence broadcasts. It is None whenever the pointer
        // is off the scene.
        state.interaction.live_pointer = None;
        if graph_response.response.contains_pointer() {
            let layer_id = graph_response.response.layer_id;
            let ptr = ui
                .ctx()
                .input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()));
            if let (Some(ptr), Some(t)) = (ptr, ui.ctx().layer_transform_from_global(layer_id)) {
                let pos = t.mul_pos(ptr);
                state.interaction.last_pointer_pos = Some(pos);
                state.interaction.live_pointer = Some(pos);
            }
        }

        // Background context menu. Graph actions when mutable, plus a "panes"
        // submenu for toggling pane visibility that is available even when
        // immutable.
        let immutable = self.immutable;
        let view_toggles = self.view_toggles;
        let ext_panes = self.ext_panes;
        let mut reset_layout = false;
        let mut request_layout = false;
        let mut request_center = false;
        if !immutable || view_toggles.is_some() {
            let layer_id = graph_response.response.layer_id;
            graph_response.response.context_menu(|ui| {
                if !immutable {
                    // The popup is placed at the right-click location, so its
                    // top-left corner in screen space corresponds to where the
                    // user clicked. Convert that to graph space for paste
                    // positioning.
                    let menu_screen_pos = ui.min_rect().left_top();
                    let ctx = ui.ctx().clone();
                    let keys = |action| crate::keybind::shortcut_text(&ctx, action);
                    let palette = keys(crate::Action::ToggleNodePalette);
                    if kit::menu_item(ui, "add node", palette).clicked() {
                        responses.push(DynResponse::new(OpenNodePalette));
                        ui.close();
                    }
                    if kit::menu_item(ui, "paste", keys(crate::Action::Paste)).clicked() {
                        let graph_pos = ui
                            .ctx()
                            .layer_transform_from_global(layer_id)
                            .map(|t| t * menu_screen_pos)
                            .unwrap_or(menu_screen_pos);
                        let pos = PastePos::GraphPos(graph_pos);
                        responses.push(DynResponse::new(Paste { text: None, pos }));
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button("auto-layout")
                        .on_hover_text(
                            "lay out the selection, or the whole graph when nothing is selected",
                        )
                        .clicked()
                    {
                        request_layout = true;
                        ui.close();
                    }
                    if ui
                        .button("center view")
                        .on_hover_text("frame the whole graph in the view")
                        .clicked()
                    {
                        request_center = true;
                        ui.close();
                    }
                    ui.separator();
                }
                if let Some(view) = view_toggles {
                    ui.menu_button("panes", |ui| {
                        crate::widget::panes_config(view, ext_panes, ui);
                        ui.separator();
                        if crate::widget::reset_layout_button(ui) {
                            reset_layout = true;
                            ui.close();
                        }
                    });
                }
            });
        }
        if request_layout {
            state.pending_auto_layout = true;
        }
        if request_center {
            state.pending_center_view = true;
        }
        if reset_layout {
            responses.push(DynResponse::new(ResetTilesLayout));
        }

        // Recover the viewport-independent camera from the `egui_graph` view,
        // which egui may have panned or zoomed this pass, and write back the
        // possibly relaid-out node layout.
        crate::view::restore_egui(scene_view, egui_view, viewport);
        ui.data_mut(|d| d.insert_temp(background_id, graph_response.response.id));

        // Apply deferred deletes now the scene no longer borrows the view.
        // Removal swap-removes nodes, so this migrates the swapped node's
        // state, layout and selection. See `crate::ops::remove_nodes`. The
        // returned reindex is surfaced so callers can migrate their own
        // index-keyed data too.
        let reindex = crate::ops::remove_nodes(
            self.graph,
            vm,
            &mut scene_view.layout,
            &mut state.interaction.selection,
            self.instances,
            to_delete,
        );
        if !reindex.is_empty() {
            changed = true;
        }

        GraphSceneResponse {
            scene: graph_response.response,
            nodes: node_responses,
            changed,
            layout_edited: !self.immutable && (layout_edited || graph_response.nodes_moved),
            responses,
            reindex,
        }
    }
}

impl Selection {
    pub fn clear(&mut self) {
        self.edges.clear();
        self.nodes.clear();
    }
}

/// Produce the layout for the given graph, or for a `subset` of its nodes.
///
/// The `graph_id` scopes node IDs so that nodes with the same index in
/// different graphs do not share egui memory state. When `subset` is `Some`,
/// only those nodes and the edges between them are laid out. The result's
/// bounding box is centred on the origin. See [`apply_auto_layout`] for
/// selection-relative placement.
pub fn layout(
    registry: &Env<'_>,
    codec: &NodeCodec,
    graph: &DataGraph,
    graph_id: egui::Id,
    params: &egui_graph::LayoutParams,
    ctx: &egui::Context,
    subset: Option<&HashSet<NodeIndex>>,
) -> egui_graph::Layout {
    let included = |n: NodeIndex| subset.is_none_or(|s| s.contains(&n));
    if !graph.node_indices().any(included) {
        return Default::default();
    }
    // Describe each node's socket count and padding and each edge's actual
    // source and destination socket. The socket-aware layout can then order
    // sockets and minimise edge crossings, matching how the nodes render.
    // Nodes reify transiently through the codec. An unknown tag falls back to
    // the placeholder's edge-derived socket counts.
    let get_node = |ca: &gantz_ca::ContentAddr| registry.node(ca);
    let meta_ctx = gantz_core::node::MetaCtx::new(&get_node);
    let socket_padding = egui_graph::socket_padding(&ctx.global_style());
    let nodes_vec = egui_graph::with_graph_memory(ctx, graph_id, |gmem| {
        let node_sizes = gmem.node_sizes();
        graph
            .node_indices()
            .filter(|&n| included(n))
            .map(|n| {
                let node_id = egui_graph::NodeId::from_u64(n.index() as u64);
                let size = node_sizes
                    .get(&node_id)
                    .cloned()
                    .unwrap_or_else(|| [200.0, 50.0].into());
                let (inputs, outputs) = match codec.reify(&graph[n]) {
                    Ok(inst) => (inst.node.n_inputs(meta_ctx), inst.node.n_outputs(meta_ctx)),
                    Err(_) => placeholder_socket_counts(graph, n),
                };
                let layout_node = egui_graph::LayoutNode::new(size)
                    .inputs(inputs)
                    .outputs(outputs)
                    .socket_padding(socket_padding);
                (node_id, layout_node)
            })
            .collect::<Vec<_>>()
    });
    let nodes = nodes_vec.into_iter();
    let edges = graph.edge_indices().filter_map(|e| {
        let (a, b) = graph.edge_endpoints(e)?;
        if !included(a) || !included(b) {
            return None;
        }
        let edge = graph.edge_weight(e)?;
        Some((
            (
                egui_graph::NodeId::from_u64(a.index() as u64),
                edge.output.0 as usize,
            ),
            (
                egui_graph::NodeId::from_u64(b.index() as u64),
                edge.input.0 as usize,
            ),
        ))
    });
    egui_graph::layout(nodes, edges, params.clone())
}

/// Apply a one-shot auto-layout to `view`, laying out `target` and merging the
/// result back into `view.layout`.
///
/// When `whole`, the target is the entire graph and the result is used as-is,
/// centred on the origin. Otherwise the result's bounding box is translated to
/// match the centre of `target`'s current bounding box, so a selection lays out
/// in place rather than snapping toward the origin. Nodes outside `target` are
/// left untouched.
pub fn apply_auto_layout(
    registry: &Env<'_>,
    codec: &NodeCodec,
    graph: &DataGraph,
    graph_id: egui::Id,
    params: &egui_graph::LayoutParams,
    ctx: &egui::Context,
    view: &mut egui_graph::View,
    target: &HashSet<NodeIndex>,
    whole: bool,
) {
    let new = layout(registry, codec, graph, graph_id, params, ctx, Some(target));
    if whole {
        view.layout = new;
        return;
    }
    // Sizes of the target nodes, so bounding boxes use full node rects.
    let sizes: HashMap<egui_graph::NodeId, egui::Vec2> =
        egui_graph::with_graph_memory(ctx, graph_id, |gmem| {
            let node_sizes = gmem.node_sizes();
            target
                .iter()
                .map(|ix| {
                    let id = egui_graph::NodeId::from_u64(ix.index() as u64);
                    let size = node_sizes
                        .get(&id)
                        .copied()
                        .unwrap_or_else(|| [200.0, 50.0].into());
                    (id, size)
                })
                .collect()
        });
    let shift = match (
        bbox_centre(target, &view.layout, &sizes),
        bbox_centre(target, &new, &sizes),
    ) {
        (Some(orig), Some(next)) => orig - next,
        _ => egui::Vec2::ZERO,
    };
    for (id, pos) in new {
        view.layout.insert(id, pos + shift);
    }
}

/// The centre of the bounding box of `target`'s nodes in `layout`, using full
/// node rects from the top-left position and size. Returns `None` when no
/// target node has a position in `layout`.
fn bbox_centre(
    target: &HashSet<NodeIndex>,
    layout: &egui_graph::Layout,
    sizes: &HashMap<egui_graph::NodeId, egui::Vec2>,
) -> Option<egui::Pos2> {
    let mut bb: Option<egui::Rect> = None;
    for ix in target {
        let id = egui_graph::NodeId::from_u64(ix.index() as u64);
        let Some(&tl) = layout.get(&id) else { continue };
        let size = sizes
            .get(&id)
            .copied()
            .unwrap_or_else(|| [200.0, 50.0].into());
        let rect = egui::Rect::from_min_size(tl, size);
        bb = Some(bb.map_or(rect, |b| b.union(rect)));
    }
    bb.map(|b| b.center())
}

/// Apply a one-shot align to `view`, moving `target`'s nodes onto a common line
/// via [`egui_graph::align_nodes`]. `by` selects the min edge, centre or max
/// edge. The row or column orientation is inferred from the selection's
/// spread. Nodes outside `target` are left untouched. The result is written
/// raw. Rendering re-snaps every node to the grid.
pub fn apply_align(
    graph_id: egui::Id,
    ctx: &egui::Context,
    view: &mut egui_graph::View,
    target: &HashSet<NodeIndex>,
    by: egui_graph::AlignBy,
) {
    // Node sizes, consulted by `align_nodes` for `AlignBy::Center` and `Max`.
    // A missing node is treated as zero-sized.
    let sizes: HashMap<egui_graph::NodeId, egui::Vec2> =
        egui_graph::with_graph_memory(ctx, graph_id, |gmem| {
            let node_sizes = gmem.node_sizes();
            target
                .iter()
                .map(|ix| {
                    let id = egui_graph::NodeId::from_u64(ix.index() as u64);
                    let size = node_sizes
                        .get(&id)
                        .copied()
                        .unwrap_or_else(|| [200.0, 50.0].into());
                    (id, size)
                })
                .collect()
        });
    let ids = target
        .iter()
        .map(|ix| egui_graph::NodeId::from_u64(ix.index() as u64));
    egui_graph::align_nodes(&mut view.layout, ids, &sizes, by, None);
}

fn nodes(
    registry: &Env<'_>,
    codec: &NodeCodec,
    graph: &mut DataGraph,
    instances: &mut NodeInstances,
    nctx: &mut egui_graph::NodesCtx,
    state: &mut GraphSceneState,
    responses: &mut Vec<DynResponse>,
    changed: &mut bool,
    vm: &mut Engine,
    nodes_to_delete: &mut Vec<NodeIndex>,
    immutable: bool,
    validate: bool,
    jump: bool,
    ui: &mut egui::Ui,
) -> Vec<(NodeIndex, NodeResponse)> {
    let get_node = |ca: &gantz_ca::ContentAddr| registry.node(ca);
    let meta_ctx = gantz_core::node::MetaCtx::new(&get_node);
    let node_ids: Vec<_> = graph.node_identifiers().collect();
    let mut pass = super::NodePass::new(registry, codec, graph, instances, vm, &[], validate);
    let mut node_responses = Vec::with_capacity(node_ids.len());
    let mut nodes_to_reset = Vec::new();
    let mut request_layout = false;
    let mut request_align: Option<egui_graph::AlignBy> = None;
    // Each socket and its doc. The one nearest the pointer shows its doc.
    let mut socket_hovers = Vec::new();
    for n_id in node_ids {
        let n_ix = graph.to_index(n_id);
        let node_id = egui_graph::NodeId::from_u64(n_ix as u64);
        let (saved, (response, moved_inputs)) = pass.with_node(
            graph,
            n_id,
            |mut instance, mut node_ctx, lost, instances| {
                let graph = node_ctx.graph();
                let locked = node_ctx.is_read_only();
                let (inputs, outputs, flow) = match &instance {
                    Some(node) => (
                        node.n_inputs(meta_ctx),
                        node.n_outputs(meta_ctx),
                        node.flow(registry),
                    ),
                    None => {
                        let (inputs, outputs) = placeholder_socket_counts(graph, n_id);
                        (inputs, outputs, egui::Direction::TopDown)
                    }
                };
                // Whether this node's UI or context menu marked a CA-affecting change.
                // See the `changed` contract on `NodeUi`.
                let mut node_changed = false;
                let mut moved_inputs = None;
                let mut node = egui_graph::node::Node::from_id(node_id)
                    .inputs(inputs)
                    .outputs(outputs)
                    .flow(flow)
                    .max_width(f32::INFINITY)
                    .content_enabled(!locked);
                if jump {
                    node = node.animation_time(0.0);
                }
                let response = node.show(nctx, ui, |nui_ctx| match instance.as_mut() {
                    Some(node) => {
                        let r = node.ui(node_ctx.reborrow(), nui_ctx);
                        node_changed |= r.changed;
                        moved_inputs = r.moved_inputs;
                        responses.extend(r.payloads);
                        r.framed
                    }
                    None => placeholder_ui(&graph[n_id], nui_ctx),
                });
                if locked {
                    lock_badge(ui, &response, lost);
                }

                // Gather each socket's doc for the hover after the loop. Each node
                // describes its own sockets. Markers read their stored docs.
                // References resolve the referenced graph's marker docs via the
                // registry.
                let sockets = response.sockets();
                let kinds = [
                    (SocketKind::Input, sockets.inputs().collect::<Vec<_>>()),
                    (SocketKind::Output, sockets.outputs().collect()),
                ];
                for (kind, socks) in kinds {
                    for (ix, sock) in socks {
                        let doc = instance
                            .as_ref()
                            .and_then(|node| node.socket_doc(registry, kind, ix));
                        let resp = sock.clone();
                        socket_hovers.push(SocketHover {
                            resp,
                            kind,
                            ix,
                            doc,
                        });
                    }
                }

                // A hover on the node's frame, where a press drags the node, shows
                // what the node does. A reference to a named graph shows that
                // graph's description.
                let description = instance.as_ref().and_then(|node| {
                    node.description()
                        .map(std::borrow::Cow::Borrowed)
                        .or_else(|| registry.node_description(&node.name(registry)))
                });
                if let Some(description) = description {
                    (*response).clone().on_hover_text(description);
                }

                response.context_menu(|ui| {
                    let selected = &state.interaction.selection.nodes;
                    let target: HashSet<NodeIndex> = if selected.contains(&n_id) {
                        selected.clone()
                    } else {
                        HashSet::from([n_id])
                    };
                    // Whether the action target is a multi-node selection. Captured
                    // before `target` may be moved.
                    let multi = target.len() > 1;
                    let ctx = ui.ctx().clone();
                    let keys = |action| crate::keybind::shortcut_text(&ctx, action);
                    // The menu leads with what it acts on, then groups its items by
                    // what they do: view, edit and state. Delete comes last.
                    if let Some(node) = &instance {
                        let heading = match multi {
                            true => format!("{} nodes", target.len()),
                            false => node.name(registry).to_string(),
                        };
                        kit::menu_heading(ui, &heading);
                        // Demo graph, if the node has one.
                        let demo_name = node.demo_graph(registry);
                        let demo_btn =
                            ui.add_enabled(demo_name.is_some(), egui::Button::new("open demo"));
                        if let Some(name) = demo_name {
                            if demo_btn.on_hover_text(format!("opens {name}")).clicked() {
                                responses.push(DynResponse::new(OpenHead(gantz_ca::Head::Branch(
                                    name.parse().expect("infallible"),
                                ))));
                                ui.close();
                            }
                        } else {
                            demo_btn.on_disabled_hover_text("no associated demo");
                        }
                        // "open <name>" for nodes that reference a named graph.
                        if let Some(head) = node.nav_head(registry)
                            && ui
                                .button(format!("open {head}"))
                                .on_hover_text("open the referenced graph in a new tab")
                                .clicked()
                        {
                            responses.push(DynResponse::new(OpenHead(head)));
                            ui.close();
                        }
                        // Detach the right-clicked node's UI into a pane of its own as
                        // a live mirror sharing VM state. Always available, even for
                        // immutable graphs, since it only observes the node.
                        if ui
                            .button("open view")
                            .on_hover_text("open this node's view in a pane of its own")
                            .clicked()
                        {
                            let ty_name = node.name(registry).to_string();
                            responses.push(DynResponse::new(OpenNodeView {
                                path: vec![n_ix],
                                ty_name,
                            }));
                            ui.close();
                        }
                        ui.separator();
                    }
                    if kit::menu_item(ui, "copy", keys(crate::Action::Copy)).clicked() {
                        responses.push(DynResponse::new(CopyNodes(target.clone())));
                        ui.close();
                    }
                    if !immutable {
                        let duplicate =
                            kit::menu_item(ui, "duplicate", keys(crate::Action::Duplicate));
                        if duplicate.clicked() {
                            responses.push(DynResponse::new(crate::DuplicateNodes(target.clone())));
                            ui.close();
                        }
                        // Nest the selected nodes into a new nested graph. Only
                        // meaningful for a multi-node selection.
                        if multi
                            && ui
                                .button("nest")
                                .on_hover_text("nest the selected nodes into a new nested graph")
                                .clicked()
                        {
                            responses.push(DynResponse::new(NestNodes(target.clone())));
                            ui.close();
                        }
                        // Replace the right-clicked node via the node palette. Only
                        // for a single node.
                        if !multi
                            && ui
                                .button("replace")
                                .on_hover_text(
                                    "replace this node with another type, keeping its edges",
                                )
                                .clicked()
                        {
                            responses.push(DynResponse::new(OpenReplacePalette(n_id)));
                            ui.close();
                        }
                        // Auto-layout the selection. Only meaningful for more than one
                        // node.
                        if multi
                            && ui
                                .button("auto-layout")
                                .on_hover_text("lay out the selected nodes")
                                .clicked()
                        {
                            request_layout = true;
                            ui.close();
                        }
                        // Align the selection onto a common row or column, inferred
                        // from the spread. Selection-only, so more than one node.
                        if multi {
                            ui.menu_button("align", |ui| {
                                let mut item = |ui: &mut egui::Ui, label, hover, by| {
                                    if ui.button(label).on_hover_text(hover).clicked() {
                                        request_align = Some(by);
                                        ui.close();
                                    }
                                };
                                item(
                                    ui,
                                    "min edges",
                                    "align the left (column) or top (row) edges",
                                    egui_graph::AlignBy::Min,
                                );
                                item(
                                    ui,
                                    "centres",
                                    "align the node centres",
                                    egui_graph::AlignBy::Center,
                                );
                                item(
                                    ui,
                                    "max edges",
                                    "align the right (column) or bottom (row) edges",
                                    egui_graph::AlignBy::Max,
                                );
                            });
                        }
                        // This node is out of the cache until the menu closes.
                        let stateful = target.iter().any(|&n| {
                            if n == n_id {
                                return instance
                                    .as_ref()
                                    .is_some_and(|node| node.stateful(meta_ctx));
                            }
                            graph.node_weight(n).is_some_and(|weight| {
                                instances
                                    .get_or_reify(codec, n.index(), weight)
                                    .is_ok_and(|inst| inst.node.stateful(meta_ctx))
                            })
                        });
                        if stateful || locked {
                            ui.separator();
                        }
                        if stateful
                            && ui
                                .button("reset state")
                                .on_hover_text("reset the node to its default state")
                                .clicked()
                        {
                            nodes_to_reset.extend(target.iter().copied());
                            ui.close();
                        }
                        // Drop the settings of a locked node that this build does not
                        // recognise. See `InstanceEntry::lost`.
                        if locked && super::discard_button(ui) {
                            responses.push(DynResponse::new(crate::DropUnknownData { node: n_id }));
                            ui.close();
                        }
                    }
                    // Node-specific items, for example the log node's "open logs".
                    if let Some(node) = instance.as_mut() {
                        let cm = node.context_menu(&mut node_ctx, ui);
                        node_changed |= cm.changed;
                        responses.extend(cm.payloads);
                    }
                    if !immutable {
                        ui.separator();
                        if kit::danger_item(ui, "delete", Some("del".to_string())).clicked() {
                            nodes_to_delete.extend(target);
                            ui.close();
                        }
                    }
                });
                (node_changed, (response, moved_inputs))
            },
        );
        *changed |= saved;
        if response.changed() {
            if let Some(ev) = response.edge_event() {
                match ev {
                    EdgeEvent::Started { kind, index } => {
                        state.interaction.edge_in_progress = Some((n_id, kind, index));
                    }
                    EdgeEvent::Ended { kind, index } => {
                        if let Some((src, _, ix)) = state.interaction.edge_in_progress.take() {
                            let (index, ix) = (index as u16, ix as u16);
                            let (a, b, w) = match kind {
                                SocketKind::Input => (src, n_id, Edge::from((ix, index))),
                                SocketKind::Output => (n_id, src, Edge::from((index, ix))),
                            };
                            if !graph.edges(a).any(|e| e.target() == b && *e.weight() == w) {
                                graph.add_edge(a, b, w);
                                *changed = true;
                            }
                        }
                    }
                    EdgeEvent::Cancelled => {
                        state.interaction.edge_in_progress = None;
                    }
                }
            }

            // If the delete key was pressed while selected, defer removal.
            if response.removed() {
                nodes_to_delete.push(n_id);
            }
        }

        if let Some(moves) = moved_inputs
            && move_input_edges(graph, n_id, &moves)
        {
            // Removing edges shifts edge indices and leaves the edge selection
            // stale.
            state.interaction.selection.edges.clear();
            *changed = true;
        }

        responses.extend(crate::action::state_written(&mut pass.writes));
        node_responses.push((n_id, response));
    }

    show_socket_doc(ui, &socket_hovers);

    for n_id in nodes_to_reset {
        reset_node(&get_node, codec, graph, instances, vm, n_id);
    }

    // A node-menu auto-layout or align click applies on the next pass by
    // `show`, when node sizes are known.
    if request_layout {
        state.pending_auto_layout = true;
    }
    if let Some(by) = request_align {
        state.pending_align = Some(by);
    }

    node_responses
}

/// Reset the selected node and its nested state. Resolve the current weight
/// before removing state in case the selection includes a placeholder.
fn reset_node(
    get_node: node::GetNode<'_>,
    codec: &NodeCodec,
    graph: &DataGraph,
    instances: &mut NodeInstances,
    vm: &mut Engine,
    n: NodeIndex,
) {
    let Some(weight) = graph.node_weight(n) else {
        return;
    };
    let ix = n.index();
    let inst = match instances.get_or_reify(codec, ix, weight) {
        Ok(inst) => inst,
        Err(e) => {
            log::warn!("cannot reset node {ix}: {e}");
            return;
        }
    };
    let path = [ix];
    if let Err(e) = node::state::remove_value(vm, &path) {
        log::error!("cannot remove state for node {ix}: {e}");
        return;
    }
    let inputs: Vec<_> = graph
        .edges_directed(n, petgraph::Direction::Incoming)
        .map(|edge| (edge.source().index(), *edge.weight()))
        .collect();
    let ctx = gantz_core::visit::Ctx::new(get_node, &path, &inputs);
    node::register(ctx, &*inst.node, vm);
}

/// The socket counts an opaque unknown-tag placeholder node presents. They
/// derive from its incident edges over the data graph, so every existing
/// connection stays visible and editable. A node may have more sockets than
/// its edges reach. Those become visible again once the tag's domain is
/// available.
fn placeholder_socket_counts(graph: &DataGraph, n: NodeIndex) -> (usize, usize) {
    let inputs = graph
        .edges_directed(n, petgraph::Direction::Incoming)
        .map(|e| e.weight().input.0 as usize + 1)
        .max()
        .unwrap_or(0);
    let outputs = graph
        .edges_directed(n, petgraph::Direction::Outgoing)
        .map(|e| e.weight().output.0 as usize + 1)
        .max()
        .unwrap_or(0);
    (inputs, outputs)
}

/// Move the edges into node `n` as `moves` gives. See
/// [`NodeUiResponse::moved_inputs`](crate::NodeUiResponse::moved_inputs).
///
/// The edges into an input past the end of `moves` stay. Returns whether
/// any edge changed.
pub(crate) fn move_input_edges(
    graph: &mut DataGraph,
    n: NodeIndex,
    moves: &[Option<usize>],
) -> bool {
    let incoming: Vec<EdgeIndex> = graph
        .edges_directed(n, petgraph::Direction::Incoming)
        .map(|e| e.id())
        .collect();
    let mut moved = false;
    let mut removed = vec![];
    for e in incoming {
        let input = usize::from(graph[e].input.0);
        let Some(&to) = moves.get(input) else {
            continue;
        };
        match to.map(u16::try_from) {
            Some(Ok(to)) if usize::from(to) != input => {
                graph[e].input = node::Input(to);
                moved = true;
            }
            Some(Ok(_)) => (),
            Some(Err(_)) | None => removed.push(e),
        }
    }
    // `remove_edge` swap-removes. Removing from the highest index down keeps
    // the lower indices valid.
    removed.sort_unstable_by_key(|e| std::cmp::Reverse(e.index()));
    for &e in &removed {
        graph.remove_edge(e);
    }
    moved || !removed.is_empty()
}

/// Mark a locked node with a glyph by its top right corner. Hovering the
/// node tells why. See [`crate::node::InstanceEntry::lost`].
fn lock_badge(ui: &egui::Ui, node: &egui::Response, lost: &[String]) {
    let mut painter = ui.ctx().layer_painter(node.layer_id);
    // Node layers are transformed, so their clip is layer-local.
    painter.set_clip_rect(node.rect.expand(32.0));
    let size = ui.text_style_height(&egui::TextStyle::Body) * 0.8;
    let rect = egui::Rect::from_min_size(
        node.rect.right_top() + egui::vec2(3.0, -size - 1.0),
        egui::Vec2::splat(size),
    );
    paint_padlock(&painter, rect, ui.visuals().warn_fg_color);
    node.clone().on_hover_text(super::locked_text(lost));
}

/// Paint a padlock that fills `rect`: a rounded body under a shackle.
fn paint_padlock(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    let body = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.top() + rect.height() * 0.45),
        rect.max,
    );
    painter.rect_filled(body, rect.height() * 0.12, color);
    let radius = rect.width() * 0.3;
    let center = egui::pos2(rect.center().x, body.top() - rect.height() * 0.05);
    let points: Vec<egui::Pos2> = (0..=12)
        .map(|i| {
            let angle = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
            center + radius * egui::vec2(angle.cos(), angle.sin())
        })
        .collect();
    let stroke = egui::Stroke::new(rect.width() * 0.14, color);
    painter.add(egui::Shape::line(points, stroke));
}

/// Render the opaque placeholder for a node whose tag is unknown to the
/// codec. It shows the tag as a title in the missing colour over a weak
/// one-line datum readout. No `NodeUi` calls are involved and the weight
/// round-trips untouched.
fn placeholder_ui(
    weight: &NodeData,
    nui_ctx: egui_graph::NodeCtx,
) -> egui_graph::FramedResponse<egui::Response> {
    /// The most chars of the datum readout shown before eliding.
    const MAX_READOUT: usize = 48;
    nui_ctx.framed(|ui, _sockets| {
        ui.vertical(|ui| {
            ui.colored_label(ui.visuals().error_fg_color, &weight.tag)
                .on_hover_text(
                    "this node's type is unknown to this application \
                     (e.g. from a domain that is not compiled in); its data is \
                     preserved untouched",
                );
            let readout = format!("{:?}", weight.data);
            let mut line: String = readout.chars().take(MAX_READOUT).collect();
            if line.len() < readout.len() {
                line.push('…');
            }
            ui.weak(line);
        })
        .response
    })
}

/// Highlight the socket in `sockets` nearest the pointer and show its doc at
/// once, with the type in bold and the description below. A socket with no
/// doc says so, so that a missing doc is not mistaken for a missed hover.
///
/// egui's own tooltips wait for the pointer to rest, so the doc shows at once
/// while egui finds the pointer on the socket's part outside its node. Over
/// the node a press drags the node, so no socket lights up there.
pub(crate) fn show_socket_doc(ui: &egui::Ui, sockets: &[SocketHover]) {
    let ctx = ui.ctx();
    if ctx.input(|i| i.pointer.any_down()) || egui::Popup::is_any_open(ctx) {
        return;
    }
    let Some(pointer) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let reach = ui.spacing().interact_size.y * SOCKET_REACH;
    let nearest = sockets
        .iter()
        .filter_map(|s| {
            let layer = s.resp.layer_id;
            let to_global = ctx.layer_transform_to_global(layer).unwrap_or_default();
            let dist = s.resp.rect.center().distance(to_global.inverse() * pointer);
            let over = s.resp.contains_pointer();
            (dist <= reach && over).then_some((dist, s, to_global))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let Some((_, socket, to_global)) = nearest else {
        return;
    };

    // The highlight sits under the node's frame, so only its outer half
    // shows, in the shape of the socket.
    let painter = ui.painter().clone().with_layer_id(socket.resp.layer_id);
    let center = socket.resp.rect.center();
    let color = ui.visuals().strong_text_color();
    painter.circle_filled(center, SOCKET_HALO, color.gamma_multiply(0.2));
    painter.circle_filled(center, SOCKET_LIT, color);

    let anchor = to_global * socket.resp.rect;
    // The doc opens away from the node: above an input, below an output.
    let align = match socket.kind {
        SocketKind::Input => egui::RectAlign::TOP_START,
        SocketKind::Output => egui::RectAlign::BOTTOM_START,
    };
    let mut tooltip =
        egui::Tooltip::always_open(ctx.clone(), socket.resp.layer_id, socket.resp.id, anchor);
    tooltip.popup = tooltip.popup.align(align);
    tooltip.show(|ui| {
        // Re-assert the wrap width every frame. The tooltip's `Area` caches the
        // width it first rendered at, and wrapped text keeps fitting that stale
        // width. Docs added to a referenced graph later would never widen it
        // until egui memory is cleared. Forcing the max width breaks that
        // feedback loop while still letting short tooltips stay narrow.
        ui.set_max_width(ui.spacing().tooltip_width);
        let doc = socket.doc.as_ref();
        let ty = doc.map(|d| d.ty.as_ref()).filter(|ty| !ty.is_empty());
        let kind = match socket.kind {
            SocketKind::Input => "input",
            SocketKind::Output => "output",
        };
        match ty {
            Some(ty) => ui.strong(ty),
            None => ui.strong(format!("{kind} {}", socket.ix)),
        };
        match doc.and_then(|d| d.description.as_ref()) {
            Some(desc) => ui.label(desc.as_ref()),
            None => ui.weak("no description"),
        };
    });
}

#[allow(clippy::too_many_arguments)]
fn edges(
    graph: &mut DataGraph,
    ectx: &mut egui_graph::EdgesCtx,
    state: &mut GraphSceneState,
    responses: &mut Vec<DynResponse>,
    changed: &mut bool,
    edge_styles: Option<(&gantz_ca::Head, &[&dyn crate::widget::EdgeStyle])>,
    shape: egui_graph::edge::EdgeShape,
    ui: &mut egui::Ui,
) {
    // Track whether any edge has a context menu open this frame.
    let mut any_context_menu_open = false;
    let mut to_delete: Vec<EdgeIndex> = Vec::new();

    for edge in graph.edge_references() {
        let e = edge.id();
        let (na, nb) = (edge.source(), edge.target());
        let edge = edge.weight();
        let (input, output) = (edge.input.0.into(), edge.output.0.into());
        let a = egui_graph::NodeId::from_u64(na.index() as u64);
        let b = egui_graph::NodeId::from_u64(nb.index() as u64);
        let mut selected = state.interaction.selection.edges.contains(&e);

        // Ask the domain stylers for this edge's styling. The first `Some` wins.
        let styling = edge_styles.and_then(|(head, styles)| {
            let ctx =
                crate::widget::EdgeStyleCtx::new(head, (na.index(), output), (nb.index(), input));
            crate::widget::edge_style::edge_styling(styles, &ctx)
        });

        let edge = egui_graph::edge::Edge::new((a, output), (b, input), &mut selected).shape(shape);
        let response = match &styling {
            None => edge.show(ectx, ui),
            Some(styling) => edge.show_with(ectx, ui, |ui, pctx| {
                paint_styled_edge(styling, &pctx, ui);
            }),
        };
        if let Some(text) = styling.and_then(|s| s.hover_text) {
            (*response).clone().on_hover_text(text);
        }

        if response.deleted() {
            to_delete.push(e);
        } else if response.changed() {
            if selected {
                state.interaction.selection.edges.insert(e);
            } else {
                state.interaction.selection.edges.remove(&e);
            }
        }

        // The context menu must be called every frame to keep it open. Store
        // the position only on the first frame it opens. After that the
        // pointer may move onto the popup, which makes `closest_point`
        // invalid.
        let context_menu_open = response.context_menu_opened();
        if context_menu_open {
            any_context_menu_open = true;
            if state.interaction.edge_context_menu_pos.is_none() {
                state.interaction.edge_context_menu_pos = Some(response.closest_point());
            }
        }
        response.context_menu(|ui| {
            if ui.button("inspect").clicked() {
                if let Some(pos) = state.interaction.edge_context_menu_pos.take() {
                    responses.push(DynResponse::new(InspectEdge { edge: e, pos }));
                }
                ui.close();
            }
            if ui.button("delete").clicked() {
                to_delete.push(e);
                ui.close();
            }
        });
    }

    // Apply deferred edge deletes. `remove_edge` swap-removes, so the former
    // last edge adopts the removed index. Go descending and remap the swapped
    // edge in the selection.
    if !to_delete.is_empty() {
        to_delete.sort_unstable_by_key(|e| std::cmp::Reverse(e.index()));
        to_delete.dedup();
        for e in to_delete {
            if graph.edge_weight(e).is_none() {
                continue;
            }
            let last = graph.edge_count() - 1;
            state.interaction.selection.edges.remove(&e);
            graph.remove_edge(e);
            if e.index() != last {
                let last_e = EdgeIndex::new(last);
                if state.interaction.selection.edges.remove(&last_e) {
                    state.interaction.selection.edges.insert(e);
                }
            }
            *changed = true;
        }
    }

    // Clear the stored position once no context menu is open.
    if !any_context_menu_open {
        state.interaction.edge_context_menu_pos = None;
    }

    // Draw the in-progress edge if there is one.
    if let Some(edge) = ectx.in_progress(ui) {
        edge.show(ui, shape);
    }
}

/// The most parallel strands a styled edge paints. A wider channel count
/// still draws this many strands at the full band width. Diagonal wrap
/// stripes overlay them so they read as a thick bound bundle rather than
/// ever-thinner strands. The exact count is left to the hover tooltip.
const STRAND_CAP: usize = 4;

/// Extra width the notch overlay adds over the base stroke so its opaque core
/// swallows the base line's anti-aliased edge. See [`EdgeStyling::notch`].
/// Without it, a continuous base line and the dashed overlay rasterize onto
/// slightly different pixels at some sub-pixel positions, leaving a faint
/// fringe of the base colour beside each notch.
const NOTCH_COVER: f32 = 1.0;

/// The wrap stripes that mark a bundle wider than [`STRAND_CAP`].
/// `WRAP_SPACING` is their spacing along the edge. `WRAP_OVERHANG` is their
/// total overshoot of the band, split across both sides so it reads as
/// wrapping around. `WRAP_LEAN` is their lean off perpendicular in radians, a
/// forward diagonal. All in graph units.
const WRAP_SPACING: f32 = 7.0;
const WRAP_OVERHANG: f32 = 4.0;
const WRAP_LEAN: f32 = 0.7;

/// Paint one edge according to its domain-supplied styling.
///
/// The custom colour applies to the default state only. Hovered and
/// selected edges keep the theme strokes resolved by the widget so those
/// affordances read the same on every edge. The width multiplier, strand
/// layout and notches apply in every state so an edge keeps its look when
/// interacted.
fn paint_styled_edge(
    styling: &crate::widget::EdgeStyling,
    pctx: &egui_graph::edge::EdgePaintCtx,
    ui: &egui::Ui,
) {
    let mut stroke = pctx.stroke;
    if !(pctx.selected || pctx.hovered) {
        if let Some(color) = styling.color {
            stroke.color = color;
        }
    }
    stroke.width *= styling.width_scale;
    let spacing = stroke.width + 1.5;
    // A wider channel count still draws the full `STRAND_CAP` band. The wrap
    // stripes below mark it as a larger bundle.
    let strands = styling.strands.max(1).min(STRAND_CAP);
    let strand_lines = egui_graph::paint::parallel_polylines(pctx.points, strands, spacing);
    for points in &strand_lines {
        paint_strand(ui, points, stroke, styling.dash);
    }
    // Notched-cord texture. Even dashes overpainted in the theme's extreme
    // background colour, so each strand reads as regularly notched. The
    // overlay is `NOTCH_COVER` wider than the base so it fully covers the
    // base line's anti-aliased edge.
    if let Some(notch) = styling.notch {
        let notch_stroke = egui::Stroke {
            width: stroke.width + NOTCH_COVER,
            color: ui.style().visuals.extreme_bg_color,
        };
        for points in &strand_lines {
            ui.painter()
                .extend(egui::Shape::dashed_line(points, notch_stroke, notch, notch));
        }
    }
    // A bundle wider than the band draws diagonal wrap stripes across it, so
    // it reads as many channels bound together rather than exactly four.
    if styling.strands > STRAND_CAP {
        let band = spacing * (STRAND_CAP as f32 - 1.0);
        for [a, b] in wrap_stripes(pctx.points, WRAP_SPACING, band + WRAP_OVERHANG, WRAP_LEAN) {
            ui.painter().add(egui::Shape::line(vec![a, b], stroke));
        }
    }
}

/// Paint a single strand along `points`, solid or dashed per `dash`.
fn paint_strand(
    ui: &egui::Ui,
    points: &[egui::Pos2],
    stroke: egui::Stroke,
    dash: Option<(f32, f32)>,
) {
    match dash {
        None => {
            ui.painter().add(egui::Shape::line(points.to_vec(), stroke));
        }
        Some((dash, gap)) => {
            ui.painter()
                .extend(egui::Shape::dashed_line(points, stroke, dash, gap));
        }
    }
}

/// Diagonal stripe segments crossing `points` every `spacing` graph units,
/// each `length` long, centred on the path and leaning `lean` radians off
/// perpendicular toward the direction of travel. Used to wrap a multi-strand
/// band into one bundle. The first stripe sits half a `spacing` in, so
/// stripes never crowd the sockets.
fn wrap_stripes(
    points: &[egui::Pos2],
    spacing: f32,
    length: f32,
    lean: f32,
) -> Vec<[egui::Pos2; 2]> {
    let mut stripes = Vec::new();
    if points.len() < 2 || spacing <= 0.0 {
        return stripes;
    }
    let half = length * 0.5;
    let (sin, cos) = lean.sin_cos();
    let mut acc = 0.0;
    let mut next = spacing * 0.5;
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let seg = b - a;
        let seg_len = seg.length();
        if seg_len <= f32::EPSILON {
            continue;
        }
        let dir = seg / seg_len;
        // The path normal, 90 degrees CCW, leaned toward the travel direction.
        let perp = egui::vec2(-dir.y, dir.x);
        let stripe = perp * cos + dir * sin;
        while next <= acc + seg_len {
            let center = a + seg * ((next - acc) / seg_len);
            stripes.push([center - stripe * half, center + stripe * half]);
            next += spacing;
        }
        acc += seg_len;
    }
    stripes
}

/// The id of the node to flag at the viewed level for a diagnostic path. It
/// is the next id under the level, so diagnostics within nested graphs flag
/// the enclosing graph node. `None` when the path is empty or lies outside
/// the level.
fn diagnostic_node_at_level(diag_path: &[node::Id], level: &[node::Id]) -> Option<node::Id> {
    diag_path.strip_prefix(level)?.first().copied()
}

/// Mark the nodes implicated by diagnostics with an outline in the error
/// colour and a tag under the node with the first message. Hovering the node
/// shows every message. A diagnostic that no node visible at this level can
/// take, for example a whole-graph error, becomes a toast.
pub fn paint_diagnostics(
    diagnostics: &[gantz_core::Diagnostic],
    level: &[node::Id],
    response: &GraphSceneResponse,
    ui: &egui::Ui,
) {
    let mut flagged: Vec<(&NodeResponse, Vec<&str>)> = vec![];
    let mut unattributed = vec![];
    for diag in diagnostics {
        let node_response = diagnostic_node_at_level(&diag.path, level).and_then(|flag| {
            let (_, node) = response.nodes.iter().find(|(ix, _)| ix.index() == flag)?;
            Some(node)
        });
        let Some(node_response) = node_response else {
            unattributed.push(diag.message.as_str());
            continue;
        };
        match flagged.iter_mut().find(|(n, _)| n.id == node_response.id) {
            Some((_, messages)) => messages.push(&diag.message),
            None => flagged.push((node_response, vec![&diag.message])),
        }
    }
    for (node_response, messages) in flagged {
        error_tag(ui, node_response, &messages);
        (**node_response)
            .clone()
            .on_hover_text(messages.join("\n\n"));
    }
    toast_unattributed(ui.ctx(), response.scene.id, &unattributed);
}

/// The outline and tag of a node with errors. See [`paint_diagnostics`].
fn error_tag(ui: &egui::Ui, node: &egui::Response, messages: &[&str]) {
    let color = ui.visuals().error_fg_color;
    // Paint on the node's own layer so the scene transform applies.
    // Everything the painter receives must be in layer-local coordinates.
    // egui maps a transformed layer's clip rects through its transform at
    // tessellation, so the pane's global clip is mapped into local space
    // rather than intersected as-is.
    let to_global = ui
        .ctx()
        .layer_transform_to_global(node.layer_id)
        .unwrap_or(egui::emath::TSTransform::IDENTITY);
    let inv = to_global.inverse();
    let mut painter = ui.ctx().layer_painter(node.layer_id);
    painter.set_clip_rect(inv.mul_rect(ui.clip_rect()));
    let frame = node.rect;
    let radius = ui.visuals().window_corner_radius;
    painter.rect_stroke(
        frame,
        radius,
        egui::Stroke::new(kit::OUTLINE, color),
        egui::StrokeKind::Outside,
    );
    let mut text = kit::elide(messages.first().copied().unwrap_or(""), kit::TAG_CHARS);
    if messages.len() > 1 {
        text.push_str(&format!(" +{}", messages.len() - 1));
    }
    let text_color = crate::style::color(ui, crate::style::Role::Panel);
    let pos = frame.left_bottom() + egui::vec2(0.0, kit::TAG_GAP);
    kit::paint_tag(&painter, ui.style(), pos, &text, color, text_color);
}

/// Toast each diagnostic of the scene `id` that no node takes, once per
/// change of the set. See [`paint_diagnostics`].
fn toast_unattributed(ctx: &egui::Context, id: egui::Id, messages: &[&str]) {
    let id = id.with("unattributed-diagnostics");
    let hash = egui::util::hash(messages);
    if ctx.data(|d| d.get_temp::<u64>(id)) == Some(hash) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(id, hash));
    for message in messages {
        super::toast::push(ctx, super::toast::Severity::Error, *message);
    }
}

#[cfg(test)]
mod tests {
    use super::{diagnostic_node_at_level, wrap_stripes};

    #[test]
    fn deleting_the_first_edge_from_its_menu_remaps_the_selected_last_edge() {
        use egui::{Event, Modifiers, PointerButton, pos2};
        use egui_graph::{NodeId, edge::EdgeShape, node::Node};

        let mut graph = gantz_ca::DataGraph::default();
        let mut view = egui_graph::View::default();
        let nodes = [80.0, 240.0, 400.0].map(|y| {
            let n = graph.add_node(crate::test_node::expr("1"));
            view.layout
                .insert(NodeId::from_u64(n.index() as u64), pos2(160.0, y));
            n
        });
        let [a, b, c] = nodes;
        let first = graph.add_edge(a, b, (0, 0).into());
        let last = graph.add_edge(b, c, (0, 0).into());
        let mut state = super::GraphSceneState::default();
        state.interaction.selection.edges.insert(last);
        let ctx = egui::Context::default();
        let mut changed = false;
        let mut pass = |events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(480.0, 480.0))),
                events,
                modifiers: Modifiers::CTRL,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                view.scene_rect = ui.available_rect_before_wrap();
                egui_graph::Graph::new("menu").show(&mut view, ui, |ui, show| {
                    show.nodes(ui, |nctx, ui| {
                        for n in nodes {
                            Node::from_id(NodeId::from_u64(n.index() as u64))
                                .inputs(1)
                                .outputs(1)
                                .flow(egui::Direction::TopDown)
                                .show(nctx, ui, |node| node.framed(|ui, _| ui.label("x")));
                        }
                    })
                    .edges(ui, |ectx, ui| {
                        super::edges(
                            &mut graph,
                            ectx,
                            &mut state,
                            &mut vec![],
                            &mut changed,
                            None,
                            EdgeShape::DEFAULT,
                            ui,
                        );
                    });
                });
            })
        };
        pass(vec![]);
        let frame = pass(vec![]);
        let edge = frame
            .shapes
            .iter()
            .find_map(|item| match &item.shape {
                egui::Shape::Path(path) if path.visual_bounding_rect().height() > 100.0 => {
                    Some(path.points[path.points.len() / 2])
                }
                _ => None,
            })
            .expect("first edge");
        // Hold Ctrl to keep the last edge selected during the menu click.
        let mut click = |pos, button| {
            pass(vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                pass(vec![Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers: Modifiers::CTRL,
                }]);
            }
            pass(vec![])
        };
        let popup = click(edge, PointerButton::Secondary);
        let delete = popup
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.text() == "delete" => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("edge delete button");
        click(delete, PointerButton::Primary);
        assert!(changed);
        assert_eq!(graph.edge_count(), 1);
        assert_eq!(graph.edge_endpoints(first), Some((b, c)));
        assert_eq!(state.interaction.selection.edges, [first].into());
    }

    #[test]
    fn wrap_stripes_space_and_span() {
        // A rightward band, length 30. The first stripe is at spacing/2 = 5,
        // then every 10, so three stripes at 5, 15 and 25.
        let pts = [egui::pos2(0.0, 0.0), egui::pos2(30.0, 0.0)];
        let stripes = wrap_stripes(&pts, 10.0, 8.0, 0.0);
        assert_eq!(stripes.len(), 3);
        for (i, [a, b]) in stripes.iter().enumerate() {
            let x = 5.0 + i as f32 * 10.0;
            // A stripe with lean 0 is perpendicular here. It is vertical,
            // centred on the path and `length` tall.
            assert!((a.x - x).abs() < 1e-4 && (b.x - x).abs() < 1e-4);
            assert!(((b.y - a.y).abs() - 8.0).abs() < 1e-4);
        }
        // A forward lean tilts the stripe toward the travel direction.
        let leaned = wrap_stripes(&pts, 10.0, 8.0, 0.7);
        assert!(leaned[0][1].x > leaned[0][0].x);
        // Degenerate inputs yield nothing.
        assert!(wrap_stripes(&pts, 0.0, 8.0, 0.0).is_empty());
        assert!(wrap_stripes(&pts[..1], 10.0, 8.0, 0.0).is_empty());
    }

    #[test]
    fn diagnostic_level_resolution() {
        // A node at the viewed level flags itself.
        assert_eq!(diagnostic_node_at_level(&[3], &[]), Some(3));
        // A node within a nested graph flags the enclosing graph node.
        assert_eq!(diagnostic_node_at_level(&[3, 2, 1], &[]), Some(3));
        // Viewing inside the nested graph flags the inner node.
        assert_eq!(diagnostic_node_at_level(&[3, 2, 1], &[3]), Some(2));
        assert_eq!(diagnostic_node_at_level(&[3, 2, 1], &[3, 2]), Some(1));
        // Outside the viewed level or empty paths are unattributable.
        assert_eq!(diagnostic_node_at_level(&[3, 2], &[4]), None);
        assert_eq!(diagnostic_node_at_level(&[], &[]), None);
        assert_eq!(diagnostic_node_at_level(&[3], &[3]), None);
    }

    #[test]
    fn reset_uses_the_current_weight_and_preserves_unknown_state() {
        use crate::node::{NodeCodec, NodeInstances, Number, kind};
        use gantz_core::{data::erase_node_typed, node::state};
        let codec = NodeCodec::new(Default::default(), [kind::<Number>()]);
        let mut instances = NodeInstances::default();
        let mut graph = gantz_ca::DataGraph::default();
        let mut number = Number::default();
        let target = graph.add_node(erase_node_typed(&number).unwrap());
        let unknown = graph.add_node(graph[target].clone());
        for ix in [target, unknown] {
            instances
                .get_or_reify(&codec, ix.index(), &graph[ix])
                .unwrap();
        }
        number.set_init(Some(42.0));
        graph[target] = erase_node_typed(&number).unwrap();
        graph[unknown].tag = "Unknown".into();

        let mut vm = steel::steel_vm::engine::Engine::new_base();
        vm.register_value(gantz_core::ROOT_STATE, steel::SteelVal::empty_hashmap());
        for ix in [target, unknown] {
            state::update(&mut vm, &[ix.index()], 1.0).unwrap();
            super::reset_node(&|_| None, &codec, &graph, &mut instances, &mut vm, ix);
        }
        assert_eq!(
            state::extract::<f64>(&vm, &[target.index()]).unwrap(),
            Some(42.0)
        );
        assert_eq!(
            state::extract::<f64>(&vm, &[unknown.index()]).unwrap(),
            Some(1.0)
        );
    }

    #[test]
    fn reset_registers_only_the_selected_subtree() {
        use gantz_core::{
            Node,
            data::erase_node_typed,
            node::{self, state},
        };
        let mut child = node::graph::Graph::default();
        child.add_node(crate::node::Number::default());
        let addr = gantz_ca::ContentAddr::from([1; 32]);
        let get_node = |ca: &gantz_ca::ContentAddr| (*ca == addr).then_some(&child as &dyn Node);
        let named = gantz_edit::NamedRef::new("child".parse().unwrap(), node::Ref::new(addr));
        let mut graph = gantz_ca::DataGraph::default();
        let sibling = graph.add_node(erase_node_typed(&named).unwrap());
        let target = graph.add_node(erase_node_typed(&named).unwrap());
        let mut vm = steel::steel_vm::engine::Engine::new_base();
        vm.register_value(gantz_core::ROOT_STATE, steel::SteelVal::empty_hashmap());
        state::update(&mut vm, &[target.index(), 0], 1.0).unwrap();
        super::reset_node(
            &get_node,
            &crate::test_node::codec(),
            &graph,
            &mut crate::node::NodeInstances::default(),
            &mut vm,
            target,
        );
        assert_eq!(
            state::extract::<f64>(&vm, &[target.index(), 0]).unwrap(),
            Some(0.0)
        );
        assert!(!state::value_exists(&vm, &[sibling.index()]).unwrap());
    }

    /// Only an auto-layout or an align request reports a layout edit, and an
    /// immutable scene reports none.
    #[test]
    fn layout_edits_come_from_requests() {
        use super::{GraphScene, GraphSceneState, NodeIndex};
        let registry = gantz_ca::Registry::default();
        let graphs = gantz_core::data::ReifiedGraphs::new();
        let builtins = gantz_core::Builtins::default();
        let ui_builtins = crate::node::UiBuiltins::default();
        let codec = crate::test_node::codec();
        let env = crate::Env {
            registry: &registry,
            builtins: &builtins,
            codec: &codec,
            graphs: &graphs,
            instances: &ui_builtins,
        };
        let mut graph = gantz_ca::DataGraph::default();
        graph.add_node(crate::test_node::expr("(+ 1 2)"));
        graph.add_node(crate::test_node::expr("(+ 3 4)"));
        let mut instances = crate::node::NodeInstances::default();
        let mut vm = steel::steel_vm::engine::Engine::new_base();
        let mut view = gantz_edit::SceneView::default();
        let ctx = egui::Context::default();
        let mut pass = |state: &mut GraphSceneState, immutable: bool| {
            let mut edited = false;
            let _ = ctx.run_ui(Default::default(), |ui| {
                let scene = GraphScene::new(&env, &codec, &mut graph, &mut instances);
                let response = scene
                    .immutable(immutable)
                    .show(&mut view, state, &mut vm, ui);
                edited = response.layout_edited;
            });
            edited
        };

        let mut state = GraphSceneState::default();
        assert!(!pass(&mut state, false), "a plain pass");
        state.pending_auto_layout = true;
        assert!(pass(&mut state, false), "an auto-layout");
        state.pending_auto_layout = true;
        assert!(!pass(&mut state, true), "an immutable auto-layout");
        state.interaction.selection.nodes = [NodeIndex::new(0), NodeIndex::new(1)].into();
        state.pending_align = Some(egui_graph::AlignBy::Center);
        assert!(pass(&mut state, false), "an align");
        assert!(!pass(&mut state, false), "a plain pass after the edits");
    }

    /// An edit that moves the `$var` names of an expr moves its edges once the
    /// edit ends. The edges of a removed name go.
    #[test]
    fn expr_edges_follow_their_names() {
        use super::{GraphScene, GraphSceneState, NodeIndex};
        use crate::{impls::expr::ExprEdit, test_node::replace_text};
        use gantz_core::Edge;
        use petgraph::visit::EdgeRef;
        let registry = gantz_ca::Registry::default();
        let graphs = gantz_core::data::ReifiedGraphs::new();
        let builtins = gantz_core::Builtins::default();
        let ui_builtins = crate::node::UiBuiltins::default();
        let codec = crate::test_node::codec();
        let env = crate::Env {
            registry: &registry,
            builtins: &builtins,
            codec: &codec,
            graphs: &graphs,
            instances: &ui_builtins,
        };
        let mut graph = gantz_ca::DataGraph::default();
        let a = graph.add_node(crate::test_node::expr("1"));
        let b = graph.add_node(crate::test_node::expr("2"));
        let e = graph.add_node(crate::test_node::expr("(list $a $b)"));
        graph.add_edge(a, e, Edge::from((0, 0)));
        graph.add_edge(b, e, Edge::from((0, 1)));
        let mut instances = crate::node::NodeInstances::default();
        let mut vm = steel::steel_vm::engine::Engine::new_base();
        let mut view = gantz_edit::SceneView::default();
        let mut state = GraphSceneState::default();
        let ctx = egui::Context::default();
        let editor = egui::Id::new("ExprEdit").with([e.index()]);
        let mut pass = |graph: &mut gantz_ca::DataGraph, events: Vec<egui::Event>, blur: bool| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let _ = ctx.run_ui(input, |ui| {
                if blur {
                    ui.memory_mut(|m| m.request_focus(egui::Id::new("other")));
                }
                let scene = GraphScene::new(&env, &codec, graph, &mut instances);
                scene.show(&mut view, &mut state, &mut vm, ui);
            });
        };
        let inputs = |graph: &gantz_ca::DataGraph| -> Vec<(NodeIndex, u16)> {
            let mut inputs: Vec<_> = graph
                .edges_directed(e, petgraph::Direction::Incoming)
                .map(|edge| (edge.source(), edge.weight().input.0))
                .collect();
            inputs.sort();
            inputs
        };

        pass(&mut graph, vec![], false);
        ExprEdit::open(&ctx, editor);
        pass(&mut graph, vec![], false);
        pass(&mut graph, replace_text("(list $b $a)"), false);
        assert_eq!(
            inputs(&graph),
            [(a, 0), (b, 1)],
            "edges wait for the edit to end"
        );
        pass(&mut graph, vec![], true);
        assert_eq!(inputs(&graph), [(a, 1), (b, 0)], "edges follow their names");

        ExprEdit::open(&ctx, editor);
        pass(&mut graph, vec![], false);
        pass(&mut graph, replace_text("(list $b)"), false);
        pass(&mut graph, vec![], true);
        assert_eq!(inputs(&graph), [(b, 0)], "the edges of a removed name go");
    }
}
