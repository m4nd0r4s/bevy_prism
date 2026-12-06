//! What `graph_rock` and `tests/graph_rock.rs` share: the rock of `rock.wesl` written four ways
//! (the acceptance demo of the shader graph, proposal §4.5), on the same scene.
//!
//! | family | material | shader |
//! |---|---|---|
//! | `Code` | `Rock`, a typed `SurfaceMaterial` | `materials/rock.wesl`, by hand: the reference |
//! | `Graph` | `RockHost`, typed, check **(A)** | `materials/rock_host.pgraph`: the graph as WESL, the Rust type owns the layout |
//! | `Dynamic` | a `DynamicSurfaceMaterial`, check **(B)** | `materials/rock_graph.pgraph`: the graph owns the layout |
//! | `Exported` | `RockExported`, typed, check **(C)** | `materials/rock_exported.wesl`: "Convert to code" of the graph |
//!
//! Every family has the same fields and the same values; the scene is the same entities, so the
//! pictures can be compared pixel for pixel by changing which family the entities draw with.
#![allow(dead_code)]

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy_prism::prelude::*;

#[path = "rock_geometry.rs"]
pub mod rock_geometry;
use rock_geometry::{fbm3, ground_mesh_sized, hash, rock_mesh};

/// The fields of the rock (the same for every family).
macro_rules! rock_material {
    ($(#[$meta:meta])* $name:ident) => {
        #[derive(SurfaceMaterial, Asset, TypePath, Clone)]
        $(#[$meta])*
        pub struct $name {
            #[param]
            pub tint: LinearRgba,
            #[param]
            pub moss_tint: LinearRgba,
            /// Texture repetitions per meter (triplanar) or per UV (ground).
            #[param]
            pub scale: f32,
            #[param(range = 0.0..=1.0)]
            pub moss_amount: f32,
            #[texture]
            pub albedo: Handle<Image>,
            #[texture]
            pub normal: Option<Handle<Image>>,
            #[texture]
            pub moss_tex: Handle<Image>,
            #[variant]
            pub triplanar: bool,
            #[variant]
            pub mossy: bool,
            /// Per entity: 0 = dry, 1 = soaked.
            #[instance]
            pub wetness: f32,
        }

        impl $name {
            pub fn from_look(look: &Look, t: &Textures) -> Self {
                Self {
                    tint: look.tint,
                    moss_tint: LinearRgba::rgb(0.9, 1.0, 0.55),
                    scale: look.scale,
                    moss_amount: look.moss_amount,
                    albedo: t.albedo.clone(),
                    normal: look.has_normal.then(|| t.normal.clone()),
                    moss_tex: t.moss.clone(),
                    triplanar: look.triplanar,
                    mossy: look.mossy,
                    wetness: 0.0,
                }
            }
        }
    };
}

rock_material! {
    /// The rock by hand (`rock.wesl`): the reference.
    #[material(shader = "materials/rock.wesl", name = "rock")]
    Rock
}
rock_material! {
    /// The graph as the shader of a typed host (`rock_host.pgraph`): check (A).
    #[material(shader = "materials/rock_host.pgraph", name = "rock_host")]
    RockHost
}
rock_material! {
    /// The graph's "Convert to code": `rock_exported.wesl`, check (C).
    #[material(shader = "materials/rock_exported.wesl", name = "rock_exported")]
    RockExported
}

/// The graph that owns its layout (check (B)).
pub const DYNAMIC: &str = "materials/rock_graph.pgraph";

/// What differs between the rocks and the ground.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub mossy: bool,
    pub triplanar: bool,
    pub scale: f32,
    pub moss_amount: f32,
    pub tint: LinearRgba,
    pub has_normal: bool,
}

impl Look {
    /// A rock with moss, the triplanar projection and a normal map.
    pub const MOSSY: Look = Look {
        mossy: true,
        triplanar: true,
        scale: 0.55,
        moss_amount: 0.85,
        tint: LinearRgba::rgb(1.0, 0.97, 0.92),
        has_normal: true,
    };
    /// The same rock without moss.
    pub const BARE: Look = Look { mossy: false, moss_amount: 0.0, ..Look::MOSSY };
    /// The ground: the mesh UV, no normal map (`HAS_NORMAL` off), moss in the lows.
    pub const GROUND: Look = Look {
        mossy: true,
        triplanar: false,
        scale: 18.0,
        moss_amount: 0.95,
        tint: LinearRgba::rgb(0.5, 0.42, 0.34),
        has_normal: false,
    };
    pub const ALL: [Look; 3] = [Look::MOSSY, Look::BARE, Look::GROUND];
}

/// The three tileable textures.
#[derive(Clone)]
pub struct Textures {
    pub albedo: Handle<Image>,
    pub normal: Handle<Image>,
    pub moss: Handle<Image>,
}

/// Which way the entities draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Code,
    Graph,
    Dynamic,
    Exported,
}

