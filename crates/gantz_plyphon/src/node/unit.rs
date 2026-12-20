//! The generic plyphon-unit node: one node type for every descriptor-table row.

use std::collections::BTreeMap;
use std::fmt;
use std::hash::{Hash, Hasher};

use gantz_ca::Datum;
use gantz_nodedef::{ExprArgs, Meta, SocketDoc, View};
use gantz_nodetag::NodeTag;
use gantz_ui::{self as ui, Element};
use plyphon::synthdef::{InputRef, UnitSpec};
use serde::{Deserialize, Serialize};

use crate::dsp::{BufferAccess, DspBuilder, NodeDsp, NodeRate, Signal, ToNodeDsp};
use crate::param::{control_inputs_expr, param_name, params_state, plyphon_param};
use crate::units::{Emit, In, UnitDesc, UnitRate, unit_desc};
use crate::view::{
    LAG, MAX_LAG, RATE, doc, edit_dialer, edit_rate, param_doc, param_row, rate_row, row,
};

/// A node wrapping one plyphon unit generator, driven entirely by its
/// [`UnitDesc`] descriptor row, see [`units`](crate::units). The descriptor
/// declares the sockets, hybrid control params, init-only values and outputs.
/// This type provides the one `Node`/`NodeDsp` implementation shared by every
/// wrapped unit.
///
/// Hybrid param values live in the node's keyed VM state, see
/// [`param`](crate::param), so editing them does not churn the graph's
/// content address. The `rate`, per-param smoothing `lags` and init-only
/// `init` values are structural, since they change the derived synthdef, and
/// live in the node weight.
///
/// Deserialization validates the `unit` name against the descriptor table.
/// An unknown unit fails to reify, like an unknown node type tag. A `rate`
/// that a [`UnitRate::Fixed`] row does not allow also fails.
#[derive(Clone, Debug, Serialize, Deserialize, NodeTag)]
#[tag("Unit")]
#[serde(try_from = "UnitNodeWire")]
pub struct UnitNode {
    #[serde(rename = "unit", serialize_with = "serialize_unit_name")]
    desc: &'static UnitDesc,
    /// The ugen rate, `ar` or `kr`. `None` means the row's
    /// [`default_rate`](UnitDesc::default_rate). An entry never holds the
    /// default rate. A [`UnitRate::Fixed`] row never has an entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rate: Option<NodeRate>,
    /// Per-hybrid-param smoothing lags in seconds, keyed by param name.
    /// Only finite positive lags are stored. Absence means no smoothing.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    lags: BTreeMap<String, f32>,
    /// Init-only structural values, keyed by name. Absent means the
    /// descriptor default. Entries never hold the default.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    init: BTreeMap<String, f32>,
}

/// The wire mirror of [`UnitNode`], deserialized then validated and
/// normalised via serde's `try_from`.
#[derive(Deserialize)]
struct UnitNodeWire {
    unit: String,
    #[serde(default)]
    rate: Option<NodeRate>,
    #[serde(default)]
    lags: BTreeMap<String, f32>,
    #[serde(default)]
    init: BTreeMap<String, f32>,
}

/// An unknown unit name or invalid structural setting for a [`UnitNode`].
#[derive(Debug)]
pub struct InvalidUnitNode(String);

/// The prefix of the edit of an init-only value, as in `init:maxdelay`.
const INIT: &str = "init:";

impl fmt::Display for InvalidUnitNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for InvalidUnitNode {}

impl TryFrom<UnitNodeWire> for UnitNode {
    type Error = InvalidUnitNode;

