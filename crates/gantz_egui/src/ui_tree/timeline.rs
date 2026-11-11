//! The renderer of the `timeline` element.
//!
//! Each panel of [`gantz_ui::figure`] draws as one track of an
//! [`egui_timeline`] timeline, under a ruler in cycles. The tracks share one
//! time axis with the ruler and the grid, and the `x` of a figure is its
//! place on that axis. A compact timeline draws the tracks alone, as thin
//! rows.

use super::canvas::panel_body;
use super::plot::{PlotFrame, stacked};
use egui_timeline as tl;
use gantz_ui::figure::Panel;

/// How a timeline draws.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Params {
    /// The beats that the grid divides each cycle into.
    pub beats: u32,
    /// Whether the tracks draw alone, as thin rows.
    pub compact: bool,
}

/// The outcome of one frame of a timeline.
pub(crate) struct Shown {
    pub response: egui::Response,
    /// The visible cycles after a pan or a zoom of this frame.
    pub view: Option<[f64; 2]>,
}

/// The map that the element and the bound node share. See
/// [`gantz_ui::Timeline`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Sync {
    /// The visible cycles.
    pub cycles: Option<[f64; 2]>,
    /// The cycles of the figures in the state.
    pub queried: Option<[f64; 2]>,
    /// Whether an ask of the element waits for the node.
    pub asked: bool,
    /// Whether the figures may be out of date.
    pub stale: bool,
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
/// The inset of a track name from the edges of its header, in points.
const HEADER_INSET: f32 = 6.0;
/// The name of a track whose panel has no title.
const UNTITLED: &str = "value";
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
    pub(crate) fn read(view: &steel::SteelVal) -> Self {
        let at = |key: &str| super::state_at(view, &[key.to_string()]);
        let cycles = |key: &str| at(key).as_ref().and_then(super::cycles_of);
        Sync {
            cycles: cycles("cycles"),
            queried: cycles("queried"),
            asked: cycles("want").is_some(),
            stale: matches!(at("stale"), Some(steel::SteelVal::BoolV(true))),
        }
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

/// Draw the `panels` as the tracks of a timeline that shows the cycles of
/// `view`, filling `size`.
pub(crate) fn timeline_body(
    panels: &[Panel],
    view: [f64; 2],
    params: Params,
    id: egui::Id,
    size: egui::Vec2,
    ui: &mut egui::Ui,
) -> Shown {
    let view = [view[0].max(0.0), view[1].max(view[0].max(0.0) + MIN_SPAN)];
    match params.compact {
        true => Shown {
            response: compact(panels, view, id, size, ui),
            view: None,
        },
        false => full(panels, view, params.beats.max(1), id, size, ui),
    }
}

/// The tracks alone, each a thin row, with no ruler and no names.
fn compact(
    panels: &[Panel],
    view: [f64; 2],
    id: egui::Id,
    size: egui::Vec2,
    ui: &mut egui::Ui,
) -> egui::Response {
    let empty = Panel::default();
    stacked(panels.len(), size, ui, |i, sub_size, ui| {
        let panel = panels.get(i).unwrap_or(&empty);
        panel_body(TRACK_FRAME, panel, Some(view), id.with(i), sub_size, ui)
    })
}

/// The timeline with its ruler, its grid and a named row per track.
fn full(
    panels: &[Panel],
    view: [f64; 2],
    beats: u32,
    id: egui::Id,
    size: egui::Vec2,
    ui: &mut egui::Ui,
) -> Shown {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(id));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));

    let style = style(ui);
    let cycle_ticks = (BEAT_TICKS * i64::from(beats)) as f64;
    let width = f64::from((rect.width() - HEADER_W).max(1.0));
    let start = (view[0] * cycle_ticks).round() as i64;
    let mut axis = tl::TimeAxis::new(start, (view[1] - view[0]) * cycle_ticks / width);
    let shown = (axis.start(), axis.ticks_per_point());
    let grid = tl::GridSpec::new(tl::Meter::new(BEAT_TICKS, i64::from(beats)));
    let faint = ui.visuals().faint_bg_color;

    tl::Timeline::new()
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
                .header(|ui| header(ui, "cycles", true))
                .show(|_, ui| {
                    let label = &mut |l: &tl::ruler::Label| cycle_label(l, cycle_ticks);
                    tl::ruler::musical_with_labels(ui, &axis, &grid, &style.ruler, label);
                });
        })
        .tracks(|tracks, _viewport, ui| {
            let x = cycles(&axis, cycle_ticks, width);
            let row = tracks.full_rect.x_range();
            for (i, panel) in panels.iter().enumerate() {
                let name = panel.title.as_deref().unwrap_or(UNTITLED);
                tracks
                    .next(ui)
                    .header(|ui| header(ui, name, false))
                    .show(|timeline, ui| {
                        let size = egui::vec2(timeline.full_rect.width(), TRACK_H);
                        let r = panel_body(TRACK_FRAME, panel, Some(x), id.with(i), size, ui);
                        ui.painter().hline(row, r.rect.bottom(), style.grid.beat);
                    });
            }
        });

    let moved = (axis.start(), axis.ticks_per_point()) != shown;
    Shown {
        response,
        view: moved.then(|| cycles(&axis, cycle_ticks, width)),
    }
}

/// The cycles that `axis` shows over `width` points.
fn cycles(axis: &tl::TimeAxis, cycle_ticks: f64, width: f64) -> [f64; 2] {
    let start = axis.start() as f64;
    let end = start + axis.ticks_per_point() * width;
    [start / cycle_ticks, end / cycle_ticks]
}

/// The name of a row in its header.
fn header(ui: &mut egui::Ui, name: &str, weak: bool) {
    ui.add_space(HEADER_INSET);
    ui.horizontal(|ui| {
        ui.add_space(HEADER_INSET);
        let text = egui::RichText::new(name);
        let text = match weak {
            true => text.weak(),
            false => text,
        };
        ui.add(egui::Label::new(text).selectable(false).truncate());
    });
}

/// The label of a ruler line: the cycle that starts at it, or the cycle and
/// the fraction of it that a beat line is at.
fn cycle_label(label: &tl::ruler::Label, cycle_ticks: f64) -> String {
    match label.rank {
        tl::StepRank::Bar => label.bar.to_string(),
        _ => {
            let cycle = format!("{:.3}", label.tick as f64 / cycle_ticks);
            cycle
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        }
    }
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
            color: visuals.selection.stroke.color,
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
}
