//! Particle layouts: which attributes each particle carries, and how they are stored.
//!
//! A layout is a Rust struct with `#[derive(ParticleLayout)]` (the only new derive of the
//! particles feature, decision D8: it is **data**, like `GpuType`, and has no hooks). Each field
//! has a *role* that tells the built-in stages what to read, or none (a custom attribute):
//!
//! ```
//! use bevy::prelude::*;
//! use prism_particles::prelude::*;
//!
//! #[derive(ParticleLayout, Clone, Copy)]
//! struct Ember {
//!     #[particle(position)] pos: Vec3,
//!     #[particle(velocity)] vel: Vec3,
//!     #[particle(age)] age: f32,
//!     #[particle(lifetime)] life: f32,
//!     #[particle(size)] size: f32,
//!     #[particle(color)] color: Vec4,
//!     #[particle(rotation)] spin: f32,
//!     heat: f32,                        // custom attribute
//! }
//!
//! assert_eq!(Ember::NAME, "ember");
//! assert_eq!(Ember::MODULE, "prism_generated::ember");
//! assert!(Ember::wesl().contains("struct Ember"));
//! ```
//!
//! `collide = Depth` reads the velocity, so a layout without one is a compile error:
//!
//! ```compile_fail
//! use bevy::prelude::*;
//! use prism_particles::prelude::*;
//!
//! #[derive(ParticleLayout, Clone, Copy)]
//! struct Pin {
//!     #[particle(position)] pos: Vec3,
//!     #[particle(age)] age: f32,
//!     #[particle(lifetime)] life: f32,
//! }
//!
//! #[derive(ParticleModule, Asset, TypePath, Clone)]
//! #[particles(layout = Pin, shader = "vfx/pins.wesl", capacity = 8, collide = Depth)]
//! struct Pins { #[param] x: f32 }
//! // error: Pins: `collide = Depth` needs a layout with a #[particle(velocity)] field
//! ```
//!
//! # Roles
//!
//! | Role | Rust type | Required | Read by |
//! |---|---|---|---|
//! | `position` | `Vec3` | yes | integration, collision, sorting, the draw |
//! | `age` | `f32` | yes | ageing, death, the draw's `life01` |
//! | `lifetime` | `f32` | yes | death (`life <= 0` is a dead slot) |
//! | `velocity` | `Vec3` | no | integration (`pos += vel * dt`), collision |
//! | `size` | `f32` | no | the draw (default 0.05) |
//! | `color` | `Vec4` (linear RGBA) | no | the draw (default white) |
//! | `rotation` | `f32` (radians) | no | the draw, with `ParticleMaterial::EXTRAS` |
//! | `axis` | `Vec3` | no | the oriented and mesh renderers (the plane's normal, the spin axis); default `+Y` |
//! | `mesh_index` | `u32` | no | the mesh renderer's `mesh_index` slot of the draw record (which mesh of a list) |
//! | `frame` | `f32` | no | flipbooks: the frame the particle shows (`StdParticleMaterial`) |
//! | `ribbon_id` | `u32` | with ribbons | the ribbon a particle belongs to; unset (`0xffffffff`), it is the instance's row |
//! | `ribbon_order` | `u32` | with ribbons | the order of a ribbon's points; set by the simulation to the instance's spawn count |
//!
//! Every other field is a custom attribute: any [`GpuType`] (`f32`, `u32`, `Vec2`..`Vec4`, ...).
//! The five renderer roles are ordinary cold fields to the simulation (they are written by
//! `spawn()` and `update()` like any other); the draw reads them at the offsets the derive
//! computed ([`LayoutDesc::role_offsets`]). A renderer whose roles the layout lacks is a
//! [`DefineError`](crate::DefineError) when the emitter type is defined, naming the field to add:
//! a ribbon needs `ribbon_id` and `ribbon_order`, a stretched renderer needs a `velocity`.
//!
//! # Hot and cold
//!
//! The split is automatic. The **hot** buffer is always the 32-byte [`ParticleCore`]
//! (`position`, `age`, `velocity`, `lifetime`): what collision, sorting and ageing read every
//! frame. Everything else is **cold** ([`ParticleLayout::Cold`], generated, 16-byte aligned):
//! `update` only writes it when the particle's cold attributes changed. The cold struct always
//! starts with the header `color`, `size`, `rotation` (defaults when the layout has no such role),
//! so the draw reads any layout through one fixed kernel; the custom fields follow in
//! declaration order. `#[particle(cold)]` is accepted on any non-core field; `#[particle(hot)]`
//! is not supported yet (the hot buffer is the fixed core), see `docs/vfx-particles-proposal.md`
//! "Deviations (V1)".
//!
//! # The generated WESL
//!
//! The module `prism_generated::<name>` (or `bevy_prism::vfx` for [`StdParticle`]) holds the
//! struct, the two input structs of the hooks and the load/store helpers the simulation uses, so a
//! module never sees the split:
//!
//! ```wesl
//! import prism_generated::ember::{Ember, SpawnInput, UpdateInput, life01};
//! fn spawn(in: SpawnInput) -> Ember { var p = in.particle; p.heat = 1.0; return p; }
//! fn update(in: UpdateInput, p: Ember) -> Ember { var q = p; q.heat = 1.0 - life01(q); return q; }
//! ```
//!
//! WESL has no generics, so the layout-dependent parts (`SpawnInput.particle`, `life01(p)`) live
//! in the layout's module and the layout-independent blocks (shapes, forces, random, ...) in
//! `bevy_prism::particles::*` take plain vectors and scalars.

