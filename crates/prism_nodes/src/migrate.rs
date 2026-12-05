//! Versioning of the format (proposal §2.8).
//!
//! `version` is the format. A reader accepts the current version as is and an older one after
//! migrating it **in memory** (a canonical write always writes the current one); a newer one is an
//! error that says to update Prism. A migration works on the parsed tree (the fields of the
//! top-level struct), before the typed decode, so it can rename or move whatever the older format
//! called differently. Version 1 is the first format, so [`MIGRATIONS`] is empty today; the
//! machinery is tested with a synthetic migration.

use crate::diag::{FormatError, code};
use crate::model::CURRENT_VERSION;
use crate::read::Dec;
use crate::syntax::{Field, K, V};

/// A step from format version `from` to `from + 1`.
pub struct Migration {
    /// The version this step reads.
    pub from: u32,
    /// Rewrites the fields of the top-level `Graph(..)` struct (the `version` field is updated by
    /// the caller).
    pub apply: fn(&mut Vec<Field>),
}

/// The migrations of this Prism, oldest first. Empty: version 1 is the first format.
pub const MIGRATIONS: [Migration; 0] = [];

fn top_fields(tree: &mut V) -> Option<&mut Vec<Field>> {
    match &mut tree.kind {
        K::Struct(f) | K::CallStruct { fields: f, .. } => Some(f),
        _ => None,
    }
}

/// Brings the parsed tree to [`CURRENT_VERSION`] with `migrations`. Returns the version the file
/// had.
pub(crate) fn migrate_tree(
    d: &Dec<'_>,
    tree: &mut V,
    migrations: &[Migration],
) -> Result<u32, FormatError> {
    let span = tree.span.clone();
    let Some(fields) = top_fields(tree) else {
        return Err(d.err(&span, "expected `Graph( .. )`"));
    };
    let Some(vf) = fields.iter().find(|f| f.key == "version") else {
        return Err(d.err(
            &span,
            "the graph has no `version` (the format version, now 1)",
        ));
    };
    let vspan = vf.value.span.clone();
    let from = match &vf.value.kind {
        K::Num { value, int: true } if *value >= 0.0 => *value as u32,
        _ => return Err(d.err(&vspan, "`version` must be an integer")),
    };
    if from > CURRENT_VERSION {
        let mut e = d.err(
            &vspan,
            format!(
                "this graph is format version {from}, but this Prism reads up to version \
                 {CURRENT_VERSION}"
            ),
        );
        e.code = code::VERSION;
        e.help = Some("update Prism to open it".into());
        return Err(e);
    }
    if from == 0 && !migrations.iter().any(|m| m.from == 0) {
        let mut e = d.err(
            &vspan,
            "format version 0 never existed; the first version is 1",
        );
        e.code = code::VERSION;
        return Err(e);
    }
    for v in from..CURRENT_VERSION {
        let Some(m) = migrations.iter().find(|m| m.from == v) else {
            let mut e = d.err(
                &vspan,
                format!("no migration from format version {v} to {}", v + 1),
            );
            e.code = code::VERSION;
            return Err(e);
        };
        (m.apply)(fields);
        if let Some(f) = fields.iter_mut().find(|f| f.key == "version") {
            f.value.kind = K::Num {
                value: f64::from(v + 1),
                int: true,
            };
        }
    }
    Ok(from)
}
