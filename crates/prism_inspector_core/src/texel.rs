//! Texel readout of a texture (prism-0cz.24): the value under the Textures panel's cursor.
//!
//! - An image with a CPU copy that tracks the GPU (a plain `Image` loaded from a file or filled by
//!   code) is read from the CPU: immediate, no GPU work.
//! - A render or storage target, an image whose CPU copy was dropped, any `mip > 0` and a format
//!   `Image::get_color_at` does not know are read **from the GPU**: a one-thread compute pass
//!   `textureLoad`s the texel (so the texture only needs `TEXTURE_BINDING`, which a render target
//!   always has; `COPY_SRC` is not required), writes it to a 16-byte buffer and that buffer is
//!   copied to a staging buffer and mapped without blocking. The value arrives 2-3 frames later
//!   ([`TexelSource::Pending`] until then, [`TexelSource::Gpu`] after).
//!
//! The probe handles one request at a time (the newest wins), shared with the render world
//! through [`TexelProbe`], like the pipeline snapshot in [`crate::pipelines`]. It reads 2D, 2D
//! array and 3D textures of float (filterable or not, so `R32Float` too), unsigned and signed
//! integer formats and `Depth*` formats; cube maps, 1D, multisampled and combined depth-stencil
//! textures say why they cannot be read.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use bevy::shader::Shader;
use prism_bevy_compat::error::poll_device;
use prism_bevy_compat::render::binding_types::{
    storage_buffer_sized, texture_2d, texture_2d_array, texture_3d, texture_depth_2d,
    uniform_buffer_sized,
};
use prism_bevy_compat::render::render_resource::{
    BindGroupEntries, BufferDescriptor, CachedComputePipelineId, CachedPipelineState,
    CommandEncoderDescriptor, ComputePassDescriptor, ComputePipelineDescriptor, MapMode,
    TextureSampleType, TextureViewDimension,
};
use prism_bevy_compat::render::{
    BindGroupLayoutDescriptor, BindGroupLayoutEntries, Buffer, BufferUsages, GpuImage,
    GpuResourceAppExt, PipelineCache, RenderAssets, RenderDevice, RenderQueue, ShaderStages,
    TextureFormat, TextureUsages,
};
use prism_bevy_compat::schedule::{Render, RenderApp, RenderSystems};

use crate::InspectorState;
use crate::model::{TexelSource, TexelValue};

/// A texel to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TexelRequest {
    pub image: AssetId<Image>,
    pub pos: UVec2,
    pub mip: u32,
    pub layer: u32,
    /// Grows with every request: a late answer to an older one is dropped.
    pub serial: u64,
}

/// How the shader loads and returns the texel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Load {
    Float,
    Uint,
    Sint,
    Depth,
}

/// The texture view the shader binds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Dim {
    D2,
    D2Array,
    D3,
}

const KEYS: [(Dim, Load); 10] = [
    (Dim::D2, Load::Float),
    (Dim::D2, Load::Uint),
    (Dim::D2, Load::Sint),
    (Dim::D2, Load::Depth),
    (Dim::D2Array, Load::Float),
    (Dim::D2Array, Load::Uint),
    (Dim::D2Array, Load::Sint),
    (Dim::D3, Load::Float),
    (Dim::D3, Load::Uint),
    (Dim::D3, Load::Sint),
];