use bevy::prelude::*;
use prism_gpu::{GpuLayout, GpuType};

use crate::types::{Particle, ParticleCore, ParticleLook};

/// What a layout field is for. The built-in stages read the roles; `Custom` fields are the
/// module's own attributes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// World position (`Vec3`). Required.
    Position,
    /// Velocity (`Vec3`).
    Velocity,
    /// Age in seconds (`f32`). Required.
    Age,
    /// Total lifetime in seconds (`f32`). Required.
    Lifetime,
    /// Billboard size (`f32`).
    Size,
    /// Linear RGBA color (`Vec4`).
    Color,
    /// Rotation around the view axis (or, for oriented and mesh particles, around `axis`),
    /// radians (`f32`).
    Rotation,
    /// The plane's normal (oriented renderer) or spin axis (mesh renderer), `Vec3`.
    Axis,
    /// Which mesh of a list the mesh renderer draws (`u32`).
    MeshIndex,
    /// The flipbook frame the particle shows (`f32`).
    Frame,
    /// The ribbon the particle belongs to (`u32`).
    RibbonId,
    /// The order of the particle in its ribbon (`u32`): set by the simulation to the instance's
    /// spawn count.
    RibbonOrder,
    /// A module-defined attribute.
    Custom,
}

impl Role {
    /// The role named in `#[particle(..)]`.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "position" => Self::Position,
            "velocity" => Self::Velocity,
            "age" => Self::Age,
            "lifetime" => Self::Lifetime,
            "size" => Self::Size,
            "color" => Self::Color,
            "rotation" => Self::Rotation,
            "axis" => Self::Axis,
            "mesh_index" => Self::MeshIndex,
            "frame" => Self::Frame,
            "ribbon_id" => Self::RibbonId,
            "ribbon_order" => Self::RibbonOrder,
            _ => return None,
        })
    }

    /// Is this one of the five roles the renderers read (stored like a custom field, in the cold
    /// buffer after the header)?
    pub fn is_renderer(self) -> bool {
        matches!(
            self,
            Self::Axis | Self::MeshIndex | Self::Frame | Self::RibbonId | Self::RibbonOrder
        )
    }

    /// Does this role live in the hot buffer ([`ParticleCore`])?
    pub fn is_hot(self) -> bool {
        matches!(
            self,
            Self::Position | Self::Velocity | Self::Age | Self::Lifetime
        )
    }
}

/// One field of a layout, as the WESL generator sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutField {
    /// Field name (the same in Rust and WESL).
    pub name: String,
    /// WGSL type (`vec3<f32>`, `f32`, `u32`, ...).
    pub wgsl: String,
    /// Role.
    pub role: Role,
    /// Where the field starts in the cold element, in 32-bit words (set by the derive for the
    /// renderer roles, which the draw reads by offset; `u32::MAX` when unknown).
    pub cold_word: u32,
    /// `#[particle(forward)]`: a sub-emitter's child reads the field in `in.parent.custom`
    /// (components packed in declaration order, at most four).
    pub forward: bool,
}

impl LayoutField {
    /// A role field with the type the role fixes.
    pub fn role(name: &str, role: Role) -> Self {
        let wgsl = match role {
            Role::Position | Role::Velocity | Role::Axis => "vec3<f32>",
            Role::Color => "vec4<f32>",
            Role::MeshIndex | Role::RibbonId | Role::RibbonOrder => "u32",
            _ => "f32",
        };
        Self {
            name: name.into(),
            wgsl: wgsl.into(),
            role,
            cold_word: u32::MAX,
            forward: false,
        }
    }

    /// A role field that sits at word `cold_word` of the cold element (`offset_of!(..) / 4`).
    pub fn role_at(name: &str, role: Role, cold_word: u32) -> Self {
        Self {
            cold_word,
            ..Self::role(name, role)
        }
    }

    /// A custom field of GPU type `T`.
    pub fn custom<T: GpuLayout>(name: &str) -> Self {
        Self::custom_wgsl(name, &T::wgsl_type())
    }

    /// A custom field with an explicit WGSL type.
    pub fn custom_wgsl(name: &str, wgsl: &str) -> Self {
        Self {
            name: name.into(),
            wgsl: wgsl.into(),
            role: Role::Custom,
            cold_word: u32::MAX,
            forward: false,
        }
    }