impl Family {
    pub const ALL: [Family; 4] = [Family::Code, Family::Graph, Family::Dynamic, Family::Exported];

    pub fn name(self) -> &'static str {
        match self {
            Family::Code => "code (rock.wesl)",
            Family::Graph => "graph, typed host (A)",
            Family::Dynamic => "graph, owns the layout (B)",
            Family::Exported => "exported code (C)",
        }
    }
}

/// The handles of every family, one per look.
#[derive(Resource, Clone)]
pub struct Looks {
    pub code: [Handle<Rock>; 3],
    pub graph: [Handle<RockHost>; 3],
    pub exported: [Handle<RockExported>; 3],
    /// Filled once the dynamic graph has loaded (`derive_dynamic`).
    pub dynamic: Vec<Handle<DynamicSurfaceMaterial>>,
}

/// Registers the three typed materials. `PgraphPlugin` goes before `RockHost`, which names a graph.
pub fn add_materials(app: &mut App) {
    app.add_plugins((PgraphPlugin::default(), DynamicSurfaceMaterialPlugin))
        .add_surface_material::<Rock>()
        .add_surface_material::<RockHost>()
        .add_surface_material::<RockExported>();
}

pub fn make_looks(
    rocks: &mut Assets<Rock>,
    graphs: &mut Assets<RockHost>,
    exported: &mut Assets<RockExported>,
    t: &Textures,
) -> Looks {
    Looks {
        code: Look::ALL.map(|l| rocks.add(Rock::from_look(&l, t))),
        graph: Look::ALL.map(|l| graphs.add(RockHost::from_look(&l, t))),
        exported: Look::ALL.map(|l| exported.add(RockExported::from_look(&l, t))),
        dynamic: Vec::new(),
    }
}

/// The three looks of the dynamic graph: copies of the loaded asset with the values of each look
/// (the graph's own defaults are the mossy rock's).
pub fn derive_dynamic(
    base: &Handle<DynamicSurfaceMaterial>,
    mats: &mut Assets<DynamicSurfaceMaterial>,
    t: &Textures,
) -> Vec<Handle<DynamicSurfaceMaterial>> {
    let proto = mats.get(base).expect("the graph is loaded").clone();
    Look::ALL
        .iter()
        .map(|l| {
            let mut m = proto.clone();
            m.set("tint", l.tint).unwrap();
            m.set("scale", l.scale).unwrap();
            m.set("moss_amount", l.moss_amount).unwrap();
            m.set_texture("albedo", Some(t.albedo.clone())).unwrap();
            m.set_texture("normal", l.has_normal.then(|| t.normal.clone())).unwrap();
            m.set_texture("moss_tex", Some(t.moss.clone())).unwrap();
            m.set_variant("triplanar", l.triplanar).unwrap();
            m.set_variant("mossy", l.mossy).unwrap();
            mats.add(m)
        })
        .collect()
}

