//! The graphs on the scene and in graph panes, and the tab strip that floats
//! over the scene.
//!
//! The main graph fills the scene. Any other open graph may show in a graph
//! pane beside it. The tab strip lists every open graph. A click shows a
//! graph on the scene, or focuses its pane.

use super::PaneCtx;
use super::panes::{graph_scene, head_immutable};
use crate::{
    HeadAccess, OpenGraphPane, ReplaceHead,
    response::DynResponse,
    style::{self, Role},
    widget,
};

/// What the tab strip holds besides its tabs.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Strip {
    /// Lead with the logo, with a dot in this colour when there are
    /// problems. `None` leaves the logo out, for a pane or the window's
    /// header holds it.
    pub logo: Option<Option<egui::Color32>>,
    /// Show the graphs' tabs. Patch-only shows the logo alone.
    pub tabs: bool,
    /// Let the strip's empty space move the window.
    pub drag: bool,
}

/// The id under which the tab strip keeps a rename in progress.
const RENAME_ID: &str = "gantz-tab-rename";

/// The id under which the tab strip keeps the main graph it last showed.
const MAIN_ID: &str = "gantz-tab-strip-main";

/// A rename of a graph from its tab.
#[derive(Clone, Default)]
struct Rename {
    /// The graph being renamed, if any.
    head: Option<gantz_ca::Head>,
    /// The text being edited.
    text: String,
    /// Whether to request focus on the next frame.
    request_focus: bool,
}

