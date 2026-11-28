//! UI do inspector em Feathers (`docs/fase-4-design.md` §5.2–5.4): widgets próprios
//! ([`widgets`], prism-sjr.21), painéis ([`panels`], prism-sjr.14) e o overlay de erros
//! ([`overlay`], prism-sjr.15). O modelo e os comandos são do `prism_inspector_core` (sem UI).

#![warn(missing_docs)]
// Queries do Bevy com filtros e `Option` são a regra numa crate de UI.
#![allow(clippy::type_complexity)]

pub mod widgets;

pub use widgets::InspectorWidgetsPlugin;
