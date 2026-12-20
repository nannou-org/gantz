//! [`crate::NodeUi`] implementations for nodes defined in other crates.

use crate::syntax;

mod apply;
mod branch;
mod delay;
pub(crate) mod expr;
mod identity;
mod inlet;
mod list;
mod log;
mod main_bang;
pub(crate) mod named_ref;
mod outlet;

/// Fill a detached pane or size the field to the widest line in the graph.
fn code_edit(
    ui: &mut egui::Ui,
    id: egui::Id,
    code: &mut String,
    fill: bool,
    margin: egui::Margin,
    hint: &'static str,
    frame: Option<egui::Frame>,
) -> egui::Response {
    let theme = syntax::Theme::of(ui);
    let (width, rows) = if fill {
        let row_h = ui.fonts_mut(|fonts| fonts.row_height(&theme.font));
        let rows = ((ui.available_height() / row_h).floor() as usize).max(1);
        (ui.available_width(), rows)
    } else {
        (code_edit_desired_width(ui, &theme, code, margin), 1)
    };
    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap_width: f32| {
        code_galley(ui, &theme, buf.as_str(), wrap_width)
    };
    let mut edit = egui::TextEdit::multiline(code)
        .id(id)
        .code_editor()
        .font(theme.font.clone())
        .margin(margin)
        .desired_rows(rows)
        .desired_width(width)
        .hint_text(hint)
        .layouter(&mut layouter);
    if let Some(frame) = frame {
        edit = edit.frame(frame);
    }
    ui.add(edit)
}

/// The `desired_width` a syntax-highlighted code [`egui::TextEdit`] needs so its
/// widest line does not wrap.
///
/// A multiline `TextEdit` lays out its text within `desired_width` minus its
/// horizontal `margin`. This measures the same unwrapped highlighted galley the
/// editor renders and adds the margin back, plus 1px for sub-pixel rounding.
fn code_edit_desired_width(
    ui: &egui::Ui,
    theme: &syntax::Theme,
    code: &str,
    margin: egui::Margin,
) -> f32 {
    let galley = code_galley(ui, theme, code, f32::INFINITY);
    galley.rect.width().ceil() + margin.sum().x + 1.0
}

/// Scheme `code` laid out in its syntax colours and wrapped at `wrap_width`.
fn code_galley(
    ui: &egui::Ui,
    theme: &syntax::Theme,
    code: &str,
    wrap_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = syntax::job(code, syntax::Mode::Code, theme);
    job.wrap.max_width = wrap_width;
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

/// The text of an inlet or outlet node, such as `in[0] tick`. The index comes
/// first as it is the identity of the socket, and `ty` is what a reader wants
/// to know about it.
fn marker_label(name: &str, ix: usize, ty: &str) -> String {
    match ty {
        "" => format!("{name}[{ix}]"),
        ty => format!("{name}[{ix}] {ty}"),
    }
}

/// Show the type and description of an inlet or outlet `node` while the
/// pointer is over it, at once and without the usual tooltip delay. An empty
/// type or description says so.
fn marker_hover(node: &egui::Response, ty: &str, description: &str) {
    if !node.hovered() || node.ctx.input(|i| i.pointer.any_down()) {
        return;
    }
    egui::Tooltip::for_widget(node).show(|ui| {
        match ty.is_empty() {
            true => ui.weak("no type"),
            false => ui.strong(ty),
        };
        match description.is_empty() {
            true => ui.weak("no description"),
            false => ui.label(description),
        };
    });
}

#[cfg(test)]
mod tests {
    use super::{branch::BranchEdit, expr::ExprEdit, marker_label};
    use crate::test_node::replace_text;
    use gantz_core::node::{Branch, Expr};

    const SOURCE: &str = "(list 0\n      (list $a))";
    const EDITED: &str = "(list 1\n      (list $b))";

    fn edit_multiline(
        fill: bool,
        inline_margin: egui::Margin,
        mut show: impl FnMut(&mut egui::Ui, egui::Id) -> egui::Response,
    ) {
        let ctx = egui::Context::default();
        let id = egui::Id::new("editor");
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(420.0, 240.0),
            )),
            ..Default::default()
        };
        let mut size = egui::Vec2::ZERO;
        let output = ctx.run_ui(input, |ui| {
            let available = ui.available_size();
            let response = show(ui, id);
            assert_eq!(response.id, id);
            size = response.rect.size();
            if fill {
                assert!((size.x - available.x).abs() < 1.0);
                assert!(size.y >= available.y - ui.text_style_height(&egui::TextStyle::Monospace));
            }
        });
        let galley = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == SOURCE => Some(&t.galley),
                _ => None,
            })
            .unwrap();
        assert_eq!(galley.rows.len(), 2);
        if !fill {
            let width = galley.size().x.ceil() + inline_margin.sum().x + 1.0;
            assert!((size.x - width).abs() < 1.0);
        }
        ctx.memory_mut(|m| m.request_focus(id));
        let input = egui::RawInput {
            events: replace_text(EDITED),
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| {
            show(ui, id);
        });
    }

    #[test]
    fn multiline_branch_edits_keep_the_connection_masks() {
        let masks = vec!["10".parse().unwrap(), "01".parse().unwrap()];
        for fill in [false, true] {
            let mut branch = Branch::new(SOURCE, masks.clone()).unwrap();
            edit_multiline(fill, egui::Margin::symmetric(4, 2), |ui, id| {
                ui.add(BranchEdit::new(&mut branch, id).fill(fill))
            });
            assert_eq!(branch.src(), EDITED);
            assert_eq!(branch.branch_conns(), masks.as_slice());
        }
    }

    #[test]
    fn multiline_expression_edits_keep_the_output_count() {
        for fill in [false, true] {
            let mut expr = Expr::new(SOURCE).unwrap().with_outputs(2);
            edit_multiline(fill, egui::Margin::ZERO, |ui, id| {
                if !fill {
                    ExprEdit::open(ui.ctx(), id);
                }
                ui.add(ExprEdit::new(&mut expr, id).fill(fill))
            });
            assert_eq!(expr.src(), EDITED);
            assert_eq!(expr.outputs(), 2);
        }
    }

    #[test]
    fn a_marker_shows_its_index_then_its_type() {
        assert_eq!(marker_label("in", 1, "clock"), "in[1] clock");
        assert_eq!(marker_label("out", 0, ""), "out[0]");
    }
}
