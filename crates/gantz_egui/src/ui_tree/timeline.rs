//! The renderer of the `timeline` element.
//!
//! Each panel of [`gantz_ui::figure`] draws as one track of an
//! [`egui_timeline`] timeline, under a ruler in cycles. The tracks share one
//! time axis with the ruler and the grid, and the `x` of a figure is its
//! place on that axis. A compact timeline draws the tracks alone, as thin
//! rows.
//!
//! The tracks come in groups, each with a playhead of its own. A timeline of
//! one group draws its playhead over the ruler and every track. A timeline of
//! several groups draws a row with the name of each group above its tracks,
//! and each playhead over the tracks of its group.

use super::TreeState;
use super::canvas::panel_body;
use super::plot::{PlotFrame, stacked};
use crate::node;
use egui_timeline as tl;
use gantz_ui::At;
use gantz_ui::figure::{Figure, Panel};
use std::sync::Arc;
use steel::SteelVal;

/// How a timeline draws.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Params {
    /// The beats that the grid divides each cycle into.
    pub beats: u32,
    /// Whether the tracks draw alone, as thin rows.
    pub compact: bool,
    /// Whether the view keeps the first playhead visible.
    pub follow: bool,
}

/// One group of the tracks of a timeline.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Group<'a> {
    /// The name of the group, for its row in a timeline of several groups.
    pub name: &'a str,
    /// The panels of the tracks.
    pub panels: &'a [Panel],
    /// The playhead of the group, in cycles.
    pub playhead: Option<f64>,
}

/// The outcome of one frame of a timeline.
pub(crate) struct Shown {
    pub response: egui::Response,
    /// The visible cycles after a pan, a zoom or a turn of the page of this
    /// frame.
    pub view: Option<[f64; 2]>,
    /// The cycle that each group seeks to, by the index of the group.
    pub seeks: Vec<(usize, f64)>,
    /// Whether the view follows the playhead, when this frame changed it.
    pub follow: Option<bool>,
}

/// The map that the element and the bound node share. See
/// [`gantz_ui::Timeline`].
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Sync {
    /// The visible cycles.
    pub cycles: Option<[f64; 2]>,
    /// The cycles of the figures in the state.
    pub queried: Option<[f64; 2]>,
    /// Whether an ask of the element waits for the node.
    pub asked: bool,
    /// Whether the figures may be out of date.
    pub stale: bool,
    /// Whether the node wants one pull evaluation.
    pub pull: bool,
    /// The path of the node whose state is the playhead.
    pub playhead: Option<Vec<usize>>,
    /// Whether the view keeps the playhead visible.
    pub follow: bool,
    /// The revision of the figures in the state. The node changes it
    /// whenever it stores new figures.
    pub rev: Option<i64>,
}

/// What the element does to keep the figures current.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Ask {
    /// Ask the node for the figures of these cycles.
    Want([f64; 2]),
    /// Queue a pull evaluation at the node, as nothing served the last ask.
    Pull,
}

/// When an element last asked, in egui temp memory.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Asked {
    /// The time of the ask, in seconds.
    at: f64,
    /// Whether a pull evaluation followed the ask.
    pulled: bool,
}

/// One `timeline` element and the node that it binds, as one group of a
/// timeline.
pub struct Source<'a> {
    /// The path that the bind of the element resolves to.
    pub path: Vec<node::Id>,
    /// The element.
    pub elem: &'a gantz_ui::Timeline,
    /// The name of the group.
    pub name: String,
}

/// The outcome of one frame of the timeline of some sources.
pub struct SourcesShown {
    pub response: egui::Response,
    /// The paths of the nodes to queue a pull evaluation at.
    pub pulls: Vec<Vec<node::Id>>,
}

/// What a timeline reads of one source.
struct Read {
    /// The state of the bound node.
    state: Option<SteelVal>,
    /// The tracks of the source.
    figs: Arc<gantz_ui::Figures>,
    /// The view map of the source.
    sync: Sync,
    /// The state of the playhead node of the source.
    playhead: Option<SteelVal>,
}

/// The figures of a source as a timeline last decoded them, in egui temp
/// memory.
#[derive(Clone)]
struct Decoded {
    /// The revision of the figures. See [`Sync::rev`].
    rev: i64,
    /// The frame that last drew the figures.
    frame: u64,
    figs: Arc<gantz_ui::Figures>,
}

/// The seconds between the asks of an element whose figures cover the
/// visible cycles.
const ASK_PERIOD: f64 = 0.1;
/// The seconds that an ask waits for an evaluation of the node before the
/// element queues a pull evaluation. A graph that a tick drives serves the
/// ask within a tick, and needs no pull.
const PULL_AFTER: f64 = 0.05;
/// How far the queried cycles can be from the cycles that the element would
/// ask for before the figures count as off centre, as a fraction of the
/// length of the visible cycles.
const OFF_CENTRE: f64 = 0.25;

