//! The UI baselines of `docs/ux-overhaul-proposal.md` §7.1 (`PRISM_UI_BENCH=1`, run it in
//! `--release`): the inspector closed, then open on each panel the example has (the cost of the
//! first three frames, where the shell and the page are built, and the idle cost after), the
//! switch from one panel to the next, the command palette, and that closing frees everything
//! (U3), with the entity counts and the main-world CPU (the time from `First` to `Last`, as in
//! the G5 harness, `graph_editor_bench.rs`), plus the entity cost of one number input. `RESULT`
//! lines go to the output. Used by `grass` (the six debug panels and Nodes) and `vfx_inspector`
//! (Particles, VFX).
//!
//!   PRISM_UI_BENCH=1 BEVY_ASSET_ROOT=crates/bevy_prism \
//!     cargo run --release -p bevy_prism --example grass --features inspector

use std::collections::VecDeque;
use std::time::Instant;

use bevy::prelude::*;
use bevy::ui::ComputedNode;
use bevy::window::PresentMode;
use bevy::winit::{UpdateMode, WinitSettings};
use bevy_prism::inspector::widgets::controls;
use bevy_prism::inspector::{InspectorUiCommand, Panel};

/// Whether `PRISM_UI_BENCH=1`.
pub fn enabled() -> bool {
    std::env::var("PRISM_UI_BENCH").is_ok_and(|v| v == "1")
}

/// The window's present mode: not paced by the display while measuring.
pub fn present_mode() -> PresentMode {
    if enabled() { PresentMode::AutoNoVsync } else { PresentMode::default() }
}

/// A row being measured: the label, the frames left, the `(frame ms, main-world ms)` samples.
type Row = (String, u32, Vec<(f32, f32)>);

#[derive(Resource, Default)]
struct Bench {
    steps: VecDeque<Step>,
    wait: u32,
    row: Option<Row>,
    started: bool,
    dt_ms: f32,
    main_ms: f32,
    first: Option<Instant>,
}

/// Entities with the inspector closed (the reference of the deltas). A separate resource: the
/// script's own resource is taken out of the world while a step runs.
#[derive(Resource)]
struct Closed(usize);

enum Step {
    Wait(u32),
    Do(Box<dyn Fn(&mut World) + Send + Sync>),
    Measure(String, u32),
    Exit,
}

/// Installs the script: closed, then each of `panels`.
pub fn install(app: &mut App, panels: &'static [Panel]) {
    app.insert_resource(WinitSettings {
        focused_mode: UpdateMode::Continuous,
        unfocused_mode: UpdateMode::Continuous,
    })
    .init_resource::<Bench>()
    .add_systems(First, |mut b: ResMut<Bench>, t: Res<Time<Real>>| {
        b.first = Some(Instant::now());
        b.dt_ms = t.delta_secs() * 1000.0;
    })
    .add_systems(Update, move |world: &mut World| run(world, panels))
    .add_systems(Last, |mut b: ResMut<Bench>| {
        if let Some(f) = b.first {
            b.main_ms = f.elapsed().as_secs_f32() * 1000.0;
        }
    });
}

fn count(world: &mut World) -> (usize, usize, usize) {
    let total = world
        .query::<Entity>()
        .iter(world)
        .filter(|e| {
            world.get_entity(*e).is_ok_and(|e| !e.contains::<bevy::ecs::resource::IsResource>())
        })
        .count();
    let nodes = world.query::<&Node>().iter(world).count();
    let computed = world.query::<&ComputedNode>().iter(world).count();
    (total, nodes, computed)
}