/// WGSL of the one-thread probe for a view and a load kind. `params.pos` is `(x, y, layer or z)`.
fn shader_source(dim: Dim, load: Load) -> String {
    let (ty, coords) = match (dim, load) {
        (Dim::D2, Load::Depth) => ("texture_depth_2d", "vec2<i32>(x, y), mip"),
        (Dim::D2, _) => ("texture_2d", "vec2<i32>(x, y), mip"),
        (Dim::D2Array, _) => ("texture_2d_array", "vec2<i32>(x, y), z, mip"),
        (Dim::D3, _) => ("texture_3d", "vec3<i32>(x, y, z), mip"),
    };
    let (tex, store) = match load {
        Load::Float => (
            format!("{ty}<f32>"),
            "out[0] = bitcast<u32>(c.x); out[1] = bitcast<u32>(c.y); out[2] = bitcast<u32>(c.z); out[3] = bitcast<u32>(c.w);",
        ),
        Load::Uint => (
            format!("{ty}<u32>"),
            "out[0] = c.x; out[1] = c.y; out[2] = c.z; out[3] = c.w;",
        ),
        Load::Sint => (
            format!("{ty}<i32>"),
            "out[0] = bitcast<u32>(c.x); out[1] = bitcast<u32>(c.y); out[2] = bitcast<u32>(c.z); out[3] = bitcast<u32>(c.w);",
        ),
        Load::Depth => (
            ty.to_string(),
            "out[0] = bitcast<u32>(c); out[1] = 0u; out[2] = 0u; out[3] = bitcast<u32>(1.0);",
        ),
    };
    format!(
        "struct Params {{ pos: vec3<u32>, mip: u32 }}\n\
         @group(0) @binding(0) var tex: {tex};\n\
         @group(0) @binding(1) var<uniform> params: Params;\n\
         @group(0) @binding(2) var<storage, read_write> out: array<u32, 4>;\n\
         @compute @workgroup_size(1)\n\
         fn main() {{\n\
             let x = i32(params.pos.x); let y = i32(params.pos.y); let z = i32(params.pos.z);\n\
             let mip = i32(params.mip);\n\
             let c = textureLoad(tex, {coords});\n\
             {store}\n\
         }}\n"
    )
}

/// What the render world read.
struct TexelAnswer {
    req: TexelRequest,
    /// The format (for the channel count and integer flag) and the 16 bytes the shader wrote.
    result: Result<(TextureFormat, Load, [u32; 4]), String>,
}

type ProbeShader = ((Dim, Load), Handle<Shader>);

#[derive(Default)]
struct Shared {
    request: Mutex<Option<TexelRequest>>,
    answer: Mutex<Option<TexelAnswer>>,
    shaders: Mutex<Vec<ProbeShader>>,
}

/// Request/answer slot between the main world and the render world (one texel at a time).
#[derive(Resource, Clone, Default)]
pub struct TexelProbe(Arc<Shared>);

impl TexelProbe {
    /// Asks the render world for a texel (replaces a request it has not started yet).
    pub(crate) fn request(&self, req: TexelRequest) {
        if let Ok(mut r) = self.0.request.lock() {
            *r = Some(req);
        }
    }

    fn take_answer(&self) -> Option<TexelAnswer> {
        self.0.answer.lock().ok()?.take()
    }

    fn shader(&self, key: (Dim, Load)) -> Option<Handle<Shader>> {
        let shaders = self.0.shaders.lock().ok()?;
        shaders
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, h)| h.clone())
    }
}

// ---------------------------------------------------------------------------
// Render world
// ---------------------------------------------------------------------------

const PENDING: u8 = 1;
const READY: u8 = 2;
const FAILED: u8 = 3;

struct Inflight {
    state: Arc<AtomicU8>,
    req: TexelRequest,
    format: TextureFormat,
    load: Load,
}

struct Pipeline {
    layout: BindGroupLayoutDescriptor,
    id: CachedComputePipelineId,
}

/// The buffers, the pipelines and the copy in flight. `init_gpu_resource`: recreated empty after
/// a device recover, so nothing of the old device is reused.
#[derive(Resource, Default)]
struct TexelStaging {
    /// `(params uniform, output storage, staging MAP_READ)`.
    buffers: Option<(Buffer, Buffer, Buffer)>,
    pipelines: Vec<((Dim, Load), Pipeline)>,
    inflight: Option<Inflight>,
}

fn layout_entries(dim: Dim, load: Load) -> BindGroupLayoutEntries<3> {
    let sample = match load {
        Load::Float => TextureSampleType::Float { filterable: false },
        Load::Uint => TextureSampleType::Uint,
        Load::Sint => TextureSampleType::Sint,
        Load::Depth => TextureSampleType::Depth,
    };
    let texture = match (dim, load) {
        (Dim::D2, Load::Depth) => texture_depth_2d(),
        (Dim::D2, _) => texture_2d(sample),
        (Dim::D2Array, _) => texture_2d_array(sample),
        (Dim::D3, _) => texture_3d(sample),
    };
    BindGroupLayoutEntries::sequential(
        ShaderStages::COMPUTE,
        (
            texture,
            uniform_buffer_sized(false, None),
            storage_buffer_sized(false, None),
        ),
    )
}