/// The ticks of the time axis in one beat. A cycle is this many ticks for
/// each of its beats, so that any number of beats divides it exactly.
const BEAT_TICKS: i64 = 1920;
/// The width of the column of track names, in points.
const HEADER_W: f32 = 96.0;
/// The height of a track, in points.
const TRACK_H: f32 = 56.0;
/// The height of the row of the name of a group, in points.
const GROUP_H: f32 = 22.0;
/// The inset of a track name from the edges of its header, in points.
const HEADER_INSET: f32 = 6.0;
/// The size of the handle at the top of a playhead, in points.
const HANDLE: egui::Vec2 = egui::vec2(9.0, 11.0);
/// The width of the playhead line of a compact timeline, in points.
const COMPACT_PLAYHEAD_W: f32 = 1.5;
/// The name of a track whose panel has no title.
const UNTITLED: &str = "value";
/// The key of the cycle of a playhead whose state is a map.
const CYCLE: &str = "cycle";
/// The fewest cycles that a view spans.
const MIN_SPAN: f64 = 1.0 / 1024.0;
/// The plot area of a track. The timeline draws the grid.
const TRACK_FRAME: PlotFrame = PlotFrame {
    grid: false,
    axes: false,
    interactive: false,
};

impl Sync {
    /// The view map `view` of the bound state.
    pub(crate) fn read(view: &SteelVal) -> Self {
        let at = |key: &str| super::state_at(view, &[key.to_string()]);
        let cycles = |key: &str| at(key).as_ref().and_then(super::cycles_of);
        let flag = |key: &str| matches!(at(key), Some(SteelVal::BoolV(true)));
        Sync {
            cycles: cycles("cycles"),
            queried: cycles("queried"),
            asked: cycles("want").is_some(),
            stale: flag("stale"),
            pull: flag("pull"),
            playhead: at("playhead").as_ref().and_then(node_path),
            follow: flag("follow"),
            rev: match at("rev") {
                Some(SteelVal::IntV(rev)) => i64::try_from(rev).ok(),
                _ => None,
            },
        }
    }
}

impl Read {
    /// What the timeline with the id `id` reads of `source`.
    fn new(source: &Source<'_>, id: egui::Id, ctx: &dyn TreeState, ui: &egui::Ui) -> Self {
        let state = ctx.value_at(&source.path).ok().flatten();
        let keyed = |keys: &Option<At>| match (keys, &state) {
            (Some(at), Some(state)) => super::state_at(state, &at.0),
            _ => None,
        };
        let tracks = match &source.elem.at {
            Some(_) => keyed(&source.elem.at),
            None => state.clone(),
        };
        let sync = keyed(&source.elem.view)
            .map(|view| Sync::read(&view))
            .unwrap_or_default();
        let figs = match tracks {
            Some(val) => figures(&val, sync.rev, id, ui),
            None => Arc::default(),
        };
        let playhead = sync
            .playhead
            .as_ref()
            .and_then(|path| ctx.value_at(path).ok().flatten());
        Read {
            state,
            figs,
            sync,
            playhead,
        }
    }
}

/// The node path that `val` lists, if it is a list of node ids.
fn node_path(val: &SteelVal) -> Option<Vec<usize>> {
    let (_, ids) = super::seq_elems(val)?;
    let id = |id: &SteelVal| match id {
        SteelVal::IntV(i) => usize::try_from(*i).ok(),
        _ => None,
    };
    ids.iter().map(id).collect()
}

/// The cycle of the playhead whose state is `state`: the number itself, or
/// the `cycle` entry of a map.
pub(crate) fn playhead_cycle(state: &SteelVal) -> Option<f64> {
    let cycle = match state {
        SteelVal::HashMapV(_) => super::state_at(state, &[CYCLE.to_string()])?,
        number => number.clone(),
    };
    gantz_core::datum::of_steel(&cycle).ok()?.as_f64()
}

/// The playhead state `state` moved to the cycle `cycle`. A map keeps its
/// other entries.
pub(crate) fn with_playhead_cycle(state: &SteelVal, cycle: f64) -> SteelVal {
    let cycle = SteelVal::NumV(cycle);
    match state {
        SteelVal::HashMapV(_) => super::with_state_at(Some(state), &[CYCLE.to_string()], cycle),
        _ => cycle,
    }
}

/// The figures that the state value `val` lists, for the element with the
/// id `id`.
///
/// The decode of the figures is most of the cost of a frame of a timeline.
/// With `rev`, the revision of the figures in the view map, the figures are
/// decoded again only when the revision is not that of the last frame. An
/// element that the last frame did not draw decodes them again, as it has
/// not seen the revisions since.
fn figures(
    val: &SteelVal,
    rev: Option<i64>,
    id: egui::Id,
    ui: &egui::Ui,
) -> Arc<gantz_ui::Figures> {
    let id = id.with("figures");
    let frame = ui.ctx().cumulative_frame_nr();
    let cached: Option<Decoded> = ui.data(|d| d.get_temp(id));
    let current = cached.filter(|cached| Some(cached.rev) == rev && cached.frame + 1 >= frame);
    let figs = match current {
        Some(cached) => cached.figs,
        None => Arc::new(gantz_ui::decode_figures(&gantz_ui::codec::steel::lower(
            val,
        ))),
    };
    if let Some(rev) = rev {
        let decoded = Decoded {
            rev,
            frame,
            figs: figs.clone(),
        };
        ui.data_mut(|d| d.insert_temp(id, decoded));
    }
    figs
}

