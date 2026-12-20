//! The definition of the `pat.timeline` node. It shows a pattern as the
//! tracks of a timeline.
//!
//! The view of the node is a `gantz_ui` timeline bound to the state of the
//! node. The timeline asks for the figures of the cycles that it shows, and
//! an evaluation of the node that finds an ask queries the pattern over them
//! with `pat/timeline-update`. A map value has one track per key and a list
//! value one per index, laid out as `pat.plot` lays out its expanded
//! channels. A node that nothing shows runs no query.
//!
//! The body of the node in a graph is the compact form of the timeline, and
//! a pane of the node shows the timeline with its ruler.

use crate::plot::{self, Conf, KeyColor, ValueLayout};
use gantz_core::vm::SteelModule;
use gantz_format::{Datum, FormatError, SugarArgs};
use gantz_nodedef::{ExprArgs, Meta, NodeDef, Resize, Row, SocketDoc, View};
use gantz_ui::{At, BindPath, Color, Dialer, Edit, Element, Label, Rgba};
use num_rational::Ratio;
use serde::{Deserialize, Serialize};

/// A node that shows the pattern it receives as the tracks of a timeline.
///
/// Its stored form must not change, since stored graphs address their nodes
/// by it.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Ptimeline {
    /// The name of the tracks as a group, in the timeline pane of a graph.
    /// The pane shows the name of the node and its index when it is empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    name: String,
    /// The start of the visible cycles of a new node.
    start: Ratio<i64>,
    /// The end of the visible cycles of a new node.
    end: Ratio<i64>,
    /// The beats that the grid divides each cycle into.
    beats: u16,
    /// The number of slices a continuous signal is sampled over, across the
    /// cycles of one query.
    res: u16,
    /// Colours for tracks by key text, or by decimal index for lists. Other
    /// tracks use `color`.
    key_colors: Vec<KeyColor>,
    /// The colour of the data. `None` follows the theme.
    color: Option<[u8; 4]>,
    /// The body width in a graph.
    width: u16,
    /// The body height in a graph.
    height: u16,
}

/// The keyword of the timeline node, also its name in the palette.
pub const KEYWORD: &str = "pat.timeline";

/// The Steel module of `pat/timeline-update`.
pub const MODULE: SteelModule =
    SteelModule::new("gantz/pattern-timeline", include_str!("timeline.scm"));

/// The key of the figures in the state of the node.
const FIGURES: &str = "figures";
/// The key of the summary of the events in the state of the node.
const SUMMARY: &str = "summary";
/// The key of the view map in the state of the node. See
/// [`gantz_ui::Timeline`].
const VIEW: &str = "view";
/// The key of the visible cycles in the view map.
const CYCLES: &str = "cycles";
/// The key of the flag of the view map that makes a timeline ask again.
const STALE: &str = "stale";
/// The key of the flag of the view map that makes a timeline queue one pull
/// evaluation at the node.
const PULL: &str = "pull";
/// The key of the flag of the view map that keeps the playhead in view.
const FOLLOW: &str = "follow";

impl Ptimeline {
    /// The default body size, `[width, height]`.
    const DEFAULT_SIZE: [u16; 2] = [160, 40];
    /// The default beats per cycle.
    const DEFAULT_BEATS: u16 = 4;
    /// The maximum beats per cycle.
    const MAX_BEATS: u16 = 64;
    /// The default slice count.
    const DEFAULT_RES: u16 = 384;
    /// The maximum slice count.
    const MAX_RES: u16 = 4096;

    /// How the figures of the node draw: one panel per channel.
    fn conf(&self) -> Conf {
        Conf {
            layout: ValueLayout::Expand,
            color: self.color.map(|c| Rgba(c).hex()),
            key_colors: self
                .key_colors
                .iter()
                .map(|kc| (kc.key.clone(), Rgba(kc.color).hex()))
                .collect(),
            y_min: None,
            y_max: None,
        }
    }