fn program(panels: &'static [Panel]) -> VecDeque<Step> {
    use Step::*;
    let mut s = VecDeque::new();
    s.push_back(Do(Box::new(|w| {
        w.write_message(InspectorUiCommand::Open(false));
    })));
    s.push_back(Wait(240));
    s.push_back(Do(Box::new(|w| {
        let (total, nodes, computed) = count(w);
        w.insert_resource(Closed(total));
        println!(
            "RESULT ui closed (never opened): entities {total}, Node entities {nodes}, ComputedNode {computed}"
        );
    })));
    s.push_back(Measure("inspector closed (never opened)".into(), 300));
    for &panel in panels {
        s.push_back(Do(Box::new(move |w| {
            w.write_message(InspectorUiCommand::Open(true));
            w.write_message(InspectorUiCommand::Show(panel));
        })));
        // The first frames after the switch: the panel is built (or shown) in these.
        s.push_back(Measure(format!("first 3 frames after showing {panel:?}"), 3));
        s.push_back(Wait(90));
        s.push_back(Do(Box::new(move |w| {
            let (total, nodes, computed) = count(w);
            let closed = w.resource::<Closed>().0;
            println!(
                "RESULT ui {panel:?}: entities {total} (+{} over closed), Node entities {nodes}, ComputedNode {computed}",
                total as i64 - closed as i64
            );
        })));
        s.push_back(Measure(format!("inspector open, {panel:?} panel, idle"), 300));
    }
    // Panel switches with the inspector open: the page in use is despawned, the next is built over
    // the next frames behind a skeleton.
    s.push_back(Do(Box::new(|w| {
        w.write_message(InspectorUiCommand::Open(true));
        w.write_message(InspectorUiCommand::Show(Panel::Materials));
    })));
    s.push_back(Wait(60));
    for &panel in panels {
        s.push_back(Do(Box::new(move |w| {
            w.write_message(InspectorUiCommand::Show(panel));
        })));
        s.push_back(Measure(format!("switch to {panel:?}, first 4 frames"), 4));
        s.push_back(Wait(30));
    }
    // The command palette: its first frames and its entities.
    s.push_back(Do(Box::new(|w| {
        w.write_message(InspectorUiCommand::Show(Panel::Materials));
    })));
    s.push_back(Wait(60));
    s.push_back(Do(Box::new(|w| {
        let before = count(w);
        w.insert_resource(PaletteBefore(before));
        w.write_message(InspectorUiCommand::Palette(true));
    })));
    s.push_back(Measure("command palette opening, first 3 frames".into(), 3));
    s.push_back(Do(Box::new(|w| {
        let after = count(w);
        let before = w.resource::<PaletteBefore>().0;
        let st = w.resource::<bevy_prism::inspector::shell::palette::PaletteState>();
        println!(
            "RESULT ui palette open: +{} entities ({} UI nodes), {} commands, search {:.2} ms, open ms [commands, entries, tree, first rows] {:.2?}",
            after.0 as i64 - before.0 as i64,
            after.1 as i64 - before.1 as i64,
            st.entries(),
            st.last_search_ms(),
            st.open_ms()
        );
        w.write_message(InspectorUiCommand::Palette(false));
    })));
    s.push_back(Wait(10));
    // Again, with the glyphs already in the atlas.
    s.push_back(Do(Box::new(|w| {
        w.write_message(InspectorUiCommand::Palette(true));
    })));
    s.push_back(Measure("command palette opening again, first 3 frames".into(), 3));
    s.push_back(Do(Box::new(|w| {
        w.write_message(InspectorUiCommand::Palette(false));
    })));
    s.push_back(Wait(10));
    // Closed again after use: the shell and the page were despawned (U3, prism-az1.22).
    s.push_back(Do(Box::new(|w| {
        w.write_message(InspectorUiCommand::Open(false));
    })));
    s.push_back(Wait(90));
    s.push_back(Do(Box::new(|w| {
        let (total, nodes, computed) = count(w);
        let closed = w.resource::<Closed>().0;
        println!(
            "RESULT ui closed after use (freed): entities {total} ({:+} over never opened), Node entities {nodes}, ComputedNode {computed}",
            total as i64 - closed as i64
        );
    })));
    s.push_back(Measure("inspector closed after use (freed)".into(), 300));
    // The error log as toasts: five errors with the inspector closed, three toasts show.
    s.push_back(Do(Box::new(|w| {
        use bevy_prism::inspector_core::{ErrorEntry, ErrorLog, ErrorSource};
        w.write_message(InspectorUiCommand::Open(false));
        let before = count(w);
        w.insert_resource(ToastsBefore(before));
        let mut log = w.resource_mut::<ErrorLog>();
        for i in 0..5 {
            log.push(ErrorEntry {
                source: ErrorSource::Shader,
                owner: format!("material bench{i}"),
                message: format!("bench error {i}: expected `;`"),
                detail: String::new(),
                file: Some(format!("shaders/bench{i}.wesl")),
                line: Some(3),
                column: Some(9),
                count: 1,
                first_frame: 0,
                last_frame: 0,
                quarantined: false,
            });
        }
    })));
    s.push_back(Wait(10));
    s.push_back(Do(Box::new(|w| {
        use bevy_prism::inspector::widgets::kit::Toasts;
        let toasts = w.resource::<Toasts>().visible().len();
        let after = count(w);
        let before = w.resource::<ToastsBefore>().0;
        println!(
            "RESULT ui error toasts (3 visible at most): {toasts} toasts, {} entities in all ({:.1} per toast), {} UI nodes",
            after.0 as i64 - before.0 as i64,
            (after.0 as i64 - before.0 as i64) as f32 / toasts.max(1) as f32,
            after.2 as i64 - before.2 as i64
        );
    })));
    // One number input (the `NumberField` baseline of G0: about 14 UI nodes, 29 entities).
    s.push_back(Do(Box::new(|w| {
        let before = count(w);
        let root = w.spawn(Node::default()).id();
        let mut queue = bevy::ecs::world::CommandQueue::default();
        {
            let mut c = Commands::new(&mut queue, w);
            for i in 0..100 {
                controls::number(&mut c, root, i as f32);
            }
        }
        queue.apply(w);
        // The text inputs spawn their children in the following frames.
        w.insert_resource(NumberBefore(before));
        w.insert_resource(NumberRoot(root));
    })));
    s.push_back(Wait(10));
    s.push_back(Do(Box::new(|w| {
        let after = count(w);
        let before = w.resource::<NumberBefore>().0;
        println!(
            "RESULT ui number input (the `FeathersNumberInput` the panels use): {:.1} entities each ({:.1} UI nodes each), measured over 100",
            (after.0 - before.0 - 1) as f32 / 100.0,
            (after.2 - before.2) as f32 / 100.0
        );
        let root = w.resource::<NumberRoot>().0;
        w.despawn(root);
    })));
    s.push_back(Wait(10));
    s.push_back(Exit);
    s
}

