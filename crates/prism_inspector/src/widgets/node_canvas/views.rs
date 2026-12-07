//! The canvas's view: what it remembers across closing the inspector (a graph's zoom, offset and
//! folded nodes, prism-az1.48) and how it moves (§4.1): the zoom that eases toward the wheel's
//! target in about 70 ms, the pan that carries on for about 140 ms after a release, both off under
//! `reduce_motion`, and both **systems that run only while something moves**.

use std::collections::{HashMap, VecDeque};

use bevy::prelude::*;

use super::NodeCanvas;
use super::geom::{self, Fold};
use crate::theme::PrismTheme;

/// Time constant of the zoom's ease, seconds.
pub const ZOOM_TAU: f32 = 0.07;
/// Time constant of the pan's inertia, seconds.
pub const PAN_TAU: f32 = 0.14;
/// The window the release velocity is averaged over, seconds.
pub const VELOCITY_WINDOW: f32 = 0.08;
/// A release slower than this (px/s) does not glide.
pub const MIN_GLIDE: f32 = 60.0;
/// The glide ends below this speed (px/s).
const STOP_SPEED: f32 = 8.0;

/// A graph's view as the canvas left it.
#[derive(Clone, Debug)]
pub struct SavedView {
    /// The zoom.
    pub zoom: f32,
    /// The offset, in view logical px.
    pub offset: Vec2,
    /// The nodes the author folded.
    pub folds: HashMap<String, Fold>,
}

/// The views of the graphs the canvas showed, by path. A resource, not part of the canvas: closing
/// the inspector frees the canvas (closed means free), and reopening it frames the graph the way
/// it was (prism-az1.48).
#[derive(Resource, Default, Debug)]
pub struct CanvasViews {
    by_path: HashMap<String, SavedView>,
}

impl CanvasViews {
    /// Remembers the view of `path`.
    pub fn remember(&mut self, path: &str, zoom: f32, offset: Vec2, folds: &HashMap<String, Fold>) {
        let v = self.by_path.entry(path.to_string()).or_insert(SavedView {
            zoom,
            offset,
            folds: HashMap::new(),
        });
        v.zoom = zoom;
        v.offset = offset;
        if v.folds != *folds {
            v.folds = folds.clone();
        }
    }

    /// The view of `path`, when the canvas showed it.
    pub fn get(&self, path: &str) -> Option<&SavedView> {
        self.by_path.get(path)
    }
}

/// What moves the view by itself.
#[derive(Clone, Debug, Default)]
pub struct Motion {
    /// The zoom the wheel asked for and the view point it zooms around.
    pub zoom_to: Option<(f32, Vec2)>,
    /// The pan's velocity, view px per second, while it glides.
    pub velocity: Vec2,
    /// The last drag deltas of a pan, `(seconds, view px)`, to average the release velocity.
    samples: VecDeque<(f32, Vec2)>,
}

impl Motion {
    /// Something moves: the system that moves it runs.
    pub fn active(&self) -> bool {
        self.zoom_to.is_some() || self.velocity != Vec2::ZERO
    }

    /// Stops everything (a press, a new gesture, another graph).
    pub fn stop(&mut self) {
        self.zoom_to = None;
        self.velocity = Vec2::ZERO;
        self.samples.clear();
    }

    /// Notes a step of a pan drag at time `t`.
    pub fn record(&mut self, t: f32, delta: Vec2) {
        self.samples.push_back((t, delta));
        while self
            .samples
            .front()
            .is_some_and(|(s, _)| t - *s > VELOCITY_WINDOW * 2.0)
        {
            self.samples.pop_front();
        }
    }

    /// The pan was released at `t`: the average velocity of the last 80 ms (view px per second).
    pub fn release(&mut self, t: f32) -> Vec2 {
        let sum: Vec2 = self
            .samples
            .iter()
            .filter(|(s, _)| t - *s <= VELOCITY_WINDOW)
            .map(|(_, d)| *d)
            .sum();
        self.samples.clear();
        sum / VELOCITY_WINDOW
    }
}

/// Runs while a canvas moves: eases the zoom toward the wheel's target and glides a released pan.
pub(crate) fn animate_view(
    time: Res<Time<Real>>,
    theme: Option<Res<PrismTheme>>,
    mut canvases: Query<&mut NodeCanvas>,
) {
    let dt = time.delta_secs().clamp(0.0, 0.05);
    let reduce = theme.as_ref().is_some_and(|t| t.reduce_motion);
    for mut c in &mut canvases {
        if !c.motion.active() {
            continue;
        }
        if let Some((target, pivot)) = c.motion.zoom_to {
            let (z, o) = if reduce {
                geom::zoom_about(c.zoom, c.offset, target / c.zoom, pivot, c.max_zoom)
            } else {
                // Exponential approach in log space: a notch eases in, no overshoot.
                let k = 1.0 - (-dt / ZOOM_TAU).exp();
                let next = (c.zoom.ln() + (target.ln() - c.zoom.ln()) * k).exp();
                geom::zoom_about(c.zoom, c.offset, next / c.zoom, pivot, c.max_zoom)
            };
            c.zoom = z;
            c.offset = o;
            if reduce || (z / target).ln().abs() < 1e-3 {
                let (z, o) = geom::zoom_about(c.zoom, c.offset, target / c.zoom, pivot, c.max_zoom);
                c.zoom = z;
                c.offset = o;
                c.motion.zoom_to = None;
            }
        }
        let v = c.motion.velocity;
        if v != Vec2::ZERO {
            if reduce {
                c.motion.velocity = Vec2::ZERO;
                continue;
            }
            // The integral of a decaying velocity over the step.
            let decay = (-dt / PAN_TAU).exp();
            c.offset += v * PAN_TAU * (1.0 - decay);
            let v = v * decay;
            c.motion.velocity = if v.length() < STOP_SPEED {
                Vec2::ZERO
            } else {
                v
            };
        }
    }
}

/// Whether any canvas is moving: the run condition of [`animate_view`].
pub(crate) fn moving(canvases: Query<&NodeCanvas>) -> bool {
    canvases.iter().any(|c| c.motion.active())
}
