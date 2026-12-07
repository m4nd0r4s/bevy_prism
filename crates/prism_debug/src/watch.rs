//! `debug::watch_*` values (`docs/phase-4-design.md` §4.2) and the [`DebugWatch`] component.

use std::fmt;

use bevy::math::{Vec2, Vec3, Vec4};
use bevy::prelude::*;

use crate::layout::{WATCH_SLOTS, WATCH_WORDS};

/// A value written by `debug::watch_<type>(slot, value)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WatchValue {
    /// `watch_f32`.
    F32(f32),
    /// `watch_vec2`.
    Vec2(Vec2),
    /// `watch_vec3`.
    Vec3(Vec3),
    /// `watch_vec4`.
    Vec4(Vec4),
    /// `watch_u32`.
    U32(u32),
    /// `watch_i32`.
    I32(i32),
}

impl WatchValue {
    /// The components as `f32` (integers converted).
    pub fn to_vec4(self) -> Vec4 {
        match self {
            Self::F32(x) => Vec4::new(x, 0.0, 0.0, 0.0),
            Self::Vec2(v) => v.extend(0.0).extend(0.0),
            Self::Vec3(v) => v.extend(0.0),
            Self::Vec4(v) => v,
            Self::U32(x) => Vec4::new(x as f32, 0.0, 0.0, 0.0),
            Self::I32(x) => Vec4::new(x as f32, 0.0, 0.0, 0.0),
        }
    }
}

impl fmt::Display for WatchValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::F32(x) => write!(f, "{x}"),
            Self::Vec2(v) => write!(f, "({}, {})", v.x, v.y),
            Self::Vec3(v) => write!(f, "({}, {}, {})", v.x, v.y, v.z),
            Self::Vec4(v) => write!(f, "({}, {}, {}, {})", v.x, v.y, v.z, v.w),
            Self::U32(x) => write!(f, "{x}u"),
            Self::I32(x) => write!(f, "{x}i"),
        }
    }
}

/// Decodes the [`WATCH_SLOTS`] slots starting at `w[0]` (only the written ones).
pub fn decode_watch(w: &[u32]) -> Vec<(u32, WatchValue)> {
    let mut out = Vec::new();
    for slot in 0..WATCH_SLOTS {
        let b = slot * WATCH_WORDS;
        let Some(s) = w.get(b..b + WATCH_WORDS) else {
            break;
        };
        let f = |i: usize| f32::from_bits(s[i]);
        let v = match s[0] {
            1 => WatchValue::F32(f(1)),
            2 => WatchValue::Vec2(Vec2::new(f(1), f(2))),
            3 => WatchValue::Vec3(Vec3::new(f(1), f(2), f(3))),
            4 => WatchValue::Vec4(Vec4::new(f(1), f(2), f(3), f(4))),
            5 => WatchValue::U32(s[1]),
            6 => WatchValue::I32(s[1] as i32),
            _ => continue,
        };
        out.push((slot as u32, v));
    }
    out
}

/// Names of the `debug::watch_*` slots and logging, for a job (on the job entity) or for the
/// pixel inspector (on the camera entity).
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_debug::DebugWatch;
/// # fn f(mut commands: Commands, job: Entity) {
/// commands.entity(job).insert(DebugWatch::labels(["velocity", "dist"]).log());
/// # }
/// ```
#[derive(Component, Clone, Debug, Default, Reflect)]
#[reflect(Component, Default)]
pub struct DebugWatch {
    /// Name of each slot (index = slot).
    pub labels: Vec<String>,
    /// Logs every new readback (`info!`).
    pub log: bool,
    /// Index of the element read from the job's bindings for thread `gid` (thread inspector). The
    /// default is the dispatch's linear index: `gid.x + gid.y * width + gid.z * width * height`,
    /// with width/height = workgroups × `@workgroup_size`. Not reflected (a function pointer): a
    /// `DebugWatch` made from a schema reads the default index.
    #[reflect(ignore)]
    pub index: Option<fn(UVec3) -> u64>,
}

impl DebugWatch {
    /// Names of slots 0, 1, ...
    pub fn labels<S: Into<String>>(labels: impl IntoIterator<Item = S>) -> Self {
        Self {
            labels: labels.into_iter().map(Into::into).collect(),
            log: false,
            index: None,
        }
    }

    /// Replaces the default element index of each binding (thread inspector).
    pub fn index(mut self, f: fn(UVec3) -> u64) -> Self {
        self.index = Some(f);
        self
    }

    /// Turns on logging of new readbacks.
    pub fn log(mut self) -> Self {
        self.log = true;
        self
    }

    /// Name of the slot (`slot<n>` if unnamed).
    pub fn label(&self, slot: u32) -> String {
        self.labels
            .get(slot as usize)
            .cloned()
            .unwrap_or_else(|| format!("slot{slot}"))
    }

    /// `name = value, ...` for the log.
    pub fn describe(&self, values: &[(u32, WatchValue)]) -> String {
        values
            .iter()
            .map(|(s, v)| format!("{} = {v}", self.label(*s)))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_written_slots_only() {
        let mut w = vec![0u32; WATCH_SLOTS * WATCH_WORDS];
        w[0] = 3;
        w[1] = 1.0f32.to_bits();
        w[2] = 2.0f32.to_bits();
        w[3] = 3.0f32.to_bits();
        w[2 * WATCH_WORDS] = 6;
        w[2 * WATCH_WORDS + 1] = (-5i32) as u32;
        let v = decode_watch(&w);
        assert_eq!(
            v,
            [
                (0, WatchValue::Vec3(Vec3::new(1.0, 2.0, 3.0))),
                (2, WatchValue::I32(-5))
            ]
        );
        let d = DebugWatch::labels(["n"]);
        assert_eq!(d.describe(&v), "n = (1, 2, 3), slot2 = -5i");
    }
}
