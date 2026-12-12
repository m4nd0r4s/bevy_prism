//! Error collection (`docs/phase-4-design.md` §4.6): Prism's `ShaderError`, pipelines in `Err`,
//! GPU errors from the handler (`GpuErrorLog`) and `JobStatus::Error`. Always runs (even with the
//! inspector closed): the error overlay reads from here.

use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use prism_asset::PrismAssetReloaded;
use prism_compute::{JobSchedule, JobStatus, Quarantined};
use prism_gpu::GpuErrorLog;
use prism_material::SurfaceMaterialTypes;
use prism_shader::ShaderError;

use crate::model::{ErrorEntry, ErrorSource, PipelineStatus};
use crate::pipelines::PrismPipelines;

/// How bad an [`ErrorLog`] entry is. The same type as the graph's problems (`Error` or `Warning`).
pub use prism_nodes::Severity;

/// What identifies an entry: the same triple [`ErrorLog::push`] groups by. See
/// [`ErrorEntry::key`] and [`ErrorLog::resolve`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ErrorKey {
    /// Where it came from.
    pub source: ErrorSource,
    /// Who owns it.
    pub owner: String,
    /// The first line of the message.
    pub message: String,
}

impl ErrorEntry {
    /// The key [`ErrorLog`] groups this entry by (and [`ErrorLog::resolve`] takes).
    pub fn key(&self) -> ErrorKey {
        ErrorKey {
            source: self.source,
            owner: self.owner.clone(),
            message: self.message.clone(),
        }
    }

    /// An entry a **host** pushes (an editor, a launcher). `owner` is the host's own string id
    /// (`"studio"`, `"studio:build"`): [`ErrorLog::remove_by_owner`] clears exactly those, and
    /// never a Prism entry (those are owned by `material rock`, `job cull`, ...).
    pub fn host(owner: impl Into<String>, message: impl Into<String>) -> Self {
        let message = message.into();
        let first = message
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .to_string();
        Self {
            source: ErrorSource::Asset,
            owner: owner.into(),
            message: first,
            detail: message,
            file: None,
            line: None,
            column: None,
            count: 1,
            first_frame: 0,
            last_frame: 0,
            quarantined: false,
        }
    }
}

/// All errors seen, grouped by (source, owner, message). Read-only for the UI; a host (and Prism
/// itself, when a shader compiles again) removes the entries it owns with
/// [`remove_by_owner`](Self::remove_by_owner), [`remove_where`](Self::remove_where) and
/// [`resolve`](Self::resolve); [`clear`](Self::clear) forgets everything.
///
/// **Owners.** Prism's entries are owned by its subsystems, spelled as the Problems page shows them
/// (`material rock`, `shader materials/rock.wesl`, `kernel cull`, `job grass_cull`, `post bloom`,
/// `no owner`). A host picks a string id of its own and puts it in the `owner` of what it pushes
/// ([`ErrorEntry::host`]); clearing by that id leaves Prism's entries alone.
#[derive(Resource, Default, Debug, Clone)]
pub struct ErrorLog {
    entries: Vec<ErrorEntry>,
    /// One per entry, in the same order (kept apart so [`ErrorEntry`] keeps its fields).
    severities: Vec<Severity>,
    /// Changes on every new or repeated error (the UI and the overlay react to this).
    pub generation: u64,
}

impl ErrorLog {
    /// The errors, oldest to newest (by first sighting).
    pub fn entries(&self) -> &[ErrorEntry] {
        &self.entries
    }

    /// The severity of each entry, in the order of [`entries`](Self::entries).
    pub fn severities(&self) -> &[Severity] {
        &self.severities
    }

    /// Appends (or counts again) an error.
    pub fn push(&mut self, e: ErrorEntry) {
        self.push_with(e, Severity::Error);
    }

