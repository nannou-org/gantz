use super::entry_table;
use gantz_core::node;
use log::{Level, Metadata, Record};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};
use web_time::SystemTime;

/// A table presenting the log entries.
pub struct LogView<'a> {
    logger: Logger,
    id: egui::Id,
    /// Labels for entries whose target identifies an emitting node, keyed by
    /// node path. See `gantz_io::log::log_target`.
    node_labels: Option<&'a HashMap<Vec<node::Id>, String>>,
}

/// The response returned by [`LogView::show`].
#[derive(Default)]
pub struct LogViewResponse {
    /// The node path of a clicked gantz-target entry, for navigation.
    pub clicked_path: Option<Vec<node::Id>>,
}

#[derive(Clone)]
pub struct LogEntry {
    pub level: Level,
    pub message: String,
    pub target: String,
    pub timestamp: SystemTime,
    /// The number of consecutive occurrences of this entry.
    pub count: usize,
}

impl crate::widget::RunEntry for LogEntry {
    fn continues(&self, other: &Self) -> bool {
        self.level == other.level && self.message == other.message && self.target == other.target
    }

    fn merge(&mut self, other: Self) {
        self.count += other.count;
        self.timestamp = other.timestamp;
    }
}

#[derive(Clone)]
pub struct Logger {
    entries: Arc<Mutex<VecDeque<LogEntry>>>,
    max_entries: usize,
}

impl Logger {
    pub const DEFAULT_MAX_ENTRIES: usize = 1_000;

    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: Arc::new(Mutex::new(VecDeque::new())),
            max_entries,
        }
    }

    pub fn get_entries(&self) -> Vec<LogEntry> {
        self.entries.lock().unwrap().iter().cloned().collect()
    }

    /// Call `f` with the entries, oldest first, without cloning them.
    pub fn with_entries<R>(&self, f: impl FnOnce(&VecDeque<LogEntry>) -> R) -> R {
        f(&self.entries.lock().unwrap())
    }

    pub fn clear(&self) {
        self.entries.lock().unwrap().clear();
    }
}

impl Default for Logger {
    fn default() -> Self {
        Self::new(Self::DEFAULT_MAX_ENTRIES)
    }
}

impl log::Log for Logger {
    fn enabled(&self, _metadata: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        let entry = LogEntry {
            level: record.level(),
            message: record.args().to_string(),
            target: record.target().to_string(),
            timestamp: SystemTime::now(),
            count: 1,
        };

        let mut entries = self.entries.lock().unwrap();
        crate::widget::push_entry(&mut entries, self.max_entries, entry);
    }

    fn flush(&self) {}
}

impl<'a> LogView<'a> {
    pub fn new(id: egui::Id, logger: Logger) -> Self {
        Self {
            logger,
            id,
            node_labels: None,
        }
    }

    /// Provide node labels for gantz-target entries. Their target cells then
    /// show `label (path)` and become clickable for navigation.
    pub fn node_labels(mut self, labels: &'a HashMap<Vec<node::Id>, String>) -> Self {
        self.node_labels = Some(labels);
        self
    }

    pub fn show(&mut self, ui: &mut egui::Ui) -> LogViewResponse {
        let level_id = self.id.with("level_filter");
        let mut level = ui
            .data(|d| d.get_temp(level_id))
            .unwrap_or_else(log::max_level);
        let state = entry_table::controls(
            ui,
            self.id,
            "log options",
            |ui| level_filter(ui, level_id, &mut level),
            || self.logger.clear(),
        );
        ui.data_mut(|d| d.insert_temp(level_id, level));
        let entries = self.logger.get_entries();
        let rows = entries
            .iter()
            .filter(|e| e.level <= level)
            .map(|e| entry_table::Row {
                level: e.level,
                message: &e.message,
                target: &e.target,
                timestamp: e.timestamp,
                count: e.count,
            });
        let mut response = LogViewResponse::default();
        entry_table::show(ui, self.id, state, rows, |ui, color, target| {
            let Some(path) = gantz_io::log::parse_log_target(target) else {
                ui.colored_label(color, target);
                return;
            };
            let ids = path
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(":");
            let text = match self.node_labels.and_then(|labels| labels.get(&path)) {
                Some(label) => format!("{label} ({ids})"),
                None => ids,
            };
            if ui.link(text).on_hover_text("select node").clicked() {
                response.clicked_path = Some(path);
            }
        });
        response
    }
}

fn level_filter(ui: &mut egui::Ui, id: egui::Id, level: &mut log::LevelFilter) {
    use log::LevelFilter as L;
    ui.horizontal(|ui| {
        ui.label("level");
        let init = *level;
        egui::ComboBox::from_id_salt(id)
            .selected_text(level.to_string())
            .show_ui(ui, |ui| {
                ui.selectable_value(level, L::Off, "Off");
                ui.selectable_value(level, L::Error, "Error");
                ui.selectable_value(level, L::Warn, "Warn");
                ui.selectable_value(level, L::Info, "Info");
                ui.selectable_value(level, L::Debug, "Debug");
                ui.selectable_value(level, L::Trace, "Trace");
            });
        if *level != init {
            log::set_max_level(*level);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log_message(logger: &Logger, message: &str) {
        log::Log::log(
            logger,
            &log::Record::builder()
                .args(format_args!("{message}"))
                .level(Level::Info)
                .target("test")
                .build(),
        );
    }

    #[test]
    fn merges_consecutive_duplicates_into_one_entry() {
        let logger = Logger::new(1000);
        log_message(&logger, "a");
        log_message(&logger, "a");
        log_message(&logger, "b");
        log_message(&logger, "a");
        let entries: Vec<_> = logger
            .get_entries()
            .iter()
            .map(|e| (e.message.clone(), e.count))
            .collect();
        assert_eq!(
            entries,
            [
                ("a".to_string(), 2),
                ("b".to_string(), 1),
                ("a".to_string(), 1),
            ]
        );
    }

    #[test]
    fn duplicates_do_not_consume_the_message_window() {
        let logger = Logger::new(2);
        log_message(&logger, "first");
        for _ in 0..100 {
            log_message(&logger, "repeated");
        }
        let entries = logger.get_entries();
        let messages: Vec<_> = entries.iter().map(|e| e.message.as_str()).collect();
        assert_eq!(messages, ["first", "repeated"]);
        assert_eq!(entries[1].count, 100);
    }
}
