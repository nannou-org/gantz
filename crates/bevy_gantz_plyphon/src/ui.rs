//! DSP settings and per-frame GUI providers.

use crate::audio::{DspEngine, MeterState};
use crate::{DspConfig, DspHead, DspSettingsChanged, DspStatus};
use bevy_app::{App, PreUpdate};
use bevy_ecs::prelude::*;
use bevy_gantz::Registry;
use bevy_gantz::head::{HeadRef, OpenHead};
use bevy_gantz_egui::GraphCache;
use bevy_gantz_egui::{
    AudioHeads, EdgeStyles, ExtPanes, GuiState, RefExtUis, RegisterResponseExt, SettingsTabs,
    StatusItems,
};
use gantz_ca as ca;
use gantz_plyphon::{
    Config, DspEdgeStyle, DspPane, DspPaneHead, DspRefExtUi, DspSettingsTab, RootPortInfo,
    root_port_info,
};
use std::collections::HashMap;

#[cfg(test)]
mod tests;

pub(super) fn register(app: &mut App) {
    // The Settings > DSP tab. The tab's emitted `Config` payloads dispatch
    // into a buffered message. `sync_dsp_settings` applies it and
    // re-snapshots it into the tab. `provide_dsp_ref_ext` provides the
    // `NamedRef` inspector's DSP `inline` toggle per frame. The
    // `init_resource` calls are idempotent, so the providers stay valid
    // with or without `GantzEguiPlugin`.
    app.init_resource::<SettingsTabs>()
        .init_resource::<ExtPanes>()
        .init_resource::<RefExtUis>()
        .init_resource::<EdgeStyles>()
        .init_resource::<AudioHeads>()
        .init_resource::<StatusItems>()
        .init_resource::<GuiState>()
        .add_message::<DspSettingsChanged>()
        .register_response_with::<Config>(dispatch_dsp_settings)
        .add_systems(
            PreUpdate,
            (
                sync_dsp_settings,
                provide_dsp_pane,
                provide_dsp_ref_ext,
                provide_dsp_edge_style,
                provide_dsp_audio_heads,
                provide_dsp_status_item,
            ),
        );
}

/// Dispatch a [`Config`] payload emitted by the DSP settings tab as a
/// buffered [`DspSettingsChanged`] message. Registered via
/// [`RegisterResponseExt::register_response_with`].
fn dispatch_dsp_settings(
    _entity: Option<Entity>,
    payload: gantz_egui::DynResponse,
    cmds: &mut Commands,
) {
    if let Ok(config) = payload.downcast::<Config>() {
        cmds.write_message(DspSettingsChanged(config));
    }
}

/// Apply any pending settings change, then provide this frame's DSP settings
/// tab. A fresh snapshot of the applied [`Config`] and [`gantz_plyphon::Status`]. See
/// [`SettingsTabs`] for the schedule contract.
fn sync_dsp_settings(
    mut msgs: MessageReader<DspSettingsChanged>,
    mut config: ResMut<DspConfig>,
    status: Res<DspStatus>,
    tab_order: Res<bevy_gantz::head::HeadTabOrder>,
    heads: Query<(&HeadRef, Option<&DspHead>), With<OpenHead>>,
    mut tabs: ResMut<SettingsTabs>,
) {
    if let Some(msg) = msgs.read().last() {
        config.0 = msg.0.clone();
    }
    let heads = tab_order
        .iter()
        .filter_map(|&e| heads.get(e).ok())
        .map(|(head_ref, dsp)| {
            let status = dsp.map(|d| d.status.clone()).unwrap_or_default();
            (head_ref.0.to_string(), status)
        })
        .collect();
    tabs.0.push(Box::new(DspSettingsTab {
        config: config.0.clone(),
        status: status.0.clone(),
        heads,
    }));
}

/// Provide this frame's DSP pane. Each open head's [`DspHead`] snapshot plus
/// the engine's presence. See [`ExtPanes`] for the schedule contract. Heads
/// without a [`DspHead`] read as [`gantz_plyphon::DeriveStatus::Pending`].
fn provide_dsp_pane(
    status: Res<DspStatus>,
    heads: Query<(&HeadRef, Option<&DspHead>), With<OpenHead>>,
    mut panes: ResMut<ExtPanes>,
) {
    let heads = heads
        .iter()
        .map(|(head_ref, dsp)| {
            let dsp = dsp.cloned().unwrap_or_default();
            let head = DspPaneHead {
                status: dsp.status,
                view: dsp.view,
            };
            (head_ref.0.clone(), head)
        })
        .collect();
    panes.0.push(Box::new(DspPane {
        present: status.0.present,
        heads,
    }));
}

/// Provide this frame's heads with an `~out`. See [`AudioHeads`].
fn provide_dsp_audio_heads(
    heads: Query<(&HeadRef, Option<&DspHead>), With<OpenHead>>,
    mut audio_heads: ResMut<AudioHeads>,
) {
    audio_heads.0.extend(
        heads
            .iter()
            .filter(|(_, dsp)| dsp.is_some_and(|d| d.outputs > 0))
            .map(|(head_ref, _)| head_ref.0.clone()),
    );
}