/// Show the tracks of `sources` as one timeline, with one group per source.
/// The timeline takes its look and its visible cycles from the first source,
/// and only the first source follows its playhead.
///
/// A pan or a zoom writes the visible cycles to the view map of every
/// source, and the timeline asks each bound node for figures there. A seek
/// writes the state of the playhead node of its group. See
/// [`gantz_ui::Timeline`].
pub fn show_sources(
    sources: &[Source<'_>],
    id: egui::Id,
    size: egui::Vec2,
    ctx: &mut dyn TreeState,
    ui: &mut egui::Ui,
) -> SourcesShown {
    // Revisions are local to a node. Removing a group can shift the other
    // groups up, and a graph removal can also reuse a node index.
    let source_id = |source: &Source<'_>| id.with((sources.len(), &source.path));
    let reads: Vec<Read> = sources
        .iter()
        .map(|source| Read::new(source, source_id(source), ctx, ui))
        .collect();
    let (Some(first), Some(lead)) = (sources.first(), reads.first()) else {
        let (_, response) = ui.allocate_exact_size(size, egui::Sense::hover());
        return SourcesShown {
            response,
            pulls: vec![],
        };
    };
    let fitted = || lead.figs.panels.first().and_then(|panel| panel.x);
    let view = lead.sync.cycles.or_else(fitted).unwrap_or([0.0, 1.0]);
    let params = Params {
        beats: first.elem.beats.unwrap_or(4),
        compact: first.elem.compact,
        follow: lead.sync.follow,
    };
    let groups: Vec<Group<'_>> = sources
        .iter()
        .zip(&reads)
        .map(|(source, read)| Group {
            name: &source.name,
            panels: &read.figs.panels,
            playhead: read.playhead.as_ref().and_then(playhead_cycle),
        })
        .collect();
    let shown = timeline_body(&groups, view, params, id, size, ui);

    // The graph strip and the pane can both see the same pending request.
    let state_id = ctx.state_id().unwrap_or(id);
    let mut set = |path: &[node::Id], val: SteelVal| {
        if let Err(e) = ctx.set_value_at(path, val) {
            log::warn!("failed to write the state of a timeline at {path:?}: {e}");
        }
    };
    for &(g, cycle) in &shown.seeks {
        if let (Some(path), Some(state)) = (&reads[g].sync.playhead, &reads[g].playhead) {
            set(path, with_playhead_cycle(state, cycle));
        }
    }
    let cycles = shown.view.unwrap_or(view);
    let span = |[start, end]: [f64; 2]| {
        SteelVal::ListV(vec![SteelVal::NumV(start), SteelVal::NumV(end)].into())
    };
    let mut pulls = vec![];
    for (g, (source, read)) in sources.iter().zip(&reads).enumerate() {
        let Some(At(keys)) = &source.elem.view else {
            continue;
        };
        let request = state_id.with((&source.path, keys));
        let ask = ask(&read.sync, cycles, request, ui);
        let want = match ask {
            Some(Ask::Want(want)) => Some(want),
            _ => None,
        };
        // Every source shows the cycles of the first, and only the first
        // follows its playhead. A source that followed a playhead of its own
        // would turn its page away from those cycles on every frame.
        let apart = g > 0 && read.sync.cycles != Some(cycles);
        let moved = shown.view.or(apart.then_some(cycles));
        let follow = match g {
            0 => shown.follow,
            _ => read.sync.follow.then_some(false),
        };
        let pull = read.sync.pull && source.elem.pull;
        // The view map with each of its entries that changed, within the
        // rest of the state.
        let entries = [
            ("cycles", moved.map(span)),
            ("want", want.map(span)),
            ("follow", follow.map(SteelVal::BoolV)),
            ("pull", read.sync.pull.then_some(SteelVal::BoolV(false))),
            // The pull evaluation writes the path again when the node still
            // has a playhead.
            ("playhead", pull.then_some(SteelVal::BoolV(false))),
        ];
        let next = entries.into_iter().fold(None, |next, (name, val)| {
            let Some(val) = val else {
                return next;
            };
            let at: Vec<String> = keys.iter().cloned().chain([name.to_string()]).collect();
            let state = next.as_ref().or(read.state.as_ref());
            Some(super::with_state_at(state, &at, val))
        });
        if let Some(next) = next {
            set(&source.path, next);
        }
        if (ask == Some(Ask::Pull) || pull) && source.elem.pull {
            pulls.push(source.path.clone());
        }
    }
    SourcesShown {
        response: shown.response,
        pulls,
    }
}

/// What the element with the id `id` does this frame to keep its figures
/// current, while it shows `cycles`. See [`gantz_ui::Timeline`].
pub(crate) fn ask(sync: &Sync, cycles: [f64; 2], id: egui::Id, ui: &egui::Ui) -> Option<Ask> {
    let id = id.with("asked");
    let now = ui.input(|i| i.time);
    let asked: Asked = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let (ask, next) = next_ask(sync, cycles, now, asked);
    if next != asked {
        ui.data_mut(|d| d.insert_temp(id, next));
    }
    // The element acts on a later frame: once the pull is due, or once the
    // next ask is.
    if (sync.asked && !next.pulled) || sync.stale {
        let wait = if sync.asked { PULL_AFTER } else { ASK_PERIOD };
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(wait));
    }
    ask
}

