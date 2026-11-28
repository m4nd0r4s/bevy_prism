//! Captura dos avisos e erros do log (`tracing`) durante os testes (Fase 5 §5.7, prism-0cz.31).
//!
//! O `GpuTestContext` instala um [`Layer`] no `LogPlugin` (pelo `custom_layer`) que guarda os
//! eventos `WARN` e `ERROR` do processo inteiro. O `LogPlugin` só é inicializado uma vez por
//! processo; como os testes de GPU de um binário são serializados, cada contexto lê só o que foi
//! logado depois de ele ser criado ([`GpuTestContext::logs`]).

use std::sync::{Mutex, PoisonError};

use bevy::log::BoxedLayer;
use bevy::log::tracing::field::{Field, Visit};
use bevy::log::tracing::{Event, Level, Subscriber};
use bevy::log::tracing_subscriber::Layer;
use bevy::log::tracing_subscriber::layer::Context;
use bevy::prelude::*;

use crate::GpuTestContext;

/// Um aviso ou erro logado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedLog {
    /// `WARN` ou `ERROR`.
    pub level: Level,
    /// Alvo do evento (o módulo que logou, ex.: `bevy_shader::shader_cache`).
    pub target: String,
    /// Mensagem (o campo `message`, com os outros campos em `nome=valor` depois).
    pub message: String,
}

static CAPTURED: Mutex<Vec<CapturedLog>> = Mutex::new(Vec::new());

/// Quantos eventos já foram capturados no processo (marca para [`logs_since`]).
pub fn log_mark() -> usize {
    CAPTURED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .len()
}

/// Os eventos capturados desde `mark` ([`log_mark`]).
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

/// O `custom_layer` do `LogPlugin` do `GpuTestContext`.
pub(crate) fn capture_layer(_app: &mut App) -> Option<BoxedLayer> {
    Some(Box::new(CaptureLayer))
}

impl GpuTestContext {
    /// Avisos e erros logados desde que este contexto foi criado.
    pub fn logs(&self) -> Vec<CapturedLog> {
        logs_since(self.log_mark)
    }

    /// Avisos e erros logados desde a criação deste contexto cujo texto contém `needle`.
    pub fn logs_containing(&self, needle: &str) -> Vec<CapturedLog> {
        self.logs()
            .into_iter()
            .filter(|l| l.message.contains(needle))
            .collect()
    }
}
