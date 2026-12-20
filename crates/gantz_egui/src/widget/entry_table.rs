//! Shared controls and rows for the log and trace panes.
use super::{copy_menu, kit};
use egui_extras::{Column, TableBuilder};
use log::Level;
use web_time::SystemTime;

#[derive(Hash)]
pub(super) struct Row<'a> {
    pub level: Level,
    pub message: &'a str,
    pub target: &'a str,
    pub timestamp: SystemTime,
    pub count: usize,
}

#[derive(Clone)]
pub(super) struct State {
    text_filter: String,
    auto_scroll: bool,
    latest: Option<egui::Id>,
    show_time: bool,
    show_level: bool,
    show_target: bool,
    wrap_messages: bool,
}

const MESSAGE_MIN_WIDTH: f32 = 100.0;

impl State {
    // Timestamps can repeat within one tick. A full queue can also replace
    // the newest row without changing the number of visible rows.
    fn follow(&mut self, rows: &[Row<'_>]) -> bool {
        if !self.auto_scroll {
            self.latest = None;
            return false;
        }
        let latest = rows.first().map(|row| egui::Id::new((rows.len(), row)));
        std::mem::replace(&mut self.latest, latest) != latest
    }
}

impl Default for State {
    fn default() -> Self {
        Self {
            text_filter: String::new(),
            auto_scroll: true,
            latest: None,
            show_time: true,
            show_level: true,
            show_target: false,
            wrap_messages: true,
        }
    }
}

pub(super) fn controls(
    ui: &mut egui::Ui,
    id: egui::Id,
    options: &str,
    level_ui: impl FnOnce(&mut egui::Ui),
    clear: impl FnOnce(),
) -> State {
    let mut state = ui
        .data(|d| d.get_temp::<State>(id.with("state")))
        .unwrap_or_default();
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let h = ui.spacing().interact_size.y;
            let btn = ui
                .add_sized([h, h], egui::Button::new(super::OPTIONS_GLYPH))
                .on_hover_text(options);
            egui::Popup::menu(&btn)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    level_ui(ui);
                    ui.checkbox(&mut state.auto_scroll, "auto-scroll");
                    ui.checkbox(&mut state.wrap_messages, "wrap messages");
                    ui.separator();
                    ui.label("columns");
                    ui.checkbox(&mut state.show_time, "time");
                    ui.checkbox(&mut state.show_level, "level");
                    ui.checkbox(&mut state.show_target, "target");
                    ui.separator();
                    if ui.button("clear").clicked() {
                        clear();
                    }
                });
            kit::field_visuals(ui);
            egui::TextEdit::singleline(&mut state.text_filter)
                .desired_width(ui.available_width())
                .hint_text("filter logs")
                .margin(kit::FIELD_MARGIN)
                .show(ui);
        });
    });
    state
}

fn matches_filter(row: &Row<'_>, filter: &str) -> bool {
    if filter.is_empty() {
        return true;
    }
    let hay = format!("{} {}", row.message, row.target).to_lowercase();
    filter.split_whitespace().all(|term| hay.contains(term))
}