/// Per entity: which look it has, and its wetness (the rain writes it, `sync_wet` copies it into
/// whichever instance component the entity has).
#[derive(Component, Clone, Copy)]
pub struct RockLook(pub usize);
#[derive(Component, Clone, Copy, Default)]
pub struct Wet(pub f32);

/// Draws `entity` with `family`: the material of its look and that family's instance component,
/// and none of the others' (a leftover instance component of another type would tag the mesh
/// twice).
pub fn assign(
    commands: &mut Commands,
    entity: Entity,
    look: usize,
    wet: f32,
    family: Family,
    l: &Looks,
) {
    let mut e = commands.entity(entity);
    // Only what belongs to another family goes: removing and inserting the same instance
    // component in one flush would free its slot and take a new one.
    if family != Family::Code {
        e.remove::<(MeshMaterial3d<Rock>, RockInstance)>();
    }
    if family != Family::Graph {
        e.remove::<(MeshMaterial3d<RockHost>, RockHostInstance)>();
    }
    if family != Family::Exported {
        e.remove::<(MeshMaterial3d<RockExported>, RockExportedInstance)>();
    }
    if family != Family::Dynamic {
        e.remove::<(DynamicMaterial3d, DynamicInstance)>();
    }
    match family {
        Family::Code => {
            e.insert((MeshMaterial3d(l.code[look].clone()), RockInstance { wetness: wet }))
        }
        Family::Graph => {
            e.insert((MeshMaterial3d(l.graph[look].clone()), RockHostInstance { wetness: wet }))
        }
        Family::Exported => e.insert((
            MeshMaterial3d(l.exported[look].clone()),
            RockExportedInstance { wetness: wet },
        )),
        Family::Dynamic => e.insert((
            DynamicMaterial3d(l.dynamic[look].clone()),
            DynamicInstance::new().with("wetness", wet),
        )),
    };
}

/// Copies every entity's `Wet` into its instance component (only when it changed).
#[allow(clippy::type_complexity)]
pub fn sync_wet(
    mut q: Query<
        (
            &Wet,
            Option<&mut RockInstance>,
            Option<&mut RockHostInstance>,
            Option<&mut RockExportedInstance>,
            Option<&mut DynamicInstance>,
        ),
        Changed<Wet>,
    >,
) {
    for (w, a, b, c, d) in &mut q {
        if let Some(mut i) = a {
            i.wetness = w.0;
        }
        if let Some(mut i) = b {
            i.wetness = w.0;
        }
        if let Some(mut i) = c {
            i.wetness = w.0;
        }
        if let Some(mut i) = d {
            i.set("wetness", w.0);
        }
    }
}

/// Where the rocks of one group stand: `(x, z, scale, stretch, rotation, shape, look)`.
pub const PLACEMENTS: [(f32, f32, f32, f32, f32, usize, usize); 3] = [
    (-0.9, 0.2, 0.62, 1.2, 0.3, 0, 0),
    (0.95, -0.15, 0.5, 1.1, 2.1, 1, 1),
    (0.1, 1.0, 0.26, 1.0, 1.1, 3, 0),
];

/// The rain front: wetness of a rock at local `x` when the front is at `front` (a function of
/// position only, so every group is wetted the same way).
pub fn wetness_at(x: f32, front: f32) -> f32 {
    let behind = front - x;
    if behind < 0.0 { 0.0 } else { (1.0 - behind / 6.0).clamp(0.0, 1.0) }
}

/// The meshes of a group.
pub struct Meshes {
    pub shapes: Vec<Handle<Mesh>>,
    pub ground: Handle<Mesh>,
}

pub fn make_meshes(meshes: &mut Assets<Mesh>) -> Meshes {
    Meshes {
        shapes: (0..4).map(|s| meshes.add(rock_mesh(s))).collect(),
        ground: meshes.add(ground_mesh_sized(4.2, 40)),
    }
}

