//! The undo stacks of the inspector (`docs/ux-overhaul-proposal.md` §3.7; session U5,
//! prism-az1.7): one [`UndoStack`] resource that holds a stack **per scope**, every step with a
//! **label** (`Set rock.moss_amount`, `Reset grass.tip`), a gesture (a scrub drag) coalesced into
//! one step, and a jump to any step.
//!
//! The scopes stay separate on purpose: undoing a step of one material never touches another
//! material, a particle module or a graph ([`UndoScope`]). Material parameters, particle module
//! fields and effect spawners record here; the shader graph keeps its own whole-graph `History`
//! (session G5) and **surfaces its labels** through the same [`HistoryView`], so the History tab
//! lists every scope the same way ([`history_view`]).
//!
//! A step is a pair of closures over the `World` ([`UndoOp`]): they restore a value by name, the
//! way the edit wrote it. They never touch [`InspectorState`](crate::InspectorState): the
//! commands that run them ([`InspectorCommand::Undo`](crate::InspectorCommand::Undo), `Redo`,
//! `UndoTo`) keep it consistent (the unsaved mark of a material).
//!
//! A **host application's** documents are the exception: the host owns their stacks (the Studio's
//! text documents keep invertible text edits, not closures over a `World`), so
//! [`UndoScope::Host`] names a [`HostHistory`] the host registered ([`HostHistories`]) and the
//! shell asks it for the labels and the position and tells it to undo, redo or jump.
//!
//! A file reload that comes from outside drops the scope's redo steps ([`UndoStack::clear_redo`]),
//! as the graph does.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::asset::UntypedAssetId;
use bevy::prelude::*;

use crate::history::HISTORY_LIMIT;

/// What a step runs to go back or forward.
pub type UndoOp = Arc<dyn Fn(&mut World) + Send + Sync + 'static>;

/// Which history a step belongs to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum UndoScope {
    /// The parameters of one material (the Materials panel).
    Material(UntypedAssetId),
    /// The fields of one particle module asset (the Particles panel).
    Particle(UntypedAssetId),
    /// One effect: its spawners and the parameters of its players (the VFX panel).
    Effect(UntypedAssetId),
    /// One open shader graph, by asset path. Its steps live in the graph editor's own history.
    Graph(String),
    /// A document of a host application, by the id of the [`HostHistory`] that answers for it
    /// (which stack of the host's it is, is the host's business: usually the focused document).
    Host(String),
    /// Everything that has no object of its own.
    #[default]
    Global,
}

impl UndoScope {
    /// A short name for the History tab's header (`Material`, `Graph`).
    pub fn kind(&self) -> &'static str {
        match self {
            UndoScope::Material(_) => "Material",
            UndoScope::Particle(_) => "Particle module",
            UndoScope::Effect(_) => "Effect",
            UndoScope::Graph(_) => "Graph",
            UndoScope::Host(_) => "Document",
            UndoScope::Global => "Global",
        }
    }
}

