//! The Problems page's data (`docs/ux-overhaul-proposal.md` §5.7): the collected errors (shader,
//! pipeline, GPU, job, asset) and the open graph's problems as one list of [`Row`]s, with the
//! grouping, the filters and the counts the page draws. Plain data: the page and the tests read
//! the same functions.
//!
//! A row keeps where it came from ([`RowKey`]): an index into the model's errors or into the
//! graph's problems, so a click and a fix go back to the owner of the data.

use prism_nodes::Severity;

use crate::graph::{Fix, Problem, ProblemSource};
use crate::model::{ErrorEntry, ErrorSource};

/// Where a problem comes from; also the order of the groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Origin {
    /// Prism's `ShaderError`: a user module, the gate, reflection, binding validation.
    Shader,
    /// A pipeline in `Err` in the `PipelineCache`.
    Pipeline,
    /// A wgpu error delivered to Prism's handler.
    Gpu,
    /// A job's `JobStatus::Error`.
    Job,
    /// The open shader graph (its diagnostics, its dependencies, the generated WESL).
    Graph,
    /// An asset that did not load, or a node-library module that does not parse.
    Asset,
}

impl Origin {
    /// Every origin, in the order of the groups.
    pub const ALL: [Origin; 6] = [
        Origin::Shader,
        Origin::Pipeline,
        Origin::Gpu,
        Origin::Job,
        Origin::Graph,
        Origin::Asset,
    ];

    /// The word the page uses (`shader`, `GPU`).
    pub fn label(self) -> &'static str {
        match self {
            Origin::Shader => "shader",
            Origin::Pipeline => "pipeline",
            Origin::Gpu => "GPU",
            Origin::Job => "job",
            Origin::Graph => "graph",
            Origin::Asset => "asset",
        }
    }

    /// The origin of a collected error.
    pub fn of_error(s: ErrorSource) -> Self {
        match s {
            ErrorSource::Shader => Origin::Shader,
            ErrorSource::Pipeline => Origin::Pipeline,
            ErrorSource::Gpu => Origin::Gpu,
            ErrorSource::Job => Origin::Job,
            ErrorSource::Asset => Origin::Asset,
        }
    }

    /// The origin of a graph problem: the library's own scan is an asset problem.
    pub fn of_problem(s: ProblemSource) -> Self {
        match s {
            ProblemSource::Library => Origin::Asset,
            _ => Origin::Graph,
        }
    }
}

/// Where a row's data lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowKey {
    /// `InspectorModel::errors[i]`.
    Error(usize),
    /// The graph problems' list, `[i]`.
    Graph(usize),
}

/// One problem.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Where the data lives.
    pub key: RowKey,
    /// The group.
    pub origin: Origin,
    /// Error or warning.
    pub severity: Severity,
    /// Who owns it (`material rock`, `job cull_grass`, `shader materials/rock.wesl`).
    pub owner: String,
    /// What is wrong (one line).
    pub message: String,
    /// The whole text (a rustc-style diagnostic, wgpu's description).
    pub detail: String,
    /// `file:line:col`, whatever is known.
    pub location: Option<String>,
    /// The file.
    pub file: Option<String>,
    /// 1-based line.
    pub line: Option<u32>,
    /// 1-based column.
    pub column: Option<u32>,
    /// How many times it appeared.
    pub count: u32,
    /// Frame of the last occurrence (0 for a graph problem, which is live).
    pub last_frame: u32,
    /// The owner is in quarantine.
    pub quarantined: bool,
    /// The node of the open graph it names.
    pub node: Option<String>,
    /// A one-click fix the editor offers.
    pub fix: Option<Fix>,
}

