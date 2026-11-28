//! Capture of log (`tracing`) warnings and errors during tests (Phase 5 §5.7, prism-0cz.31).
//!
//! `GpuTestContext` installs a [`Layer`] in the `LogPlugin` (via `custom_layer`) that stores the
//! `WARN` and `ERROR` events of the whole process. The `LogPlugin` is only initialized once per
//! process; since a binary's GPU tests are serialized, each context reads only what was logged
//! after it was created ([`GpuTestContext::logs`]).

use std::sync::{Mutex, PoisonError};

use bevy::log::BoxedLayer;
use bevy::log::tracing::field::{Field, Visit};
use bevy::log::tracing::{Event, Level, Subscriber};
use bevy::log::tracing_subscriber::Layer;
use bevy::log::tracing_subscriber::layer::Context;
use bevy::prelude::*;

use crate::GpuTestContext;

/// A logged warning or error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedLog {
    /// `WARN` or `ERROR`.
    pub level: Level,
    /// Event target (the module that logged it, e.g. `bevy_shader::shader_cache`).
    pub target: String,
    /// Message (the `message` field, followed by the other fields as `name=value`).
    pub message: String,
}

static CAPTURED: Mutex<Vec<CapturedLog>> = Mutex::new(Vec::new());

/// How many events have been captured in the process so far (a mark for [`logs_since`]).
pub fn log_mark() -> usize {
    CAPTURED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .len()
}

/// The events captured since `mark` ([`log_mark`]).
pub fn logs_since(mark: usize) -> Vec<CapturedLog> {
    let logs = CAPTURED.lock().unwrap_or_else(PoisonError::into_inner);
    logs.get(mark..).map(<[_]>::to_vec).unwrap_or_default()
}

struct CaptureLayer;

#[derive(Default)]
struct MessageVisitor(String, String);

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        } else {
            self.1.push_str(&format!(" {}={value:?}", field.name()));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.0 = value.to_string();
        } else {
            self.1.push_str(&format!(" {}={value}", field.name()));
        }
    }
}

impl<S: Subscriber> Layer<S> for CaptureLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let level = *event.metadata().level();
        if level > Level::WARN {
            return;
        }
        let mut v = MessageVisitor::default();
        event.record(&mut v);
        CAPTURED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(CapturedLog {
                level,
                target: event.metadata().target().to_string(),
                message: v.0 + &v.1,
            });
    }
}

/// The `custom_layer` of the `GpuTestContext`'s `LogPlugin`.
pub(crate) fn capture_layer(_app: &mut App) -> Option<BoxedLayer> {
    Some(Box::new(CaptureLayer))
}

impl GpuTestContext {
    /// Warnings and errors logged since this context was created.
    pub fn logs(&self) -> Vec<CapturedLog> {
        logs_since(self.log_mark)
    }

    /// Warnings and errors logged since this context was created whose text contains `needle`.
    pub fn logs_containing(&self, needle: &str) -> Vec<CapturedLog> {
        self.logs()
            .into_iter()
            .filter(|l| l.message.contains(needle))
            .collect()
    }
}
