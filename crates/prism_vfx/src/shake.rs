//! Camera shake: the [`CameraShake`] component and the tiny default system that applies it.
//!
//! The model is trauma (Squirrel Eiserloh's GDC talk): `trauma` in `[0, 1]` is added by impacts
//! (a [`CameraShakeTrack`](crate::CameraShakeTrack), or your own code) and decays linearly; the shake
//! you see is `trauma²` times a smooth noise, as a small offset and a small rotation of the camera.
//!
//! The camera's `Transform` is **not** changed for the rest of your game: the shake is applied just
//! before the transforms propagate and the camera's own `Transform` is put back right after, so
//! a camera controller that reads or writes it sees its own values, and the render sees the
//! shaken `GlobalTransform`.
//!
//! The system is replaceable: a camera without a `CameraShake` is left alone, and every shake a
//! track asks for is also a [`ShakeImpulse`] message, so a game with its own camera rig can read
//! those instead.

use bevy::prelude::*;
use bevy::transform::TransformSystems;

use crate::quality::VfxQuality;

/// Shake of a camera (a component on the camera entity). See the [module docs](self).
///
/// ```
/// use bevy::prelude::*;
/// use prism_vfx::CameraShake;
/// let mut shake = CameraShake::default();
/// shake.add_impulse(0.6, 0.4); // trauma 0.6, gone in 0.4 s
/// assert!(shake.amount() > 0.3);
/// ```
#[derive(Component, Clone, Debug, Reflect)]
#[reflect(Component, Default)]
pub struct CameraShake {
    /// Current trauma in `[0, 1]`.
    pub trauma: f32,
    /// Trauma lost per second.
    pub decay: f32,
    /// Largest offset in the camera's own axes (meters) at trauma 1.
    pub max_translation: Vec3,
    /// Largest turn around the camera's own axes (`pitch`, `yaw`, `roll`, radians) at trauma 1.
    pub max_rotation: Vec3,
    /// How fast the noise moves (Hz).
    pub frequency: f32,
    /// Seed of the noise.
    pub seed: u32,
    time: f32,
    /// The camera's real transform while the shake is applied (between the two systems).
    base: Option<Transform>,
}

impl Default for CameraShake {
    fn default() -> Self {
        Self {
            trauma: 0.0,
            decay: 1.0,
            max_translation: Vec3::new(0.25, 0.25, 0.1),
            max_rotation: Vec3::new(0.03, 0.03, 0.05),
            frequency: 22.0,
            seed: 0x5ea4,
            time: 0.0,
            base: None,
        }
    }
}

impl CameraShake {
    /// Adds `amount` of trauma (clamped to 1) and keeps the decay.
    pub fn add_trauma(&mut self, amount: f32) {
        self.trauma = (self.trauma + amount).clamp(0.0, 1.0);
    }

    /// Adds `amount` of trauma and sets the decay so that **all** the trauma is gone in `seconds`
    /// (an impulse that lasts as long as the effect that caused it).
    pub fn add_impulse(&mut self, amount: f32, seconds: f32) {
        self.add_trauma(amount);
        self.decay = self.trauma / seconds.max(1.0 / 120.0);
    }

    /// The strength of the shake right now: `trauma²`.
    pub fn amount(&self) -> f32 {
        self.trauma * self.trauma
    }

    /// The offset and the rotation the camera is shaken by at the current trauma and time.
    pub fn sample(&self) -> (Vec3, Quat) {
        let a = self.amount();
        if a <= 0.0 {
            return (Vec3::ZERO, Quat::IDENTITY);
        }
        let t = self.time * self.frequency;
        let n = |axis: u32| noise(t, self.seed.wrapping_add(axis.wrapping_mul(0x9e37_79b9)));
        let offset = Vec3::new(n(0), n(1), n(2)) * self.max_translation * a;
        let rot = Quat::from_euler(
            EulerRot::YXZ,
            n(3) * self.max_rotation.y * a,
            n(4) * self.max_rotation.x * a,
            n(5) * self.max_rotation.z * a,
        );
        (offset, rot)
    }
}