impl Row {
    /// An error (not a warning).
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

/// The rows of the collected errors and the graph's problems: errors before warnings, then the
/// newest first within an origin.
pub fn rows(errors: &[ErrorEntry], graph: &[Problem]) -> Vec<Row> {
    rows_with_severity(errors, &[], graph)
}

/// [`rows`] with the severity of each collected error (`severities[i]` is that of `errors[i]`;
/// an error without one is an error). A host's warning is a warning row.
pub fn rows_with_severity(
    errors: &[ErrorEntry],
    severities: &[Severity],
    graph: &[Problem],
) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::with_capacity(errors.len() + graph.len());
    for (i, e) in errors.iter().enumerate() {
        out.push(Row {
            key: RowKey::Error(i),
            origin: Origin::of_error(e.source),
            severity: severities.get(i).copied().unwrap_or(Severity::Error),
            owner: e.owner.clone(),
            message: e.message.clone(),
            detail: e.detail.clone(),
            location: e.location(),
            file: e.file.clone(),
            line: e.line,
            column: e.column,
            count: e.count,
            last_frame: e.last_frame,
            quarantined: e.quarantined,
            node: None,
            fix: None,
        });
    }
    for (i, p) in graph.iter().enumerate() {
        out.push(Row {
            key: RowKey::Graph(i),
            origin: Origin::of_problem(p.source),
            severity: p.severity,
            owner: match &p.node {
                Some(n) => format!("node {n}"),
                None => p.file.clone(),
            },
            message: p.message.clone(),
            detail: match &p.help {
                Some(h) => format!("{}\n{}\nhelp: {h}", p.code, p.message),
                None => format!("{}\n{}", p.code, p.message),
            },
            location: (!p.file.is_empty()).then(|| p.location()),
            file: (!p.file.is_empty()).then(|| p.file.clone()),
            line: (p.line > 0).then_some(p.line),
            column: (p.col > 0).then_some(p.col),
            count: 1,
            last_frame: 0,
            quarantined: false,
            node: p.node.clone(),
            fix: p.fix.clone(),
        });
    }
    out.sort_by(|a, b| {
        (!a.is_error(), a.origin, std::cmp::Reverse(a.last_frame)).cmp(&(
            !b.is_error(),
            b.origin,
            std::cmp::Reverse(b.last_frame),
        ))
    });
    out
}

/// What the page's chips and search keep.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProblemFilter {
    /// Only this severity.
    pub severity: Option<Severity>,
    /// Only this origin.
    pub origin: Option<Origin>,
    /// A search over the owner, the message, the location and the detail (case-insensitive, every
    /// word must match).
    pub search: String,
}

impl ProblemFilter {
    /// Whether `r` passes.
    pub fn keeps(&self, r: &Row) -> bool {
        if self.severity.is_some_and(|s| s != r.severity)
            || self.origin.is_some_and(|o| o != r.origin)
        {
            return false;
        }
        let hay = format!(
            "{} {} {} {}",
            r.owner,
            r.message,
            r.location.as_deref().unwrap_or(""),
            r.origin.label()
        )
        .to_lowercase();
        self.search
            .to_lowercase()
            .split_whitespace()
            .all(|w| hay.contains(w))
    }
}

/// The indices of the rows that pass the filter, in order.
pub fn filter(rows: &[Row], f: &ProblemFilter) -> Vec<usize> {
    rows.iter()
        .enumerate()
        .filter(|(_, r)| f.keeps(r))
        .map(|(i, _)| i)
        .collect()
}

/// The rows of one origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The origin.
    pub origin: Origin,
    /// Indices into the rows, in their order.
    pub rows: Vec<usize>,
}

/// `indices` grouped by origin, in the order of [`Origin::ALL`]; an origin with no row has no
/// group.
pub fn group(rows: &[Row], indices: &[usize]) -> Vec<Group> {
    Origin::ALL
        .iter()
        .filter_map(|&o| {
            let rs: Vec<usize> = indices
                .iter()
                .copied()
                .filter(|&i| rows[i].origin == o)
                .collect();
            (!rs.is_empty()).then_some(Group {
                origin: o,
                rows: rs,
            })
        })
        .collect()
}

/// How many problems there are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Errors.
    pub errors: usize,
    /// Warnings.
    pub warnings: usize,
    /// Per origin, in the order of [`Origin::ALL`].
    pub by_origin: [usize; 6],
}

impl Counts {
    /// Errors and warnings.
    pub fn total(&self) -> usize {
        self.errors + self.warnings
    }

    /// How many rows come from `o`.
    pub fn of(&self, o: Origin) -> usize {
        self.by_origin[o as usize]
    }
}

