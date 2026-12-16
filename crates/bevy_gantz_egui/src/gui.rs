//! The GUI pass and the handling of its response.

use crate::{
    AppVersion, AudioHeads, BaseImmutable, BaseNames, BuiltinNodes, CollabUi, DecoratedWindow,
    EdgeStyles, ExtPanes, GraphCache, GuiState, HeadAccess, HostNativePaneWindows, NodeCodecRes,
    OpenHeadViews, PerfGui, PerfVm, RefExtUis, ResponseDispatchers, SettingsTabs, StatusItems,
    TraceCapture, WindowedPanesRequested, base, env, refresh_cache,
};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_egui::EguiContexts;
use bevy_egui::egui;
use bevy_gantz::CompileConfig;
use bevy_gantz::Registry;
use bevy_gantz::head;
use bevy_log as log;
use gantz_egui::widget::{Pane, WindowedPane};

/// The inputs of the `Gantz` widget. Shared by the docked GUI pass in
/// [`update`] and the native pop-out windows, so a pane gets the same
/// inputs either way.
#[derive(SystemParam)]
pub struct GantzInputs<'w, 's> {
    registry: ResMut<'w, Registry>,
    cache: ResMut<'w, GraphCache>,
    codec: Res<'w, NodeCodecRes>,
    perf_gui: ResMut<'w, PerfGui>,
    builtins: Res<'w, BuiltinNodes>,
    base_names: Res<'w, BaseNames>,
    base_immutable: Res<'w, BaseImmutable>,
    compile_config: Res<'w, CompileConfig>,
    change_validation: Res<'w, bevy_gantz::ValidateCommitted>,
    trace_capture: Res<'w, TraceCapture>,
    perf_vms: Query<'w, 's, &'static mut PerfVm>,
    settings_tabs: ResMut<'w, SettingsTabs>,
    ext_panes: ResMut<'w, ExtPanes>,
    ref_ext_uis: Res<'w, RefExtUis>,
    edge_styles: Res<'w, EdgeStyles>,
    audio_heads: Res<'w, AudioHeads>,
    status_items: Res<'w, StatusItems>,
    decorated_window: Option<Res<'w, DecoratedWindow>>,
    app_version: Option<Res<'w, AppVersion>>,
    host_native: Option<Res<'w, HostNativePaneWindows>>,
    export_paths: Option<Res<'w, base::ExportPaths>>,
    base_sources: Res<'w, base::BaseSources>,
    base_name_sources: Res<'w, base::BaseNameSources>,
    collab_ui: Option<Res<'w, CollabUi>>,
    clipboard: Option<ResMut<'w, bevy_egui::EguiClipboard>>,
}

#[derive(SystemParam)]
pub(crate) struct GuiPass<'w, 's> {
    gui_state: ResMut<'w, GuiState>,
    vms: NonSendMut<'w, head::HeadVms>,
    tab_order: Res<'w, head::HeadTabOrder>,
    focused: ResMut<'w, head::FocusedHead>,
    heads_query: Query<'w, 's, OpenHeadViews, With<head::OpenHead>>,
    inputs: GantzInputs<'w, 's>,
    dispatchers: Res<'w, ResponseDispatchers>,
    cmds: Commands<'w, 's>,
}

/// Update the Gantz GUI and process widget responses.
///
/// This system:
/// - Shows the Gantz widget in an egui CentralPanel
/// - Processes GUI responses such as head open, close and replace
/// - Dispatches dynamic response payloads via [`ResponseDispatchers`]
/// - Uses TraceCapture for tracing, and the focused head's PerfVm and PerfGui
///   for performance capture
#[allow(clippy::too_many_arguments)]
pub fn update(
    mut ctxs: EguiContexts,
    gui_state: ResMut<GuiState>,
    vms: NonSendMut<head::HeadVms>,
    tab_order: Res<head::HeadTabOrder>,
    focused: ResMut<head::FocusedHead>,
    heads_query: Query<OpenHeadViews, With<head::OpenHead>>,
    inputs: GantzInputs,
    mut requested: ResMut<WindowedPanesRequested>,
    dispatchers: Res<ResponseDispatchers>,
    cmds: Commands,
) -> Result {
    let ctx = ctxs.ctx_mut()?;
    let gui_start = web_time::Instant::now();
    let mut pass = GuiPass {
        gui_state,
        vms,
        tab_order,
        focused,
        heads_query,
        inputs,
        dispatchers,
        cmds,
    };
    requested.0 = render_windows(&mut pass, [(ctx.clone(), None)]);
    pass.inputs.perf_gui.0.record(gui_start.elapsed());
    Ok(())
}