/// Provide this frame's status line item: the output's sample rate, the
/// engine's load and a meter of each output channel's peak. A click on its
/// icon mutes the focused graph. See [`StatusItems`].
fn provide_dsp_status_item(
    dsp: Option<NonSend<DspEngine>>,
    mut items: ResMut<StatusItems>,
    mut meter_state: Local<MeterState>,
) {
    let Some(dsp) = dsp else {
        return;
    };
    let levels = dsp.meter(&mut meter_state);
    let rate = format_rate(dsp.sample_rate);
    let load = dsp.load();
    let (text, short) = match cfg!(target_arch = "wasm32") {
        true => (String::new(), None),
        false => {
            let percent = (load * 100.0).round();
            (format!("dsp {percent}%"), Some(format!("{percent}%")))
        }
    };
    items.0.push(gantz_egui::widget::StatusItem {
        icon: Some(gantz_egui::widget::StatusIcon::Speaker),
        lead: Some(rate),
        text,
        short,
        hover: Some(format!(
            "{}. the bars show each output channel's peak, red when it clips. dsp is \
             the share of each audio buffer's time spent filling it. click to open \
             the dsp settings.",
            dsp.device
        )),
        action: Some(gantz_egui::widget::StatusAction::OpenSettings(
            gantz_plyphon::egui::settings::TITLE.to_string(),
        )),
        icon_action: Some(gantz_egui::widget::StatusAction::ToggleMute),
        meter: levels,
    });
}

/// A sample rate in kilohertz, such as `48 khz` or `44.1 khz`.
fn format_rate(hz: f64) -> String {
    let khz = hz / 1_000.0;
    match khz.fract() == 0.0 {
        true => format!("{khz:.0} khz"),
        false => format!("{khz:.1} khz"),
    }
}

/// Provide this frame's DSP `NamedRef` inspector extension. The `inline`
/// toggle for references to DSP graphs. See [`RefExtUis`] for the schedule
/// contract.
///
/// The DSP-graph set is a pure walk over the stored registry data, see
/// [`gantz_plyphon::dsp_graphs`]. It is recomputed only when the registry
/// changes and handed to the UI.
fn provide_dsp_ref_ext(
    registry: Res<Registry>,
    mut dsp_graphs: Local<Option<std::sync::Arc<std::collections::HashSet<ca::ContentAddr>>>>,
    mut ref_ext_uis: ResMut<RefExtUis>,
) {
    if registry.is_changed() || dsp_graphs.is_none() {
        *dsp_graphs = Some(std::sync::Arc::new(gantz_plyphon::dsp_graphs(&registry)));
    }
    let dsp_graphs = dsp_graphs.clone().expect("just initialised");
    ref_ext_uis.0.push(Box::new(DspRefExtUi { dsp_graphs }));
}

/// Provide this frame's DSP edge styler. Each open head's root-level port
/// classification, driving signal-edge rendering in the graph scene. See
/// [`EdgeStyles`] for the schedule contract.
///
/// Classification requires the concrete node type, see [`root_port_info`],
/// so it is computed here and handed to the UI. It is recomputed per head only
/// when the registry, the head's working graph or its [`DspHead`] change.
fn provide_dsp_edge_style(
    registry: Res<Registry>,
    reified: Res<GraphCache>,
    heads: Query<(&HeadRef, Option<Ref<DspHead>>), With<OpenHead>>,
    mut cache: Local<HashMap<ca::Head, std::sync::Arc<RootPortInfo>>>,
    mut edge_styles: ResMut<EdgeStyles>,
) {
    let mut styled: HashMap<ca::Head, std::sync::Arc<RootPortInfo>> = HashMap::new();
    for (head_ref, dsp) in heads.iter() {
        let head = head_ref.0.clone();
        // The head's committed graph, read from the reified cache. It equals
        // the working graph, see `bevy_gantz::head::WorkingGraph`. An edit
        // commits, so `registry.is_changed()` covers working-graph changes.
        let Some(graph) = registry
            .head_commit(&head)
            .and_then(|c| reified.get(&c.graph))
        else {
            continue;
        };
        let stale = registry.is_changed()
            || reified.is_changed()
            || dsp.as_ref().is_some_and(|d| d.is_changed())
            || !cache.contains_key(&head);
        if stale {
            let shapes = dsp.as_ref().map(|d| d.shapes.clone()).unwrap_or_default();
            let info = root_port_info(graph, &reified.0, &shapes);
            cache.insert(head.clone(), std::sync::Arc::new(info));
        }
        styled.insert(head.clone(), cache[&head].clone());
    }
    // Forget closed heads.
    cache.retain(|head, _| styled.contains_key(head));
    edge_styles.0.push(Box::new(DspEdgeStyle { heads: styled }));
}