/// A history a host application owns (see the [module](self)): what the shell's `Cmd+Z`,
/// `Cmd+Shift+Z`, the undo and redo buttons and the History tab need to show and drive it. The
/// methods get the `World`, so the stack can live wherever the host keeps it (a resource, a
/// component of the focused document).
///
/// ```
/// use bevy::prelude::*;
/// use prism_inspector_core::{HistoryView, HostHistory, RegisterHostHistory};
///
/// #[derive(Resource, Default)]
/// struct Doc { steps: Vec<String>, applied: usize }
///
/// struct DocHistory;
/// impl HostHistory for DocHistory {
///     fn title(&self, _: &World) -> String { "main.ron".into() }
///     fn view(&self, w: &World) -> HistoryView {
///         let d = w.resource::<Doc>();
///         HistoryView { labels: d.steps.clone(), applied: d.applied }
///     }
///     fn undo(&self, w: &mut World) { let mut d = w.resource_mut::<Doc>(); d.applied = d.applied.saturating_sub(1); }
///     fn redo(&self, w: &mut World) { let mut d = w.resource_mut::<Doc>(); d.applied = (d.applied + 1).min(d.steps.len()); }
/// }
///
/// let mut app = App::new();
/// app.init_resource::<Doc>().register_host_history("studio.doc", DocHistory);
/// ```
pub trait HostHistory: Send + Sync + 'static {
    /// What the History tab calls the history now (the focused document's name).
    fn title(&self, world: &World) -> String {
        let _ = world;
        "Document".to_string()
    }

    /// The labels, oldest first, and how many are applied.
    fn view(&self, world: &World) -> HistoryView;

    /// Takes one step back (nothing if there is none).
    fn undo(&self, world: &mut World);

    /// Takes one step forward (nothing if there is none).
    fn redo(&self, world: &mut World);

    /// Goes to a position: `applied` steps stay applied. The default undoes or redoes one step at
    /// a time until [`HostHistory::view`] says it got there (or stops moving); a host that can
    /// do it in one go (one edit, one reparse) overrides it.
    fn jump_to(&self, world: &mut World, applied: usize) {
        for _ in 0..=crate::HISTORY_LIMIT {
            let at = self.view(world).applied;
            if at == applied {
                return;
            }
            if at > applied {
                self.undo(world);
            } else {
                self.redo(world);
            }
            if self.view(world).applied == at {
                return;
            }
        }
    }
}

/// The histories the host application registered, by id ([`UndoScope::Host`]).
#[derive(Resource, Default, Clone)]
pub struct HostHistories {
    map: HashMap<String, Arc<dyn HostHistory>>,
}

impl HostHistories {
    /// Registers (or replaces) the history `id`.
    pub fn register(&mut self, id: impl Into<String>, history: impl HostHistory) {
        self.map.insert(id.into(), Arc::new(history));
    }

    /// The history `id`.
    pub fn get(&self, id: &str) -> Option<Arc<dyn HostHistory>> {
        self.map.get(id).cloned()
    }
}

/// `App::register_host_history`.
pub trait RegisterHostHistory {
    /// Registers the history `id` (see [`HostHistory`]); the shell uses it for the pages that
    /// name it.
    fn register_host_history(&mut self, id: &str, history: impl HostHistory) -> &mut Self;
}

impl RegisterHostHistory for App {
    fn register_host_history(&mut self, id: &str, history: impl HostHistory) -> &mut Self {
        self.world_mut()
            .get_resource_or_init::<HostHistories>()
            .register(id, history);
        self
    }
}

/// One recorded step.
#[derive(Clone)]
struct Step {
    label: String,
    undo: UndoOp,
    redo: UndoOp,
}

#[derive(Default)]
struct Stack {
    steps: Vec<Step>,
    /// How many steps are applied (the current position); steps past it are the redo steps.
    applied: usize,
    /// The key of the gesture that is still open: the next record with the same key belongs to
    /// the same step.
    gesture: Option<String>,
}

/// What the History tab shows for one scope: the labels, oldest first, and the position.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryView {
    /// The labels, oldest first.
    pub labels: Vec<String>,
    /// How many of them are applied; the position marker sits after the last applied one.
    pub applied: usize,
}

impl HistoryView {
    /// Steps that [`InspectorCommand::Undo`](crate::InspectorCommand::Undo) can take.
    pub fn can_undo(&self) -> bool {
        self.applied > 0
    }

    /// Steps that `Redo` can take.
    pub fn can_redo(&self) -> bool {
        self.applied < self.labels.len()
    }

    /// The label the next undo would take back.
    pub fn undo_label(&self) -> Option<&str> {
        self.applied
            .checked_sub(1)
            .and_then(|i| self.labels.get(i))
            .map(String::as_str)
    }

    /// The label the next redo would redo.
    pub fn redo_label(&self) -> Option<&str> {
        self.labels.get(self.applied).map(String::as_str)
    }
}