    /// Marks the field `#[particle(forward)]`.
    pub fn forwarded(mut self) -> Self {
        self.forward = true;
        self
    }

    /// The scalar components the field takes in `Particle.custom` when forwarded, or `None` if its
    /// type cannot be forwarded (`f32`, `u32`, `i32` and `vec2`..`vec4` of `f32`, `u32` or `i32`).
    fn forward_components(&self) -> Option<Vec<(&'static str, &'static str)>> {
        // (component accessor, type of the component)
        let t = self.wgsl.as_str();
        let comps = |n: usize, ty: &'static str| {
            Some(
                ["x", "y", "z", "w"][..n]
                    .iter()
                    .map(|c| (*c, ty))
                    .collect::<Vec<_>>(),
            )
        };
        match t {
            "f32" => Some(vec![("", "f32")]),
            "u32" => Some(vec![("", "u32")]),
            "i32" => Some(vec![("", "i32")]),
            "vec2<f32>" => comps(2, "f32"),
            "vec3<f32>" => comps(3, "f32"),
            "vec4<f32>" => comps(4, "f32"),
            "vec2<u32>" => comps(2, "u32"),
            "vec3<u32>" => comps(3, "u32"),
            "vec4<u32>" => comps(4, "u32"),
            "vec2<i32>" => comps(2, "i32"),
            "vec3<i32>" => comps(3, "i32"),
            "vec4<i32>" => comps(4, "i32"),
            _ => None,
        }
    }
}

/// A layout described for the WESL generator (what `#[derive(ParticleLayout)]` emits).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutDesc {
    /// WESL struct name (`Ember`).
    pub struct_name: String,
    /// WESL module that holds the struct and helpers (`prism_generated::ember`).
    pub module: String,
    /// WESL type of the cold struct as written inside the module (`EmberCold`, imported from
    /// `cold_module`, or `types::ParticleLook` for the standard layout).
    pub cold_type: String,
    /// The `import` line that brings the cold type into scope (empty if `cold_type` is
    /// path-qualified).
    pub cold_import: String,
    /// The standard layout: `struct_name` is an alias of the canonical `types::Particle`, which
    /// is also the event type, so there is no struct to declare and no conversion to write.
    pub standard: bool,
    /// The fields, in declaration order.
    pub fields: Vec<LayoutField>,
}

/// Why a field list is not a valid layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutError {
    /// A required role is missing.
    Missing(&'static str),
    /// A role appears twice.
    Duplicate(&'static str),
    /// A `#[particle(forward)]` field has a type that cannot be forwarded (the field's name).
    ForwardType(String),
    /// The `#[particle(forward)]` fields have more than the four components of
    /// `Particle.custom`.
    ForwardTooMany(usize),
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(r) => write!(f, "the layout has no #[particle({r})] field"),
            Self::Duplicate(r) => write!(f, "more than one #[particle({r})] field"),
            Self::ForwardType(n) => write!(
                f,
                "`#[particle(forward)]` on `{n}`: only f32, u32, i32 and vec2..vec4 of them can be \
                 forwarded"
            ),
            Self::ForwardTooMany(n) => write!(
                f,
                "the `#[particle(forward)]` fields have {n} components; a sub-emitter child \
                 receives at most 4 (`Particle.custom`)"
            ),
        }
    }
}

impl std::error::Error for LayoutError {}

impl LayoutDesc {
    fn by_role(&self, role: Role) -> Option<&LayoutField> {
        self.fields.iter().find(|f| f.role == role)
    }

    /// Checks the roles: position, age and lifetime exactly once; the others at most once.
    pub fn validate(&self) -> Result<(), LayoutError> {
        for (role, name, required) in [
            (Role::Position, "position", true),
            (Role::Age, "age", true),
            (Role::Lifetime, "lifetime", true),
            (Role::Velocity, "velocity", false),
            (Role::Size, "size", false),
            (Role::Color, "color", false),
            (Role::Rotation, "rotation", false),
            (Role::Axis, "axis", false),
            (Role::MeshIndex, "mesh_index", false),
            (Role::Frame, "frame", false),
            (Role::RibbonId, "ribbon_id", false),
            (Role::RibbonOrder, "ribbon_order", false),
        ] {
            match self.fields.iter().filter(|f| f.role == role).count() {
                0 if required => return Err(LayoutError::Missing(name)),
                0 | 1 => {}
                _ => return Err(LayoutError::Duplicate(name)),
            }
        }
        let mut comps = 0;
        for f in self.fields.iter().filter(|f| f.forward) {
            match f.forward_components() {
                Some(c) => comps += c.len(),
                None => return Err(LayoutError::ForwardType(f.name.clone())),
            }
        }
        if comps > 4 {
            return Err(LayoutError::ForwardTooMany(comps));
        }
        Ok(())
    }

    /// Does the layout have a velocity (collision and integration need one)?
    pub fn has_velocity(&self) -> bool {
        self.by_role(Role::Velocity).is_some()
    }