/// Draw the main window or a batch of native pop-outs. Only the main window
/// reports the panes to open in separate windows.
pub(crate) fn render_windows(
    pass: &mut GuiPass,
    windows: impl IntoIterator<Item = (egui::Context, Option<Pane>)>,
) -> Vec<WindowedPane> {
    let mut access = HeadAccess::new(&pass.tab_order, &mut pass.heads_query, &mut pass.vms);
    let mut focused_ix = (**pass.focused)
        .and_then(|e| pass.tab_order.iter().position(|&x| x == e))
        .unwrap_or(0);
    let mut windowed_panes = Vec::new();
    let mut changed_heads = Vec::new();
    let mut layout_edited_heads = Vec::new();
    let mut payloads = Vec::new();

    for (ctx, mut pane) in windows {
        let mut response = show_panel(ctx, pane.is_some(), |ui| {
            show_gantz(
                &mut pass.inputs,
                pass.tab_order.get(focused_ix).copied(),
                &mut pass.gui_state,
                focused_ix,
                &mut access,
                pane.as_mut(),
                ui,
            )
        });
        if response.focused_head < pass.tab_order.len() {
            focused_ix = response.focused_head;
        }
        if pane.is_none() {
            windowed_panes = response.windowed_panes;
        }
        for head in response.changed_heads {
            if !changed_heads.contains(&head) {
                changed_heads.push(head);
            }
        }
        layout_edited_heads.extend(response.layout_edited_heads);
        payloads.extend(response.responses.drain());
    }
    if let Some(&entity) = pass.tab_order.get(focused_ix)
        && **pass.focused != Some(entity)
    {
        **pass.focused = Some(entity);
    }

    // A commit can change the identity of a detached head. Resolve payloads
    // from every pane with the original mapping.
    let head_to_entity = access.into_head_entities();
    let inputs = &mut pass.inputs;
    let mut committed = false;
    for head in &changed_heads {
        let Some(&entity) = head_to_entity.get(head) else {
            continue;
        };
        let Ok(mut data) = pass.heads_query.get_mut(entity) else {
            continue;
        };
        committed |= bevy_gantz::commit_working_graph(
            &mut inputs.registry,
            &mut pass.cmds,
            entity,
            &mut data.core.head_ref.0,
            &data.core.working_graph.0,
        );
    }
    if committed {
        refresh_cache(&inputs.registry, &mut inputs.cache, &inputs.codec.0);
    }

    for head in &layout_edited_heads {
        if let Some(&entity) = head_to_entity.get(head) {
            pass.cmds.entity(entity).insert(crate::LayoutEdited);
        }
    }
    for (head, payload) in payloads {
        log::debug!("{payload:?}");
        let entity = head.and_then(|h| head_to_entity.get(&h).copied());
        match pass.dispatchers.0.get(&payload.type_id()) {
            Some(dispatch) => dispatch(entity, payload, &mut pass.cmds),
            None => log::warn!("unhandled response payload: {}", payload.type_name()),
        }
    }
    windowed_panes
}