/// Draw `head`'s graph scene into `ui`. Interacting with the scene focuses
/// the head. `id` keeps the scene's state apart from other scenes.
pub(super) fn head_scene<Access>(
    cx: &mut PaneCtx<'_, '_, Access>,
    ui: &mut egui::Ui,
    head: &gantz_ca::Head,
    id: egui::Id,
    ext_panes: &[widget::ExtPaneEntry],
) where
    Access: HeadAccess,
{
    let Some(ix) = cx.access.heads().iter().position(|h| h == head) else {
        return;
    };
    let immutable = head_immutable(head, cx.gantz.base_immutable, cx.gantz.base_names);
    // egui_graph checks the same delete keys in every visible scene.
    let immutable = immutable
        || (ix != cx.focused_head
            && ui.input(|i| {
                i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)
            }));
    let diagnostics = cx.access.diagnostics(head).to_vec();

    // Global layout params combined with this head's flow.
    let layout_config = cx.state.layout_config;
    // Global grid, snap and align options, applied to every head. The
    // ground under the panes draws the scene and its grid, so the scene
    // draws neither. See `chrome::ground_shapes`.
    let mut scene_config = cx.state.scene_config;
    let grid = scene_config.grid;
    scene_config.grid.show = false;
    let widgets = &mut ui.style_mut().visuals.widgets.noninteractive;
    widgets.bg_fill = egui::Color32::TRANSPARENT;
    widgets.weak_bg_fill = egui::Color32::TRANSPARENT;
    let head_state = cx.state.open_heads.entry(head.clone()).or_default();
    // A scene that comes to show another head places its nodes at once.
    let shown_id = id.with("shown-head");
    if ui.data(|d| d.get_temp::<gantz_ca::Head>(shown_id)).as_ref() != Some(head) {
        head_state.scene.pending_jump = true;
        ui.data_mut(|d| d.insert_temp(shown_id, head.clone()));
    }
    let layout_params = layout_config.to_params(head_state.layout_flow);
    let view_toggles = &mut cx.state.view_toggles;

    // The rect positions the overlays.
    let rect = ui.available_rect_before_wrap();

    // The camera rides out for overlays that map graph-space positions to
    // the scene, such as peer pointers.
    let (graph_response, camera, empty) = match cx.access.with_head_mut(head, |data| {
        let camera = data.view.camera;
        let empty = data.graph.node_count() == 0;
        let res = graph_scene(
            id,
            cx.gantz.env,
            cx.gantz.codec,
            data.graph,
            data.instances,
            head,
            head_state,
            view_toggles,
            ext_panes,
            cx.gantz.edge_styles,
            data.view,
            layout_params,
            scene_config,
            immutable,
            cx.gantz.validates_change_tracking(),
            &diagnostics,
            data.vm,
            ui,
        );
        super::chrome::record_ground(ui.ctx(), id, rect, data.view.camera, grid);
        (res, camera, empty)
    }) {
        Some((res, camera, empty)) => (res, Some(camera), empty),
        None => (None, None, false),
    };

    if let Some(response) = graph_response {
        if response.scene.clicked() || response.any_node_interacted() {
            cx.focused_head = ix;
        }
        // Record a CA-affecting edit so the app can commit just this head.
        if response.changed {
            cx.response.changed_heads.push(head.clone());
        }
        if response.layout_edited {
            cx.response.layout_edited_heads.push(head.clone());
        }
        // `Gantz::show` migrates the node-view paths past this frame's
        // deletions after layout, since the live tree is not reachable here.
        if !response.reindex.is_empty() {
            cx.response
                .node_view_reindexes
                .push((head.clone(), response.reindex));
        }
        cx.response.responses.extend(Some(head), response.responses);
    }

    // An empty graph shows how to start, unless a join is still filling it.
    let awaiting = match (cx.gantz.collab, head) {
        (Some(collab), gantz_ca::Head::Branch(name)) => collab
            .sessions
            .get(name)
            .is_some_and(|d| d.awaiting_snapshot),
        _ => false,
    };
    if empty && !awaiting {
        let hint = empty_hint(ui, rect, cx.state.view_toggles.patch_only);
        if hint.contains_pointer() && ui.input(|i| i.pointer.primary_clicked()) {
            cx.focused_head = ix;
        }
    }

    // While a join is still connecting or has failed, the graph is only a
    // placeholder, so dim the scene and say what is happening. Peers' live
    // pointers paint beneath it.
    if let (Some(collab), gantz_ca::Head::Branch(name)) = (cx.gantz.collab, head) {
        if let Some(display) = collab.sessions.get(name) {
            if cx.state.collab.show_pointers && !display.pointers.is_empty() {
                if let Some(camera) = camera {
                    paint_peer_pointers(rect, camera, &display.pointers, ui);
                    // Cursors move between this peer's frames.
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
            paint_session_overlay(rect, display, ui);
        }
    }
}

/// The tab strip: a pill floating over the top-left of the scene, with a tab
/// per open graph and a button for a new one. The main graph's tab is filled.
/// A nested main graph shows its ancestors before its tab, each a step up.
/// See [`Strip`] for what else it holds.
///
/// The strip ends before `max_right`. Tabs that do not fit scroll, and the
/// main graph's tab scrolls into view when it changes. Returns the strip's
/// rect.
pub(super) fn tab_strip<Access>(
    cx: &mut PaneCtx<'_, '_, Access>,
    ui: &egui::Ui,
    anchor: egui::Pos2,
    max_right: f32,
    main: Option<&gantz_ca::Head>,
    ext_panes: &[widget::ExtPaneEntry],
    strip: Strip,
) -> egui::Rect
where
    Access: HeadAccess,
{
    let rename_id = egui::Id::new(RENAME_ID);
    let mut rename: Rename = ui.data(|d| d.get_temp(rename_id)).unwrap_or_default();
    let main_id = egui::Id::new(MAIN_ID);
    let last_main = ui.data(|d| d.get_temp::<Option<gantz_ca::Head>>(main_id));
    let reveal = last_main.as_ref().map(Option::as_ref) != Some(main);
    let heads: Vec<gantz_ca::Head> = cx.access.heads().to_vec();
    let shape = style::shape(ui.ctx());
    // A strip that leads with the logo sets it where a pane's header would,
    // so the logo stays still as the panes show and hide.
    let pad = 4.0;
    let lead = match strip.logo {
        Some(_) => super::chrome::HEADER_INSET,
        None => pad,
    };
    let frame = egui::Frame::new()
        .fill(style::color(ui, Role::Panel))
        .corner_radius(shape.window_corner())
        .inner_margin(egui::Margin {
            left: lead as i8,
            right: pad as i8,
            top: pad as i8,
            bottom: pad as i8,
        });
    let drag_id = egui::Id::new("gantz-tab-strip-drag");
    let strip_rect = egui::Area::new(egui::Id::new("gantz-tab-strip"))
        .order(egui::Order::Middle)
        .fixed_pos(anchor)
        .show(ui.ctx(), |ui| {
            // The strip's empty space moves the window. It takes the strip's
            // rect from the last pass, so the tabs drawn after it stay on top.
            let last = ui.data(|d| d.get_temp::<egui::Rect>(drag_id));
            if let Some(rect) = last.filter(|_| strip.drag) {
                if let (Some(action), _) = super::decor::drag_area(ui, rect, drag_id) {
                    cx.response.responses.push(None, action);
                }
            }
            let framed = frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    // The strip is as tall as a pane's header, with its row
                    // centred.
                    ui.set_height(super::chrome::HEADER_HEIGHT - 2.0 * pad);
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if let Some(dot) = strip.logo {
                        let view = &mut cx.state.view_toggles;
                        let responses = &mut cx.response.responses;
                        super::decor::logo_button(ui, dot, view, responses, ext_panes);
                    }
                    if !strip.tabs {
                        return;
                    }
                    // The tabs scroll in the room left beside the new graph
                    // button. Wheel or drag them.
                    let spacing = ui.spacing().item_spacing.x;
                    let new_width = widget::kit::pill_width(ui, "+");
                    let room = max_right - pad - new_width - spacing - ui.cursor().min.x;
                    ui.spacing_mut().scroll.fade.strength = 1.0;
                    ui.style_mut().always_scroll_the_only_direction = true;
                    egui::ScrollArea::horizontal()
                        .id_salt("gantz-tab-strip-scroll")
                        .max_width(room.max(0.0))
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if let Some(main) = main {
                                    let crumbs = breadcrumb(main, ui);
                                    cx.response.responses.extend(Some(main), crumbs);
                                }
                                let closable = heads.len() > 1;
                                for (ix, head) in heads.iter().enumerate() {
                                    if rename.head.as_ref() == Some(head) {
                                        rename_tab(cx, ui, head, &mut rename);
                                        continue;
                                    }
                                    let tab =
                                        graph_tab(cx, ui, head, ix, main, closable, &mut rename);
                                    if reveal && main == Some(head) {
                                        tab.scroll_to_me(None);
                                    }
                                }
                            });
                        });
                    let new = widget::kit::pill(ui, false, "+").on_hover_text("new graph");
                    if new.clicked() {
                        cx.response.responses.push(None, crate::NewGraph);
                    }
                });
            });
            ui.data_mut(|d| d.insert_temp(drag_id, framed.response.rect));
            framed.response.rect
        })
        .inner;
    ui.data_mut(|d| {
        d.insert_temp(rename_id, rename);
        d.insert_temp(main_id, main.cloned());
    });
    strip_rect
}