/// The ask of a frame at the time `now`, and the record of the last ask
/// after it. See [`ask`].
fn next_ask(sync: &Sync, cycles: [f64; 2], now: f64, asked: Asked) -> (Option<Ask>, Asked) {
    let since = now - asked.at;
    if sync.asked {
        let pull = !asked.pulled && since >= PULL_AFTER;
        let pulled = asked.pulled || pull;
        return (pull.then_some(Ask::Pull), Asked { pulled, ..asked });
    }
    let len = cycles[1] - cycles[0];
    let want = [(cycles[0] - len).max(0.0), cycles[1] + len];
    let slack = len * 1e-9;
    let covers = |q: [f64; 2]| q[0] <= cycles[0] + slack && cycles[1] <= q[1] + slack;
    let centred = |q: [f64; 2]| {
        let off = len * OFF_CENTRE;
        (q[0] - want[0]).abs() <= off && (q[1] - want[1]).abs() <= off
    };
    let due = !(0.0..ASK_PERIOD).contains(&since);
    let ask = match sync.queried {
        Some(q) if covers(q) => (sync.stale || !centred(q)) && due,
        _ => true,
    };
    match ask {
        true => {
            let asked = Asked {
                at: now,
                pulled: false,
            };
            (Some(Ask::Want(want)), asked)
        }
        false => (None, asked),
    }
}