pub(super) fn show<'a>(
    ui: &mut egui::Ui,
    id: egui::Id,
    mut state: State,
    entries: impl DoubleEndedIterator<Item = Row<'a>>,
    mut target_ui: impl FnMut(&mut egui::Ui, egui::Color32, &str),
) {
    let filter = state.text_filter.to_lowercase();
    let rows: Vec<_> = entries
        .rev()
        .filter(|row| matches_filter(row, &filter))
        .collect();
    let copy_id = id.with("copy");
    copy_menu::keep(ui, copy_id);
    ui.spacing_mut().item_spacing.x = 14.0;
    let table_w = table_width(ui);
    let mut table = TableBuilder::new(ui)
        .id_salt(id)
        .cell_layout(egui::Layout::left_to_right(egui::Align::TOP));
    if state.follow(&rows) {
        table = table.vertical_scroll_offset(0.0);
    }
    if state.show_time {
        table = table.column(Column::auto());
    }
    if state.show_level {
        table = table.column(Column::auto());
    }
    if state.show_target {
        table = table.column(Column::auto().at_least(80.0));
    }
    table
        .column(Column::remainder().at_least(MESSAGE_MIN_WIDTH).clip(true))
        .body(|mut body| {
            let spacing = body.ui_mut().spacing().item_spacing.x;
            let width = message_width(table_w, body.widths(), spacing);
            let ui = body.ui_mut();
            let font = egui::TextStyle::Body.resolve(ui.style());
            let text = ui.visuals().text_color();
            let strong = ui.visuals().strong_text_color();
            let now = SystemTime::now();
            let layouts: Vec<_> = rows
                .iter()
                .map(|entry| {
                    let freshness = freshness(now, entry.timestamp);
                    let color = text.lerp_to_gamma(strong, freshness);
                    let galley = message_galley(
                        ui.painter(),
                        &font,
                        width,
                        state.wrap_messages,
                        color,
                        entry,
                    );
                    (color, galley, freshness)
                })
                .collect();
            let heights = layouts
                .iter()
                .map(|(_, galley, _)| galley.size().y.max(18.0));
            body.heterogeneous_rows(heights, |mut row| {
                let entry = &rows[row.index()];
                let (color, galley, freshness) = &layouts[row.index()];
                if state.show_time {
                    row.col(|ui| copy_menu::menu(&time_label(ui, entry.timestamp), copy_id));
                }
                if state.show_level {
                    row.col(|ui| copy_menu::menu(&level_label(ui, entry.level), copy_id));
                }
                if state.show_target {
                    row.col(|ui| target_ui(ui, *color, entry.target));
                }
                row.col(|ui| copy_menu::menu(&message_label(ui, entry, galley.clone()), copy_id));
                if *freshness > 0.0 {
                    row.response().ctx.request_repaint();
                }
            });
        });
    ui.data_mut(|d| d.insert_temp(id.with("state"), state));
}

fn message_label(
    ui: &mut egui::Ui,
    entry: &Row<'_>,
    galley: std::sync::Arc<egui::Galley>,
) -> egui::Response {
    let res = ui.add(egui::Label::new(galley).show_tooltip_when_elided(false));
    if entry.count > 1 {
        res.on_hover_text(format!("{}\n\n{} in a row", entry.message, entry.count))
    } else {
        res.on_hover_text(entry.message)
    }
}

fn time_label(ui: &mut egui::Ui, timestamp: SystemTime) -> egui::Response {
    let t = crate::system_time_from_web(timestamp).expect("failed to convert");
    ui.weak(super::format_local_time(t))
        .on_hover_text(super::format_local_datetime(t))
}

fn level_label(ui: &mut egui::Ui, level: Level) -> egui::Response {
    let visuals = ui.visuals();
    let (color, text) = match level {
        Level::Error => (visuals.error_fg_color, "error"),
        Level::Warn => (visuals.warn_fg_color, "warn"),
        Level::Info => (visuals.text_color(), "info"),
        Level::Debug => (visuals.weak_text_color(), "debug"),
        Level::Trace => (visuals.weak_text_color(), "trace"),
    };
    ui.colored_label(color, text)
}

fn freshness(now: SystemTime, timestamp: SystemTime) -> f32 {
    now.duration_since(timestamp)
        .map_or(0.0, |age| (1.0 - age.as_secs_f32()).max(0.0).powi(3))
}

/// The width that a log table in `ui` lays its columns out across. See
/// [`message_width`].
fn table_width(ui: &egui::Ui) -> f32 {
    ui.available_rect_before_wrap().width() - ui.spacing().scroll.allocated_width()
}

/// The width of a log table's trailing message column: what the table's
/// `table_width` leaves after its other columns and the `spacing` between
/// them. It does not come from the column's own width, which an egui table
/// never shrinks below the widest message of the last pass. A message laid
/// out at that width would hold the column wide as its pane narrows.
fn message_width(table_width: f32, widths: &[f32], spacing: f32) -> f32 {
    let others = widths.split_last().map_or(0.0, |(_, others)| {
        others.iter().sum::<f32>() + spacing * others.len() as f32
    });
    (table_width - others).max(MESSAGE_MIN_WIDTH)
}