/// One group: a ground tile and three rocks at `origin`, all drawn with `family`. Returns the
/// entities as `(entity, look, local x)`.
pub fn spawn_group(
    commands: &mut Commands,
    origin: Vec3,
    family: Family,
    m: &Meshes,
    l: &Looks,
) -> Vec<(Entity, usize, f32)> {
    let mut out = Vec::new();
    let ground = commands
        .spawn((
            Mesh3d(m.ground.clone()),
            Transform::from_translation(origin),
            Wet(0.15),
            RockLook(2),
        ))
        .id();
    assign(commands, ground, 2, 0.15, family, l);
    out.push((ground, 2, 0.0));
    for &(x, z, s, stretch, rot, shape, look) in &PLACEMENTS {
        let e = commands
            .spawn((
                Mesh3d(m.shapes[shape].clone()),
                Transform::from_translation(origin + Vec3::new(x, 0.0, z))
                    .with_rotation(Quat::from_rotation_y(rot))
                    .with_scale(Vec3::new(s * stretch, s * 0.8, s)),
                Wet(0.0),
                RockLook(look),
            ))
            .id();
        assign(commands, e, look, 0.0, family, l);
        out.push((e, look, x));
    }
    out
}

// ---- textures painted on the CPU (the test; the example paints them with a kernel) ----

fn repeat() -> ImageSampler {
    ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        ..default()
    })
}

/// A tileable noise texture of `n`×`n` texels: `f` maps the noise (0..1, twice) and a small
/// per-texel hash to a color. The noise wraps by sampling a torus in 4D-like fashion.
fn painted(n: u32, f: impl Fn(f32, f32, f32) -> [u8; 4]) -> Image {
    let tau = std::f32::consts::TAU;
    let mut data = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (u, v) = (x as f32 / n as f32 * tau, y as f32 / n as f32 * tau);
            let p = Vec3::new(u.cos(), u.sin(), v.cos()) * 1.3 + Vec3::Y * v.sin() * 1.3;
            let a = fbm3(p, 3, 4) * 0.5 + 0.5;
            let b = fbm3(p * 2.7 + Vec3::splat(5.0), 8, 3) * 0.5 + 0.5;
            let c = (hash(x as i32, y as i32, 3, 7) * 0.5 + 0.5) * 0.08;
            data.extend(f(a, b, c));
        }
    }
    let mut img = Image::new(
        Extent3d { width: n, height: n, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = repeat();
    img
}

pub fn cpu_textures(images: &mut Assets<Image>) -> Textures {
    let q = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    let albedo = painted(128, |a, b, c| {
        let g = 0.38 + 0.4 * a + 0.12 * b + c;
        [q(g), q(g * 0.92), q(g * 0.82), 255]
    });
    let normal = painted(128, |a, b, _| {
        let (nx, ny) = ((a - 0.5) * 0.9, (b - 0.5) * 0.9);
        let nz = (1.0 - nx * nx - ny * ny).max(0.05).sqrt();
        [q(nx * 0.5 + 0.5), q(ny * 0.5 + 0.5), q(nz * 0.5 + 0.5), 255]
    });
    let moss = painted(128, |a, b, c| {
        let g = 0.25 + 0.5 * b + c;
        [q(g * 0.45), q(g * 0.8), q(g * 0.25), q(a + 0.2)]
    });
    Textures { albedo: images.add(albedo), normal: images.add(normal), moss: images.add(moss) }
}

/// Pixels (RGBA) that differ between two captures of the same size, and how many there are.
pub fn differing(a: &Image, b: &Image) -> (usize, usize) {
    let (Some(da), Some(db)) = (a.data.as_deref(), b.data.as_deref()) else {
        return (usize::MAX, 0);
    };
    let n = da.len() / 4;
    if da.len() != db.len() {
        return (usize::MAX, n);
    }
    let bad = da
        .as_chunks::<4>()
        .0
        .iter()
        .zip(db.as_chunks::<4>().0.iter())
        .filter(|(x, y)| x != y)
        .count();
    (bad, n)
}