/// The view dimension a GPU image is bound with (what Bevy created the `texture_view` as).
fn dim_of(gpu: &GpuImage) -> Result<Dim, String> {
    let tex = &gpu.texture;
    let size = tex.size();
    let explicit = gpu
        .texture_view_descriptor
        .as_ref()
        .and_then(|d| d.dimension);
    let dim = explicit.unwrap_or(match tex.dimension() {
        prism_bevy_compat::render::TextureDimension::D1 => TextureViewDimension::D1,
        prism_bevy_compat::render::TextureDimension::D3 => TextureViewDimension::D3,
        prism_bevy_compat::render::TextureDimension::D2 if size.depth_or_array_layers > 1 => {
            TextureViewDimension::D2Array
        }
        prism_bevy_compat::render::TextureDimension::D2 => TextureViewDimension::D2,
    });
    match dim {
        TextureViewDimension::D2 => Ok(Dim::D2),
        TextureViewDimension::D2Array => Ok(Dim::D2Array),
        TextureViewDimension::D3 => Ok(Dim::D3),
        other => Err(format!(
            "{other:?} textures are not read back (2D, array and 3D only)"
        )),
    }
}

fn load_of(format: TextureFormat) -> Result<Load, String> {
    match format.sample_type(None, None) {
        Some(TextureSampleType::Float { .. }) => Ok(Load::Float),
        Some(TextureSampleType::Uint) => Ok(Load::Uint),
        Some(TextureSampleType::Sint) => Ok(Load::Sint),
        Some(TextureSampleType::Depth) => Ok(Load::Depth),
        None => Err(format!(
            "{format:?}: combined depth-stencil and planar formats are not read back"
        )),
    }
}

