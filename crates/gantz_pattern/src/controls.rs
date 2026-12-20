//! Inspector controls shared by `pat.plot` and `pat.timeline`.

use gantz_format::Datum;
use gantz_nodedef::Row;
use gantz_ui::{At, BindPath, Button, Color, Dialer, Edit, Element, Label, Rgba};
use num_rational::Ratio;
use serde::{Deserialize, Serialize};

pub(crate) enum Start {
    Any,
    NonNegative,
}

/// A colour for the channel whose key text matches `key`.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct KeyColor {
    /// A map key's text, or a list index in decimal.
    pub(crate) key: String,
    /// The channel colour.
    pub(crate) color: [u8; 4],
}

/// The step of the grid that span bounds snap to, in cycles.
pub(crate) const SPAN_STEP: Ratio<i64> = Ratio::new_raw(1, crate::mini::GRID);
/// Grey stays visible on light and dark themes when no colour is set.
const KEY_COLOR: [u8; 4] = [128, 128, 128, 255];
pub(crate) const SUMMARY: &str = "summary";

pub(crate) fn row(label: &str, ui: Element) -> Row {
    Row {
        label: label.into(),
        ui,
        lines: 1,
    }
}

pub(crate) fn hrow(children: Vec<Element>) -> Element {
    Element::Row(gantz_ui::Row {
        children,
        ..Default::default()
    })
}

pub(crate) fn summary_row() -> Row {
    row(
        "state",
        Element::Label(Label {
            text: "0 events".into(),
            bind: Some(BindPath(vec![])),
            at: Some(At(vec![SUMMARY.into()])),
            ..Label::default()
        }),
    )
}

pub(crate) fn span_row(start: Ratio<i64>, end: Ratio<i64>, start_tip: &str, end_tip: &str) -> Row {
    let dialer = |edit: &str, value: Ratio<i64>, tip: &str| {
        Element::Dialer(Dialer {
            on: Some(Edit(edit.into())),
            value: Some(to_f64(value)),
            step: Some(1.0 / 16.0),
            tip: Some(tip.into()),
            ..Dialer::default()
        })
    };
    row(
        "span",
        hrow(vec![
            dialer("start", start, start_tip),
            dialer("end", end, end_tip),
        ]),
    )
}

pub(crate) fn edit_span(
    start: &mut Ratio<i64>,
    end: &mut Ratio<i64>,
    policy: Start,
    edit: &str,
    value: &Datum,
) {
    let Some(r) = number(value).and_then(crate::mini::snap) else {
        return;
    };
    match (edit, policy) {
        ("start", Start::Any) => *start = r,
        ("start", Start::NonNegative) => *start = r.max(Ratio::from_integer(0)),
        ("end", _) => *end = r,
        _ => return,
    }
    *end = (*end).max(*start + SPAN_STEP);
}

pub(crate) fn color_row(color: Option<[u8; 4]>, tip: &str) -> Row {
    row(
        "colour",
        Element::Color(Color {
            on: Some(Edit("color".into())),
            value: color.map(Rgba),
            theme: true,
            tip: Some(tip.into()),
            ..Color::default()
        }),
    )
}

pub(crate) fn keys_row(keys: &[KeyColor]) -> Row {
    let row = |(i, kc): (usize, &KeyColor)| {
        hrow(vec![
            Element::TextInput(gantz_ui::TextInput {
                on: Some(Edit(format!("key-name-{i}"))),
                value: Some(kc.key.clone()),
                hint: Some("key".into()),
                ..gantz_ui::TextInput::default()
            }),
            Element::Color(Color {
                on: Some(Edit(format!("key-color-{i}"))),
                value: Some(Rgba(kc.color)),
                theme: false,
                tip: Some("the channel colour".into()),
                ..Color::default()
            }),
            Element::Button(Button {
                on: Some(Edit(format!("key-remove-{i}"))),
                label: Some("x".into()),
                tip: Some("remove this key colour".into()),
                ..Button::default()
            }),
        ])
    };
    let add = Element::Button(Button {
        on: Some(Edit("key-add".into())),
        label: Some("+".into()),
        tip: Some("colour a map key or list index".into()),
        ..Button::default()
    });
    let children: Vec<_> = keys.iter().enumerate().map(row).chain([add]).collect();
    Row {
        label: "keys".into(),
        lines: children.len() as u32,
        ui: Element::Col(gantz_ui::Col {
            children,
            ..Default::default()
        }),
    }
}

pub(crate) fn edit_colors(
    color: &mut Option<[u8; 4]>,
    keys: &mut Vec<KeyColor>,
    edit: &str,
    value: &Datum,
) {
    if edit == "color" {
        *color = match value {
            Datum::Str(c) => Rgba::parse(c).map(|c| c.0).or(*color),
            _ => None,
        };
        return;
    }
    if edit == "key-add" {
        keys.push(KeyColor {
            key: String::new(),
            color: color.unwrap_or(KEY_COLOR),
        });
        return;
    }
    let Some((what, ix)) = edit.rsplit_once('-') else {
        return;
    };
    let Some(ix) = ix.parse::<usize>().ok().filter(|&i| i < keys.len()) else {
        return;
    };
    match (what, value) {
        ("key-name", Datum::Str(key)) => keys[ix].key = key.clone(),
        ("key-color", Datum::Str(c)) => {
            if let Some(c) = Rgba::parse(c).map(|c| c.0) {
                keys[ix].color = c;
            }
        }
        ("key-remove", _) => {
            keys.remove(ix);
        }
        _ => (),
    }
}

/// The number that a control sent.
pub(crate) fn number(value: &Datum) -> Option<f64> {
    match value {
        Datum::F64(f) => Some(*f),
        Datum::I64(i) => Some(*i as f64),
        _ => None,
    }
}

pub(crate) fn to_f64(r: Ratio<i64>) -> f64 {
    *r.numer() as f64 / *r.denom() as f64
}