/// A shake somebody asked for by message (the `CameraShake` track sends it to every camera that has
/// a [`CameraShake`], and this message tells *your* code about it if you apply shakes yourself).
#[derive(Message, Clone, Debug, PartialEq)]
pub struct ShakeImpulse {
    /// The amplitude (trauma added), already scaled by distance and `VfxQuality::shake_scale`.
    pub trauma: f32,
    /// Seconds until it is gone.
    pub seconds: f32,
    /// Where it came from.
    pub position: Vec3,
}

/// Smooth value noise in `[-1, 1]`: a hash at the integers, smoothstep between them.
fn noise(x: f32, seed: u32) -> f32 {
    let i = x.floor();
    let f = x - i;
    let h = |k: i32| {
        let mut v = (k as u32) ^ seed.wrapping_mul(0x85eb_ca6b);
        v = v.wrapping_mul(0x27d4_eb2f);
        v ^= v >> 15;
        v = v.wrapping_mul(0x1656_67b1);
        v ^= v >> 13;
        (v & 0xffff) as f32 / 32767.5 - 1.0
    };
    let u = f * f * (3.0 - 2.0 * f);
    let a = h(i as i32);
    let b = h(i as i32 + 1);
    a + (b - a) * u
}

/// Advances the trauma and puts the shake on the cameras, right before the transforms propagate.
fn apply(
    time: Res<Time>,
    quality: Res<VfxQuality>,
    mut cameras: Query<(&mut CameraShake, &mut Transform)>,
) {
    let dt = time.delta_secs();
    for (mut shake, mut transform) in &mut cameras {
        if shake.trauma <= 0.0 {
            shake.base = None;
            continue;
        }
        let decay = shake.decay;
        shake.time += dt;
        shake.trauma = (shake.trauma - decay * dt).max(0.0);
        let (offset, rot) = shake.sample();
        let (offset, rot) = if quality.shake_scale == 1.0 {
            (offset, rot)
        } else {
            (
                offset * quality.shake_scale,
                Quat::IDENTITY.slerp(rot, quality.shake_scale.clamp(0.0, 1.0)),
            )
        };
        let base = *transform;
        shake.base = Some(base);
        transform.translation = base.translation + base.rotation * offset;
        transform.rotation = base.rotation * rot;
    }
}

/// Puts the camera's own transform back, after the propagation.
fn restore(mut cameras: Query<(&mut CameraShake, &mut Transform)>) {
    for (mut shake, mut transform) in &mut cameras {
        if let Some(base) = shake.base.take() {
            *transform = base;
        }
    }
}

pub(crate) fn build(app: &mut App) {
    app.add_message::<ShakeImpulse>().add_systems(
        PostUpdate,
        (
            apply
                .after(crate::tracks::VfxTrackSystems::Tracks)
                .before(TransformSystems::Propagate),
            restore.after(TransformSystems::Propagate),
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trauma_is_squared_and_clamped() {
        let mut s = CameraShake::default();
        s.add_trauma(0.5);
        assert!((s.amount() - 0.25).abs() < 1e-6);
        s.add_trauma(5.0);
        assert_eq!(s.trauma, 1.0);
        s.add_impulse(0.5, 0.5);
        assert!((s.decay - 2.0).abs() < 1e-5, "all the trauma gone in 0.5 s");
    }

    #[test]
    fn noise_is_smooth_bounded_and_deterministic() {
        let mut last = noise(0.0, 7);
        for i in 1..2000 {
            let x = i as f32 * 0.01;
            let v = noise(x, 7);
            assert!((-1.01..=1.01).contains(&v));
            assert!(
                (v - last).abs() < 0.2,
                "a 0.01 step moved the noise by {}",
                (v - last).abs()
            );
            last = v;
        }
        assert_eq!(noise(3.3, 7), noise(3.3, 7));
        assert_ne!(noise(3.3, 7), noise(3.3, 8));
    }

    #[test]
    fn no_trauma_no_shake() {
        let s = CameraShake::default();
        assert_eq!(s.sample(), (Vec3::ZERO, Quat::IDENTITY));
    }
}
