//! **SPIKE** helper: frame time and main-world CPU rows, in the format of the G5 harness
//! (`crates/bevy_prism/examples/support/graph_editor_bench.rs`), for the U0 examples. The
//! main-world CPU is the time from `First` to `Last` (it excludes the render world).

use std::time::Instant;

use bevy::prelude::*;

/// Samples of the row being measured: `(frame ms, main-world ms)`.
#[derive(Resource, Default)]
pub struct Frames {
    first: Option<Instant>,
    dt_ms: f32,
    main_ms: f32,
    row: Option<(String, u32, Vec<(f32, f32)>)>,
}

impl Frames {
    /// The sample of the frame that just ended (valid in `Update`, from the previous frame's
    /// `Last`).
    pub fn sample(&self) -> (f32, f32) {
        (self.dt_ms, self.main_ms)
    }

    /// Starts a row of `frames` frames.
    pub fn begin(&mut self, label: impl Into<String>, frames: u32) {
        self.row = Some((label.into(), frames, Vec::new()));
    }

    /// Whether a row is being measured.
    pub fn busy(&self) -> bool {
        self.row.is_some()
    }
}

/// Installs the timing systems.
pub struct FramesPlugin;

impl Plugin for FramesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Frames>()
            .add_systems(First, |mut f: ResMut<Frames>, t: Res<Time<Real>>| {
                f.first = Some(Instant::now());
                f.dt_ms = t.delta_secs() * 1000.0;
            })
            .add_systems(Update, collect)
            .add_systems(Last, |mut f: ResMut<Frames>| {
                if let Some(t) = f.first {
                    f.main_ms = t.elapsed().as_secs_f32() * 1000.0;
                }
            });
    }
}

fn collect(mut f: ResMut<Frames>) {
    let sample = (f.dt_ms, f.main_ms);
    let mut done = None;
    if let Some((label, left, v)) = f.row.as_mut() {
        v.push(sample);
        *left -= 1;
        if *left == 0 {
            done = Some((label.clone(), std::mem::take(v)));
        }
    }
    if let Some((label, v)) = done {
        f.row = None;
        report(&label, &v);
    }
}

/// Prints one `RESULT` line.
pub fn report(label: &str, v: &[(f32, f32)]) {
    let mut dt: Vec<f32> = v.iter().map(|x| x.0).collect();
    let mut main: Vec<f32> = v.iter().map(|x| x.1).collect();
    dt.sort_by(f32::total_cmp);
    main.sort_by(f32::total_cmp);
    let pick = |s: &[f32], q: f32| s[((s.len() as f32 - 1.0) * q) as usize];
    let avg = |s: &[f32]| s.iter().sum::<f32>() / s.len().max(1) as f32;
    println!(
        "RESULT {label}: {} frames | frame ms avg {:.2} p50 {:.2} p95 {:.2} p99 {:.2} | main-world ms avg {:.2} p95 {:.2}",
        v.len(),
        avg(&dt),
        pick(&dt, 0.5),
        pick(&dt, 0.95),
        pick(&dt, 0.99),
        avg(&main),
        pick(&main, 0.95),
    );
}
