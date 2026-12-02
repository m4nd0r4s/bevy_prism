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

pub use prism_particles::{Lod, LodCamera, LodView};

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

    #[test]
    fn screen_size_falls_linearly_then_culls() {
        let lod = Lod::NONE.with_screen_size(2.0, 0.1, 0.3);
        assert_eq!(lod.at_screen(0.5), (1.0, false));
        assert_eq!(lod.at_screen(0.3), (1.0, false));
        let (mid, culled) = lod.at_screen(0.2);
        // Halfway between 0.3 and 0.1, to the default `min_spawn_scale` of 1: no change.
        assert!(!culled && (mid - 1.0).abs() < 1e-6, "{mid}");
        let lod = Lod {
            min_spawn_scale: 0.5,
            ..lod
        };
        let (mid, culled) = lod.at_screen(0.2);
        assert!(!culled && (mid - 0.75).abs() < 1e-5, "{mid}");
        assert_eq!(lod.at_screen(0.1), (0.5, false));
        assert_eq!(lod.at_screen(0.09), (0.0, true));
    }

    #[test]
    fn the_screen_rule_uses_the_camera_that_sees_it_biggest_and_the_fov() {
        use bevy::prelude::Vec3;
        let lod = Lod::NONE.with_screen_size(2.0, 0.1, 0.3);
        let cam = |z: f32, fov: f32| LodCamera {
            position: Vec3::new(0.0, 0.0, z),
            view: LodView::Perspective {
                cot_half_fov: 1.0 / (fov * 0.5).tan(),
            },
        };
        let here = Vec3::ZERO;
        let wide = std::f32::consts::FRAC_PI_4;
        // 2 m at 60 m with a 45 degree lens: 0.08 of the screen: off.
        assert!(lod.evaluate(here, &[cam(60.0, wide)]).1);
        // Another camera, close, sees it: on.
        assert!(!lod.evaluate(here, &[cam(60.0, wide), cam(5.0, wide)]).1);
        // A narrow lens brings it back.
        assert!(!lod.evaluate(here, &[cam(60.0, 0.2)]).1);
        // Orthographic: the distance does not matter, the view's height does.
        let ortho = |half_height: f32| LodCamera {
            position: Vec3::new(0.0, 0.0, 500.0),
            view: LodView::Orthographic { half_height },
        };
        assert!(!lod.evaluate(here, &[ortho(5.0)]).1, "2 / 5 = 0.4");
        assert!(lod.evaluate(here, &[ortho(50.0)]).1, "2 / 50 = 0.04");
        // No cameras, or no rule: no LOD.
        assert_eq!(lod.evaluate(here, &[]), (1.0, false));
        assert_eq!(Lod::NONE.evaluate(here, &[cam(60.0, wide)]), (1.0, false));
    }
}