    /// Does the layout have a field with this role?
    pub fn has_role(&self, role: Role) -> bool {
        self.by_role(role).is_some()
    }

    /// Where the draw finds the renderer roles in the cold element.
    pub fn role_offsets(&self) -> RoleOffsets {
        let at = |r| self.by_role(r).map_or(RoleOffsets::NONE, |f| f.cold_word);
        RoleOffsets {
            axis: at(Role::Axis),
            mesh_index: at(Role::MeshIndex),
            frame: at(Role::Frame),
            ribbon_id: at(Role::RibbonId),
            ribbon_order: at(Role::RibbonOrder),
        }
    }

    /// The cold fields after the header: the custom attributes and the renderer roles, in
    /// declaration order.
    fn cold_extras(&self) -> impl Iterator<Item = &LayoutField> {
        self.fields
            .iter()
            .filter(|f| f.role == Role::Custom || f.role.is_renderer())
    }

    /// The WESL source of the layout's module (without any trailing compatibility code).
    ///
    /// # Panics
    ///
    /// If the layout is not valid ([`LayoutDesc::validate`]).
    pub fn wesl(&self) -> String {
        if let Err(e) = self.validate() {
            panic!("invalid particle layout `{}`: {e}", self.struct_name);
        }
        let s = &self.struct_name;
        let cold = &self.cold_type;
        let name = |role| self.by_role(role).map(|f| f.name.as_str());
        let (pos, age, life) = (
            name(Role::Position).unwrap_or("pos"),
            name(Role::Age).unwrap_or("age"),
            name(Role::Lifetime).unwrap_or("life"),
        );
        let mut o = String::new();
        o.push_str(&format!(
            "// Generated by prism_particles from `#[derive(ParticleLayout)]` (layout `{s}`). Do not edit.\n"
        ));
        o.push_str("import bevy_prism::particles::types;\n");
        if !self.cold_import.is_empty() {
            o.push_str(&self.cold_import);
            o.push('\n');
        }
        o.push('\n');
        if self.standard {
            o.push_str(&format!("alias {s} = types::Particle;\n\n"));
        } else {
            o.push_str(&format!("struct {s} {{\n"));
            for f in &self.fields {
                o.push_str(&format!("    {}: {},\n", f.name, f.wgsl));
            }
            o.push_str("}\n\n");
        }
        // The two inputs of the hooks. `particle` is the layout's default particle.
        o.push_str(&format!(
            "// Input of `spawn`: `particle` is the default particle (at the instance origin, at rest,\n\
             // 1 s lifetime), `parent` the dying parent of a sub-emitter child. `index` counts the\n\
             // spawns of one request (a rate or burst step, or one `emit`). The `emit_*` fields come\n\
             // from `VfxCommands::emit` (for a rate or burst: the instance origin, +Y, the instance's\n\
             // `user`); `spawn_t` goes from 0 to 1 over the spawns of a request (`Spawn::per_meter`\n\
             // spreads them along the instance's motion: lerp from\n\
             // `instance.prev_world_from_local[3].xyz` to `origin`). `instance` is the instance's\n\
             // table row: its `params`, `time`, `user` and both transforms.\n\
             struct SpawnInput {{\n\
             \x20   particle: {s},\n\
             \x20   index: u32,\n\
             \x20   seed: u32,\n\
             \x20   time: f32,\n\
             \x20   dt: f32,\n\
             \x20   origin: vec3<f32>,\n\
             \x20   world_from_local: mat4x4<f32>,\n\
             \x20   from_event: bool,\n\
             \x20   parent: types::Particle,\n\
             \x20   emit_position: vec3<f32>,\n\
             \x20   emit_normal: vec3<f32>,\n\
             \x20   emit_user: u32,\n\
             \x20   spawn_t: f32,\n\
             \x20   instance: types::ParticleInstance,\n\
             }}\n\n\
             // Input of `update`. `index` is the local index inside the instance's slice, `slot` the\n\
             // particle's index in the whole arena (what `neighbors()` skips as the particle itself).\n\
             struct UpdateInput {{\n\
             \x20   index: u32,\n\
             \x20   seed: u32,\n\
             \x20   time: f32,\n\
             \x20   dt: f32,\n\
             \x20   origin: vec3<f32>,\n\
             \x20   instance: types::ParticleInstance,\n\
             \x20   slot: u32,\n\
             }}\n\n\
             // Input of `on_collide`, called when the particle hit an analytic collider faster than\n\
             // the emitter's `event_speed`. `point` and `normal` are the contact (world space; the\n\
             // particle was already moved out and its velocity answered), `speed` the speed along the\n\
             // normal before the answer, `collider` the collider's index in the world and `tag` its\n\
             // `ParticleCollider::with_tag` value.\n\
             struct CollideInput {{\n\
             \x20   index: u32,\n\
             \x20   seed: u32,\n\
             \x20   time: f32,\n\
             \x20   dt: f32,\n\
             \x20   origin: vec3<f32>,\n\
             \x20   instance: types::ParticleInstance,\n\
             \x20   slot: u32,\n\
             \x20   point: vec3<f32>,\n\
             \x20   normal: vec3<f32>,\n\
             \x20   speed: f32,\n\
             \x20   collider: u32,\n\
             \x20   tag: u32,\n\
             }}\n\n\
             // Input of `on_death`, called once when the particle dies (of old age, or killed by a\n\
             // collision: `killed`), before its slot is freed.\n\
             struct DeathInput {{\n\
             \x20   index: u32,\n\
             \x20   seed: u32,\n\
             \x20   time: f32,\n\
             \x20   dt: f32,\n\
             \x20   origin: vec3<f32>,\n\
             \x20   instance: types::ParticleInstance,\n\
             \x20   slot: u32,\n\
             \x20   killed: bool,\n\
             }}\n\n"
        ));
        // defaults
        o.push_str(&format!(
            "fn defaults(origin: vec3<f32>) -> {s} {{\n    var p: {s};\n"
        ));
        for f in &self.fields {
            let n = &f.name;
            let v = match f.role {
                Role::Position => "origin".to_string(),
                Role::Lifetime => "1.0".to_string(),
                Role::Size => "0.05".to_string(),
                Role::Color => "vec4<f32>(1.0)".to_string(),
                Role::Axis => "vec3<f32>(0.0, 1.0, 0.0)".to_string(),
                // Unset: the simulation takes the instance's row.
                Role::RibbonId => "0xffffffffu".to_string(),
                _ => format!("{}()", f.wgsl),
            };
            o.push_str(&format!("    p.{n} = {v};\n"));
        }
        o.push_str("    return p;\n}\n\n");
        // from_parts
        o.push_str(&format!(
            "fn from_parts(c: types::ParticleCore, l: {cold}) -> {s} {{\n    var p: {s};\n"
        ));
        for f in &self.fields {
            let n = &f.name;
            let src = match f.role {
                Role::Position => "c.pos".to_string(),
                Role::Velocity => "c.vel".to_string(),
                Role::Age => "c.age".to_string(),
                Role::Lifetime => "c.life".to_string(),
                Role::Size => "l.size".to_string(),
                Role::Color => "l.color".to_string(),
                Role::Rotation => "l.rotation".to_string(),
                _ => format!("l.{n}"),
            };
            o.push_str(&format!("    p.{n} = {src};\n"));
        }
        o.push_str("    return p;\n}\n\n");
        // core_of
        let vel = name(Role::Velocity).map_or("vec3<f32>(0.0)".to_string(), |n| format!("p.{n}"));
        o.push_str(&format!(
            "fn core_of(p: {s}) -> types::ParticleCore {{\n    return types::ParticleCore(p.{pos}, p.{age}, {vel}, p.{life});\n}}\n\n"
        ));
        // cold_of
        let get =
            |role, default: &str| name(role).map_or(default.to_string(), |n| format!("p.{n}"));
        o.push_str(&format!(
            "fn cold_of(p: {s}) -> {cold} {{\n    var l: {cold};\n    l.color = {};\n    l.size = {};\n    l.rotation = {};\n",
            get(Role::Color, "vec4<f32>(1.0)"),
            get(Role::Size, "0.05"),
            get(Role::Rotation, "0.0"),
        ));
        for f in self.cold_extras() {
            o.push_str(&format!("    l.{0} = p.{0};\n", f.name));
        }
        o.push_str("    return l;\n}\n\n");
        // cold_changed
        let mut terms: Vec<String> = Vec::new();
        for f in self.fields.iter().filter(|f| !f.role.is_hot()) {
            terms.push(bits_differ(
                &format!("a.{}", f.name),
                &format!("b.{}", f.name),
                &f.wgsl,
            ));
        }
        let body = if terms.is_empty() {
            "false".to_string()
        } else {
            terms.join("\n        || ")
        };
        o.push_str(&format!(
            "// Bitwise, so an `update` that does not touch the cold fields folds to `false`.\n\
             fn cold_changed(a: {s}, b: {s}) -> bool {{\n    return {body};\n}}\n\n"
        ));
        // with_ribbon: the simulation fills the ribbon roles after `spawn()`.
        match (name(Role::RibbonId), name(Role::RibbonOrder)) {
            (Some(id), Some(order)) => o.push_str(&format!(
                "// After `spawn()`: an unset `ribbon_id` becomes the instance's row (one ribbon per\n\
                 // instance), and `ribbon_order` the number of particles the instance has spawned\n\
                 // before this one, which orders the points of a ribbon.\n\
                 fn with_ribbon(p: {s}, inst: u32, order: u32) -> {s} {{\n    var q = p;\n    \
                 if q.{id} == 0xffffffffu {{\n        q.{id} = inst;\n    }}\n    q.{order} = order;\n    return q;\n}}\n\n"
            )),
            _ => o.push_str(&format!(
                "fn with_ribbon(p: {s}, inst: u32, order: u32) -> {s} {{\n    return p;\n}}\n\n"
            )),
        }
        // integrate
        o.push_str(&format!(
            "// After `update`: ages and (with `move_position`) integrates `pos += vel * dt`.\n\
             fn integrate(p: {s}, dt: f32, move_position: bool) -> {s} {{\n    var q = p;\n"
        ));
        if let Some(v) = name(Role::Velocity) {
            o.push_str(&format!(
                "    if move_position {{\n        q.{pos} += q.{v} * dt;\n    }}\n"
            ));
        }
        o.push_str(&format!("    q.{age} += dt;\n    return q;\n}}\n\n"));
        // to_event
        if self.standard {
            o.push_str(&format!(
                "fn to_event(p: {s}) -> types::Particle {{\n    return p;\n}}\n\n"
            ));
        } else {
            o.push_str(&format!(
                "// What a sub-emitter's child reads as `in.parent`: the standard particle, with the\n\
                 // `#[particle(forward)]` attributes packed into `custom` (an `f32` as it is, a\n\
                 // `u32` or `i32` as its bits: `bitcast<u32>(in.parent.custom.y)`).\n\
                 fn to_event(p: {s}) -> types::Particle {{\n    var e: types::Particle;\n"
            ));
            o.push_str(&format!(
                "    e.pos = p.{pos};\n    e.age = p.{age};\n    e.life = p.{life};\n"
            ));
            o.push_str(&format!("    e.vel = {vel};\n"));
            o.push_str(&format!(
                "    e.color = {};\n",
                get(Role::Color, "vec4<f32>(1.0)")
            ));
            o.push_str(&format!("    e.size = {};\n", get(Role::Size, "0.05")));
            o.push_str(&format!(
                "    e.rotation = {};\n",
                get(Role::Rotation, "0.0")
            ));
            // The `#[particle(forward)]` fields, packed into `custom`.
            let mut k = 0;
            for f in self.fields.iter().filter(|f| f.forward) {
                let Some(comps) = f.forward_components() else {
                    continue;
                };
                for (c, ty) in comps {
                    let src = if c.is_empty() {
                        format!("p.{}", f.name)
                    } else {
                        format!("p.{}.{c}", f.name)
                    };
                    let src = if ty == "f32" {
                        src
                    } else {
                        format!("bitcast<f32>({src})")
                    };
                    o.push_str(&format!(
                        "    e.custom.{} = {src};\n",
                        ["x", "y", "z", "w"][k]
                    ));
                    k += 1;
                }
            }
            o.push_str("    return e;\n}\n\n");
        }
        // life01
        o.push_str(&format!(
            "// Fraction of the lifetime already lived, in [0, 1].\n\
             fn life01(p: {s}) -> f32 {{\n    return clamp(p.{age} / max(p.{life}, 1.0e-6), 0.0, 1.0);\n}}\n"
        ));
        o
    }
}