    /// Applies the edit `edit` with `value`. Gives whether the node changed.
    fn apply(&mut self, edit: &str, value: &Datum) -> bool {
        let before = self.clone();
        let count = |v: &Datum, max: u16| plot::number(v).map(|n| n.clamp(1.0, f64::from(max)));
        match (edit, value) {
            ("start", v) => {
                if let Some(r) = plot::number(v).and_then(crate::mini::snap) {
                    self.start = r.max(Ratio::from_integer(0));
                    self.end = self.end.max(self.start + plot::SPAN_STEP);
                }
            }
            ("end", v) => {
                if let Some(r) = plot::number(v).and_then(crate::mini::snap) {
                    self.end = r.max(self.start + plot::SPAN_STEP);
                }
            }
            ("name", Datum::Str(name)) => self.name = name.clone(),
            ("beats", v) => self.beats = count(v, Self::MAX_BEATS).map_or(self.beats, |n| n as u16),
            ("res", v) => self.res = count(v, Self::MAX_RES).map_or(self.res, |n| n as u16),
            ("color", Datum::Str(c)) => self.color = Rgba::parse(c).map(|c| c.0).or(self.color),
            ("color", _) => self.color = None,
            (edit, v) => {
                let new = self.color.unwrap_or(plot::KEY_COLOR);
                if !plot::edit_key_colors(&mut self.key_colors, new, edit, v) {
                    return false;
                }
            }
        }
        *self != before
    }

    /// The timeline of the state of the node, compact for the body in a
    /// graph.
    fn timeline(&self, compact: bool) -> Element {
        Element::Timeline(gantz_ui::Timeline {
            bind: Some(BindPath(vec![])),
            at: Some(At(vec![FIGURES.into()])),
            view: Some(At(vec![VIEW.into()])),
            beats: Some(self.beats.into()),
            name: (!self.name.is_empty()).then(|| self.name.clone()),
            compact,
            ..gantz_ui::Timeline::default()
        })
    }

    /// The rows of the node inspector.
    fn rows(&self) -> Vec<Row> {
        let row = |label: &str, ui: Element, lines: usize| Row {
            label: label.into(),
            ui,
            lines: lines as u32,
        };
        let dialer = |edit: &str, value: f64, step: f64, max: Option<f64>, tip: &str| {
            Element::Dialer(Dialer {
                on: Some(Edit(edit.into())),
                value: Some(value),
                min: max.map(|_| 1.0),
                max,
                step: Some(step),
                tip: Some(tip.into()),
                ..Dialer::default()
            })
        };
        let keys = plot::key_color_rows(&self.key_colors);
        let n_keys = keys.len();
        vec![
            row(
                "name",
                Element::TextInput(gantz_ui::TextInput {
                    on: Some(Edit("name".into())),
                    value: Some(self.name.clone()),
                    hint: Some("group".into()),
                    tip: Some("the name of the tracks as a group, in the timeline pane".into()),
                    ..gantz_ui::TextInput::default()
                }),
                1,
            ),
            row(
                "state",
                Element::Label(Label {
                    text: "0 events".into(),
                    bind: Some(BindPath(vec![])),
                    at: Some(At(vec![SUMMARY.into()])),
                    ..Label::default()
                }),
                1,
            ),
            row(
                "span",
                plot::hrow(vec![
                    dialer(
                        "start",
                        plot::to_f64(self.start),
                        1.0 / 16.0,
                        None,
                        "start of the cycles that a new node shows",
                    ),
                    dialer(
                        "end",
                        plot::to_f64(self.end),
                        1.0 / 16.0,
                        None,
                        "end of the cycles that a new node shows",
                    ),
                ]),
                1,
            ),
            row(
                "beats",
                dialer(
                    "beats",
                    f64::from(self.beats),
                    1.0,
                    Some(f64::from(Self::MAX_BEATS)),
                    "beats that the grid divides each cycle into",
                ),
                1,
            ),
            row(
                "res",
                dialer(
                    "res",
                    f64::from(self.res),
                    1.0,
                    Some(f64::from(Self::MAX_RES)),
                    "slices a signal is sampled over",
                ),
                1,
            ),
            row("keys", plot::vcol(keys), n_keys),
            row(
                "colour",
                Element::Color(Color {
                    on: Some(Edit("color".into())),
                    value: self.color.map(Rgba),
                    theme: true,
                    tip: Some("the colour of the tracks".into()),
                    ..Color::default()
                }),
                1,
            ),
        ]
    }
}