/// Lay out a log message at `width`. Wrap it or truncate it with an ellipsis.
/// Prefix repeated messages with a dim `×count`.
fn message_galley(
    painter: &egui::Painter,
    font: &egui::FontId,
    width: f32,
    wrap: bool,
    color: egui::Color32,
    entry: &Row<'_>,
) -> std::sync::Arc<egui::Galley> {
    use egui::text::{LayoutJob, TextFormat};
    let mut job = LayoutJob {
        wrap: if wrap {
            egui::text::TextWrapping::wrap_at_width(width)
        } else {
            egui::text::TextWrapping::truncate_at_width(width)
        },
        ..Default::default()
    };
    if entry.count > 1 {
        let format = TextFormat::simple(font.clone(), color.gamma_multiply(0.7));
        job.append(&format!("×{} ", entry.count), 0.0, format);
    }
    job.append(entry.message, 0.0, TextFormat::simple(font.clone(), color));
    painter.layout_job(job)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget::log_view::{LogView, Logger};
    use egui::{Event, Id};

    const MESSAGE: &str = "A long message that wraps onto several lines in a narrow pane";

    #[test]
    fn following_detects_same_tick_messages_and_resumes_at_the_latest_row() {
        let mut state = State::default();
        let timestamp = SystemTime::now();
        let row = |message, count| Row {
            level: Level::Info,
            message,
            target: "test",
            timestamp,
            count,
        };
        assert!(state.follow(&[row("a", 1)]));
        assert!(!state.follow(&[row("a", 1)]));
        assert!(state.follow(&[row("a", 2)]));
        assert!(state.follow(&[row("b", 1)]));
        assert!(state.follow(&[row("b", 1), row("c", 1), row("b", 1)]));
        state.auto_scroll = false;
        assert!(!state.follow(&[row("d", 1)]));
        state.auto_scroll = true;
        assert!(state.follow(&[row("d", 1)]));
    }

    #[test]
    fn log_view_filters_wraps_and_copies() {
        let logger = Logger::default();
        for (level, message) in [
            (Level::Info, MESSAGE),
            (Level::Info, MESSAGE),
            (Level::Info, "unrelated"),
            (Level::Debug, "hidden message"),
        ] {
            log::Log::log(
                &logger,
                &log::Record::builder()
                    .level(level)
                    .target("test")
                    .args(format_args!("{message}"))
                    .build(),
            );
        }
        check_view(|ui, id| {
            ui.data_mut(|d| d.insert_temp(id.with("level_filter"), log::LevelFilter::Info));
            LogView::new(id, logger.clone()).show(ui);
        });
    }

    #[cfg(feature = "tracing")]
    #[test]
    fn trace_view_filters_wraps_and_copies() {
        use crate::widget::trace_view::{TraceCapture, TraceView};
        use tracing_subscriber::prelude::*;
        let capture = TraceCapture::default();
        let subscriber = tracing_subscriber::registry().with(capture.clone().layer());
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(target: "test", "{MESSAGE}");
            tracing::info!(target: "test", "{MESSAGE}");
            tracing::info!(target: "test", "unrelated");
            tracing::debug!(target: "test", "hidden message");
        });
        check_view(|ui, id| {
            TraceView::new(
                id,
                capture.clone(),
                tracing::level_filters::LevelFilter::INFO,
            )
            .show(ui);
        });
    }

    fn check_view(mut show: impl FnMut(&mut egui::Ui, Id)) {
        let ctx = egui::Context::default();
        let id = Id::new("pane");
        let state = State {
            text_filter: "TEST  Message".into(),
            show_time: false,
            show_level: false,
            ..Default::default()
        };
        ctx.data_mut(|d| d.insert_temp(id.with("state"), state));
        let mut frame = |events| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(180.0, 300.0),
                )),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| show(ui, id))
        };
        let expected = format!("×2 {MESSAGE}");
        let output = frame(vec![]);
        let mut texts = output.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t),
            _ => None,
        });
        assert!(
            !texts
                .clone()
                .any(|t| matches!(t.galley.text(), "unrelated" | "hidden message"))
        );
        let label = texts.find(|t| t.galley.text() == expected).unwrap();
        assert!(label.galley.rows.len() > 1);

        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let from = label.pos + egui::vec2(1.0, 4.0);
        let to = label.pos + label.galley.size() - egui::vec2(1.0, 4.0);
        frame(vec![Event::PointerMoved(from)]);
        frame(vec![button(from, true)]);
        frame(vec![Event::PointerMoved(to)]);
        frame(vec![button(to, false)]);
        let output = frame(vec![Event::Copy]);
        assert!(output.platform_output.commands.iter().any(|command| {
            matches!(command, egui::OutputCommand::CopyText(text) if text == &expected)
        }));
    }
}