/// One graph's tab. A click shows the graph on the scene, or focuses its
/// pane. A double-click renames it. A right-click offers the rest.
fn graph_tab<Access>(
    cx: &mut PaneCtx<'_, '_, Access>,
    ui: &mut egui::Ui,
    head: &gantz_ca::Head,
    ix: usize,
    main: Option<&gantz_ca::Head>,
    closable: bool,
    rename: &mut Rename,
) -> egui::Response
where
    Access: HeadAccess,
{
    let id = ui.id().with(("tab", ix));
    let in_pane = cx.state.graphs.in_pane(head);
    let title = match (main, head) {
        // A nested main graph's ancestors lead the strip, so its tab names
        // only its own level.
        (Some(m), gantz_ca::Head::Branch(name)) if m == head && name.is_nested() => name
            .segments()
            .last()
            .map(|s| s.as_str().to_string())
            .unwrap_or_else(|| head.to_string()),
        _ => head.to_string(),
    };
    let mut tab = widget::Tab::new(title, id)
        .look(widget::tab::TabLook::Pill)
        .active(main == Some(head))
        .closable(closable)
        .hint("double-click to rename. right-click for more");
    if let (Some(collab), gantz_ca::Head::Branch(name)) = (cx.gantz.collab, head) {
        if let Some(display) = collab.sessions.get(name) {
            let color = style::color(ui, display.conn.role());
            tab = tab.status_dot(color, display.hover_text());
        }
    }
    if cx.gantz.audio_heads.is_some_and(|a| a.contains(head)) {
        let muted = cx.state.open_heads.get(head).is_some_and(|s| s.muted);
        tab = tab.audio(muted);
    }
    let res = tab.show(ui);
    if res.audio.as_ref().is_some_and(|r| r.clicked()) {
        let head_state = cx.state.open_heads.entry(head.clone()).or_default();
        head_state.muted = !head_state.muted;
    }
    if res.close.as_ref().is_some_and(|r| r.clicked()) {
        cx.response
            .responses
            .push(None, crate::CloseHead(head.clone()));
    }
    if res.tab.clicked() {
        cx.focused_head = ix;
        if !in_pane {
            cx.state.graphs.main = Some(head.clone());
        }
    }
    if res.tab.double_clicked() {
        start_rename(head, rename);
    }
    res.tab.context_menu(|ui| {
        if in_pane {
            if ui.button("show on the scene").clicked() {
                cx.state.graphs.panes.retain(|_, h| h != head);
                cx.state.graphs.main = Some(head.clone());
                cx.focused_head = ix;
                ui.close();
            }
        } else if ui.button("open in a pane").clicked() {
            cx.response
                .responses
                .push(None, OpenGraphPane(head.clone()));
            ui.close();
        }
        if ui.button("rename").clicked() {
            start_rename(head, rename);
            ui.close();
        }
        if closable && ui.button("close").clicked() {
            cx.response
                .responses
                .push(None, crate::CloseHead(head.clone()));
            ui.close();
        }
    });
    res.tab
}