impl Default for Ptimeline {
    fn default() -> Self {
        Ptimeline {
            name: String::new(),
            start: Ratio::from_integer(0),
            end: Ratio::from_integer(4),
            beats: Self::DEFAULT_BEATS,
            res: Self::DEFAULT_RES,
            key_colors: vec![],
            color: None,
            width: Self::DEFAULT_SIZE[0],
            height: Self::DEFAULT_SIZE[1],
        }
    }
}

impl NodeDef for Ptimeline {
    const TAG: &'static str = "Ptimeline";

    fn meta(&self) -> Meta {
        Meta {
            name: KEYWORD.into(),
            description: "Show a pattern as tracks on a timeline".into(),
            inputs: 2,
            outputs: 0,
            stateful: true,
            pull: true,
            requires: vec![
                "gantz/pattern".into(),
                plot::MODULE.name.into(),
                MODULE.name.into(),
            ],
            ..Meta::default()
        }
    }

    /// Stores the figures of the pattern over the cycles that a timeline
    /// asks for, if one asks, and the path of the playhead node. With no
    /// pattern connected the timeline has no tracks.
    fn expr(&self, ctx: ExprArgs<'_>) -> Result<String, String> {
        let input = |ix: usize| ctx.inputs.get(ix).copied().flatten();
        let graph = ctx.path.split_last().map_or(&[][..], |(_, graph)| graph);
        let here: Vec<String> = graph.iter().map(usize::to_string).collect();
        Ok(format!(
            "(set! state (pat/timeline-update state {} {} {} (quote ({})) {}))",
            input(0).unwrap_or("'()"),
            self.res,
            self.conf().expr(),
            here.join(" "),
            input(1).unwrap_or("#f"),
        ))
    }

    /// A timeline of the figures in the state. The body in a graph is its
    /// compact form, and resizes. A pane shows the timeline with its ruler.
    fn view(&self) -> View {
        View {
            inputs: vec![
                SocketDoc::new("pattern", "the pattern to show"),
                SocketDoc::new(
                    "path",
                    "the node whose state is the playhead, from a `bind`. a clock such as \
                     `pat.window`, or a number of cycles",
                ),
            ],
            body: Some(self.timeline(true)),
            pane: Some(self.timeline(false)),
            resize: Some(Resize {
                width: "width".into(),
                height: "height".into(),
                margin: true,
                default: Self::DEFAULT_SIZE,
            }),
            rows: self.rows(),
            hide_state: true,
            fill: true,
            ..View::default()
        }
    }

    fn edit(&self, edit: &str, value: &Datum) -> Option<Self> {
        let mut p = self.clone();
        p.apply(edit, value).then_some(p)
    }

    /// A view of the cycles of the fields that follows the playhead, with no
    /// figures yet. It wants a pull evaluation, as [`Self::sync_state`] does.
    fn init_state(&self) -> Option<Datum> {
        let cycles = [self.start, self.end].map(|r| Datum::F64(plot::to_f64(r)));
        let mut view = Datum::Map(vec![
            (CYCLES.into(), Datum::Seq(cycles.into())),
            (PULL.into(), Datum::Bool(true)),
            (FOLLOW.into(), Datum::Bool(true)),
        ]);
        view.canonicalize();
        Some(Datum::Map(vec![(VIEW.into(), view)]))
    }

    /// Marks the figures stale and wants one pull evaluation. A timeline then
    /// asks for figures with the look of the node. The pull reaches the `bind`
    /// of the playhead, and an evaluation from a tick does not. A state with
    /// no visible cycles starts again.
    fn sync_state(&self, state: &Datum) -> Option<Datum> {
        let view = state.get(VIEW);
        if view.and_then(|view| view.get(CYCLES)).is_none() {
            return self.init_state();
        }
        let set = |flag: &str| view.and_then(|view| view.get(flag)) == Some(&Datum::Bool(true));
        if set(STALE) && set(PULL) {
            return None;
        }
        let Datum::Map(entries) = state else {
            return self.init_state();
        };
        let mut entries = entries.clone();
        for (key, value) in &mut entries {
            if let (VIEW, Datum::Map(view)) = (key.as_str(), value) {
                view.retain(|(k, _)| k != STALE && k != PULL);
                view.push((STALE.into(), Datum::Bool(true)));
                view.push((PULL.into(), Datum::Bool(true)));
            }
        }
        let mut next = Datum::Map(entries);
        next.canonicalize();
        Some(next)
    }
}