    fn try_from(wire: UnitNodeWire) -> Result<Self, Self::Error> {
        let UnitNodeWire {
            unit,
            rate,
            lags,
            init,
        } = wire;
        let Some(desc) = unit_desc(&unit) else {
            return Err(InvalidUnitNode(format!("unknown plyphon unit `{unit}`")));
        };
        for name in init.keys() {
            if desc.init_default(name).is_none() {
                return Err(InvalidUnitNode(format!(
                    "unit `{unit}` has no init value `{name}`"
                )));
            }
        }
        if let (UnitRate::Fixed(fixed), Some(rate)) = (desc.rate, rate) {
            if rate != fixed {
                return Err(InvalidUnitNode(format!(
                    "unit `{unit}` runs at `{}` only, got `{}`",
                    fixed.token(),
                    rate.token()
                )));
            }
        }
        // Normalise. Entries at their defaults are represented by absence, so
        // hand-authored data cannot land on a non-canonical content address.
        let rate = rate.filter(|r| *r != desc.default_rate());
        let init = init
            .into_iter()
            .filter(|(name, v)| {
                let default = desc.init_default(name).expect("validated above");
                v.to_bits() != default.to_bits()
            })
            .collect();
        let mut node = UnitNode {
            desc,
            rate,
            lags: BTreeMap::new(),
            init,
        };
        for (name, lag) in lags {
            node.try_set_lag(name, lag)?;
        }
        Ok(node)
    }
}

impl UnitNode {
    /// Look up the default node by `desc.unit`, just as on deserialization.
    /// All other fields come from [`crate::UNITS`].
    ///
    /// # Panics
    ///
    /// Panics if `desc.unit` is unknown. Use [`Self::from_unit`] for a fallible lookup.
    pub fn from_desc(desc: &'static UnitDesc) -> Self {
        Self::from_unit(desc.unit).unwrap_or_else(|| panic!("unknown plyphon unit `{}`", desc.unit))
    }

    /// Look up the default node by plyphon unit name. Return `None` for unknown units.
    pub fn from_unit(unit: &str) -> Option<Self> {
        unit_desc(unit).map(Self::from_table_row)
    }

    /// Build a default node from a row taken directly from [`crate::UNITS`].
    pub(crate) fn from_table_row(desc: &'static UnitDesc) -> Self {
        UnitNode {
            desc,
            rate: None,
            lags: BTreeMap::new(),
            init: BTreeMap::new(),
        }
    }

    /// The plyphon unit name this node wraps, for example `"LPF"`.
    pub fn unit(&self) -> &str {
        self.desc.unit
    }

    /// The node's descriptor row.
    pub fn desc(&self) -> &'static UnitDesc {
        self.desc
    }

    /// The ugen rate, `ar` or `kr`, the unit runs at.
    pub fn rate(&self) -> NodeRate {
        self.rate.unwrap_or_else(|| self.desc().default_rate())
    }

    /// Set the ugen rate. It is structural and affects the content address.
    /// The default rate of the row removes the entry, which is the canonical
    /// form. A fixed-rate row ignores the call.
    pub fn set_rate(&mut self, rate: NodeRate) {
        let desc = self.desc();
        self.rate = match desc.rate {
            UnitRate::Fixed(_) => None,
            UnitRate::Any => Some(rate).filter(|r| *r != desc.default_rate()),
        };
    }

    /// The `name`d hybrid param's smoothing lag in seconds. `0.0` is none.
    pub fn lag(&self, name: &str) -> f32 {
        self.lags.get(name).copied().unwrap_or(0.0)
    }

    /// Set the smoothing lag of a hybrid param in seconds. A positive lag
    /// bakes a `LagControl` into the synthdef and changes the content address.
    /// Zero removes the entry. An unknown param or a negative or non-finite
    /// lag leaves the node unchanged and logs a warning.
    pub fn set_lag(&mut self, name: &str, lag: f32) {
        if let Err(err) = self.try_set_lag(name.into(), lag) {
            log::warn!("{err}");
        }
    }

    fn try_set_lag(&mut self, name: String, lag: f32) -> Result<(), InvalidUnitNode> {
        let unit = self.unit();
        if !self.desc.hybrid_params().any(|(n, _)| n == name) {
            return Err(InvalidUnitNode(format!(
                "unit `{unit}` has no hybrid param `{name}` to lag"
            )));
        }
        if !lag.is_finite() || lag < 0.0 {
            return Err(InvalidUnitNode(format!(
                "unit `{unit}` needs a finite non-negative lag for `{name}`, got {lag}"
            )));
        }
        if lag == 0.0 {
            self.lags.remove(&name);
        } else {
            self.lags.insert(name, lag);
        }
        Ok(())
    }

    /// The `name`d init-only value, or the descriptor default when unset.
    pub fn init_value(&self, name: &str) -> f32 {
        self.init
            .get(name)
            .copied()
            .or_else(|| self.desc().init_default(name))
            .unwrap_or(0.0)
    }

    /// Set the `name`d init-only value. It is structural and affects the
    /// content address, since it is baked into the def as a constant. The
    /// descriptor default removes the entry, the canonical form.
    pub fn set_init(&mut self, name: &str, value: f32) {
        match self.desc().init_default(name) {
            Some(default) if default.to_bits() == value.to_bits() => {
                self.init.remove(name);
            }
            Some(_) => {
                self.init.insert(name.to_string(), value);
            }
            // No such init entry, nothing to set.
            None => (),
        }
    }

    /// The init-only channel count `name`, rounded and clamped to `1..=max`.
    fn channels_value(&self, name: &str, max: usize) -> usize {
        (self.init_value(name).round().max(1.0) as usize).min(max.max(1))
    }

    /// The Steel placeholder of the node's expr. This is one non-numeric
    /// value per dsp output, or one value for a node with no outputs.
    fn output_placeholder(&self) -> String {
        match self.desc().outputs.len() {
            0 | 1 => "'()".to_string(),
            n => format!("(list {})", vec!["'()"; n].join(" ")),
        }
    }
}