    /// [`push`](Self::push) with a severity (a repeated entry keeps the worse one).
    pub fn push_with(&mut self, mut e: ErrorEntry, severity: Severity) {
        self.generation += 1;
        if let Some(i) = self
            .entries
            .iter()
            .position(|o| o.source == e.source && o.owner == e.owner && o.message == e.message)
        {
            let old = &mut self.entries[i];
            old.count += 1;
            old.last_frame = e.last_frame;
            old.quarantined |= e.quarantined;
            old.detail = std::mem::take(&mut e.detail);
            if severity == Severity::Error {
                self.severities[i] = Severity::Error;
            }
            return;
        }
        if self.entries.len() >= 500 {
            self.entries.remove(0);
            self.severities.remove(0);
        }
        self.entries.push(e);
        self.severities.push(severity);
    }

    /// Forgets them all (the "clear" button of the Errors panel).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.severities.clear();
        self.generation += 1;
    }

    /// Removes the entries for which `remove(entry, severity)` is true. Returns how many.
    pub fn remove_matching(
        &mut self,
        mut remove: impl FnMut(&ErrorEntry, Severity) -> bool,
    ) -> usize {
        let before = self.entries.len();
        let mut i = 0;
        while i < self.entries.len() {
            if remove(&self.entries[i], self.severities[i]) {
                self.entries.remove(i);
                self.severities.remove(i);
            } else {
                i += 1;
            }
        }
        let n = before - self.entries.len();
        if n > 0 {
            self.generation += 1;
        }
        n
    }

    /// Removes every entry owned by `owner` (a host's id, or a Prism owner such as
    /// `material rock`), whatever its source or severity. Returns how many. Problems and the
    /// tab badge follow on the next refresh.
    pub fn remove_by_owner(&mut self, owner: &str) -> usize {
        self.remove_matching(|e, _| e.owner == owner)
    }

    /// Removes the entries owned by `owner` with exactly this severity (a host clears its warnings
    /// and keeps its errors). Returns how many.
    pub fn remove_where(&mut self, owner: &str, severity: Severity) -> usize {
        self.remove_matching(|e, s| e.owner == owner && s == severity)
    }

    /// Removes every entry from `source` (all the pipeline errors, say). Returns how many.
    pub fn remove_by_source(&mut self, source: ErrorSource) -> usize {
        self.remove_matching(|e, _| e.source == source)
    }

    /// Removes the one entry with this key: the error is fixed. Returns whether there was one.
    pub fn resolve(&mut self, key: &ErrorKey) -> bool {
        self.remove_matching(|e, _| {
            e.source == key.source && e.owner == key.owner && e.message == key.message
        }) > 0
    }
}

fn entry(source: ErrorSource, owner: String, message: &str, frame: u32) -> ErrorEntry {
    let first = message
        .lines()
        .next()
        .unwrap_or_default()
        .trim()
        .to_string();
    ErrorEntry {
        source,
        owner,
        message: first,
        detail: message.to_string(),
        file: None,
        line: None,
        column: None,
        count: 1,
        first_frame: frame,
        last_frame: frame,
        quarantined: false,
    }
}

/// Readable owner of a pipeline label (`prism_material_rock_main` → `material rock`).
pub fn owner_of_label(label: &str, types: Option<&SurfaceMaterialTypes>) -> String {
    if let Some(k) = label.strip_prefix("prism_kernel_") {
        return format!("kernel {k}");
    }
    if let Some(j) = label.strip_prefix("prism_job_") {
        return format!("job {j}");
    }
    if let Some(p) = label.strip_prefix("prism_post_") {
        return format!("post {p}");
    }
    if let Some(m) = label.strip_prefix("prism_material_") {
        // The material name may contain `_`: match against the registered types, otherwise strip the pass.
        let name = types
            .and_then(|t| {
                t.iter()
                    .filter(|t| m.starts_with(t.name) && m[t.name.len()..].starts_with('_'))
                    .max_by_key(|t| t.name.len())
                    .map(|t| t.name.to_string())
            })
            .unwrap_or_else(|| {
                let n = m.rsplit_once('_').map_or(m, |(a, _)| a);
                // Instanced path: `prism_material_<name>_instanced_<pass>` (prism-0cz.26).
                n.strip_suffix("_instanced").unwrap_or(n).to_string()
            });
        return format!("material {name}");
    }
    label.to_string()
}