/// Reads a `(pat.timeline <keyword>...)` form, such as
/// `(pat.timeline #:end 8 #:beats 3 #:width 240)`.
pub(crate) fn read_spec(args: SugarArgs<'_>) -> Result<Datum, FormatError> {
    let mut p = Ptimeline::default();
    if let Some(name) = args.keyword_strs("name")?.pop() {
        p.name = name;
    }
    if let Some(start) = plot::ratio_keyword(&args, "start")? {
        p.start = start;
    }
    if let Some(end) = plot::ratio_keyword(&args, "end")? {
        p.end = end;
    }
    let count = |n: i64, max: u16| n.clamp(1, i64::from(max)) as u16;
    if let Some(n) = args.keyword_int("beats")? {
        p.beats = count(n, Ptimeline::MAX_BEATS);
    }
    if let Some(n) = args.keyword_int("res")? {
        p.res = count(n, Ptimeline::MAX_RES);
    }
    if let Some(w) = args.keyword_int("width")? {
        p.width = w.clamp(0, i64::from(u16::MAX)) as u16;
    }
    if let Some(h) = args.keyword_int("height")? {
        p.height = h.clamp(0, i64::from(u16::MAX)) as u16;
    }
    tagged(&p).ok_or_else(|| FormatError::malformed("pat.timeline does not encode"))
}

/// The default timeline as a node datum.
pub(crate) fn read_bare() -> Option<Datum> {
    tagged(&Ptimeline::default())
}

/// Writes a timeline as a bare `pat.timeline` or a keyword form. `None` when
/// a setting has no keyword. The generic node form then applies.
pub(crate) fn write_spec(node: &Datum) -> Option<String> {
    let p: Ptimeline = gantz_format::from_datum(node.clone()).ok()?;
    let d = Ptimeline::default();
    if !p.key_colors.is_empty() || p.color.is_some() {
        return None;
    }
    let mut kws = vec![];
    if !p.name.is_empty() {
        kws.push(format!("#:name {:?}", p.name));
    }
    if p.start != d.start {
        kws.push(format!("#:start {}", p.start));
    }
    if p.end != d.end {
        kws.push(format!("#:end {}", p.end));
    }
    let ints = [
        ("beats", p.beats, d.beats),
        ("res", p.res, d.res),
        ("width", p.width, d.width),
        ("height", p.height, d.height),
    ];
    for (key, value, default) in ints {
        if value != default {
            kws.push(format!("#:{key} {value}"));
        }
    }
    Some(match kws.is_empty() {
        true => KEYWORD.to_string(),
        false => format!("({KEYWORD} {})", kws.join(" ")),
    })
}