impl PartialEq for UnitNode {
    fn eq(&self, other: &Self) -> bool {
        fn bits(map: &BTreeMap<String, f32>) -> impl Iterator<Item = (&String, u32)> {
            map.iter().map(|(k, v)| (k, v.to_bits()))
        }
        self.unit() == other.unit()
            && self.rate == other.rate
            && bits(&self.lags).eq(bits(&other.lags))
            && bits(&self.init).eq(bits(&other.init))
    }
}

impl Eq for UnitNode {}

impl Hash for UnitNode {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.unit().hash(state);
        self.rate.hash(state);
        for (name, v) in &self.lags {
            name.hash(state);
            v.to_bits().hash(state);
        }
        for (name, v) in &self.init {
            name.hash(state);
            v.to_bits().hash(state);
        }
    }
}

impl gantz_nodedef::NodeDef for UnitNode {
    const TAG: &'static str = <Self as NodeTag>::TAG;

    fn meta(&self) -> Meta {
        let desc = self.desc();
        Meta {
            name: desc.keyword.into(),
            description: desc.doc.into(),
            inputs: desc.n_sockets(),
            outputs: desc.outputs.len(),
            // Hybrid param values live in keyed state.
            stateful: desc.hybrid_params().next().is_some(),
            ..Meta::default()
        }
    }

    fn expr(&self, ctx: ExprArgs<'_>) -> Result<String, String> {
        // Steel-inert bar the hybrid inputs. A connected number is written
        // into the param's keyed state and the DSP runtime applies it via
        // `set_control`. The `number?` guard ignores a dsp source's
        // non-numeric placeholder. See `control_inputs_expr`.
        let hybrids: Vec<(usize, &str)> = self.desc().hybrid_sockets().collect();
        Ok(control_inputs_expr(
            &ctx,
            &hybrids,
            &self.output_placeholder(),
        ))
    }

    fn init_state(&self) -> Option<Datum> {
        let defaults: Vec<(&str, f64)> = self
            .desc()
            .hybrid_params()
            .map(|(name, default)| (name, default as f64))
            .collect();
        (!defaults.is_empty()).then(|| params_state(&defaults))
    }

    fn view(&self) -> View {
        let desc = self.desc();
        let inputs = desc.sockets().filter_map(socket_doc).collect();
        let outputs = desc.outputs.iter().map(|d| doc("signal", *d)).collect();
        let mut rows = vec![];
        for entry in desc.inputs {
            match entry {
                // Param values live in keyed state. Lags are structural.
                In::Param {
                    name,
                    header,
                    min,
                    max,
                    suffix,
                    ..
                } => {
                    let at = vec![name.to_string(), crate::param::VALUE.to_string()];
                    let range = [*min, *max];
                    rows.push(param_row(name, header, at, range, suffix, self.lag(name)));
                }
                // Init-only values are baked into the def as constants, so an
                // edit is structural and re-derives.
                In::Init { name, doc, .. } => {
                    let value = ui::Dialer {
                        step: Some(0.001),
                        tip: Some(doc.to_string()),
                        ..edit_dialer(&format!("{INIT}{name}"), self.init_value(name).into())
                    };
                    rows.push(row(name, Element::Dialer(value)));
                }
                In::Signal { .. } | In::Buffer { .. } | In::Group { .. } | In::Baked(_) => (),
            }
        }
        // The channel count sets the outputs, so an edit is structural.
        if let Emit::InitChannels { name, max, doc, .. } = desc.emit {
            let value = ui::Dialer {
                min: Some(1.0),
                max: Some(max as f64),
                step: Some(0.05),
                precision: Some(0),
                tip: Some(doc.to_string()),
                ..edit_dialer(&format!("{INIT}{name}"), self.init_value(name).into())
            };
            rows.push(row(name, Element::Dialer(value)));
        }
        // A fixed-rate row has no rate to choose.
        if desc.rate == UnitRate::Any {
            rows.push(rate_row(self.rate()));
        }
        View {
            inputs,
            outputs,
            rows,
            hide_state: desc.hybrid_params().next().is_some(),
            ..View::default()
        }
    }