/// The counts of `rows`.
pub fn counts(rows: &[Row]) -> Counts {
    let mut c = Counts::default();
    for r in rows {
        if r.is_error() {
            c.errors += 1;
        } else {
            c.warnings += 1;
        }
        c.by_origin[r.origin as usize] += 1;
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(source: ErrorSource, owner: &str, message: &str, frame: u32) -> ErrorEntry {
        ErrorEntry {
            source,
            owner: owner.into(),
            message: message.into(),
            detail: message.into(),
            file: (source == ErrorSource::Shader).then(|| "materials/rock.wesl".to_string()),
            line: (source == ErrorSource::Shader).then_some(12),
            column: (source == ErrorSource::Shader).then_some(5),
            count: 1,
            first_frame: frame,
            last_frame: frame,
            quarantined: false,
        }
    }

    fn problem(sev: Severity, source: ProblemSource, node: &str, fix: Option<Fix>) -> Problem {
        Problem {
            severity: sev,
            code: "graph::type".into(),
            message: format!("bad node {node}"),
            help: None,
            file: "graphs/rock.pgraph".into(),
            line: 3,
            col: 1,
            node: Some(node.into()),
            port: None,
            source,
            fix,
        }
    }

    fn sample() -> Vec<Row> {
        let errors = [
            err(ErrorSource::Job, "job cull", "dispatch too large", 10),
            err(
                ErrorSource::Shader,
                "material rock",
                "unknown identifier `x`",
                4,
            ),
            err(ErrorSource::Shader, "material moss", "type mismatch", 9),
            err(ErrorSource::Pipeline, "material rock", "pipeline failed", 7),
        ];
        let graph = [
            problem(
                Severity::Error,
                ProblemSource::Graph,
                "sw",
                Some(Fix::SetSwizzle {
                    node: "sw".into(),
                    mask: "xy".into(),
                }),
            ),
            problem(Severity::Warning, ProblemSource::Wesl, "w", None),
            problem(Severity::Warning, ProblemSource::Library, "lib", None),
        ];
        rows(&errors, &graph)
    }

    #[test]
    fn rows_are_errors_first_then_by_origin_newest_first() {
        let r = sample();
        assert_eq!(r.len(), 7);
        let order: Vec<(bool, Origin)> = r.iter().map(|r| (r.is_error(), r.origin)).collect();
        assert_eq!(
            order,
            [
                (true, Origin::Shader),
                (true, Origin::Shader),
                (true, Origin::Pipeline),
                (true, Origin::Job),
                (true, Origin::Graph),
                (false, Origin::Graph),
                (false, Origin::Asset),
            ]
        );
        // The newer shader error comes first.
        assert_eq!(r[0].owner, "material moss");
        assert_eq!(r[1].owner, "material rock");
    }

    #[test]
    fn grouping_follows_the_origin_order_and_skips_empty_groups() {
        let r = sample();
        let all: Vec<usize> = (0..r.len()).collect();
        let g = group(&r, &all);
        let origins: Vec<Origin> = g.iter().map(|g| g.origin).collect();
        assert_eq!(
            origins,
            [
                Origin::Shader,
                Origin::Pipeline,
                Origin::Job,
                Origin::Graph,
                Origin::Asset
            ]
        );
        assert_eq!(g[0].rows.len(), 2);
        assert_eq!(g[3].rows.len(), 2);
        // Every row is in exactly one group.
        assert_eq!(g.iter().map(|g| g.rows.len()).sum::<usize>(), r.len());
    }

    #[test]
    fn filters_by_severity_origin_and_search() {
        let r = sample();
        let f = |sev, origin, s: &str| {
            filter(
                &r,
                &ProblemFilter {
                    severity: sev,
                    origin,
                    search: s.into(),
                },
            )
        };
        assert_eq!(f(None, None, "").len(), 7);
        assert_eq!(f(Some(Severity::Warning), None, "").len(), 2);
        assert_eq!(f(Some(Severity::Error), None, "").len(), 5);
        assert_eq!(f(None, Some(Origin::Shader), "").len(), 2);
        assert_eq!(f(None, Some(Origin::Shader), "moss").len(), 1);
        // Every word must match; the location counts.
        assert_eq!(f(None, None, "rock.wesl:12").len(), 2);
        assert_eq!(f(None, None, "ROCK pipeline").len(), 1);
        assert_eq!(f(None, None, "no such thing").len(), 0);
        // The origin's own word matches too.
        assert_eq!(f(None, None, "gpu").len(), 0);
        assert_eq!(f(None, None, "job").len(), 1);
    }

    #[test]
    fn counts_add_up() {
        let r = sample();
        let c = counts(&r);
        assert_eq!((c.errors, c.warnings, c.total()), (5, 2, 7));
        assert_eq!(c.of(Origin::Shader), 2);
        assert_eq!(c.of(Origin::Gpu), 0);
        assert_eq!(c.of(Origin::Asset), 1);
        assert_eq!(c.by_origin.iter().sum::<usize>(), 7);
    }

    #[test]
    fn a_graph_row_keeps_its_fix_and_its_node() {
        let r = sample();
        let sw = r.iter().find(|r| r.node.as_deref() == Some("sw")).unwrap();
        assert_eq!(
            sw.fix,
            Some(Fix::SetSwizzle {
                node: "sw".into(),
                mask: "xy".into()
            })
        );
        assert_eq!(sw.key, RowKey::Graph(0));
        assert_eq!(sw.location.as_deref(), Some("graphs/rock.pgraph:3"));
    }
}