type JobErrorItem = (
    &'static JobStatus,
    Option<&'static JobSchedule>,
    Option<&'static prism_graph::GpuAccesses>,
    Has<Quarantined>,
);
type JobErrorFilter = Or<(Changed<JobStatus>, Added<Quarantined>)>;

#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_errors(
    mut log: ResMut<ErrorLog>,
    mut shader_errors: MessageReader<ShaderError>,
    mut reloads: MessageReader<PrismAssetReloaded>,
    gpu: Option<Res<GpuErrorLog>>,
    pipelines: Option<Res<PrismPipelines>>,
    types: Option<Res<SurfaceMaterialTypes>>,
    jobs: Query<JobErrorItem, JobErrorFilter>,
    frame: Option<Res<FrameCount>>,
    mut gpu_seen: Local<u64>,
    mut pipeline_errs: Local<Vec<String>>,
) {
    let frame = frame.map_or(0, |f| f.0);
    let types = types.as_deref();
    for ShaderError(d) in shader_errors.read() {
        if d.severity != prism_shader::ShaderSeverity::Error {
            continue;
        }
        // Owner: the material whose user module is the file; otherwise the file itself.
        let owner = d
            .file
            .as_deref()
            .and_then(|f| {
                types.and_then(|t| {
                    t.iter()
                        .find(|t| t.shader == f)
                        .map(|t| format!("material {}", t.name))
                })
            })
            .or_else(|| d.file.as_ref().map(|f| format!("shader {f}")))
            .unwrap_or_else(|| "no owner".into());
        let mut e = entry(ErrorSource::Shader, owner, &d.message, frame);
        e.detail = d.to_string();
        e.file = d.file.clone();
        e.line = d.line;
        e.column = d.column;
        log.push(e);
    }
    // A file that reloaded cleanly is fixed: what the log holds about it is stale (prism-az1.126).
    // Read after the new errors, so a reload that failed *and* a later one that worked end clean.
    for r in reloads.read() {
        if r.is_ok() {
            let path = r.path.replace('\\', "/");
            log.remove_matching(|e, _| {
                matches!(e.source, ErrorSource::Shader | ErrorSource::Asset)
                    && e.file
                        .as_deref()
                        .is_some_and(|f| f.replace('\\', "/") == path)
            });
        }
    }
    if let Some(gpu) = gpu
        && gpu.total != *gpu_seen
    {
        let new = (gpu.total - *gpu_seen).min(gpu.entries.len() as u64) as usize;
        *gpu_seen = gpu.total;
        for r in &gpu.entries[gpu.entries.len() - new..] {
            let owner = r
                .owner
                .as_deref()
                .map_or_else(|| "no owner".to_string(), |l| owner_of_label(l, types));
            let mut e = entry(
                ErrorSource::Gpu,
                owner,
                &format!("{:?}: {}", r.ty, r.description),
                r.frame,
            );
            e.quarantined = r.quarantined;
            log.push(e);
        }
    }
    if let Some(p) = pipelines {
        let list = p.list();
        // An owner whose pipelines are all ready again is fixed: a pipeline error it had (a shader
        // that was not loaded yet when the pipeline was queued, a shader that did not compile) is
        // stale (prism-az1.126).
        if log
            .entries()
            .iter()
            .any(|e| e.source == ErrorSource::Pipeline)
        {
            let mut owners: std::collections::HashMap<String, bool> = Default::default();
            for i in &list {
                let ready = i.state == PipelineStatus::Ok;
                let all = owners
                    .entry(owner_of_label(&i.label, types))
                    .or_insert(true);
                *all &= ready;
            }
            log.remove_matching(|e, _| {
                e.source == ErrorSource::Pipeline && owners.get(&e.owner) == Some(&true)
            });
        }
        let errs: Vec<(String, String)> = list
            .into_iter()
            .filter_map(|i| match i.state {
                PipelineStatus::Err(m) => Some((i.label, m)),
                _ => None,
            })
            .collect();
        for (label, msg) in &errs {
            let key = format!("{label}\n{msg}");
            if !pipeline_errs.contains(&key) {
                let mut e = entry(
                    ErrorSource::Pipeline,
                    owner_of_label(label, types),
                    msg,
                    frame,
                );
                e.detail = format!("pipeline `{label}`: {msg}");
                log.push(e);
            }
        }
        *pipeline_errs = errs.iter().map(|(l, m)| format!("{l}\n{m}")).collect();
    }
    for (status, schedule, acc, quarantined) in &jobs {
        if let JobStatus::Error(msg) = status {
            let name = schedule
                .map(|s| s.name.as_str())
                .filter(|n| !n.is_empty())
                .or(acc.map(|a| a.kind_name))
                .unwrap_or("?");
            let mut e = entry(ErrorSource::Job, format!("job {name}"), msg, frame);
            e.quarantined = quarantined;
            log.push(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prism(source: ErrorSource, owner: &str, message: &str) -> ErrorEntry {
        let mut e = entry(source, owner.to_string(), message, 3);
        e.file = (source == ErrorSource::Shader).then(|| "materials/rock.wesl".to_string());
        e
    }

    fn log() -> ErrorLog {
        let mut l = ErrorLog::default();
        l.push(prism(
            ErrorSource::Shader,
            "material rock",
            "unknown identifier",
        ));
        l.push(prism(
            ErrorSource::Pipeline,
            "material rock",
            "pipeline failed",
        ));
        l.push(prism(ErrorSource::Job, "job cull", "dispatch too large"));
        l.push(ErrorEntry::host("studio", "build failed"));
        l.push_with(ErrorEntry::host("studio", "deprecated"), Severity::Warning);
        l.push(ErrorEntry::host("studio:lint", "unused import"));
        l
    }

    #[test]
    fn a_host_clears_only_its_own_entries() {
        let mut l = log();
        assert_eq!(l.remove_by_owner("studio"), 2);
        let owners: Vec<&str> = l.entries().iter().map(|e| e.owner.as_str()).collect();
        assert_eq!(
            owners,
            ["material rock", "material rock", "job cull", "studio:lint"],
            "another host's id and every Prism owner stay"
        );
        assert_eq!(l.severities().len(), l.entries().len());
        assert_eq!(l.remove_by_owner("studio"), 0, "nothing left to remove");
    }

    #[test]
    fn a_prism_shader_error_survives_a_host_clear() {
        let mut l = log();
        let g = l.generation;
        l.remove_by_owner("studio");
        assert!(l.generation > g, "the UI is told");
        assert!(
            l.entries()
                .iter()
                .any(|e| e.source == ErrorSource::Shader && e.owner == "material rock")
        );
    }

    #[test]
    fn remove_where_takes_the_severity_into_account() {
        let mut l = log();
        assert_eq!(l.remove_where("studio", Severity::Warning), 1);
        assert_eq!(l.remove_where("studio", Severity::Warning), 0);
        assert!(l.entries().iter().any(|e| e.message == "build failed"));
        assert_eq!(l.remove_where("studio", Severity::Error), 1);
        assert_eq!(l.entries().len(), 4);
    }

    #[test]
    fn resolve_removes_one_entry_by_its_key() {
        let mut l = log();
        let key = l.entries()[1].key();
        assert_eq!(key.source, ErrorSource::Pipeline);
        assert!(l.resolve(&key));
        assert!(!l.resolve(&key), "already gone");
        assert_eq!(l.entries().len(), 5);
        assert!(
            l.entries()
                .iter()
                .all(|e| e.source != ErrorSource::Pipeline)
        );
        assert_eq!(l.severities().len(), 5);
    }

    #[test]
    fn remove_by_source_and_a_repeat_keeps_the_worse_severity() {
        let mut l = ErrorLog::default();
        l.push_with(ErrorEntry::host("h", "x"), Severity::Warning);
        l.push(ErrorEntry::host("h", "x"));
        assert_eq!(l.entries().len(), 1);
        assert_eq!(l.entries()[0].count, 2);
        assert_eq!(l.severities(), [Severity::Error]);
        assert_eq!(l.remove_by_source(ErrorSource::Asset), 1);
        assert!(l.entries().is_empty() && l.severities().is_empty());
    }

    #[test]
    fn clear_keeps_working() {
        let mut l = log();
        l.clear();
        assert!(l.entries().is_empty() && l.severities().is_empty());
    }
}