/// The undo stacks of the inspector (see the [module](self)).
#[derive(Resource, Default)]
pub struct UndoStack {
    stacks: HashMap<UndoScope, Stack>,
    /// Grows with every change (the History tab and the header buttons redraw on it).
    pub generation: u64,
    /// Grows with every new step (a coalesced change of a gesture is not one).
    pub recorded: u64,
    /// The scope and the label of the step recorded last: the UI offers an *Undo* toast after a
    /// reset.
    pub last: Option<(UndoScope, String)>,
}

impl UndoStack {
    /// Records a step: `undo` goes back, `redo` goes forward again. The redo steps of the scope
    /// are forgotten.
    pub fn record(
        &mut self,
        scope: UndoScope,
        label: impl Into<String>,
        undo: UndoOp,
        redo: UndoOp,
    ) {
        self.record_gesture(scope, None, label, undo, redo, true);
    }

    /// Records a step of a gesture: while the gesture of `key` is open (a change with
    /// `is_final == false` was recorded and its final one has not come yet), further records with
    /// the same key replace the step's `redo` and keep its `undo`, so a drag is one step. `key`
    /// `None` is a plain step.
    pub fn record_gesture(
        &mut self,
        scope: UndoScope,
        key: Option<String>,
        label: impl Into<String>,
        undo: UndoOp,
        redo: UndoOp,
        is_final: bool,
    ) {
        self.generation += 1;
        let stack = self.stacks.entry(scope.clone()).or_default();
        if let Some(k) = &key
            && stack.gesture.as_ref() == Some(k)
            && stack.applied == stack.steps.len()
            && let Some(last) = stack.steps.last_mut()
        {
            last.redo = redo;
            stack.gesture = (!is_final).then(|| k.clone());
            return;
        }
        stack.steps.truncate(stack.applied);
        let label = label.into();
        stack.steps.push(Step {
            label: label.clone(),
            undo,
            redo,
        });
        if stack.steps.len() > HISTORY_LIMIT {
            stack.steps.remove(0);
        }
        stack.applied = stack.steps.len();
        stack.gesture = if is_final { None } else { key };
        self.recorded += 1;
        self.last = Some((scope, label));
    }

    /// Whether a gesture of `key` is open in `scope`: the caller can skip reading the old value.
    pub fn gesture_open(&self, scope: &UndoScope, key: &str) -> bool {
        self.stacks.get(scope).is_some_and(|s| {
            s.gesture.as_deref() == Some(key) && s.applied == s.steps.len() && !s.steps.is_empty()
        })
    }

    /// Closes the open gesture of `scope` (a final change with nothing to record).
    pub fn end_gesture(&mut self, scope: &UndoScope) {
        if let Some(s) = self.stacks.get_mut(scope) {
            s.gesture = None;
        }
    }

    /// The steps of `scope` and the position (empty for a scope that never recorded).
    pub fn view(&self, scope: &UndoScope) -> HistoryView {
        self.stacks
            .get(scope)
            .map(|s| HistoryView {
                labels: s.steps.iter().map(|x| x.label.clone()).collect(),
                applied: s.applied,
            })
            .unwrap_or_default()
    }

    /// Takes one step back: moves the position and returns what to run, with the label.
    pub fn step_back(&mut self, scope: &UndoScope) -> Option<(String, UndoOp)> {
        let s = self.stacks.get_mut(scope)?;
        let i = s.applied.checked_sub(1)?;
        s.applied = i;
        s.gesture = None;
        self.generation += 1;
        let step = &s.steps[i];
        Some((step.label.clone(), step.undo.clone()))
    }

    /// Takes one step forward: moves the position and returns what to run, with the label.
    pub fn step_forward(&mut self, scope: &UndoScope) -> Option<(String, UndoOp)> {
        let s = self.stacks.get_mut(scope)?;
        let step = s.steps.get(s.applied)?;
        let out = (step.label.clone(), step.redo.clone());
        s.applied += 1;
        s.gesture = None;
        self.generation += 1;
        Some(out)
    }

    /// Forgets the redo steps of `scope` (its file was reloaded from outside).
    pub fn clear_redo(&mut self, scope: &UndoScope) {
        if let Some(s) = self.stacks.get_mut(scope) {
            if s.applied < s.steps.len() {
                s.steps.truncate(s.applied);
                self.generation += 1;
            }
            s.gesture = None;
        }
    }