/// A tab while its graph is renamed: a name field that commits on Enter or
/// focus loss and cancels on Escape.
fn rename_tab<Access>(
    cx: &mut PaneCtx<'_, '_, Access>,
    ui: &mut egui::Ui,
    head: &gantz_ca::Head,
    rename: &mut Rename,
) where
    Access: HeadAccess,
{
    let registry = cx.gantz.env.registry;
    let res = ui
        .scope(|ui| {
            ui.set_max_width(160.0);
            widget::head_name_edit(head, &mut rename.text, registry, ui)
        })
        .inner;
    if rename.request_focus {
        res.response.request_focus();
        rename.request_focus = false;
    }
    let ended = res.response.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Escape));
    if ended {
        if let Some((original, new_name)) = res.new_branch {
            let branch = crate::BranchHead { original, new_name };
            cx.response.responses.push(None, branch);
        }
        *rename = Rename::default();
    }
}

fn start_rename(head: &gantz_ca::Head, rename: &mut Rename) {
    rename.head = Some(head.clone());
    rename.text = match head {
        gantz_ca::Head::Branch(name) => name.to_string(),
        gantz_ca::Head::Commit(_) => String::new(),
    };
    rename.request_focus = true;
}

/// The ancestors of a nested graph, each a weak label that steps up to it,
/// with a separator after each. A root graph has none.
fn breadcrumb(head: &gantz_ca::Head, ui: &mut egui::Ui) -> Vec<DynResponse> {
    let mut responses = vec![];
    let gantz_ca::Head::Branch(name) = head else {
        return responses;
    };
    if !name.is_nested() {
        return responses;
    }
    let segs: Vec<&str> = name.segments().iter().map(|s| s.as_str()).collect();
    let sep = gantz_ca::name::SEP.to_string();
    for i in 0..segs.len() - 1 {
        let prefix = segs[..=i].join(&sep);
        let resp =
            widget::kit::pill(ui, false, segs[i]).on_hover_text(format!("go up to {prefix}"));
        if resp.clicked() {
            let parent = gantz_ca::Head::Branch(prefix.parse().expect("a valid prefix"));
            responses.push(DynResponse::new(ReplaceHead(parent)));
        }
        ui.weak("/");
    }
    responses
}

/// Paint session peers' live pointers over the scene.
///
/// Positions arrive in graph-space coordinates. The head's camera maps them
/// to screen space, so cursors land on the right nodes regardless of either
/// peer's viewport. Painted on a foreground layer for the same reason as
/// [`paint_session_overlay`]. The scene's sublayer background would hide a
/// plain `ui.painter()` overlay.
fn paint_peer_pointers(
    rect: egui::Rect,
    camera: gantz_edit::Camera,
    pointers: &[crate::collab::PointerDisplay],
    ui: &egui::Ui,
) {
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.id().with("peer_pointers"));
    let mut painter = ui.ctx().layer_painter(layer);
    painter.set_clip_rect(rect);
    for pointer in pointers {
        let screen = rect.center() + (pointer.pos - camera.center) * camera.zoom;
        // Skip cursors far outside the viewport. The clip rect would hide
        // them anyway, and this skips the label layout too.
        if !rect.expand(24.0).contains(screen) {
            continue;
        }
        painter.circle(
            screen,
            4.0,
            pointer.color,
            egui::Stroke::new(1.0f32, style::color(ui, Role::Scrim)),
        );
        painter.text(
            screen + egui::vec2(8.0, 6.0),
            egui::Align2::LEFT_TOP,
            &pointer.label,
            egui::FontId::proportional(11.0),
            pointer.color,
        );
    }
}