/// One attribute of a layout as it sits in the particle buffers: where its words are, for tools
/// that read particles without knowing the layout's Rust type (the particle picker, the NaN
/// check). See [`LayoutDesc::attributes`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutAttribute {
    /// The field's name.
    pub name: String,
    /// Its WGSL type (`vec3<f32>`).
    pub wgsl: String,
    /// Its role.
    pub role: Role,
    /// In the hot buffer ([`ParticleCore`], 8 words) rather than the cold element.
    pub hot: bool,
    /// Where it starts, in 32-bit words of the hot or the cold element.
    pub word: u32,
    /// How many words it takes.
    pub words: u32,
    /// Is it made of `f32`s (so NaN and Inf mean something)?
    pub float: bool,
}

/// `(align, size)` in bytes of a WGSL scalar or vector type in a storage buffer.
fn wgsl_layout(wgsl: &str) -> Option<(u32, u32)> {
    Some(match wgsl {
        "f32" | "u32" | "i32" => (4, 4),
        "vec2<f32>" | "vec2<u32>" | "vec2<i32>" => (8, 8),
        "vec3<f32>" | "vec3<u32>" | "vec3<i32>" => (16, 12),
        "vec4<f32>" | "vec4<u32>" | "vec4<i32>" => (16, 16),
        _ => return None,
    })
}