/// Draw the tracks of `groups` as a timeline that shows the cycles of
/// `view`, filling `size`.
pub(crate) fn timeline_body(
    groups: &[Group<'_>],
    view: [f64; 2],
    params: Params,
    id: egui::Id,
    size: egui::Vec2,
    ui: &mut egui::Ui,
) -> Shown {
    let start = view[0].max(0.0);
    let view = [start, view[1].max(start + MIN_SPAN)];
    let lead = groups.iter().find_map(|group| group.playhead);
    let paged = match (params.follow, lead) {
        (true, Some(playhead)) => page(view, playhead),
        _ => None,
    };
    let view = paged.unwrap_or(view);
    let mut shown = match params.compact {
        true => compact(groups, view, id, size, ui),
        false => full(groups, view, params, id, size, ui),
    };
    shown.view = shown.view.or(paged);
    shown
}

/// The page of `view` that shows the cycle `at`, when `view` does not show
/// it: `view` moved by a whole number of its lengths.
fn page(view: [f64; 2], at: f64) -> Option<[f64; 2]> {
    if (view[0]..view[1]).contains(&at) {
        return None;
    }
    let len = view[1] - view[0];
    let start = (view[0] + ((at - view[0]) / len).floor() * len).max(0.0);
    Some([start, start + len])
}

/// The tracks alone, each a thin row, with no ruler and no names. Each
/// playhead is a line over all the rows.
fn compact(
    groups: &[Group<'_>],
    view: [f64; 2],
    id: egui::Id,
    size: egui::Vec2,
    ui: &mut egui::Ui,
) -> Shown {
    let panels: Vec<&Panel> = groups.iter().flat_map(|group| group.panels).collect();
    let empty = Panel::default();
    let response = stacked(panels.len(), size, ui, |i, sub_size, ui| {
        let panel = panels.get(i).copied().unwrap_or(&empty);
        panel_body(TRACK_FRAME, panel, Some(view), id.with(i), sub_size, ui)
    });
    let rect = response.rect;
    for (g, group) in groups.iter().enumerate() {
        let shown = group.playhead.filter(|p| (view[0]..=view[1]).contains(p));
        if let Some(playhead) = shown {
            let along = ((playhead - view[0]) / (view[1] - view[0])) as f32;
            let x = rect.left() + along * rect.width();
            let stroke = egui::Stroke::new(COMPACT_PLAYHEAD_W, playhead_color(g, ui));
            ui.painter().vline(x, rect.y_range(), stroke);
        }
    }
    Shown {
        response,
        view: None,
        seeks: vec![],
        follow: None,
    }
}

/// The timeline with its ruler, its grid and a named row per track.
fn full(
    groups: &[Group<'_>],
    view: [f64; 2],
    params: Params,
    id: egui::Id,
    size: egui::Vec2,
    ui: &mut egui::Ui,
) -> Shown {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(id));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));

    let style = style(ui);
    let beats = params.beats.max(1);
    let cycle_ticks = (BEAT_TICKS * i64::from(beats)) as f64;
    let width = f64::from((rect.width() - HEADER_W).max(1.0));
    let start = (view[0] * cycle_ticks).round() as i64;
    let mut axis = tl::TimeAxis::new(start, (view[1] - view[0]) * cycle_ticks / width);
    let shown = (axis.start(), axis.ticks_per_point());
    let grid = tl::GridSpec::new(tl::Meter::new(BEAT_TICKS, i64::from(beats)));
    let faint = ui.visuals().faint_bg_color;
    let lead = groups.iter().find_map(|group| group.playhead);
    let titled = groups.len() > 1;
    let mut follow = None;
    let mut ruler_seek = None;
    let mut rows = Vec::with_capacity(groups.len());

    let set_playhead = tl::Timeline::new()
        .header(HEADER_W)
        .show_with_axis(&mut child, &mut axis, &style)
        .background(|bg, ui| {
            if let Some(header) = bg.header_full_rect {
                ui.painter().rect_filled(header, 0.0, faint);
            }
        })
        .paint_grid_with_axis(&axis, &grid, &style.grid)
        .pinned_tracks(|tracks, ui| {
            tracks
                .next(ui)
                .header(|ui| {
                    let toggle = lead.is_some().then_some(params.follow);
                    follow = ruler_header(ui, toggle);
                })
                .show(|_, ui| {
                    let label = &mut |l: &tl::ruler::Label| cycle_label(l, cycle_ticks);
                    let ruler = &style.ruler;
                    ruler_seek =
                        tl::ruler::musical_with_labels(ui, &axis, &grid, ruler, label).seek;
                });
        })
        .tracks(|tracks, _viewport, ui| {
            let x = cycles(&axis, cycle_ticks, width);
            let row = tracks.full_rect.x_range();
            let mut track = 0;
            for group in groups {
                rows.push(tracks.group(ui, |tracks, ui| {
                    if titled {
                        tracks
                            .next(ui)
                            .header(|ui| header(ui, egui::RichText::new(group.name).strong(), None))
                            .show(|timeline, ui| {
                                let size = egui::vec2(timeline.full_rect.width(), GROUP_H);
                                let (cell, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                                ui.painter().rect_filled(cell, 0.0, faint);
                            });
                    }
                    for panel in group.panels {
                        let name = panel.title.as_deref().unwrap_or(UNTITLED);
                        let value = group.playhead.and_then(|at| value_at(panel, at));
                        tracks
                            .next(ui)
                            .header(|ui| header(ui, egui::RichText::new(name), value.as_deref()))
                            .show(|timeline, ui| {
                                let size = egui::vec2(timeline.full_rect.width(), TRACK_H);
                                let id = id.with(track);
                                let r = panel_body(TRACK_FRAME, panel, Some(x), id, size, ui);
                                ui.painter().hline(row, r.rect.bottom(), style.grid.beat);
                            });
                        track += 1;
                    }
                }));
            }
        });

    let mut seeks = vec![];
    for (g, (group, rows)) in groups.iter().zip(rows).enumerate() {
        let Some(playhead) = group.playhead else {
            continue;
        };
        let tick = (playhead * cycle_ticks).round() as i64;
        let line = tl::Playhead::new().handle(HANDLE);
        let line = match titled {
            true => line.rows(rows),
            false => line,
        };
        let style = tl::PlayheadStyle {
            color: playhead_color(g, ui),
        };
        let dragged = set_playhead.playhead_drag_at(&mut child, &axis, tick, line, &style);
        if let Some(tick) = dragged.seek.or(ruler_seek) {
            seeks.push((g, tick as f64 / cycle_ticks));
        }
    }

    let moved = (axis.start(), axis.ticks_per_point()) != shown;
    let view = moved.then(|| cycles(&axis, cycle_ticks, width));
    // A pan or a zoom that takes the playhead out of view stops the follow,
    // as the view would turn back to the page of the playhead at once.
    let lost = |view: [f64; 2]| lead.is_some_and(|at| !(view[0]..view[1]).contains(&at));
    if params.follow && view.is_some_and(lost) {
        follow = Some(false);
    }
    Shown {
        response,
        view,
        seeks,
        follow,
    }
}

/// The cycles that `axis` shows over `width` points.
fn cycles(axis: &tl::TimeAxis, cycle_ticks: f64, width: f64) -> [f64; 2] {
    let start = axis.start() as f64;
    let end = start + axis.ticks_per_point() * width;
    [start / cycle_ticks, end / cycle_ticks]
}

/// The header of a row: its name, and under it the value of the track at
/// the playhead, if any.
fn header(ui: &mut egui::Ui, name: egui::RichText, value: Option<&str>) {
    let line = |ui: &mut egui::Ui, text: egui::RichText| {
        ui.horizontal(|ui| {
            ui.add_space(HEADER_INSET);
            ui.add(egui::Label::new(text).selectable(false).truncate());
        });
    };
    ui.add_space(HEADER_INSET);
    line(ui, name);
    if let Some(value) = value {
        line(ui, egui::RichText::new(value).small().weak());
    }
}

/// The header of the ruler: the unit of the ruler, and the toggle of the
/// follow flag `follow` when the timeline has a playhead. Gives the new
/// flag after a click of the toggle.
fn ruler_header(ui: &mut egui::Ui, follow: Option<bool>) -> Option<bool> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.add_space(HEADER_INSET);
        let unit = egui::RichText::new("cycles").small().weak();
        ui.add(egui::Label::new(unit).selectable(false));
        if let Some(follow) = follow {
            let text = egui::RichText::new("follow").small();
            let toggle = ui
                .selectable_label(follow, text)
                .on_hover_text("keep the playhead in view");
            if toggle.clicked() {
                clicked = Some(!follow);
            }
        }
    });
    clicked
}