    fn edit(&self, edit: &str, value: &Datum) -> Option<Self> {
        let mut node = self.clone();
        if let Some(name) = edit.strip_prefix(LAG) {
            let lag = value
                .as_f64()
                .filter(|v| v.is_finite() && *v >= 0.0)?
                .min(MAX_LAG.into());
            node.try_set_lag(name.into(), lag as f32).ok()?;
        } else if let Some(name) = edit.strip_prefix(INIT) {
            let value = value.as_f64().filter(|v| v.is_finite())? as f32;
            let value = match self.desc().emit {
                Emit::InitChannels {
                    name: channels,
                    max,
                    ..
                } if channels == name => value.round().clamp(1.0, max as f32),
                _ => value,
            };
            node.set_init(name, value);
        } else if edit == RATE {
            node.set_rate(edit_rate(value)?);
        } else {
            return None;
        }
        Some(node)
    }
}

fn serialize_unit_name<S: serde::Serializer>(desc: &UnitDesc, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(desc.unit)
}

/// The doc of a socket of a unit's descriptor row.
fn socket_doc(socket: &In) -> Option<SocketDoc> {
    match socket {
        In::Signal { doc: d, .. } | In::Group { doc: d, .. } => Some(doc("signal", *d)),
        In::Param { doc: d, .. } => Some(param_doc(d)),
        In::Buffer { doc: d, access, .. } => {
            let note = match access {
                BufferAccess::Read => "a `~sample` or `~buffer`",
                BufferAccess::Write => "a `~buffer`. The unit writes it",
            };
            Some(doc("buffer", format!("{d} - {note}")))
        }
        In::Baked(_) | In::Init { .. } => None,
    }
}

/// Channel `c`'s wire of a connected input. Mono broadcasts its only channel
/// across the whole group. A narrower multi-channel signal contributes
/// silence past its width, per the [`Signal`] group conventions.
pub(crate) fn channel_select(signal: &Signal, c: usize) -> InputRef {
    match signal.width() {
        1 => signal.channel(0).expect("a `Signal` is never empty"),
        _ => signal.channel(c).unwrap_or(InputRef::Constant(0.0)),
    }
}

/// How one plyphon input of the emitted units is fed, resolved once per node.
/// Params are shared across the channel group. Wires select per channel.
enum Feed {
    /// A connected socket's signal.
    Wire(Signal),
    /// An unconnected hybrid input's shared control param.
    Param(u32),
    /// A constant. This is silence for an unconnected signal input, `-1` for
    /// an unresolved buffer, a baked value or an init-only value.
    Const(f32),
    /// A group socket's signal, `None` when unconnected. It feeds one
    /// trailing input per channel.
    Group(Option<Signal>),
}

/// A buffer socket that resolved to a buffer source.
struct ResolvedBuffer {
    /// The [`In::Buffer`] entry's name.
    name: &'static str,
    /// The bufnum wire.
    bufnum: InputRef,
    /// Whether the unit writes the buffer.
    access: BufferAccess,
    /// The buffer's channel count.
    channels: usize,
}

impl NodeDsp for UnitNode {
    fn n_dsp_inputs(&self) -> usize {
        // Every socket is a dsp input.
        self.desc().n_sockets()
    }

    fn n_dsp_outputs(&self) -> usize {
        self.desc().outputs.len()
    }