/// A timeline as a node datum, tagged with its tag.
fn tagged(p: &Ptimeline) -> Option<Datum> {
    match gantz_nodedef::encode(p).ok()? {
        Datum::Map(fields) => Some(Datum::tagged(Ptimeline::TAG, fields)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expr(node: &Ptimeline, path: &[usize], inputs: &[Option<&str>]) -> String {
        let ctx = ExprArgs {
            inputs,
            outputs: &[],
            path,
            args: "%args",
        };
        node.expr(ctx).unwrap()
    }

    /// The expr updates the state from the pattern, with the slice count and
    /// the conf of the node, the path of its graph and the playhead path. An
    /// input with no connection passes no pattern and no playhead.
    #[test]
    fn expr_updates_the_state() {
        let node = Ptimeline::default();
        assert_eq!(
            expr(&node, &[3, 7], &[Some("p"), Some("b")]),
            "(set! state (pat/timeline-update state p 384 \
             (quote (expand #f () #f #f)) (quote (3)) b))",
        );
        assert_eq!(
            expr(&node, &[7], &[None, None]),
            "(set! state (pat/timeline-update state '() 384 \
             (quote (expand #f () #f #f)) (quote ()) #f))",
        );
    }

    /// A new node shows the cycles of its fields and wants a pull. A sync
    /// marks the figures stale and keeps the visible cycles. A second sync
    /// changes nothing, until a timeline clears the pull.
    #[test]
    fn state_starts_at_the_fields_and_syncs_stale() {
        let node = Ptimeline::default();
        let state = node.init_state().unwrap();
        let cycles = |state: &Datum| state.get(VIEW).and_then(|v| v.get(CYCLES)).cloned();
        let flag = |state: &Datum, flag: &str| {
            state.get(VIEW).and_then(|v| v.get(flag)) == Some(&Datum::Bool(true))
        };
        let span = Datum::Seq(vec![Datum::F64(0.0), Datum::F64(4.0)]);
        assert_eq!(cycles(&state), Some(span.clone()));
        assert!(flag(&state, PULL) && !flag(&state, STALE));
        let synced = node.sync_state(&state).unwrap();
        assert_eq!(cycles(&synced), Some(span.clone()));
        assert!(flag(&synced, PULL) && flag(&synced, STALE));
        assert_eq!(node.sync_state(&synced), None);
        let stale = Datum::Bool(true);
        let pulled = Datum::Map(vec![(CYCLES.into(), span), (STALE.into(), stale)]);
        let pulled = Datum::Map(vec![(VIEW.into(), pulled)]);
        assert!(flag(&node.sync_state(&pulled).unwrap(), PULL));
        assert_eq!(node.sync_state(&Datum::Seq(vec![])), node.init_state());
    }

    #[test]
    fn span_edits_keep_a_grid_step_and_clamp_the_start() {
        let mut p = Ptimeline::default();
        assert!(p.apply("start", &Datum::F64(5.0001)));
        assert_eq!(p.start, Ratio::from_integer(5));
        let end = p.start + plot::SPAN_STEP;
        assert_eq!(p.end, end);
        assert!(p.apply("start", &Datum::F64(-0.5)));
        assert_eq!(p.start, Ratio::from_integer(0));
        assert_eq!(p.end, end);
        assert!(p.apply("end", &Datum::I64(-1)));
        assert_eq!(p.end, plot::SPAN_STEP);
    }

    #[test]
    fn key_colours_survive_a_theme_reset_and_reload() {
        let mut p = Ptimeline::default();
        assert!(p.apply("color", &Datum::Str("#2277ff80".into())));
        assert!(p.apply("key-add", &Datum::Null));
        assert!(p.apply("key-name-0", &Datum::Str("sn".into())));
        assert!(p.apply("color", &Datum::Null));
        let restored: Ptimeline = gantz_format::from_datum(tagged(&p).unwrap()).unwrap();
        assert_eq!(restored, p);
        assert_eq!(
            restored.conf().expr(),
            r##"(quote (expand #f (("sn" "#2277ff80")) #f #f))"##
        );
    }

    /// Edits clamp, and an unknown edit changes nothing.
    #[test]
    fn edits_clamp() {
        let node = Ptimeline::default();
        let edit = |edit: &str, n: f64| node.edit(edit, &Datum::F64(n));
        assert_eq!(edit("beats", 3.0).unwrap().beats, 3);
        assert_eq!(edit("beats", 0.0).unwrap().beats, 1);
        assert_eq!(edit("res", 1e9).unwrap().res, Ptimeline::MAX_RES);
        assert!(edit("beats", 4.0).is_none());
        assert!(edit("nope", 1.0).is_none());
    }

    /// The name of the group reaches the element and the keyword form. An
    /// empty name is left out of both.
    #[test]
    fn the_name_reaches_the_element_and_the_keyword_form() {
        let name = |node: &Ptimeline| match node.timeline(false) {
            Element::Timeline(t) => t.name,
            _ => panic!("the view is a timeline"),
        };
        let unnamed = Ptimeline::default();
        let named = unnamed.edit("name", &Datum::Str("drums".into())).unwrap();
        assert_eq!(name(&named).as_deref(), Some("drums"));
        assert_eq!(name(&unnamed), None);
        let form = |node: &Ptimeline| write_spec(&tagged(node).unwrap());
        assert_eq!(
            form(&named).as_deref(),
            Some("(pat.timeline #:name \"drums\")")
        );
        assert_eq!(form(&unnamed).as_deref(), Some("pat.timeline"));
    }
}