impl LayoutDesc {
    /// Where each field of the layout lives in the hot and cold buffers: the four hot roles are
    /// the fixed words of [`ParticleCore`]; the cold element starts with `color` (words 0-3),
    /// `size` (4) and `rotation` (5), and the other fields follow in declaration order with the
    /// alignment of their WGSL type. A field whose type is not a scalar or a vector (an array, a
    /// matrix) ends the list: the offsets after it are not known here.
    pub fn attributes(&self) -> Vec<LayoutAttribute> {
        let mut out = Vec::new();
        let mut put = |f: &LayoutField, hot: bool, word: u32, words: u32| {
            out.push(LayoutAttribute {
                name: f.name.clone(),
                wgsl: f.wgsl.clone(),
                role: f.role,
                hot,
                word,
                words,
                float: f.wgsl.ends_with("f32>") || f.wgsl == "f32",
            });
        };
        for f in &self.fields {
            match f.role {
                Role::Position => put(f, true, 0, 3),
                Role::Age => put(f, true, 3, 1),
                Role::Velocity => put(f, true, 4, 3),
                Role::Lifetime => put(f, true, 7, 1),
                Role::Color => put(f, false, 0, 4),
                Role::Size => put(f, false, 4, 1),
                Role::Rotation => put(f, false, 5, 1),
                _ => {}
            }
        }
        let mut byte = 24u32;
        for f in self.cold_extras() {
            let Some((align, size)) = wgsl_layout(&f.wgsl) else {
                break;
            };
            byte = byte.next_multiple_of(align);
            put(f, false, byte / 4, size / 4);
            byte += size;
        }
        out
    }
}