/// `Render`/`Cleanup` (after the frame's submit): collects the readback in flight, then starts
/// the pending request.
fn probe_texel(
    probe: Res<TexelProbe>,
    mut staging: ResMut<TexelStaging>,
    images: Res<RenderAssets<GpuImage>>,
    pipeline_cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    let answer = |a: TexelAnswer| {
        if let Ok(mut s) = probe.0.answer.lock() {
            *s = Some(a);
        }
    };
    if let Some(inflight) = &staging.inflight {
        poll_device(&device);
        match inflight.state.load(Ordering::Acquire) {
            READY => {
                let words = staging.buffers.as_ref().and_then(|(_, _, stage)| {
                    let view = stage.slice(..).get_mapped_range().ok()?;
                    let mut w = [0u32; 4];
                    for (slot, c) in w.iter_mut().zip(view.as_chunks::<4>().0) {
                        *slot = u32::from_le_bytes(*c);
                    }
                    drop(view);
                    stage.unmap();
                    Some(w)
                });
                let (req, format, load) = (inflight.req, inflight.format, inflight.load);
                staging.inflight = None;
                answer(TexelAnswer {
                    req,
                    result: words
                        .map(|w| (format, load, w))
                        .ok_or_else(|| "the texel could not be mapped".to_string()),
                });
            }
            FAILED => {
                let req = inflight.req;
                staging.inflight = None;
                staging.buffers = None;
                answer(TexelAnswer {
                    req,
                    result: Err("the GPU readback failed (device lost?)".into()),
                });
            }
            _ => return,
        }
    }
    let Some(req) = probe.0.request.lock().ok().and_then(|r| *r) else {
        return;
    };
    // Consumes the request: answered (or started) from here on.
    let finish = |a: Option<TexelAnswer>| {
        if let Ok(mut r) = probe.0.request.lock()
            && *r == Some(req)
        {
            *r = None;
        }
        if let Some(a) = a {
            answer(a);
        }
    };
    let fail = |msg: String| {
        finish(Some(TexelAnswer {
            req,
            result: Err(msg),
        }))
    };
    let Some(gpu) = images.get(req.image) else {
        return fail("the texture is not on the GPU (yet)".into());
    };
    let tex = &gpu.texture;
    let format = tex.format();
    if !tex.usage().contains(TextureUsages::TEXTURE_BINDING) {
        return fail("not readable (no TEXTURE_BINDING in the image's usage)".into());
    }
    if tex.sample_count() > 1 {
        return fail("multisampled texture: resolve it first".into());
    }
    let (dim, load) = match dim_of(gpu).and_then(|d| Ok((d, load_of(format)?))) {
        Ok(k) => k,
        Err(e) => return fail(e),
    };
    if req.mip >= tex.mip_level_count() {
        return fail(format!(
            "mip {} (the texture has {})",
            req.mip,
            tex.mip_level_count()
        ));
    }
    let size = tex.size();
    let (w, h) = (
        (size.width >> req.mip).max(1),
        (size.height >> req.mip).max(1),
    );
    let depth = match dim {
        Dim::D3 => (size.depth_or_array_layers >> req.mip).max(1),
        _ => size.depth_or_array_layers,
    };
    if req.pos.x >= w || req.pos.y >= h || req.layer >= depth {
        return fail(format!(
            "({}, {}, layer {}) is outside the {w}×{h}×{depth} level",
            req.pos.x, req.pos.y, req.layer
        ));
    }
    // The pipeline for this view and load kind (compiled the first time it is needed: the request
    // stays queued until it is ready).
    let key = (dim, load);
    let index = match staging.pipelines.iter().position(|(k, _)| *k == key) {
        Some(i) => i,
        None => {
            let Some(shader) = probe.shader(key) else {
                return fail("the probe shaders are not loaded".into());
            };
            let layout =
                BindGroupLayoutDescriptor::new("prism_inspector_texel", &layout_entries(dim, load));
            let id = pipeline_cache.queue_compute_pipeline(ComputePipelineDescriptor {
                label: Some("prism_inspector_texel".into()),
                layout: vec![layout.clone()],
                shader,
                ..default()
            });
            staging.pipelines.push((key, Pipeline { layout, id }));
            staging.pipelines.len() - 1
        }
    };
    let (layout, id) = {
        let p = &staging.pipelines[index].1;
        (p.layout.clone(), p.id)
    };
    if let CachedPipelineState::Err(e) = pipeline_cache.get_compute_pipeline_state(id) {
        return fail(format!("the probe pipeline failed: {e}"));
    }
    let Some(pipeline) = pipeline_cache.get_compute_pipeline(id) else {
        return; // still compiling: try again next frame
    };
    let (params, out, stage) = staging
        .buffers
        .get_or_insert_with(|| {
            let buf = |label, usage| {
                device.create_buffer(&BufferDescriptor {
                    label: Some(label),
                    size: 16,
                    usage,
                    mapped_at_creation: false,
                })
            };
            (
                buf(
                    "prism_inspector_texel_params",
                    BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                ),
                buf(
                    "prism_inspector_texel_out",
                    BufferUsages::STORAGE | BufferUsages::COPY_SRC,
                ),
                buf(
                    "prism_inspector_texel_staging",
                    BufferUsages::MAP_READ | BufferUsages::COPY_DST,
                ),
            )
        })
        .clone();
    let mut p = [0u8; 16];
    for (i, v) in [req.pos.x, req.pos.y, req.layer, req.mip]
        .iter()
        .enumerate()
    {
        p[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    queue.write_buffer(&params, 0, &p);
    let bind_group = device.create_bind_group(
        "prism_inspector_texel",
        &pipeline_cache.get_bind_group_layout(&layout),
        &BindGroupEntries::sequential((
            &gpu.texture_view,
            params.as_entire_buffer_binding(),
            out.as_entire_buffer_binding(),
        )),
    );
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("prism_inspector_texel"),
    });
    {
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("prism_inspector_texel"),
            ..default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&out, 0, &stage, 0, Some(16));
    queue.submit([encoder.finish()]);
    let state = Arc::new(AtomicU8::new(PENDING));
    let cb = state.clone();
    stage.slice(..).map_async(MapMode::Read, move |r| {
        cb.store(if r.is_ok() { READY } else { FAILED }, Ordering::Release);
    });
    staging.inflight = Some(Inflight {
        state,
        req,
        format,
        load,
    });
    finish(None);
}