/// Build the `Gantz` widget from `inputs` and show it. With a `pane`, show
/// only that popped-out pane, as a native window does. `focused` is the
/// focused head's entity, whose VM perf capture the widget shows.
fn show_gantz(
    inputs: &mut GantzInputs,
    focused: Option<Entity>,
    state: &mut gantz_egui::widget::GantzState,
    focused_ix: usize,
    access: &mut HeadAccess,
    pane: Option<&mut Pane>,
    ui: &mut egui::Ui,
) -> gantz_egui::widget::gantz::GantzResponse {
    let GantzInputs {
        registry,
        cache,
        codec,
        perf_gui,
        builtins,
        base_names,
        base_immutable,
        compile_config,
        change_validation,
        trace_capture,
        perf_vms,
        settings_tabs,
        ext_panes,
        ref_ext_uis,
        edge_styles,
        audio_heads,
        status_items,
        decorated_window,
        app_version,
        host_native,
        export_paths,
        base_sources,
        base_name_sources,
        collab_ui,
        clipboard,
    } = inputs;
    let node_reg = env(registry, cache, builtins, codec);
    let level = bevy_log::tracing_subscriber::filter::LevelFilter::current();
    let mut perf_vm = focused.and_then(|e| perf_vms.get_mut(e).ok());

    // A native host owns the pop-out windows when `HostNativePaneWindows` is
    // present. Otherwise the widget draws them itself as `egui::Window`s.
    let pane_window_mode = match host_native {
        Some(_) => gantz_egui::widget::PaneWindowMode::HostNative,
        None => gantz_egui::widget::PaneWindowMode::EguiWindow,
    };

    // The base source names, for the graph config pane's source dropdown.
    let source_names: Vec<&str> = base_sources.0.iter().map(|s| s.name).collect();

    // Clipboard reader for widget paste affordances. The `RefCell` is needed
    // because the widget takes a shared `Fn` while `EguiClipboard::get_text`
    // needs `&mut`.
    let clipboard = clipboard.as_mut().map(std::cell::RefCell::new);
    let read_clipboard = || {
        clipboard
            .as_ref()
            .and_then(|c| c.borrow_mut().get_text())
            .filter(|t| !t.is_empty())
    };

    let mut tabs: Vec<&mut dyn gantz_egui::widget::SettingsTab> = settings_tabs
        .0
        .iter_mut()
        .map(|t| &mut **t as &mut dyn gantz_egui::widget::SettingsTab)
        .collect();
    let mut panes: Vec<&mut dyn gantz_egui::widget::ExtPane> = ext_panes
        .0
        .iter_mut()
        .map(|p| &mut **p as &mut dyn gantz_egui::widget::ExtPane)
        .collect();
    let exts: Vec<&dyn gantz_egui::node::RefExtUi> = ref_ext_uis
        .0
        .iter()
        .map(|e| &**e as &dyn gantz_egui::node::RefExtUi)
        .collect();
    let stylers: Vec<&dyn gantz_egui::widget::EdgeStyle> = edge_styles
        .0
        .iter()
        .map(|s| &**s as &dyn gantz_egui::widget::EdgeStyle)
        .collect();
    let mut widget = gantz_egui::widget::Gantz::new(&node_reg, &base_names.0)
        .base_immutable(base_immutable.0)
        .compile_config(compile_config.0)
        .validate_change_tracking(change_validation.0)
        .trace_capture(trace_capture.0.clone(), level)
        .perf_captures(perf_vm.as_deref_mut().map(|p| &mut p.0), &mut perf_gui.0)
        .pane_window_mode(pane_window_mode)
        .settings_tabs(&mut tabs)
        .ext_panes(&mut panes)
        .ref_ext_uis(&exts)
        .edge_styles(&stylers)
        .audio_heads(&audio_heads.0)
        .status_items(&status_items.0)
        .clipboard(&read_clipboard);
    // Base-source authoring context. Present only where the per-source
    // write-back runs, since `update-base` inserts ExportPaths. The main app
    // never shows a non-durable source dropdown.
    if let Some(window) = decorated_window {
        widget = widget.native_window(window.0);
    }
    if let Some(version) = &app_version {
        widget = widget.version(&version.0);
    }
    if let Some(paths) = export_paths {
        widget = widget.base_sources(gantz_egui::widget::BaseSourcesCtx {
            sources: &source_names,
            name_sources: &base_name_sources.0,
            default_source: paths.default_source,
        });
    }
    if let Some(collab_ui) = collab_ui {
        widget = widget.collab(&collab_ui.0);
    }

    match pane {
        None => widget.show(state, focused_ix, access, ui),
        Some(pane) => widget.render_windowed_pane(state, focused_ix, access, pane, ui),
    }
}

fn show_panel<R>(ctx: egui::Context, popout: bool, draw: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let panel = egui::CentralPanel::default();
    let (id, panel) = if popout {
        ("gantz-windowed-pane-panel", panel)
    } else {
        ("central_panel", panel.frame(egui::Frame::default()))
    };
    let panel_id = egui::Id::new((ctx.viewport_id(), id));
    let rect = ctx.content_rect();
    let mut panel_ui = egui::Ui::new(
        ctx,
        panel_id,
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(rect),
    );
    panel_ui.set_clip_rect(rect);
    panel.show_inside(&mut panel_ui, draw).inner
}