    fn is_buffer_input(&self, input: usize) -> bool {
        self.desc().is_buffer_socket(input)
    }

    fn is_writer(&self) -> bool {
        self.desc().emit == Emit::Sink
    }

    fn ugens(&self, path: &[usize], inputs: &[Option<Signal>], b: &mut DspBuilder) -> Vec<Signal> {
        let desc = self.desc();
        // Resolve each plyphon input's feed once. Connected sockets keep their
        // signal. Unconnected hybrids get one shared control param, broadcast
        // across the group. A buffer socket gets its source's bufnum, or `-1`.
        // Everything else is a constant.
        let mut sockets = 0..;
        let mut buffers: Vec<ResolvedBuffer> = Vec::new();
        let feeds: Vec<Feed> = desc
            .inputs
            .iter()
            .map(|entry| match entry {
                In::Signal { .. } => {
                    let socket = sockets.next().expect("infinite range");
                    match inputs.get(socket).cloned().flatten() {
                        Some(signal) => Feed::Wire(signal),
                        None => Feed::Const(0.0),
                    }
                }
                In::Param { name, default, .. } => {
                    let socket = sockets.next().expect("infinite range");
                    match inputs.get(socket).cloned().flatten() {
                        Some(signal) => Feed::Wire(signal),
                        None => {
                            let param =
                                plyphon_param(param_name(path, name), *default, self.lag(name));
                            Feed::Param(b.push_param_keyed(path, name, param))
                        }
                    }
                }
                In::Buffer { name, access, .. } => {
                    let socket = sockets.next().expect("infinite range");
                    let input = inputs.get(socket).and_then(Option::as_ref);
                    match b.buffer_input(input, *access) {
                        Some((bufnum, binding)) => {
                            buffers.push(ResolvedBuffer {
                                name,
                                bufnum,
                                access: *access,
                                channels: binding.channels,
                            });
                            Feed::Wire(Signal::mono(bufnum))
                        }
                        None => Feed::Const(-1.0),
                    }
                }
                In::Group { .. } => {
                    let socket = sockets.next().expect("infinite range");
                    Feed::Group(inputs.get(socket).cloned().flatten())
                }
                In::Baked(v) => Feed::Const(*v),
                In::Init { name, default, .. } => {
                    Feed::Const(self.init.get(*name).copied().unwrap_or(*default))
                }
            })
            .collect();
        let buffer = |name: &str| buffers.iter().find(|r| r.name == name);
        // A group feeds as many channels as the buffer it writes.
        let write_channels = buffers
            .iter()
            .find(|r| r.access == BufferAccess::Write)
            .map(|r| r.channels);
        // The input to scale by its buffer's rate, and that buffer's bufnum.
        let scale = desc.rate_scale.and_then(|rs| {
            let ix = desc
                .inputs
                .iter()
                .position(|e| e.name() == Some(rs.input))?;
            Some((ix, buffer(rs.buffer)?.bufnum))
        });
        // The inputs of the unit for channel `c`, in plyphon order.
        let unit_inputs = |b: &mut DspBuilder, c: usize| -> Vec<InputRef> {
            let mut ins = Vec::with_capacity(feeds.len());
            for (ix, feed) in feeds.iter().enumerate() {
                let input = match feed {
                    Feed::Wire(signal) => channel_select(signal, c),
                    Feed::Param(p) => InputRef::Param(*p),
                    Feed::Const(v) => InputRef::Constant(*v),
                    Feed::Group(signal) => {
                        let width = write_channels
                            .or(signal.as_ref().map(Signal::width))
                            .unwrap_or(1);
                        ins.extend((0..width).map(|ch| match signal {
                            Some(signal) => channel_select(signal, ch),
                            None => InputRef::Constant(0.0),
                        }));
                        continue;
                    }
                };
                ins.push(match scale {
                    Some((six, bufnum)) if six == ix => b.rate_scaled(bufnum, input),
                    _ => input,
                });
            }
            ins
        };
        let spec = |inputs: Vec<InputRef>, num_outputs: usize| UnitSpec {
            name: desc.emitted_unit().to_string(),
            rate: self.rate().to_plyphon(),
            inputs,
            num_outputs,
            special_index: desc.special_index(),
        };
        let unit_outputs = |unit: u32, n: usize| -> Signal {
            (0..n as u32)
                .map(|output| InputRef::Unit { unit, output })
                .collect()
        };
        match desc.emit {
            Emit::Expand => {
                // One unit per channel of the widest connected input, or a
                // single unit when nothing is connected. Output port `j`
                // groups every channel unit's `j`th output.
                let width = inputs
                    .iter()
                    .flatten()
                    .map(Signal::width)
                    .max()
                    .unwrap_or(1);
                let units: Vec<u32> = (0..width)
                    .map(|c| {
                        let ins = unit_inputs(b, c);
                        b.push_unit(spec(ins, desc.outputs.len()))
                    })
                    .collect();
                (0..desc.outputs.len() as u32)
                    .map(|output| {
                        units
                            .iter()
                            .map(|&unit| InputRef::Unit { unit, output })
                            .collect()
                    })
                    .collect()
            }
            Emit::Single => {
                let ins = unit_inputs(b, 0);
                let unit = b.push_unit(spec(ins, desc.outputs.len()));
                (0..desc.outputs.len() as u32)
                    .map(|output| Signal::mono(InputRef::Unit { unit, output }))
                    .collect()
            }
            Emit::BufferChannels { socket } => {
                let n = buffer(socket).map_or(1, |r| r.channels);
                let ins = unit_inputs(b, 0);
                let unit = b.push_unit(spec(ins, n));
                vec![unit_outputs(unit, n)]
            }
            Emit::InitChannels { name, max, .. } => {
                let n = self.channels_value(name, max);
                let ins = unit_inputs(b, 0);
                let unit = b.push_unit(spec(ins, n));
                vec![unit_outputs(unit, n)]
            }
            Emit::Sink => {
                let ins = unit_inputs(b, 0);
                b.push_unit(spec(ins, 1));
                vec![]
            }
        }
    }
}