#[derive(Resource)]
struct PaletteBefore((usize, usize, usize));
#[derive(Resource)]
struct ToastsBefore((usize, usize, usize));
#[derive(Resource)]
struct NumberBefore((usize, usize, usize));
#[derive(Resource)]
struct NumberRoot(Entity);

fn stats(label: &str, v: &[(f32, f32)]) {
    if v.len() <= 6 {
        let each: Vec<String> = v.iter().map(|x| format!("{:.2}", x.1)).collect();
        println!("RESULT ui {label}: main-world ms per frame [{}]", each.join(", "));
    }
    let mut dt: Vec<f32> = v.iter().map(|x| x.0).collect();
    let mut main: Vec<f32> = v.iter().map(|x| x.1).collect();
    dt.sort_by(f32::total_cmp);
    main.sort_by(f32::total_cmp);
    let pick = |s: &[f32], q: f32| s[((s.len() as f32 - 1.0) * q) as usize];
    let avg = |s: &[f32]| s.iter().sum::<f32>() / s.len().max(1) as f32;
    println!(
        "RESULT ui {label}: {} frames | frame ms avg {:.2} p50 {:.2} p95 {:.2} | main-world ms avg {:.2} p50 {:.2} p95 {:.2} max {:.2}",
        v.len(),
        avg(&dt),
        pick(&dt, 0.5),
        pick(&dt, 0.95),
        avg(&main),
        pick(&main, 0.5),
        pick(&main, 0.95),
        main.last().copied().unwrap_or(0.0),
    );
}

fn run(world: &mut World, panels: &'static [Panel]) {
    let mut b = std::mem::take(&mut *world.resource_mut::<Bench>());
    let metrics = (b.dt_ms, b.main_ms);
    if !b.started {
        b.started = true;
        b.steps = program(panels);
    }
    let mut exit = false;
    'f: {
        if b.wait > 0 {
            b.wait -= 1;
            break 'f;
        }
        if let Some((label, left, v)) = b.row.as_mut() {
            v.push(metrics);
            *left -= 1;
            if *left == 0 {
                stats(label, v);
                b.row = None;
            }
            break 'f;
        }
        match b.steps.pop_front() {
            Some(Step::Wait(n)) => b.wait = n,
            Some(Step::Do(f)) => f(world),
            Some(Step::Measure(l, n)) => b.row = Some((l, n, Vec::new())),
            Some(Step::Exit) => exit = true,
            None => {}
        }
    }
    *world.resource_mut::<Bench>() = b;
    if exit {
        world.write_message(AppExit::Success);
    }
}