/// The value of the track of `panel` at the cycle `at`, as text, if a
/// figure of the track covers the cycle.
fn value_at(panel: &Panel, at: f64) -> Option<String> {
    // The tip of a figure starts with the name of its track.
    let value = |tip: &str| {
        let named = panel.title.as_deref().and_then(|title| {
            let rest = tip.strip_prefix(title)?;
            rest.strip_prefix(": ")
        });
        named.unwrap_or(tip).to_string()
    };
    panel.figures.iter().rev().find_map(|figure| match figure {
        Figure::Seg(s) if (s.from[0]..s.to[0]).contains(&at) => match &s.tip {
            Some(tip) => Some(value(tip)),
            None => Some(number(s.from[1])),
        },
        Figure::Rect(r) if (r.min[0]..r.max[0]).contains(&at) => {
            r.label.clone().or_else(|| r.tip.as_deref().map(value))
        }
        Figure::Line(l) => l.points.windows(2).find_map(|pair| {
            let [[x0, y0], [x1, y1]] = [pair[0], pair[1]];
            let inside = x0 <= at && at <= x1 && x0 < x1;
            inside.then(|| number(y0 + (y1 - y0) * (at - x0) / (x1 - x0)))
        }),
        _ => None,
    })
}

/// `x` with up to three decimals.
fn number(x: f64) -> String {
    let text = format!("{x:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The label of a ruler line: the cycle that starts at it, or the cycle and
/// the fraction of it that a beat line is at.
fn cycle_label(label: &tl::ruler::Label, cycle_ticks: f64) -> String {
    match label.rank {
        tl::StepRank::Bar => label.bar.to_string(),
        _ => number(label.tick as f64 / cycle_ticks),
    }
}

/// The colour of the playhead of the group `g`.
fn playhead_color(g: usize, ui: &egui::Ui) -> egui::Color32 {
    let visuals = ui.visuals();
    let colors = [
        visuals.selection.stroke.color,
        visuals.warn_fg_color,
        visuals.hyperlink_color,
        visuals.error_fg_color,
    ];
    colors[g % colors.len()]
}

/// The style of the timeline, from the visuals of `ui`.
fn style(ui: &egui::Ui) -> tl::TimelineStyle {
    let visuals = ui.visuals();
    let border = visuals.widgets.noninteractive.bg_stroke.color;
    let weak = visuals.weak_text_color();
    let line = |color: egui::Color32, k: f32| egui::Stroke::new(1.0_f32, color.gamma_multiply(k));
    tl::TimelineStyle {
        background: egui::Color32::TRANSPARENT,
        separator: line(border, 1.0),
        grid: tl::GridStyle {
            bar: line(border, 1.0),
            beat: line(border, 0.6),
            division: line(border, 0.3),
        },
        ruler: tl::RulerStyle {
            bar: line(weak, 1.0),
            beat: line(weak, 0.7),
            division: line(weak, 0.4),
            label_font: egui::TextStyle::Small.resolve(ui.style()),
            label_color: weak,
            ..tl::RulerStyle::default()
        },
        playhead: tl::PlayheadStyle {
            color: playhead_color(0, ui),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sync whose figures cover `queried`.
    fn queried(queried: [f64; 2]) -> Sync {
        Sync {
            queried: Some(queried),
            ..Sync::default()
        }
    }

    /// The ask of a frame at `now`, after an ask at time 0.
    fn ask_at(sync: &Sync, cycles: [f64; 2], now: f64) -> Option<Ask> {
        next_ask(sync, cycles, now, Asked::default()).0
    }

    #[test]
    fn an_element_asks_at_once_for_cycles_that_its_figures_do_not_cover() {
        let want = Some(Ask::Want([0.0, 2.0]));
        assert_eq!(ask_at(&Sync::default(), [0.0, 1.0], 0.01), want);
        assert_eq!(ask_at(&queried([0.0, 0.5]), [0.0, 1.0], 0.01), want);
        // The cycles on each side of the visible ones are part of the ask.
        let want = Some(Ask::Want([1.0, 7.0]));
        assert_eq!(ask_at(&queried([0.0, 3.0]), [3.0, 5.0], 0.01), want);
    }

    #[test]
    fn stale_or_off_centre_figures_wait_for_the_period() {
        let stale = Sync {
            stale: true,
            ..queried([0.0, 2.0])
        };
        assert_eq!(ask_at(&stale, [0.0, 1.0], ASK_PERIOD * 0.5), None);
        let want = Some(Ask::Want([0.0, 2.0]));
        assert_eq!(ask_at(&stale, [0.0, 1.0], ASK_PERIOD), want);
        // A pan of half the visible length is off centre, and still covered.
        let off = queried([0.0, 2.0]);
        assert_eq!(ask_at(&off, [0.5, 1.5], ASK_PERIOD * 0.5), None);
        let want = Some(Ask::Want([0.0, 2.5]));
        assert_eq!(ask_at(&off, [0.5, 1.5], ASK_PERIOD), want);
        // Current, centred figures need no ask.
        assert_eq!(ask_at(&queried([0.0, 2.0]), [0.0, 1.0], 10.0), None);
    }

    #[test]
    fn a_pane_waits_for_the_request_from_the_graph_strip() {
        struct State(SteelVal);
        impl TreeState for State {
            fn state_id(&self) -> Option<egui::Id> {
                Some(egui::Id::new("graph"))
            }

            fn value_at(&self, _: &[usize]) -> Result<Option<SteelVal>, steel::SteelErr> {
                Ok(Some(self.0.clone()))
            }

            fn set_value_at(&mut self, _: &[usize], val: SteelVal) -> Result<(), steel::SteelErr> {
                self.0 = val;
                Ok(())
            }
        }

        let mut state = State(SteelVal::Void);
        let input = egui::RawInput {
            time: Some(1.0),
            ..Default::default()
        };
        let _ = egui::Context::default().run_ui(input, |ui| {
            for compact in [true, false] {
                let elem = gantz_ui::Timeline {
                    compact,
                    view: Some(At(vec!["view".into()])),
                    ..Default::default()
                };
                let source = Source {
                    path: vec![1],
                    elem: &elem,
                    name: String::new(),
                };
                let size = egui::vec2(600.0, 100.0);
                let shown = show_sources(&[source], egui::Id::new(compact), size, &mut state, ui);
                assert!(shown.pulls.is_empty());
                let view = super::super::state_at(&state.0, &["view".into()]).unwrap();
                assert!(Sync::read(&view).asked);
            }
        });
    }

    #[test]
    fn an_ask_that_nothing_serves_pulls_once() {
        let waiting = Sync {
            asked: true,
            ..Sync::default()
        };
        let asked = Asked::default();
        let (ask, asked) = next_ask(&waiting, [0.0, 1.0], PULL_AFTER * 0.5, asked);
        assert_eq!((ask, asked.pulled), (None, false));
        let (ask, asked) = next_ask(&waiting, [0.0, 1.0], PULL_AFTER, asked);
        assert_eq!((ask, asked.pulled), (Some(Ask::Pull), true));
        let (ask, _) = next_ask(&waiting, [0.0, 1.0], 1.0, asked);
        assert_eq!(ask, None);
    }

    #[test]
    fn an_axis_gives_back_the_cycles_of_its_view() {
        let (cycle_ticks, width) = (7680.0, 400.0);
        let axis = tl::TimeAxis::new(7680, 2.0 * cycle_ticks / width);
        let [start, end] = cycles(&axis, cycle_ticks, width);
        assert_eq!(start, 1.0);
        assert!((end - 3.0).abs() < 1e-9);
    }

    #[test]
    fn a_page_turns_by_whole_lengths_of_the_view() {
        assert_eq!(page([0.0, 4.0], 3.9), None);
        assert_eq!(page([0.0, 4.0], 4.0), Some([4.0, 8.0]));
        assert_eq!(page([0.0, 4.0], 9.5), Some([8.0, 12.0]));
        assert_eq!(page([8.0, 12.0], 1.0), Some([0.0, 4.0]));
        // A page never starts before cycle 0.
        assert_eq!(page([1.0, 3.0], 0.5), Some([0.0, 2.0]));
    }

    #[test]
    fn the_value_at_a_cycle_is_of_the_figure_that_covers_it() {
        use gantz_ui::figure::{Line, Rect, Seg};
        let seg = |from: f64, to: f64, tip: &str| {
            Figure::Seg(Seg {
                from: [from, 1.0],
                to: [to, 1.0],
                color: None,
                tip: Some(tip.into()),
            })
        };
        let panel = Panel {
            title: Some("freq".into()),
            figures: vec![seg(0.0, 0.5, "freq: 220"), seg(0.5, 1.0, "440")],
            ..Panel::default()
        };
        // The name of the track is left out of the value.
        assert_eq!(value_at(&panel, 0.25).as_deref(), Some("220"));
        assert_eq!(value_at(&panel, 0.5).as_deref(), Some("440"));
        assert_eq!(value_at(&panel, 1.0), None);
        let rect = Figure::Rect(Rect {
            min: [0.0, 0.0],
            max: [1.0, 1.0],
            frac: true,
            color: None,
            label: Some("bd".into()),
            tip: None,
        });
        let line = Figure::Line(Line {
            points: vec![[0.0, 0.0], [2.0, 1.0]],
            color: None,
        });
        let panel = Panel {
            figures: vec![line, rect],
            ..Panel::default()
        };
        assert_eq!(value_at(&panel, 0.5).as_deref(), Some("bd"));
        assert_eq!(value_at(&panel, 1.5).as_deref(), Some("0.75"));
    }

    #[test]
    fn a_playhead_is_a_number_or_the_cycle_of_a_map() {
        let cycle = [CYCLE.to_string()];
        let map = crate::ui_tree::with_state_at(None, &cycle, SteelVal::IntV(2));
        assert_eq!(playhead_cycle(&SteelVal::NumV(1.5)), Some(1.5));
        assert_eq!(playhead_cycle(&map), Some(2.0));
        assert_eq!(playhead_cycle(&with_playhead_cycle(&map, 3.25)), Some(3.25));
        let number = with_playhead_cycle(&SteelVal::NumV(1.0), 2.0);
        assert_eq!(playhead_cycle(&number), Some(2.0));
        assert_eq!(playhead_cycle(&SteelVal::Void), None);
    }

    /// One frame of a timeline of `groups` over cycles 0 to 4, in a window
    /// 800 points wide, with the pointer events `events`.
    fn frame(ctx: &egui::Context, events: Vec<egui::Event>, groups: &[Group<'_>]) -> Shown {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..egui::RawInput::default()
        };
        let params = Params {
            beats: 4,
            compact: false,
            follow: false,
        };
        let mut shown = None;
        let _ = ctx.run_ui(input, |ui| {
            let id = egui::Id::new("timeline");
            let size = ui.available_size();
            shown = Some(timeline_body(groups, [0.0, 4.0], params, id, size, ui));
        });
        shown.expect("the frame ran")
    }

    /// The seeks of a press at `from` that drags to the x of `to`.
    fn drag(groups: &[Group<'_>], from: egui::Pos2, to: f32) -> Vec<(usize, f64)> {
        let ctx = egui::Context::default();
        let button = |pos: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(&ctx, vec![], groups);
        frame(
            &ctx,
            vec![egui::Event::PointerMoved(from), button(from, true)],
            groups,
        );
        let to = egui::pos2(to, from.y);
        frame(&ctx, vec![egui::Event::PointerMoved(to)], groups).seeks
    }

    #[test]
    fn a_drag_of_a_playhead_seeks_its_group_and_the_ruler_seeks_every_group() {
        let panels = [Panel::default()];
        let group = |name: &'static str, playhead: f64| Group {
            name,
            panels: &panels,
            playhead: Some(playhead),
        };
        let groups = [group("a", 1.0), group("b", 2.0)];
        // The x of a cycle, in a timeline 800 points wide.
        let x = |cycle: f32| HEADER_W + cycle / 4.0 * (800.0 - HEADER_W);
        let near = |seek: f64, cycle: f64| (seek - cycle).abs() < 0.01;
        // A drag on the ruler seeks both groups to the cycle of the pointer.
        let seeks = drag(&groups, egui::pos2(x(2.5), 10.0), x(3.0));
        assert_eq!(seeks.len(), 2);
        assert!(seeks.iter().all(|&(_, seek)| near(seek, 3.0)), "{seeks:?}");
        // A drag of a playhead, at any height that it covers, seeks its own
        // group alone. Each playhead covers only the rows of its group.
        let dragged = |cycle: f32| -> Vec<Vec<(usize, f64)>> {
            (30..300)
                .step_by(6)
                .map(|y| drag(&groups, egui::pos2(x(cycle), y as f32), x(3.5)))
                .filter(|seeks| !seeks.is_empty())
                .collect()
        };
        let (a, b) = (dragged(1.0), dragged(2.0));
        assert!(!a.is_empty() && !b.is_empty());
        let only = |seeks: &[Vec<(usize, f64)>], g: usize| {
            seeks
                .iter()
                .all(|s| matches!(s.as_slice(), &[(group, seek)] if group == g && near(seek, 3.5)))
        };
        assert!(only(&a, 0), "{a:?}");
        assert!(only(&b, 1), "{b:?}");
    }
}