impl ToNodeDsp for UnitNode {
    fn to_node_dsp(&self) -> Option<&dyn NodeDsp> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gantz_core::datum::{Datum, from_datum, to_datum};

    #[test]
    fn from_desc_uses_the_canonical_row_before_and_after_serialization() {
        static ALT: UnitDesc = UnitDesc {
            inputs: &[],
            ..crate::UNITS[0]
        };
        let node = UnitNode::from_desc(&ALT);
        assert!(std::ptr::eq(node.desc(), &crate::UNITS[0]));
        assert_eq!(node.n_dsp_inputs(), crate::UNITS[0].n_sockets());
        let wire = to_datum(&node).unwrap();
        assert_eq!(wire, unit_datum(ALT.unit, None));
        let back: UnitNode = from_datum(wire).unwrap();
        assert!(std::ptr::eq(back.desc(), &crate::UNITS[0]));
        assert_eq!(node, back);
    }

    #[test]
    fn serde_round_trips() {
        let mut node = UnitNode::from_unit("CombC").expect("CombC row");
        node.set_rate(NodeRate::Control);
        node.set_lag("delay", 0.02);
        node.set_init("maxdelay", 0.5);
        let ron = ron::to_string(&node).expect("serialize");
        let back: UnitNode = ron::from_str(&ron).expect("deserialize");
        assert_eq!(node, back);
    }

    // `~mul` heads its `b` row `factor`, and the value and the lag still key
    // on `b`, so stored state and lags keep their meaning.
    #[test]
    fn a_row_header_keeps_the_param_keys() {
        let node = UnitNode::from_unit("Mul").expect("Mul row");
        let view = gantz_nodedef::NodeDef::view(&node);
        let row = view.rows.iter().find(|r| r.label == "factor");
        let Some(Element::Row(ui::Row { children, .. })) = row.map(|r| &r.ui) else {
            panic!("no factor row: {:?}", view.rows);
        };
        let [Element::Dialer(value), Element::Dialer(lag)] = children.as_slice() else {
            panic!("children: {children:?}");
        };
        let at = vec!["b".to_string(), crate::param::VALUE.to_string()];
        assert_eq!(value.at, Some(ui::At(at)));
        assert_eq!(lag.on, Some(ui::Edit(format!("{LAG}b"))));
    }

