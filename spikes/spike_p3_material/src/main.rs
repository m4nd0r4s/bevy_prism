//! Spike P3 (Fase 3): verifica, contra o Bevy 0.20.1, quatro pontos do desenho da Fase 3:
//!
//! 1. `AsBindGroup` por **delegação** a um struct-sombra com `#[derive(AsBindGroup)]`
//!    (o `derive(SurfaceMaterial)` faria isso).
//! 2. Globals (`MaterialGlobals`) num `ShaderBuffer` partilhado, ligado no bind group do material
//!    com `@group(constants::PRISM_GLOBALS_GROUP) @binding(constants::PRISM_GLOBAL_WEATHER)`.
//! 3. `#[instance]` via `GpuComponentArrayBuffer` + `MeshTag` (`mesh_functions::get_tag`), com
//!    3 entidades partilhando o MESMO material.
//! 4. Varyings do usuário: IO próprio do template (locations ≥ 10), `vertex()` com
//!    `ptr<function, Varyings>`, e reconstrução do `VertexOutput` do Bevy no fragment para chamar
//!    `pbr_input_from_vertex_output`/`apply_pbr_lighting`.
//!
//! Rodar (a partir de `spikes/`):
//! `CARGO_TARGET_DIR=../target/spikes3 CARGO_INCREMENTAL=0 cargo run -p spike_p3_material`

use bevy::{
    asset::{uuid_handle, RenderAssetUsages},
    camera::RenderTarget,
    core_pipeline::tonemapping::Tonemapping,
    ecs::{query::QueryItem, system::lifetimeless::Read},
    mesh::MeshVertexBufferLayoutRef,
    pbr::{MaterialPipeline, MaterialPipelineKey},
    prelude::*,
    render::{
        gpu_component_array_buffer::{
            GpuComponentArray, GpuComponentArrayBuffer, GpuComponentArrayBufferPlugin,
        },
        render_resource::{
            AsBindGroup, AsBindGroupError, BindGroupBuilder, BindGroupLayout,
            BindGroupLayoutEntry, BindlessDescriptor, BindlessSlabResourceLimit,
            RenderPipelineDescriptor, SpecializedMeshPipelineError, TextureFormat,
        },
        renderer::RenderDevice,
        storage::ShaderBuffer,
        view::screenshot::{Screenshot, ScreenshotCaptured},
    },
    shader::{ShaderDefVal, ShaderRef},
    window::WindowResolution,
};
use bevy::ecs::system::SystemParamItem;

const VERTEX: Handle<Shader> = uuid_handle!("7a0b2d1a-1f0e-4c8a-9a51-0c1a7f300001");
const FRAGMENT: Handle<Shader> = uuid_handle!("7a0b2d1a-1f0e-4c8a-9a51-0c1a7f300002");
const GEN_MAT: Handle<Shader> = uuid_handle!("7a0b2d1a-1f0e-4c8a-9a51-0c1a7f300003");
const GLOBALS: Handle<Shader> = uuid_handle!("7a0b2d1a-1f0e-4c8a-9a51-0c1a7f300004");

/// Slot fixo do global `Weather` no bind group do material (faixa reservada pelo Prism).
const WEATHER_SLOT: u32 = 2;

// ---------------------------------------------------------------------------
// 3. #[instance] via GpuComponentArrayBuffer
// ---------------------------------------------------------------------------
#[derive(Component, Clone, Copy)]
struct P3Instance {
    color: Vec4,
}

impl GpuComponentArrayBuffer for P3Instance {
    type QueryData = Read<P3Instance>;
    type QueryFilter = Changed<P3Instance>;
    type Out = [f32; 4];
    fn extract_component(item: QueryItem<'_, '_, Self::QueryData>) -> Option<Self::Out> {
        Some(item.color.to_array())
    }
}

// ---------------------------------------------------------------------------
// 1. Material com AsBindGroup delegado a um struct-sombra
// ---------------------------------------------------------------------------
#[derive(AsBindGroup, Clone)]
struct P3Bindings {
    #[uniform(0)]
    base: Vec4,
    #[storage(1, read_only)]
    instances: Handle<ShaderBuffer>,
    #[storage(2, read_only)]
    weather: Handle<ShaderBuffer>,
}

#[derive(Asset, TypePath, Clone)]
struct P3Mat {
    base: LinearRgba,
    instances: Handle<ShaderBuffer>,
    weather: Handle<ShaderBuffer>,
}

impl P3Mat {
    fn shadow(&self) -> P3Bindings {
        P3Bindings {
            base: self.base.to_vec4(),
            instances: self.instances.clone(),
            weather: self.weather.clone(),
        }
    }
}

impl AsBindGroup for P3Mat {
    type Data = <P3Bindings as AsBindGroup>::Data;
    type Param = <P3Bindings as AsBindGroup>::Param;

    fn bindless_slot_count() -> Option<BindlessSlabResourceLimit> {
        P3Bindings::bindless_slot_count()
    }
    fn bindless_supported(rd: &RenderDevice) -> bool {
        P3Bindings::bindless_supported(rd)
    }
    fn label() -> &'static str {
        "p3_mat"
    }
    fn bind_group_data(&self) -> Self::Data {
        self.shadow().bind_group_data()
    }
    fn build_bind_group(
        &self,
        layout: &BindGroupLayout,
        render_device: &RenderDevice,
        param: &mut SystemParamItem<'_, '_, Self::Param>,
        force_no_bindless: bool,
        output: &mut BindGroupBuilder,
    ) -> Result<(), AsBindGroupError> {
        self.shadow()
            .build_bind_group(layout, render_device, param, force_no_bindless, output)
    }
    fn bind_group_layout_entries(
        render_device: &RenderDevice,
        force_no_bindless: bool,
    ) -> Vec<BindGroupLayoutEntry> {
        P3Bindings::bind_group_layout_entries(render_device, force_no_bindless)
    }
    fn bindless_descriptor() -> Option<BindlessDescriptor> {
        P3Bindings::bindless_descriptor()
    }
}

