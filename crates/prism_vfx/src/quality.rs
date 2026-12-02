//! Scalability: the global [`VfxQuality`] and the per-effect distance [`Lod`].
//!
//! `VfxQuality` is a resource, so a settings menu trades quality for frame time in one place. It
//! scales the spawners of **every** player live (`spawn_scale`), scales the budget of an emitter
//! type when the type is created (`budget_scale`), and switches emitters and tracks that declare a
//! minimum level (`min_quality`). The level presets are [`QualityLevel::Low`] to
//! [`QualityLevel::Epic`].

use bevy::prelude::*;

/// A quality level. Ordered: `Low < Medium < High < Epic`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QualityLevel {
    /// The cheapest: a quarter of the particles, and only what the effect marks as essential.
    Low,
    /// A little over half the particles.
    Medium,
    /// The effect as authored.
    #[default]
    High,
    /// More particles and the extras an effect keeps for the best hardware.
    Epic,
}

impl QualityLevel {
    /// Every level, from the cheapest.
    pub const ALL: [QualityLevel; 4] = [Self::Low, Self::Medium, Self::High, Self::Epic];

    /// The name as written in a `.vfx.ron` (`min_quality: High`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Epic => "Epic",
        }
    }

    /// The level named `name` (`Low`, `Medium`, `High`, `Epic`).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.name() == name)
    }
}

/// The global quality setting of VFX (a resource; `High` by default).
///
/// ```
/// use bevy::prelude::*;
/// use prism_vfx::{QualityLevel, VfxQuality};
/// let mut app = App::new();
/// app.insert_resource(VfxQuality::from_level(QualityLevel::Low));
/// // Later, from a settings menu:
/// app.world_mut().resource_mut::<VfxQuality>().set_level(QualityLevel::Epic);
/// ```
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct VfxQuality {
    /// The level: what an emitter's or a track's `min_quality` is compared with.
    pub level: QualityLevel,
    /// Multiplies every spawner (rates, bursts, per-meter), live. A burst never rounds down to
    /// nothing while this is above zero.
    pub spawn_scale: f32,
    /// Multiplies the budget of an emitter type **when the type is created** (the first time an
    /// effect that uses it plays, or after a hot reload that rebuilt it): an arena cannot grow or
    /// shrink under live instances.
    pub budget_scale: f32,
    /// Multiplies the amplitude of camera shakes (an accessibility setting; `0` turns them off).
    pub shake_scale: f32,
}

impl VfxQuality {
    /// The preset of `level`.
    pub fn from_level(level: QualityLevel) -> Self {
        let (spawn_scale, budget_scale) = match level {
            QualityLevel::Low => (0.25, 0.5),
            QualityLevel::Medium => (0.6, 0.75),
            QualityLevel::High => (1.0, 1.0),
            QualityLevel::Epic => (1.5, 1.5),
        };
        Self {
            level,
            spawn_scale,
            budget_scale,
            shake_scale: 1.0,
        }
    }

    /// Switches to the preset of `level`, keeping `shake_scale`.
    pub fn set_level(&mut self, level: QualityLevel) {
        *self = Self {
            shake_scale: self.shake_scale,
            ..Self::from_level(level)
        };
    }

    /// Is something that needs `min` on?
    pub fn allows(&self, min: QualityLevel) -> bool {
        self.level >= min
    }
}

impl Default for VfxQuality {
    fn default() -> Self {
        Self::from_level(QualityLevel::High)
    }
}

/// Distance LOD of one effect, measured from the nearest active camera to the player.
///
/// Between `reduce_from` and `cull_distance` the spawners scale down linearly to
/// `min_spawn_scale`; past `cull_distance` the player stops spawning and is not drawn (what is
/// alive finishes unseen), and its tracks are off.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lod {
    /// Beyond this distance (m) the effect is off.
    pub cull_distance: Option<f32>,
    /// From this distance (m) the spawn rate starts to fall.
    pub reduce_from: Option<f32>,
    /// The spawn scale at `cull_distance` (`0.25` keeps a quarter of the particles).
    pub min_spawn_scale: f32,
}

impl Lod {
    /// No LOD (the default).
    pub const NONE: Self = Self {
        cull_distance: None,
        reduce_from: None,
        min_spawn_scale: 1.0,
    };

    /// Off beyond `cull_distance`, with the rate falling from `reduce_from` to `min_spawn_scale`.
    pub fn new(cull_distance: f32, reduce_from: f32, min_spawn_scale: f32) -> Self {
        Self {
            cull_distance: Some(cull_distance),
            reduce_from: Some(reduce_from),
            min_spawn_scale,
        }
    }

    /// `(spawn scale, culled)` at `distance` meters.
    pub fn at(&self, distance: f32) -> (f32, bool) {
        if self.cull_distance.is_some_and(|c| distance > c) {
            return (0.0, true);
        }
        let Some(from) = self.reduce_from else {
            return (1.0, false);
        };
        if distance <= from {
            return (1.0, false);
        }
        let end = self
            .cull_distance
            .unwrap_or(from * 2.0)
            .max(from + f32::EPSILON);
        let f = ((distance - from) / (end - from)).clamp(0.0, 1.0);
        (
            1.0 + (self.min_spawn_scale.clamp(0.0, 1.0) - 1.0) * f,
            false,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_ordered_and_scale() {
        assert!(QualityLevel::Low < QualityLevel::Epic);
        let low = VfxQuality::from_level(QualityLevel::Low);
        assert!(low.spawn_scale < VfxQuality::default().spawn_scale);
        assert!(low.allows(QualityLevel::Low) && !low.allows(QualityLevel::Medium));
        assert_eq!(QualityLevel::from_name("Epic"), Some(QualityLevel::Epic));
        assert_eq!(QualityLevel::from_name("epic"), None);
        let mut q = VfxQuality {
            shake_scale: 0.0,
            ..default()
        };
        q.set_level(QualityLevel::Medium);
        assert_eq!(
            q.shake_scale, 0.0,
            "the accessibility setting survives a level change"
        );
    }

    #[test]
    fn lod_falls_linearly_then_culls() {
        let lod = Lod::new(100.0, 40.0, 0.25);
        assert_eq!(lod.at(10.0), (1.0, false));
        assert_eq!(lod.at(40.0), (1.0, false));
        let (mid, culled) = lod.at(70.0);
        assert!(!culled && (mid - 0.625).abs() < 1e-5, "{mid}");
        assert_eq!(lod.at(100.0), (0.25, false));
        assert_eq!(lod.at(100.1), (0.0, true));
        assert_eq!(Lod::NONE.at(1.0e6), (1.0, false));
    }
}