/// Where the draw reads the renderer roles in a layout's cold element, in 32-bit words
/// ([`RoleOffsets::NONE`] when the layout has no such role).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoleOffsets {
    /// `axis` (three words).
    pub axis: u32,
    /// `mesh_index`.
    pub mesh_index: u32,
    /// `frame`.
    pub frame: u32,
    /// `ribbon_id`.
    pub ribbon_id: u32,
    /// `ribbon_order`.
    pub ribbon_order: u32,
}

impl RoleOffsets {
    /// No such role.
    pub const NONE: u32 = u32::MAX;
}

/// A WGSL expression that is true when `a` and `b` differ bitwise.
fn bits_differ(a: &str, b: &str, wgsl: &str) -> String {
    match wgsl {
        "f32" => format!("bitcast<u32>({a}) != bitcast<u32>({b})"),
        "u32" | "i32" => format!("{a} != {b}"),
        "vec2<f32>" => format!("any(bitcast<vec2<u32>>({a}) != bitcast<vec2<u32>>({b}))"),
        // Component-wise: Metal cannot `as_type` a packed `float3`.
        "vec3<f32>" => format!(
            "(bitcast<u32>({a}.x) != bitcast<u32>({b}.x) || bitcast<u32>({a}.y) != bitcast<u32>({b}.y) || bitcast<u32>({a}.z) != bitcast<u32>({b}.z))"
        ),
        "vec4<f32>" => format!("any(bitcast<vec4<u32>>({a}) != bitcast<vec4<u32>>({b}))"),
        "vec2<u32>" | "vec3<u32>" | "vec4<u32>" | "vec2<i32>" | "vec3<i32>" | "vec4<i32>" => {
            format!("any({a} != {b})")
        }
        // Arrays and matrices: always write (correct, just not skipped).
        _ => "true".to_string(),
    }
}

/// The attributes of a particle: implemented by `#[derive(ParticleLayout)]` (and by hand for the
/// standard layout, [`StdParticle`]). See the [module docs](self).
pub trait ParticleLayout: Sized + Send + Sync + 'static {
    /// The cold buffer's element: `color`, `size`, `rotation`, then the custom fields.
    type Cold: GpuType;
    /// Name in snake_case (`ember`).
    const NAME: &'static str;
    /// WESL module of the struct and helpers (`prism_generated::ember`).
    const MODULE: &'static str;
    /// Does the layout have a `velocity` (collision needs one)?
    const HAS_VELOCITY: bool;
    /// The layout for the WESL generator.
    fn desc() -> LayoutDesc;
    /// The particle from its two buffers' elements (for CPU-side reads and tests).
    fn from_gpu(core: &ParticleCore, cold: &Self::Cold) -> Self;
    /// The two buffers' elements of the particle (for CPU-side writes and tests).
    fn to_gpu(&self) -> (ParticleCore, Self::Cold);
    /// The source of the layout's WESL module.
    fn wesl() -> String {
        Self::desc().wesl()
    }
}

/// The default layout, with v1's fields: `pos`, `age`, `vel`, `life`, `color`, `size` and a free
/// `custom: vec4`, plus `rotation`. It is also the GPU struct [`Particle`], and its WESL module
/// is `bevy_prism::vfx` (what v1 modules import).
pub type StdParticle = Particle;

impl ParticleLayout for Particle {
    type Cold = ParticleLook;
    const NAME: &'static str = "std_particle";
    const MODULE: &'static str = "bevy_prism::vfx";
    const HAS_VELOCITY: bool = true;

    fn desc() -> LayoutDesc {
        LayoutDesc {
            struct_name: "Particle".into(),
            module: <Self as ParticleLayout>::MODULE.into(),
            cold_type: "types::ParticleLook".into(),
            cold_import: String::new(),
            standard: true,
            fields: vec![
                LayoutField::role("pos", Role::Position),
                LayoutField::role("age", Role::Age),
                LayoutField::role("vel", Role::Velocity),
                LayoutField::role("life", Role::Lifetime),
                LayoutField::role("color", Role::Color),
                LayoutField::role("size", Role::Size),
                LayoutField::role("rotation", Role::Rotation),
                LayoutField::custom::<Vec4>("custom"),
            ],
        }
    }