impl Material for P3Mat {
    fn vertex_shader() -> ShaderRef {
        VERTEX.into()
    }
    fn fragment_shader() -> ShaderRef {
        FRAGMENT.into()
    }
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let defs = [
            ShaderDefVal::UInt("PRISM_GLOBALS_GROUP".into(), 3),
            ShaderDefVal::UInt("PRISM_GLOBAL_WEATHER".into(), WEATHER_SLOT),
        ];
        descriptor.vertex.shader_defs.extend(defs.clone());
        if let Some(f) = descriptor.fragment.as_mut() {
            f.shader_defs.extend(defs);
        }
        Ok(())
    }
}

#[derive(Resource)]
struct Target(Handle<Image>, #[allow(dead_code)] Handle<Shader>);

#[derive(Resource, Default)]
struct Shot(Option<Image>);

fn main() {
    let mut app = App::new();
    app.add_plugins(DefaultPlugins.set(WindowPlugin {
        primary_window: Some(Window {
            title: "spike_p3_material".into(),
            resolution: WindowResolution::new(160, 80),
            ..default()
        }),
        ..default()
    }))
    .add_plugins((
        MaterialPlugin::<P3Mat>::default(),
        GpuComponentArrayBufferPlugin::<P3Instance>::default(),
    ))
    .init_resource::<Shot>()
    .add_systems(Startup, setup)
    .add_systems(Update, drive);

    let mut shaders = app.world_mut().resource_mut::<Assets<Shader>>();
    let mut put = |h: &Handle<Shader>, src: &'static str, path: &str| {
        let _ = shaders.insert(h.id(), Shader::from_wesl(src, path));
    };
    put(&GLOBALS, include_str!("gen/weather.wesl"), "embedded://bevy_prism/globals/weather.wesl");
    put(&GEN_MAT, include_str!("gen/p3mat.wesl"), "embedded://prism_generated/p3mat.wesl");
    put(&VERTEX, include_str!("gen/p3_vertex.wesl"), "prism_gen/p3_vertex.wesl");
    put(&FRAGMENT, include_str!("gen/p3_fragment.wesl"), "prism_gen/p3_fragment.wesl");
    app.run();
}

fn setup(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut mats: ResMut<Assets<P3Mat>>,
    array: Res<GpuComponentArray<P3Instance>>,
) {
    let user = asset_server.load("materials/p3_user.wesl");
    let target = images.add(Image::new_target_texture(
        300,
        100,
        TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    commands.insert_resource(Target(target.clone(), user));

    // Global partilhado: um ShaderBuffer só, referenciado por todos os materiais.
    let weather = buffers.add(ShaderBuffer::new(
        vec![0.25f32, 0.25, 0.25, 1.0],
        RenderAssetUsages::default(),
    ));
    let mat = mats.add(P3Mat {
        base: LinearRgba::WHITE,
        instances: array.buffer.clone(),
        weather,
    });
    let quad = meshes.add(Rectangle::new(0.9, 0.9));
    let colors = [Vec4::new(1.0, 0.0, 0.0, 1.0), Vec4::new(0.0, 1.0, 0.0, 1.0), Vec4::new(0.0, 0.0, 1.0, 1.0)];
    for (i, c) in colors.into_iter().enumerate() {
        commands.spawn((
            Mesh3d(quad.clone()),
            MeshMaterial3d(mat.clone()),
            P3Instance { color: c },
            Transform::from_xyz(i as f32 - 1.0, 0.0, 0.0),
        ));
    }
    commands.spawn((
        Camera3d::default(),
        Tonemapping::None,
        Msaa::Off,
        RenderTarget::Image(target.into()),
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: bevy::camera::ScalingMode::Fixed { width: 3.0, height: 1.0 },
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_xyz(0.0, 0.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

fn drive(
    mut commands: Commands,
    mut frame: Local<u32>,
    target: Res<Target>,
    shot: Res<Shot>,
    mut exit: MessageWriter<AppExit>,
) {
    *frame += 1;
    if *frame == 240 {
        commands.spawn(Screenshot::image(target.0.clone())).observe(
            |ev: On<ScreenshotCaptured>, mut shot: ResMut<Shot>| {
                shot.0 = Some(ev.image.clone());
            },
        );
    }
    if let Some(img) = &shot.0 {
        let rgba = img.clone().try_into_dynamic().unwrap().to_rgba8();
        let expected: [[u8; 3]; 3] = [[188, 0, 0], [0, 188, 0], [0, 0, 188]];
        let mut ok = true;
        for (i, e) in expected.iter().enumerate() {
            let p = rgba.get_pixel(50 + 100 * i as u32, 50).0;
            let d = (0..3).map(|k| (p[k] as i32 - e[k] as i32).abs()).max().unwrap();
            println!("quad {i}: pixel {:?} esperado {:?} -> diff {d}", &p[..3], e);
            ok &= d <= 2;
        }
        println!("{}", if ok { "PASS spike_p3_material" } else { "FAIL spike_p3_material" });
        exit.write(if ok { AppExit::Success } else { AppExit::error() });
    }
    if *frame > 1200 {
        println!("FAIL: sem screenshot");
        exit.write(AppExit::error());
    }
}