// ---------------------------------------------------------------------------
// Main world
// ---------------------------------------------------------------------------

/// `Last`: turns the render world's answer into the [`TexelValue`] the panel reads (if it is
/// still the latest request).
pub(crate) fn deliver(probe: Option<Res<TexelProbe>>, mut state: ResMut<InspectorState>) {
    let Some(answer) = probe.and_then(|p| p.take_answer()) else {
        return;
    };
    if answer.req.serial != state.texel_serial {
        return;
    }
    let r = answer.req;
    let mut v = TexelValue {
        image: r.image,
        pos: r.pos,
        mip: r.mip,
        layer: r.layer,
        value: None,
        source: TexelSource::Gpu,
        channels: 4,
        integer: false,
    };
    match answer.result {
        Ok((format, load, w)) => {
            let f = |i: usize| f32::from_bits(w[i]);
            let c = match load {
                Load::Float | Load::Depth => [f(0), f(1), f(2), f(3)],
                Load::Uint => [w[0] as f32, w[1] as f32, w[2] as f32, w[3] as f32],
                Load::Sint => [
                    w[0] as i32 as f32,
                    w[1] as i32 as f32,
                    w[2] as i32 as f32,
                    w[3] as i32 as f32,
                ],
            };
            v.value = Some(LinearRgba::new(c[0], c[1], c[2], c[3]));
            v.channels = channels_of(format);
            v.integer = matches!(load, Load::Uint | Load::Sint);
        }
        Err(e) => v.source = TexelSource::Unavailable(e),
    }
    state.texel = Some(v);
}

/// How many channels the format has (1 to 4): only those are meaningful in the readout.
pub(crate) fn channels_of(format: TextureFormat) -> u8 {
    format.components().clamp(1, 4)
}

/// Integer (`Uint`/`Sint`) format.
pub(crate) fn is_integer(format: TextureFormat) -> bool {
    matches!(
        format.sample_type(None, None),
        Some(TextureSampleType::Uint | TextureSampleType::Sint)
    )
}

pub(crate) fn build(app: &mut App) {
    let probe = TexelProbe::default();
    // The probe shaders: plain `Shader` assets, extracted to the render world like any other.
    if let Some(mut shaders) = app.world_mut().get_resource_mut::<Assets<Shader>>()
        && let Ok(mut list) = probe.0.shaders.lock()
    {
        for key in KEYS {
            let path = format!("prism_inspector/texel_{:?}_{:?}.wgsl", key.0, key.1);
            list.push((
                key,
                shaders.add(Shader::from_wgsl(shader_source(key.0, key.1), path)),
            ));
        }
    }
    app.insert_resource(probe.clone());
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render
            .insert_resource(probe)
            .init_gpu_resource::<TexelStaging>()
            .add_systems(Render, probe_texel.in_set(RenderSystems::Cleanup));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every probe shader is valid WGSL (the layouts are checked by the GPU test).
    #[test]
    fn probe_shaders_parse() {
        for (dim, load) in KEYS {
            let src = shader_source(dim, load);
            naga::front::wgsl::parse_str(&src)
                .unwrap_or_else(|e| panic!("{dim:?}/{load:?}: {}\n{src}", e.emit_to_string(&src)));
        }
    }

    #[test]
    fn channels_and_integer_flags() {
        assert_eq!(channels_of(TextureFormat::R32Float), 1);
        assert_eq!(channels_of(TextureFormat::Rg16Float), 2);
        assert_eq!(channels_of(TextureFormat::Rgba8UnormSrgb), 4);
        assert!(is_integer(TextureFormat::R32Uint));
        assert!(!is_integer(TextureFormat::R32Float));
    }
}