    fn from_gpu(core: &ParticleCore, cold: &ParticleLook) -> Self {
        Particle::new(
            core.pos,
            core.age,
            core.vel,
            core.life,
            cold.color,
            cold.size,
            cold.rotation,
            cold.custom,
        )
    }

    fn to_gpu(&self) -> (ParticleCore, ParticleLook) {
        (
            ParticleCore::new(self.pos, self.age, self.vel, self.life),
            ParticleLook::new(self.color, self.size, self.rotation, self.custom),
        )
    }

    fn wesl() -> String {
        // The v1 contract (`bevy_prism::vfx`): the generated module plus the helpers v1 modules
        // imported from it.
        let imports = "import bevy_prism::particles::random::{\n    hash_seed as lib_hash_seed, random as lib_random, random3 as lib_random3,\n    random_direction as lib_random_direction, random_in_sphere as lib_random_in_sphere,\n};\n";
        let mut s = Self::desc().wesl().replacen(
            "import bevy_prism::particles::types;\n",
            &format!("import bevy_prism::particles::types;\n{imports}"),
            1,
        );
        s.push('\n');
        s.push_str(include_str!("wesl/vfx_compat.wesl"));
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ember() -> LayoutDesc {
        LayoutDesc {
            struct_name: "Ember".into(),
            module: "prism_generated::ember".into(),
            cold_type: "EmberCold".into(),
            cold_import: "import prism_generated::ember_cold::EmberCold;".into(),
            standard: false,
            fields: vec![
                LayoutField::role("pos", Role::Position),
                LayoutField::role("vel", Role::Velocity),
                LayoutField::role("age", Role::Age),
                LayoutField::role("life", Role::Lifetime),
                LayoutField::role("spin", Role::Rotation),
                LayoutField::custom::<f32>("heat"),
                LayoutField::custom::<u32>("tag"),
            ],
        }
    }

    #[test]
    fn roles_are_validated() {
        let mut d = ember();
        assert_eq!(d.validate(), Ok(()));
        d.fields.retain(|f| f.role != Role::Age);
        assert_eq!(d.validate(), Err(LayoutError::Missing("age")));
        let mut d = ember();
        d.fields.push(LayoutField::role("p2", Role::Position));
        assert_eq!(d.validate(), Err(LayoutError::Duplicate("position")));
    }

    #[test]
    fn wesl_has_the_struct_the_hooks_and_the_helpers() {
        let w = ember().wesl();
        for needle in [
            "struct Ember {",
            "    spin: f32,",
            "    heat: f32,",
            "struct SpawnInput {",
            "    particle: Ember,",
            "fn defaults(origin: vec3<f32>) -> Ember",
            "fn from_parts(c: types::ParticleCore, l: EmberCold) -> Ember",
            "p.spin = l.rotation;",
            "l.heat = p.heat;",
            "fn core_of(p: Ember)",
            "fn cold_of(p: Ember) -> EmberCold",
            "l.color = vec4<f32>(1.0);",
            "fn integrate(p: Ember, dt: f32, move_position: bool)",
            "q.pos += q.vel * dt;",
            "fn to_event(p: Ember) -> types::Particle",
            "fn life01(p: Ember)",
            "bitcast<u32>(a.spin) != bitcast<u32>(b.spin)",
            "a.tag != b.tag",
        ] {
            assert!(w.contains(needle), "missing `{needle}` in:\n{w}");
        }
    }

    #[test]
    fn no_velocity_means_no_integration_and_zero_event_velocity() {
        let mut d = ember();
        d.fields.retain(|f| f.role != Role::Velocity);
        let w = d.wesl();
        assert!(!w.contains("q.pos += "), "{w}");
        assert!(w.contains("types::ParticleCore(p.pos, p.age, vec3<f32>(0.0), p.life)"));
        assert!(!d.has_velocity());
    }

    #[test]
    fn the_standard_layout_is_the_canonical_particle() {
        let w = <Particle as ParticleLayout>::wesl();
        assert!(w.contains("alias Particle = types::Particle;"));
        assert!(!w.contains("struct Particle {"));
        assert!(w.contains("fn to_event(p: Particle) -> types::Particle"));
        // The round trip through the two buffers' elements.
        let p = Particle::new(
            Vec3::new(1.0, 2.0, 3.0),
            0.5,
            Vec3::Y,
            2.0,
            Vec4::new(0.1, 0.2, 0.3, 0.4),
            0.7,
            1.5,
            Vec4::splat(9.0),
        );
        let (c, l) = p.to_gpu();
        assert_eq!(Particle::from_gpu(&c, &l), p);
    }
}
