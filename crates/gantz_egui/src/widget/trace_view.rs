use super::entry_table;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};
use tracing::{Level, level_filters::LevelFilter};
use tracing_subscriber::Layer;
use web_time::SystemTime;

/// A table presenting traces captured from tracing.
pub struct TraceView {
    capture: TraceCapture,
    id: egui::Id,
    level: LevelFilter,
}

#[derive(Clone)]
pub struct TraceEntry {
    pub level: Level,
    pub message: String,
    pub target: String,
    pub timestamp: SystemTime,
    /// The number of consecutive occurrences of this entry.
    pub count: usize,
}

#[derive(Clone)]
pub struct TraceCapture {
    entries: Arc<Mutex<VecDeque<TraceEntry>>>,
    max_entries: usize,
}

pub struct TraceCaptureLayer<S> {
    capture: TraceCapture,
    _subscriber: std::marker::PhantomData<S>,
}

#[derive(Default)]
struct MessageVisitor {
    message: String,
    /// The target of an event bridged from the `log` crate. The bridge gives
    /// every such event the target "log" and records the real one here.
    log_target: Option<String>,
}

impl TraceCapture {
    pub const DEFAULT_MAX_ENTRIES: usize = 1_000;

    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: Arc::new(Mutex::new(VecDeque::new())),
            max_entries,
        }
    }

    pub fn get_entries(&self) -> Vec<TraceEntry> {
        self.entries.lock().unwrap().iter().cloned().collect()
    }

    /// Call `f` with the entries, oldest first, without cloning them.
    pub fn with_entries<R>(&self, f: impl FnOnce(&VecDeque<TraceEntry>) -> R) -> R {
        f(&self.entries.lock().unwrap())
    }

    pub fn clear(&self) {
        self.entries.lock().unwrap().clear();
    }

    /// Create a tracing layer that captures traces into this TraceCapture.
    pub fn layer<S>(self) -> TraceCaptureLayer<S>
    where
        S: tracing::Subscriber,
    {
        TraceCaptureLayer {
            capture: self,
            _subscriber: std::marker::PhantomData,
        }
    }

    fn add_entry(&self, entry: TraceEntry) {
        let mut entries = self.entries.lock().unwrap();
        crate::widget::push_entry(&mut entries, self.max_entries, entry);
    }
}

impl crate::widget::RunEntry for TraceEntry {
    fn continues(&self, other: &Self) -> bool {
        self.level == other.level && self.message == other.message && self.target == other.target
    }

    fn merge(&mut self, other: Self) {
        self.count += other.count;
        self.timestamp = other.timestamp;
    }
}

impl TraceView {
    pub fn new(id: egui::Id, capture: TraceCapture, level: LevelFilter) -> Self {
        Self { capture, id, level }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        let state = entry_table::controls(
            ui,
            self.id,
            "trace options",
            |ui| {
                let _level = ui.label(format!("level {}", self.level));
                #[cfg(not(target_arch = "wasm32"))]
                _level.on_hover_text("adjust with RUST_LOG env var at startup");
            },
            || self.capture.clear(),
        );
        let entries = self.capture.get_entries();
        let rows = entries
            .iter()
            .filter(|e| e.level <= self.level)
            .map(|e| entry_table::Row {
                level: match e.level {
                    Level::ERROR => log::Level::Error,
                    Level::WARN => log::Level::Warn,
                    Level::INFO => log::Level::Info,
                    Level::DEBUG => log::Level::Debug,
                    Level::TRACE => log::Level::Trace,
                },
                message: &e.message,
                target: &e.target,
                timestamp: e.timestamp,
                count: e.count,
            });
        entry_table::show(ui, self.id, state, rows, |ui, color, target| {
            ui.colored_label(color, target);
        });
    }
}

impl Default for TraceCapture {
    fn default() -> Self {
        Self::new(Self::DEFAULT_MAX_ENTRIES)
    }
}

impl<S> Clone for TraceCaptureLayer<S> {
    fn clone(&self) -> Self {
        Self {
            capture: self.capture.clone(),
            _subscriber: std::marker::PhantomData,
        }
    }
}

impl<S> Layer<S> for TraceCaptureLayer<S>
where
    S: tracing::Subscriber,
{
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        let metadata = event.metadata();

        let mut visitor = MessageVisitor::default();
        event.record(&mut visitor);

        let entry = TraceEntry {
            level: *metadata.level(),
            message: visitor.message,
            target: visitor
                .log_target
                .unwrap_or_else(|| metadata.target().to_string()),
            timestamp: SystemTime::now(),
            count: 1,
        };

        self.capture.add_entry(entry);
    }
}

impl tracing::field::Visit for MessageVisitor {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            if !self.message.is_empty() {
                self.message.push(' ');
            }
            self.message.push_str(&format!("{:?}", value));
        }
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        match field.name() {
            "message" => {
                if !self.message.is_empty() {
                    self.message.push(' ');
                }
                self.message.push_str(value);
            }
            "log.target" => self.log_target = Some(value.to_string()),
            _ => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(message: &str) -> TraceEntry {
        TraceEntry {
            level: Level::INFO,
            message: message.to_string(),
            target: "test".to_string(),
            timestamp: SystemTime::now(),
            count: 1,
        }
    }

    #[test]
    fn merges_consecutive_duplicates_into_one_entry() {
        let capture = TraceCapture::new(1000);
        capture.add_entry(entry("a"));
        capture.add_entry(entry("a"));
        capture.add_entry(entry("b"));
        capture.add_entry(entry("a"));
        let entries: Vec<_> = capture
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
        let capture = TraceCapture::new(2);
        capture.add_entry(entry("first"));
        for _ in 0..100 {
            capture.add_entry(entry("repeated"));
        }
        let entries = capture.get_entries();
        let messages: Vec<_> = entries.iter().map(|e| e.message.as_str()).collect();
        assert_eq!(messages, ["first", "repeated"]);
        assert_eq!(entries[1].count, 100);
    }
}