/// A quiet hint over an empty graph in `rect`: the outline mark, and the keys
/// that add a node and that show or hide the panes. Each key sits left of the
/// centre line and its meaning right of it.
fn empty_hint(ui: &mut egui::Ui, rect: egui::Rect, patch_only: bool) -> egui::Response {
    // This sublayer covers the scene. A click here never reaches egui_graph.
    let parent = ui.layer_id();
    let layer = egui::LayerId::new(parent.order, ui.id().with("empty_hint"));
    ui.ctx().set_sublayer(parent, layer);
    let builder = egui::UiBuilder::new().layer_id(layer).max_rect(rect);
    ui.scope_builder(builder, |ui| {
        let ctx = ui.ctx().clone();
        let faint = ui.visuals().weak_text_color().gamma_multiply(0.35);
        let mark_height = (rect.height() * 0.18).clamp(48.0, 120.0);
        let mark = crate::logo::mark_outline(mark_height, faint);
        let size = mark.size().unwrap_or(egui::Vec2::splat(mark_height));
        let center = rect.center() - egui::vec2(0.0, mark_height * 0.5);
        mark.paint_at(ui, egui::Rect::from_center_size(center, size));
        let panes = match patch_only {
            true => "show the panes",
            false => "hide the panes",
        };
        let hints = [
            (crate::Action::ToggleNodePalette, "add a node"),
            (crate::Action::TogglePatchOnly, panes),
        ];
        let row = ui.spacing().interact_size.y + 4.0;
        let gap = 6.0;
        let mut y = center.y + size.y / 2.0 + 20.0;
        for (action, text) in hints {
            let Some(keys) = crate::keybind::shortcut_text(&ctx, action) else {
                continue;
            };
            let key_rect =
                egui::Rect::from_x_y_ranges(rect.left()..=rect.center().x - gap, y..=y + row);
            let key_ui = egui::UiBuilder::new()
                .max_rect(key_rect)
                .layout(egui::Layout::right_to_left(egui::Align::Center));
            ui.scope_builder(key_ui, |ui| widget::kit::keycap(ui, &keys, false));
            let text_rect =
                egui::Rect::from_x_y_ranges(rect.center().x + gap..=rect.right(), y..=y + row);
            let text_ui = egui::UiBuilder::new()
                .max_rect(text_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center));
            ui.scope_builder(text_ui, |ui| ui.weak(text));
            y += row;
        }
    })
    .response
}

/// Dim a joining session's still-empty scene with its sync progress, or the
/// error when the join failed. Painted only while the join placeholder is
/// shown, that is while `awaiting_snapshot`. Once the snapshot arrives the
/// graph renders unobscured. A host never shows a placeholder.
fn paint_session_overlay(rect: egui::Rect, display: &crate::collab::SessionDisplay, ui: &egui::Ui) {
    use crate::collab::SessionConn;
    // Only ever cover the empty placeholder scene. Once the graph has loaded a
    // mid-session error surfaces through the tab's status dot, not a full-scene
    // overlay that would obscure a usable graph.
    if !display.awaiting_snapshot {
        return;
    }
    let (heading, detail, color) = if let Some(error) = &display.error {
        (
            "Failed to connect".to_string(),
            Some(error.clone()),
            style::color(ui, SessionConn::Degraded.role()),
        )
    } else {
        // Animated ellipsis while waiting.
        let dots = 1 + (ui.input(|i| i.time) * 2.0) as usize % 3;
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
        let heading = format!("Connecting{}", ".".repeat(dots));
        (
            heading,
            Some(display.sync_status()),
            ui.visuals().strong_text_color(),
        )
    };
    // egui_graph draws the scene in a sublayer with an opaque background,
    // composited directly above this pane's own layer, so a `ui.painter()`
    // overlay would be hidden beneath it. Paint on a foreground layer instead.
    let layer = egui::LayerId::new(egui::Order::Foreground, ui.id().with("session_overlay"));
    let mut painter = ui.ctx().layer_painter(layer);
    painter.set_clip_rect(rect);
    painter.rect_filled(rect, 0.0, style::color(ui, Role::Scrim));
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        heading,
        egui::FontId::proportional(20.0),
        color,
    );
    if let Some(detail) = detail {
        painter.text(
            rect.center() + egui::vec2(0.0, 28.0),
            egui::Align2::CENTER_CENTER,
            detail,
            egui::FontId::proportional(14.0),
            ui.visuals().weak_text_color(),
        );
    }
}