    /// Forgets every step of `scope`.
    pub fn clear(&mut self, scope: &UndoScope) {
        if self.stacks.remove(scope).is_some() {
            self.generation += 1;
        }
    }

    /// The scopes that have steps.
    pub fn scopes(&self) -> impl Iterator<Item = &UndoScope> {
        self.stacks
            .iter()
            .filter(|(_, s)| !s.steps.is_empty())
            .map(|(k, _)| k)
    }
}

/// The history of `scope` as the History tab shows it: the stack's own steps, or for a graph the
/// labels of the editor's `History<Graph>`.
pub fn history_view(world: &World, scope: &UndoScope) -> HistoryView {
    if let UndoScope::Host(id) = scope {
        return world
            .get_resource::<HostHistories>()
            .and_then(|h| h.get(id))
            .map(|h| h.view(world))
            .unwrap_or_default();
    }
    view_in(
        world.get_resource::<UndoStack>(),
        world.get_resource::<crate::GraphEditor>(),
        scope,
    )
}

/// [`history_view`] for a system that has the two resources as parameters (a host's history
/// needs the `World`: it reads as empty here, use [`history_view`]).
pub fn view_in(
    stack: Option<&UndoStack>,
    editor: Option<&crate::GraphEditor>,
    scope: &UndoScope,
) -> HistoryView {
    if let UndoScope::Graph(path) = scope {
        return editor.map(|e| e.history_view(path)).unwrap_or_default();
    }
    stack.map(|s| s.view(scope)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(log: &Arc<std::sync::Mutex<Vec<String>>>, text: &str) -> UndoOp {
        let (log, text) = (log.clone(), text.to_string());
        Arc::new(move |_| log.lock().unwrap().push(text.clone()))
    }

    #[test]
    fn a_gesture_is_one_step_and_a_new_step_forgets_the_redo() {
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut s = UndoStack::default();
        let sc = UndoScope::Global;
        // A drag: three changes, the last one final.
        s.record_gesture(
            sc.clone(),
            Some("a".into()),
            "Set a",
            op(&log, "u0"),
            op(&log, "r1"),
            false,
        );
        s.record_gesture(
            sc.clone(),
            Some("a".into()),
            "Set a",
            op(&log, "u1"),
            op(&log, "r2"),
            false,
        );
        s.record_gesture(
            sc.clone(),
            Some("a".into()),
            "Set a",
            op(&log, "u2"),
            op(&log, "r3"),
            true,
        );
        assert_eq!(s.view(&sc).labels, ["Set a"]);
        // Another key, another step.
        s.record_gesture(
            sc.clone(),
            Some("b".into()),
            "Set b",
            op(&log, "ub"),
            op(&log, "rb"),
            true,
        );
        assert_eq!(s.view(&sc).labels, ["Set a", "Set b"]);
        let (label, undo) = s.step_back(&sc).unwrap();
        assert_eq!(label, "Set b");
        let mut w = World::new();
        undo(&mut w);
        let (_, undo) = s.step_back(&sc).unwrap();
        undo(&mut w);
        assert_eq!(
            *log.lock().unwrap(),
            ["ub", "u0"],
            "the first undo of the drag goes to its start"
        );
        assert_eq!(s.view(&sc).applied, 0);
        // A new step drops what could be redone.
        s.record(sc.clone(), "Set c", op(&log, "uc"), op(&log, "rc"));
        assert_eq!(s.view(&sc).labels, ["Set c"]);
        assert!(s.step_forward(&sc).is_none());
    }

    #[test]
    fn the_stack_is_bounded() {
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut s = UndoStack::default();
        for i in 0..HISTORY_LIMIT + 10 {
            s.record(
                UndoScope::Global,
                format!("step {i}"),
                op(&log, "u"),
                op(&log, "r"),
            );
        }
        let v = s.view(&UndoScope::Global);
        assert_eq!(v.labels.len(), HISTORY_LIMIT);
        assert_eq!(v.labels[0], "step 10");
    }
}