    #[test]
    #[should_panic(expected = "unknown plyphon unit `NoSuchUnit`")]
    fn from_desc_rejects_unknown_units() {
        static UNKNOWN: UnitDesc = UnitDesc {
            unit: "NoSuchUnit",
            ..crate::UNITS[0]
        };
        UnitNode::from_desc(&UNKNOWN);
    }

    #[test]
    fn unknown_unit_fails_to_deserialize() {
        let err = ron::from_str::<UnitNode>(r#"(unit: "NoSuchUnit")"#).unwrap_err();
        assert!(err.to_string().contains("unknown plyphon unit"), "{err}");
    }

    #[test]
    fn unknown_lag_and_init_keys_are_rejected() {
        assert!(ron::from_str::<UnitNode>(r#"(unit: "LPF", lags: {"nope": 0.1})"#).is_err());
        assert!(ron::from_str::<UnitNode>(r#"(unit: "LPF", init: {"nope": 0.1})"#).is_err());
        let mut node = UnitNode::from_unit("LPF").unwrap();
        node.set_lag("nope", 0.1);
        assert_eq!(to_datum(&node).unwrap(), unit_datum("LPF", None));
    }

    fn sine_with_lag(lag: f32) -> Datum {
        let lags = Datum::Map(vec![("freq".into(), Datum::F64(lag.into()))]);
        Datum::Map(vec![
            ("unit".into(), Datum::Str("SinOsc".into())),
            ("lags".into(), lags),
        ])
    }

    fn freq_control_lag(node: &UnitNode) -> Option<f32> {
        let mut builder = DspBuilder::new(1);
        node.ugens(&[0], &[], &mut builder);
        let def = builder.finish("sine").def;
        def.params
            .iter()
            .find(|p| p.name == "0/freq")
            .expect("freq control")
            .lag
    }

    #[test]
    fn smoothing_lag_round_trips_and_zero_removes_it() {
        let mut node = UnitNode::from_unit("SinOsc").unwrap();
        node.set_lag("freq", 0.25);
        let wire = sine_with_lag(0.25);
        assert_eq!(to_datum(&node).unwrap(), wire);
        let back: UnitNode = from_datum(wire).unwrap();
        assert_eq!(back, node);
        assert_eq!(freq_control_lag(&back), Some(0.25));

        node.set_lag("freq", 0.0);
        assert_eq!(to_datum(&node).unwrap(), unit_datum("SinOsc", None));
        assert_eq!(from_datum::<UnitNode>(sine_with_lag(0.0)).unwrap(), node);
        assert_eq!(freq_control_lag(&node), None);
    }

    #[test]
    fn a_negative_edit_that_rounds_to_zero_cannot_clear_a_lag() {
        use gantz_nodedef::NodeDef;
        let node: UnitNode = from_datum(sine_with_lag(0.25)).unwrap();
        let tiny = Datum::F64(-f64::MIN_POSITIVE);
        assert!(node.edit("lag:freq", &tiny).is_none());
        let cleared = node.edit("lag:freq", &Datum::F64(0.0)).unwrap();
        assert_eq!(freq_control_lag(&cleared), None);
    }

    #[test]
    fn invalid_lags_fail_to_decode_and_leave_existing_controls_unchanged() {
        let mut node: UnitNode = from_datum(sine_with_lag(0.25)).unwrap();
        for lag in [-1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let err = from_datum::<UnitNode>(sine_with_lag(lag))
                .unwrap_err()
                .to_string();
            assert!(
                err.contains("SinOsc") && err.contains("freq") && err.contains("lag"),
                "{err}"
            );
            assert!(
                gantz_nodedef::NodeDef::edit(&node, "lag:freq", &Datum::F64(lag.into())).is_none()
            );
            node.set_lag("freq", lag);
            assert_eq!(to_datum(&node).unwrap(), sine_with_lag(0.25));
            assert_eq!(freq_control_lag(&node), Some(0.25));
        }
    }

    #[test]
    fn defaulted_entries_normalise_to_absence() {
        // A zero lag and a default init value are non-canonical spellings of
        // unset. Deserialization must land on the canonical node.
        let node: UnitNode =
            ron::from_str(r#"(unit: "CombC", lags: {"delay": 0.0}, init: {"maxdelay": 0.2})"#)
                .expect("deserialize");
        assert_eq!(node, UnitNode::from_unit("CombC").expect("CombC row"));
        // The setters keep the same invariant.
        let mut node = UnitNode::from_unit("CombC").expect("CombC row");
        node.set_lag("delay", 0.02);
        node.set_lag("delay", 0.0);
        node.set_init("maxdelay", 0.5);
        node.set_init("maxdelay", 0.2);
        assert_eq!(node, UnitNode::from_unit("CombC").expect("CombC row"));
        // An explicit default rate is also a non-canonical form.
        let node: UnitNode = from_datum(unit_datum("CombC", Some("ar"))).expect("deserialize");
        assert_eq!(node, UnitNode::from_unit("CombC").expect("CombC row"));
        let mut node = UnitNode::from_unit("CombC").expect("CombC row");
        node.set_rate(NodeRate::Control);
        node.set_rate(NodeRate::Audio);
        assert_eq!(node, UnitNode::from_unit("CombC").expect("CombC row"));
    }

    /// A `Unit` datum in the content-address form, with an optional `rate`.
    fn unit_datum(unit: &str, rate: Option<&str>) -> Datum {
        let mut fields = vec![("unit".to_string(), Datum::Str(unit.to_string()))];
        if let Some(rate) = rate {
            fields.push(("rate".to_string(), Datum::Str(rate.to_string())));
        }
        Datum::Map(fields)
    }

    /// The content-address form of the rate must not change, because the
    /// address includes it. A default rate is absent. A control rate is
    /// `"kr"`.
    #[test]
    fn rate_wire_form_is_stable() {
        let mut node = UnitNode::from_unit("SinOsc").expect("SinOsc row");
        assert_eq!(to_datum(&node).unwrap(), unit_datum("SinOsc", None));
        node.set_rate(NodeRate::Control);
        assert_eq!(to_datum(&node).unwrap(), unit_datum("SinOsc", Some("kr")));
        // A fixed-rate row serializes bare at its fixed rate.
        let node = UnitNode::from_unit("A2K").expect("A2K row");
        assert_eq!(node.rate(), NodeRate::Control);
        assert_eq!(to_datum(&node).unwrap(), unit_datum("A2K", None));
    }

    /// Node identity is the erased data-layer content address. A param lag
    /// and a control rate are part of it. An explicit default rate is not.
    #[test]
    fn structural_fields_key_the_content_address() {
        let content_addr = |n: &UnitNode| gantz_nodedef::node_data(n).unwrap().content_addr();
        let sinosc = || UnitNode::from_unit("SinOsc").expect("SinOsc row");
        let lag = || UnitNode::from_unit("Lag").expect("Lag row");
        let mut ar_sine = sinosc();
        ar_sine.set_rate(NodeRate::Audio);
        let mut lagged_sine = sinosc();
        lagged_sine.set_lag("freq", 0.5);
        let mut kr_sine = sinosc();
        kr_sine.set_rate(NodeRate::Control);
        let mut kr_lag = lag();
        kr_lag.set_rate(NodeRate::Control);
        for (label, a, b, same) in [
            ("an identical node", sinosc(), sinosc(), true),
            ("an explicit audio rate", sinosc(), ar_sine, true),
            ("a freq lag", sinosc(), lagged_sine, false),
            ("a control rate", sinosc(), kr_sine, false),
            ("a control rate on a lag", lag(), kr_lag, false),
        ] {
            let effect = if same { "keeps" } else { "changes" };
            assert_eq!(
                content_addr(&a) == content_addr(&b),
                same,
                "{label} {effect} the content address",
            );
        }
    }

    #[test]
    fn fixed_rate_rows_reify_bare_and_reject_the_other_rate() {
        let a2k = UnitNode::from_unit("A2K").expect("A2K row");
        // An explicit fixed rate is a non-canonical form of no rate.
        let node: UnitNode = from_datum(unit_datum("A2K", Some("kr"))).expect("deserialize");
        assert_eq!(node, a2k);
        let err = from_datum::<UnitNode>(unit_datum("A2K", Some("ar"))).unwrap_err();
        assert!(err.to_string().contains("runs at `kr` only"), "{err}");
        // The setter does nothing.
        let mut node = a2k.clone();
        node.set_rate(NodeRate::Audio);
        assert_eq!(node, a2k);
        assert_eq!(node.rate(), NodeRate::Control);
    }
}
