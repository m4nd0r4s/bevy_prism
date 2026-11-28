//! Nível 1 (proposta §7.1, bead E2_JOB): kernels **dinâmicos**, por nome. O shader declara os
//! próprios bindings (`@group(0) @binding(N)`), o Prism lê a reflection e liga os recursos e os
//! valores pelos nomes dados em Rust.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_compute::prelude::*;
//! use prism_gpu::prelude::*;
//!
//! fn setup(mut commands: Commands, mut kernels: KernelAssets, mut gpu: GpuAssets) {
//!     let blur = kernels.load("shaders/blur.wesl#blur_h");
//!     let a = gpu.storage_texture_2d((512, 512), TextureFormat::Rgba8Unorm);
//!     let b = gpu.storage_texture_2d((512, 512), TextureFormat::Rgba8Unorm);
//!     commands.spawn((
//!         ComputeJob::new(blur)
//!             .bind("src", &a)
//!             .bind("dst", &b)
//!             .set("radius", 4.0_f32),      // membro de uniform, uniform inteiro ou override
//!         Dispatch::per_pixel(&a),
//!         RunEvery::Frame,
//!     ));
//! }
//! ```
//!
//! Resolução (main world, a cada frame, com a reflection do `ShaderWatch`):
//!
//! - cada binding do shader (só `@group(0)`) precisa de um `.bind(nome, ..)` do tipo certo
//!   (storage ↔ `GpuBuffer`, textura/storage texture ↔ imagem, sampler ↔ `.bind_sampler`), com o
//!   stride do buffer igual ao do array; os uniforms são montados a partir dos `.set(..)` (os
//!   membros não dados ficam zerados);
//! - `.set(nome, valor)` procura, nesta ordem: constante `override`, uniform inteiro (`var<uniform>
//!   nome`), membro `uniform.membro` ou membro único `membro` de algum uniform; o tipo WGSL tem de
//!   casar;
//! - nomes que não existem viram `ShaderError` com "você quis dizer"; o job fica com
//!   [`JobStatus::Error`](crate::JobStatus) e não roda;
//! - os acessos do grafo saem da reflection: `var<storage, read>` = leitura, `read_write` =
//!   leitura e escrita, storage texture pelo acesso declarado, textura amostrada = leitura;
//! - **recursos por view** (v0.4, prism-aov.44): os bindings do `@group(1)` são os de um
//!   `#[view(..)]` tipado, reconhecidos pelo tipo e sem `.bind`: `var<uniform> x: View`
//!   (`bevy_render::view::View`), `var<uniform> x: PrismViewInfo` (o struct de 32 bytes de
//!   [`PrismViewSlots`](crate::PrismViewSlots), declarado no próprio shader),
//!   `texture_depth_2d` (depth do prepass) e `texture_2d<f32>` (normais do prepass). Com algum
//!   deles, um `ComputeJob` spawnado como entidade roda por câmera (sem `GpuStage`, vai para o
//!   `BeforePrepass`, ou o `AfterPrepass` se lê o prepass) e, com
//!   [`RunInShadowViews`](crate::RunInShadowViews), também nas views de sombra. Em
//!   `ComputeSequence`/`GpuCommands` continua não suportado.

use std::borrow::Cow;

use bevy::asset::{Asset, UntypedHandle};
use bevy::ecs::system::{SystemParam, SystemState};
use bevy::ecs::world::Mut;
use bevy::math::{IVec2, IVec3, IVec4, Mat4, UVec2, UVec3, UVec4, Vec2, Vec3, Vec4};
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use prism_gpu::{GpuBuffer, GpuTexture, GpuType};
use prism_graph::GpuAccesses;
use prism_shader::{
    BINDING_MISMATCH, BindingInfo, BindingKind, Dim, MISSING_IMPORT, SampleKind, ShaderDefVal,
    ShaderDiagnostic, ShaderError, ShaderReflection, ShaderWatch, StorageAccess, WatchStatus,
    did_you_mean,
};

use crate::double::{DoubleBuffer, DoubleTexture, PingPongSide};
use crate::graph::JobSchedule;
use crate::job::{Dispatch, JobSeq, JobStatus, PipelinePolicy};
use crate::kernel::{
    Access, KERNEL_BIND_GROUP, KernelBinding, KernelBindingKind, KernelResource, VIEW_BIND_GROUP,
    ViewResource, check_entry_point, intern, kernel_accesses,
};
use crate::plugin::JobPlan;
use crate::render::{
    DynLayout, ExtractedStep, PipelineCore, PrepCtx, PreparedDispatch, prepare_with_core,
};
use crate::runs::JobRuns;
use crate::step::{ErasedPlan, ReadyStep, StepKernel, StepPlan, hash_key};

/// Um kernel dinâmico: um shader e o nome do entry point `@compute`.
///
/// Crie com [`KernelAssets::load`] (`"shaders/x.wesl#entry"`) ou [`KernelAsset::new`] +
/// `Assets<KernelAsset>::add`.
#[derive(Asset, TypePath, Clone, Debug)]
pub struct KernelAsset {
    /// O shader (WESL/WGSL).
    pub shader: Handle<Shader>,
    /// O entry point `@compute`.
    pub entry: String,
    /// Caminho de origem (`"shaders/x.wesl#entry"`), se veio de [`KernelAssets::load`].
    pub path: Option<String>,
}

impl KernelAsset {
    /// Kernel com o shader e o entry point dados.
    pub fn new(shader: Handle<Shader>, entry: impl Into<String>) -> Self {
        Self {
            shader,
            entry: entry.into(),
            path: None,
        }
    }
}

/// Handles já criados por [`KernelAssets::load`], por caminho.
#[derive(Resource, Default, Debug)]
pub struct KernelAssetPaths(HashMap<String, Handle<KernelAsset>>);

/// `SystemParam` para carregar kernels dinâmicos.
///
/// **Desvio da proposta §7.1:** não é `asset_server.load::<Kernel>("x.wesl#entry")`. Com um rótulo
/// (`#entry`) no caminho, o Bevy 0.20 escolhe o loader pela extensão e não pelo tipo, o que
/// colidiria com o `ShaderLoader` do `.wesl`. O `load` daqui carrega o `Shader` pelo
/// `AssetServer` e cria o [`KernelAsset`] na hora (o mesmo caminho dá o mesmo handle).
#[derive(SystemParam)]
pub struct KernelAssets<'w> {
    server: Res<'w, AssetServer>,
    assets: ResMut<'w, Assets<KernelAsset>>,
    paths: ResMut<'w, KernelAssetPaths>,
}

impl KernelAssets<'_> {
    /// Kernel de `"caminho/do/shader.wesl#entry"` (sem `#entry`: `main`).
    pub fn load(&mut self, path: impl Into<String>) -> Handle<KernelAsset> {
        let path = path.into();
        if let Some(h) = self.paths.0.get(&path) {
            return h.clone();
        }
        let (file, entry) = path.split_once('#').unwrap_or((path.as_str(), "main"));
        let shader = self.server.load::<Shader>(file.to_string());
        let h = self.assets.add(KernelAsset {
            shader,
            entry: entry.to_string(),
            path: Some(path.clone()),
        });
        self.paths.0.insert(path, h.clone());
        h
    }

    /// Acrescenta um kernel.
    pub fn add(&mut self, kernel: KernelAsset) -> Handle<KernelAsset> {
        self.assets.add(kernel)
    }

    /// O kernel.
    pub fn get(&self, handle: &Handle<KernelAsset>) -> Option<&KernelAsset> {
        self.assets.get(handle)
    }
}

/// [`KernelAssets::load`] fora de um sistema (ex.: testes).
pub fn load_kernel_asset(world: &mut World, path: &str) -> Handle<KernelAsset> {
    let mut state = SystemState::<KernelAssets>::new(world);
    let mut k = state
        .get_mut(world)
        .expect("KernelAssets (PrismComputePlugin)");
    let h = k.load(path);
    state.apply(world);
    h
}

/// Recurso ligado por nome a um binding de um [`ComputeJob`].
#[derive(Clone, Debug)]
pub struct JobResource {
    resource: KernelResource,
    elem_size: Option<u64>,
    _keep: Vec<UntypedHandle>,
}

impl JobResource {
    /// O sampler de uma imagem (para um binding `sampler`).
    pub fn sampler(image: impl Into<JobResource>) -> Self {
        let mut r = image.into();
        if let KernelResource::Image(id) = r.resource {
            r.resource = KernelResource::Sampler(id);
        }
        r
    }

    fn image(h: &Handle<Image>) -> Self {
        Self {
            resource: KernelResource::Image(h.id()),
            elem_size: None,
            _keep: vec![h.clone().untyped()],
        }
    }
}

impl<T: GpuType> From<&GpuBuffer<T>> for JobResource {
    fn from(b: &GpuBuffer<T>) -> Self {
        Self {
            resource: KernelResource::Buffer(b.id()),
            elem_size: Some(T::SIZE),
            _keep: vec![b.handle().clone().untyped()],
        }
    }
}

impl<T: GpuType> From<GpuBuffer<T>> for JobResource {
    fn from(b: GpuBuffer<T>) -> Self {
        Self::from(&b)
    }
}

impl From<&GpuTexture> for JobResource {
    fn from(t: &GpuTexture) -> Self {
        Self::image(&t.0)
    }
}

impl From<GpuTexture> for JobResource {
    fn from(t: GpuTexture) -> Self {
        Self::image(&t.0)
    }
}

impl From<&Handle<Image>> for JobResource {
    fn from(h: &Handle<Image>) -> Self {
        Self::image(h)
    }
}

impl From<Handle<Image>> for JobResource {
    fn from(h: Handle<Image>) -> Self {
        Self::image(&h)
    }
}

/// Valor dado por nome a um [`ComputeJob`] (`.set`): membro de uniform, uniform inteiro ou
/// constante `override`.
#[derive(Clone, Debug, PartialEq)]
pub struct JobValue {
    bytes: Vec<u8>,
    wgsl: Cow<'static, str>,
    scalar: Option<f64>,
}

impl JobValue {
    /// Um valor `GpuType` qualquer (struct, vetor, ..), com o tipo WGSL do `GpuType`.
    pub fn gpu<T: GpuType>(value: &T) -> Self {
        Self {
            bytes: bytemuck::bytes_of(value).to_vec(),
            wgsl: T::wgsl_type(),
            scalar: None,
        }
    }

    /// Tipo WGSL do valor.
    pub fn wgsl_type(&self) -> &str {
        &self.wgsl
    }

    fn scalar<T: bytemuck::Pod>(v: T, wgsl: &'static str, f: f64) -> Self {
        Self {
            bytes: bytemuck::bytes_of(&v).to_vec(),
            wgsl: Cow::Borrowed(wgsl),
            scalar: Some(f),
        }
    }

    fn vector<T: bytemuck::Pod>(v: T, wgsl: &'static str) -> Self {
        Self {
            bytes: bytemuck::bytes_of(&v).to_vec(),
            wgsl: Cow::Borrowed(wgsl),
            scalar: None,
        }
    }
}

impl From<f32> for JobValue {
    fn from(v: f32) -> Self {
        Self::scalar(v, "f32", f64::from(v))
    }
}

impl From<u32> for JobValue {
    fn from(v: u32) -> Self {
        Self::scalar(v, "u32", f64::from(v))
    }
}

impl From<i32> for JobValue {
    fn from(v: i32) -> Self {
        Self::scalar(v, "i32", f64::from(v))
    }
}

impl From<bool> for JobValue {
    fn from(v: bool) -> Self {
        Self::scalar(u32::from(v), "bool", if v { 1.0 } else { 0.0 })
    }
}

macro_rules! vector_values {
    ($($t:ty => $w:literal),* $(,)?) => {
        $(impl From<$t> for JobValue {
            fn from(v: $t) -> Self {
                Self::vector(v, $w)
            }
        })*
    };
}

vector_values! {
    Vec2 => "vec2<f32>", Vec3 => "vec3<f32>", Vec4 => "vec4<f32>",
    UVec2 => "vec2<u32>", UVec3 => "vec3<u32>", UVec4 => "vec4<u32>",
    IVec2 => "vec2<i32>", IVec3 => "vec3<i32>", IVec4 => "vec4<i32>",
    Mat4 => "mat4x4<f32>",
}

/// Um job de compute **dinâmico** (regras em [`resolve_compute_job`]): o kernel ([`KernelAsset`]) mais os
/// recursos e valores por nome. Vai numa entidade com [`Dispatch`] (e `RunEvery`, `GpuStage`, ..),
/// ou em [`GpuCommands::dispatch`](crate::GpuCommands::dispatch) e
/// [`ComputeSequence::step`](crate::ComputeSequence::step).
///
/// Nível 1 (proposta §7.1, bead E2_JOB): kernels **dinâmicos**, por nome. O shader declara os
/// próprios bindings (`@group(0) @binding(N)`), o Prism lê a reflection e liga os recursos e os
/// valores pelos nomes dados em Rust.
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_compute::prelude::*;
/// use prism_gpu::prelude::*;
///
/// fn setup(mut commands: Commands, mut kernels: KernelAssets, mut gpu: GpuAssets) {
///     let blur = kernels.load("shaders/blur.wesl#blur_h");
///     let a = gpu.storage_texture_2d((512, 512), TextureFormat::Rgba8Unorm);
///     let b = gpu.storage_texture_2d((512, 512), TextureFormat::Rgba8Unorm);
///     commands.spawn((
///         ComputeJob::new(blur)
///             .bind("src", &a)
///             .bind("dst", &b)
///             .set("radius", 4.0_f32),      // membro de uniform, uniform inteiro ou override
///         Dispatch::per_pixel(&a),
///         RunEvery::Frame,
///     ));
/// }
/// ```
#[derive(Component, Clone, Debug)]
#[require(
    JobStatus,
    JobPlan,
    JobSeq,
    JobSchedule,
    GpuAccesses,
    JobRuns,
    ErasedPlan
)]
pub struct ComputeJob {
    kernel: Handle<KernelAsset>,
    name: Option<Cow<'static, str>>,
    binds: Vec<(String, JobResource)>,
    values: Vec<(String, JobValue)>,
    defs: Vec<ShaderDefVal>,
}

impl ComputeJob {
    /// Job do kernel `kernel`, sem recursos.
    pub fn new(kernel: Handle<KernelAsset>) -> Self {
        Self {
            kernel,
            name: None,
            binds: Vec::new(),
            values: Vec::new(),
            defs: Vec::new(),
        }
    }

    /// Liga `resource` (`&GpuBuffer<T>`, `&GpuTexture`, `&Handle<Image>`, [`JobResource::sampler`])
    /// ao binding `name` do shader. Ligar o mesmo nome de novo substitui.
    pub fn bind(mut self, name: impl Into<String>, resource: impl Into<JobResource>) -> Self {
        let name = name.into();
        let r = resource.into();
        match self.binds.iter_mut().find(|(n, _)| *n == name) {
            Some((_, old)) => *old = r,
            None => self.binds.push((name, r)),
        }
        self
    }

    /// Liga o sampler da imagem ao binding `sampler` chamado `name`.
    pub fn bind_sampler(self, name: impl Into<String>, image: impl Into<JobResource>) -> Self {
        self.bind(name, JobResource::sampler(image))
    }

    /// Liga um [`DoubleBuffer`] a `<name>_in` (frente) e `<name>_out` (trás), com auto-swap
    /// depois de cada execução.
    pub fn bind_double<T: GpuType>(self, name: &str, double: &DoubleBuffer<T>) -> Self {
        let keep: Vec<UntypedHandle> = double
            .buffers()
            .iter()
            .map(|b| b.handle().clone().untyped())
            .collect();
        let side = |s| JobResource {
            resource: double.kernel_resource(s),
            elem_size: Some(T::SIZE),
            _keep: keep.clone(),
        };
        let (a, b) = (side(PingPongSide::In), side(PingPongSide::Out));
        self.bind(format!("{name}_in"), a)
            .bind(format!("{name}_out"), b)
    }

    /// Liga uma [`DoubleTexture`] a `<name>_in` e `<name>_out`.
    pub fn bind_double_texture(self, name: &str, double: &DoubleTexture) -> Self {
        let keep: Vec<UntypedHandle> = double
            .textures()
            .iter()
            .map(|t| t.0.clone().untyped())
            .collect();
        let side = |s| JobResource {
            resource: double.kernel_resource(s),
            elem_size: None,
            _keep: keep.clone(),
        };
        let (a, b) = (side(PingPongSide::In), side(PingPongSide::Out));
        self.bind(format!("{name}_in"), a)
            .bind(format!("{name}_out"), b)
    }

    /// Dá o valor `value` a `name`: constante `override`, uniform inteiro, `uniform.membro` ou
    /// membro único de um uniform.
    pub fn set(mut self, name: impl Into<String>, value: impl Into<JobValue>) -> Self {
        let name = name.into();
        let v = value.into();
        match self.values.iter_mut().find(|(n, _)| *n == name) {
            Some((_, old)) => *old = v,
            None => self.values.push((name, v)),
        }
        self
    }

    /// Como [`Self::set`] com um `GpuType` qualquer (ex.: o struct inteiro do uniform).
    pub fn set_uniform<T: GpuType>(self, name: impl Into<String>, value: &T) -> Self {
        self.set(name, JobValue::gpu(value))
    }

    /// Acrescenta um shader def (`@if(NOME)`) à composição do shader.
    pub fn shader_def(mut self, def: ShaderDefVal) -> Self {
        self.defs.push(def);
        self
    }

    /// Nome exibido (diagnósticos, debug groups, timings).
    pub fn named(mut self, name: impl Into<Cow<'static, str>>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// O kernel.
    pub fn kernel(&self) -> &Handle<KernelAsset> {
        &self.kernel
    }

    /// Nome exibido.
    pub fn display_name(&self) -> String {
        self.name.as_deref().unwrap_or("compute_job").to_string()
    }
}

/// Resultado da resolução de um [`ComputeJob`] contra a reflection.
#[derive(Clone, Debug)]
pub struct ResolvedJob {
    /// Bindings do `@group(0)`, na ordem da reflection.
    pub bindings: Vec<KernelBinding>,
    /// Recursos, alinhados com `bindings`.
    pub resources: Vec<KernelResource>,
    /// Bindings por view do `@group(1)` (v0.4, prism-aov.44), reconhecidos pelo tipo (ver
    /// [`ComputeJob`]): o recurso vem da view em que o job roda.
    pub view_bindings: Vec<KernelBinding>,
    /// Constantes `override` dadas.
    pub constants: Vec<(String, f64)>,
    /// `@workgroup_size` resolvido.
    pub workgroup_size: [u32; 3],
    /// Avisos (ex.: binding ligado que o shader declara mas não usa).
    pub warnings: Vec<ShaderDiagnostic>,
}

fn normalize_wgsl(t: &str) -> String {
    let t: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    let alias = |s: &str| -> Option<&'static str> {
        Some(match s {
            "vec2f" => "vec2<f32>",
            "vec3f" => "vec3<f32>",
            "vec4f" => "vec4<f32>",
            "vec2u" => "vec2<u32>",
            "vec3u" => "vec3<u32>",
            "vec4u" => "vec4<u32>",
            "vec2i" => "vec2<i32>",
            "vec3i" => "vec3<i32>",
            "vec4i" => "vec4<i32>",
            "mat4x4f" => "mat4x4<f32>",
            _ => return None,
        })
    };
    alias(&t).map(str::to_string).unwrap_or(t)
}

fn err(msg: String) -> ShaderDiagnostic {
    ShaderDiagnostic::error(msg).with_code(BINDING_MISMATCH)
}

fn kind_text(k: &BindingKind) -> &'static str {
    match k {
        BindingKind::Uniform => "var<uniform>",
        BindingKind::Storage { .. } => "var<storage>",
        BindingKind::StorageTexture { .. } => "storage texture",
        BindingKind::Texture { .. } => "textura",
        BindingKind::Sampler { .. } => "sampler",
        _ => "recurso",
    }
}

fn synth_binding(job: &str, b: &BindingInfo) -> Result<KernelBinding, ShaderDiagnostic> {
    let unsupported = |what: &str| {
        err(format!(
            "ComputeJob `{job}`: o binding `{}` ({what}) não é suportado em jobs dinâmicos",
            b.name
        ))
        .with_location(b.location.clone())
    };
    let kind = match &b.kind {
        BindingKind::Uniform => KernelBindingKind::Uniform,
        BindingKind::Storage { read_only } => KernelBindingKind::Storage {
            access: if *read_only {
                Access::Read
            } else {
                Access::ReadWrite
            },
            atomic: false,
        },
        BindingKind::StorageTexture {
            format,
            access,
            dim,
        } => {
            let access = match access {
                StorageAccess::ReadOnly => Access::Read,
                StorageAccess::WriteOnly => Access::Write,
                StorageAccess::ReadWrite => Access::ReadWrite,
                StorageAccess::Atomic => return Err(unsupported("storage texture atômica")),
            };
            let d3 = match dim {
                Dim::D2 => false,
                Dim::D3 => true,
                _ => return Err(unsupported("dimensão diferente de 2d/3d")),
            };
            KernelBindingKind::StorageTexture {
                access,
                format: *format,
                d3,
            }
        }
        BindingKind::Texture {
            dim,
            sample,
            multisampled,
        } => {
            if *multisampled || *sample != SampleKind::Float {
                return Err(unsupported("só texturas `f32` filtráveis, sem multisample"));
            }
            let d3 = match dim {
                Dim::D2 => false,
                Dim::D3 => true,
                _ => return Err(unsupported("dimensão diferente de 2d/3d")),
            };
            KernelBindingKind::Texture { d3 }
        }
        BindingKind::Sampler { comparison: false } => KernelBindingKind::Sampler,
        _ => return Err(unsupported(kind_text(&b.kind))),
    };
    Ok(KernelBinding {
        name: intern(&b.name),
        group: KERNEL_BIND_GROUP,
        binding: b.binding,
        kind,
        wgsl_type: b.ty.clone(),
        elem_size: b.stride,
        size: b.size,
        rust_type: "ComputeJob",
        rust_location: "",
        structs: Vec::new(),
        external: false,
    })
}

/// Um binding do `@group(1)` de um `ComputeJob`: o recurso por view, reconhecido pelo tipo
/// (prism-aov.44). `var<uniform> x: View` (`bevy_render::view::View`) = a view uniform;
/// `var<uniform> x: PrismViewInfo` (32 bytes, o mesmo struct do `#[view(info)]`) = o slot da
/// view; `texture_depth_2d` = depth do prepass; `texture_2d<f32>` = normais do prepass.
fn synth_view_binding(job: &str, b: &BindingInfo) -> Result<KernelBinding, ShaderDiagnostic> {
    let resource = match &b.kind {
        BindingKind::Uniform if b.ty == "View" => ViewResource::Uniform,
        BindingKind::Uniform if b.ty == "PrismViewInfo" => {
            if b.size != Some(crate::views::VIEW_INFO_SIZE) {
                return Err(err(format!(
                    "ComputeJob `{job}`: o uniform por view `{}: PrismViewInfo` tem {} bytes; o \
                     `PrismViewInfo` do Prism tem {}",
                    b.name,
                    b.size.unwrap_or(0),
                    crate::views::VIEW_INFO_SIZE
                ))
                .with_location(b.location.clone()));
            }
            ViewResource::Info
        }
        BindingKind::Texture {
            dim: Dim::D2,
            sample: SampleKind::Depth,
            multisampled: false,
        } => ViewResource::Depth,
        BindingKind::Texture {
            dim: Dim::D2,
            sample: SampleKind::Float,
            multisampled: false,
        } => ViewResource::Normal,
        _ => {
            return Err(err(format!(
                "ComputeJob `{job}`: o binding `{}` ({}: {}) está em @group(1), o grupo por \
                 view, mas não é um recurso de view",
                b.name,
                kind_text(&b.kind),
                b.ty
            ))
            .with_location(b.location.clone())
            .with_note(
                "no @group(1) um ComputeJob aceita `var<uniform> x: View`, `var<uniform> x: \
                 PrismViewInfo`, `texture_depth_2d` (depth do prepass) e `texture_2d<f32>` \
                 (normais do prepass)",
            ));
        }
    };
    let mut kb = KernelBinding::view(intern(&b.name), b.binding, resource, "ComputeJob", "");
    if resource == ViewResource::Info {
        kb.size = b.size;
    }
    Ok(kb)
}

/// Resolve os nomes de `job` contra a reflection do shader composto.
///
/// Resolução (main world, a cada frame, com a reflection do `ShaderWatch`):
///
/// - cada binding do shader (só `@group(0)`) precisa de um `.bind(nome, ..)` do tipo certo
///   (storage ↔ `GpuBuffer`, textura/storage texture ↔ imagem, sampler ↔ `.bind_sampler`), com o
///   stride do buffer igual ao do array; os uniforms são montados a partir dos `.set(..)` (os
///   membros não dados ficam zerados);
/// - `.set(nome, valor)` procura, nesta ordem: constante `override`, uniform inteiro (`var<uniform>
///   nome`), membro `uniform.membro` ou membro único `membro` de algum uniform; o tipo WGSL tem de
///   casar;
/// - nomes que não existem viram `ShaderError` com "você quis dizer"; o job fica com
///   [`JobStatus::Error`](crate::JobStatus) e não roda;
/// - os acessos do grafo saem da reflection: `var<storage, read>` = leitura, `read_write` =
///   leitura e escrita, storage texture pelo acesso declarado, textura amostrada = leitura.
pub fn resolve_compute_job(
    job_name: &str,
    entry: &str,
    job: &ComputeJob,
    refl: &ShaderReflection,
) -> Result<ResolvedJob, ShaderDiagnostic> {
    let entry_info = check_entry_point(job_name, entry, refl)?;
    let mut warnings = Vec::new();

    // Nomes ligados que o shader não tem.
    for (name, _) in &job.binds {
        if refl.binding(name).is_some() {
            continue;
        }
        if refl.stripped_bindings.iter().any(|s| s == name) {
            warnings.push(
                ShaderDiagnostic::warning(format!(
                    "ComputeJob `{job_name}`: o binding `{name}` é declarado mas não é usado pelo \
                     shader"
                ))
                .with_code(BINDING_MISMATCH),
            );
            continue;
        }
        let mut d = err(format!(
            "ComputeJob `{job_name}`: o shader não tem o binding `{name}` (.bind(\"{name}\", ..))"
        ));
        let names = refl.bindings.iter().map(|b| b.name.as_str());
        if let Some(s) = did_you_mean(name, names) {
            d = d.with_help(format!("você quis dizer `{s}`?"));
        } else if !refl.bindings.is_empty() {
            let list: Vec<_> = refl
                .bindings
                .iter()
                .map(|b| format!("`{}`", b.name))
                .collect();
            d = d.with_note(format!("bindings do shader: {}", list.join(", ")));
        }
        return Err(d);
    }

    // Valores: override, uniform inteiro, membro.
    let mut constants = Vec::new();
    let mut uniform_sets: HashMap<String, Vec<(u64, &JobValue)>> = HashMap::default();
    for (name, value) in &job.values {
        if let Some(o) = refl.overrides.iter().find(|o| o.name == *name) {
            let Some(v) = value.scalar else {
                return Err(err(format!(
                    "ComputeJob `{job_name}`: a constante override `{name}: {}` recebeu um `{}`",
                    o.ty, value.wgsl
                )));
            };
            let ok = match o.ty.as_str() {
                "u32" => v >= 0.0 && v.fract() == 0.0 && v <= f64::from(u32::MAX),
                "i32" => v.fract() == 0.0,
                _ => true,
            };
            if !ok {
                return Err(err(format!(
                    "ComputeJob `{job_name}`: valor {v} inválido para a constante override \
                     `{name}: {}`",
                    o.ty
                )));
            }
            constants.push((name.clone(), v));
            continue;
        }
        let (uniform, member) = match name.split_once('.') {
            Some((u, m)) => (Some(u), Some(m)),
            None => (None, None),
        };
        let target = if let (Some(u), Some(m)) = (uniform, member) {
            refl.binding(u)
                .filter(|b| b.kind == BindingKind::Uniform)
                .and_then(|b| {
                    let s = refl.struct_named(&b.ty)?;
                    let mem = s.members.iter().find(|x| x.name == m)?;
                    Some((b, mem.offset, mem.size, mem.ty.clone()))
                })
        } else if let Some(b) = refl
            .binding(name)
            .filter(|b| b.kind == BindingKind::Uniform)
        {
            Some((b, 0, b.size.unwrap_or(0), b.ty.clone()))
        } else {
            let hits: Vec<_> = refl
                .bindings
                .iter()
                .filter(|b| b.kind == BindingKind::Uniform)
                .filter_map(|b| {
                    let s = refl.struct_named(&b.ty)?;
                    let mem = s.members.iter().find(|x| x.name == *name)?;
                    Some((b, mem.offset, mem.size, mem.ty.clone()))
                })
                .collect();
            if hits.len() > 1 {
                return Err(err(format!(
                    "ComputeJob `{job_name}`: `{name}` é membro de mais de um uniform; use \
                     `uniform.{name}`"
                )));
            }
            hits.into_iter().next()
        };
        let Some((b, offset, size, ty)) = target else {
            let mut candidates: Vec<String> =
                refl.overrides.iter().map(|o| o.name.clone()).collect();
            for b in refl
                .bindings
                .iter()
                .filter(|b| b.kind == BindingKind::Uniform)
            {
                candidates.push(b.name.clone());
                if let Some(s) = refl.struct_named(&b.ty) {
                    for m in &s.members {
                        candidates.push(m.name.clone());
                        candidates.push(format!("{}.{}", b.name, m.name));
                    }
                }
            }
            let mut d = err(format!(
                "ComputeJob `{job_name}`: `{name}` não é constante override nem uniform (ou \
                 membro de uniform) do shader (.set(\"{name}\", ..))"
            ));
            if let Some(s) = did_you_mean(name, candidates.iter().map(String::as_str)) {
                d = d.with_help(format!("você quis dizer `{s}`?"));
            } else if !candidates.is_empty() {
                d = d.with_note(format!("nomes aceitos: {}", candidates.join(", ")));
            }
            return Err(d);
        };
        if normalize_wgsl(&value.wgsl) != normalize_wgsl(&ty) || value.bytes.len() as u64 != size {
            return Err(err(format!(
                "ComputeJob `{job_name}`: `{name}` é `{ty}` ({size} bytes) no shader, mas recebeu \
                 `{}` ({} bytes)",
                value.wgsl,
                value.bytes.len()
            ))
            .with_location(b.location.clone()));
        }
        uniform_sets
            .entry(b.name.clone())
            .or_default()
            .push((offset, value));
    }

    // Bindings do shader.
    let mut bindings = Vec::new();
    let mut resources = Vec::new();
    let mut view_bindings = Vec::new();
    for b in &refl.bindings {
        if b.group == VIEW_BIND_GROUP {
            if job.binds.iter().any(|(n, _)| *n == b.name) {
                return Err(err(format!(
                    "ComputeJob `{job_name}`: o binding `{}` está em @group(1) (por view): o \
                     recurso vem da view em que o job roda e não é ligado com .bind",
                    b.name
                ))
                .with_location(b.location.clone()));
            }
            view_bindings.push(synth_view_binding(job_name, b)?);
            continue;
        }
        if b.group != KERNEL_BIND_GROUP {
            return Err(err(format!(
                "ComputeJob `{job_name}`: o binding `{}` está em @group({}); jobs dinâmicos só \
                 usam @group(0) (e @group(1) para os recursos por view)",
                b.name, b.group
            ))
            .with_location(b.location.clone()));
        }
        let kb = synth_binding(job_name, b)?;
        let res = if b.kind == BindingKind::Uniform {
            let size = b.size.unwrap_or(0) as usize;
            let mut bytes = vec![0u8; size];
            for (offset, v) in uniform_sets.get(&b.name).into_iter().flatten() {
                let o = *offset as usize;
                bytes[o..o + v.bytes.len()].copy_from_slice(&v.bytes);
            }
            if bytes.is_empty() {
                return Err(err(format!(
                    "ComputeJob `{job_name}`: tamanho desconhecido do uniform `{}`",
                    b.name
                )));
            }
            KernelResource::Uniform(bytes)
        } else {
            let Some((_, r)) = job.binds.iter().find(|(n, _)| *n == b.name) else {
                return Err(err(format!(
                    "ComputeJob `{job_name}`: o binding `{}` ({}: {}) não foi ligado",
                    b.name,
                    kind_text(&b.kind),
                    b.ty
                ))
                .with_location(b.location.clone())
                .with_help(format!("use .bind(\"{}\", ..)", b.name)));
            };
            check_resource(job_name, b, r)?
        };
        bindings.push(kb);
        resources.push(res);
    }

    // R5: limites por estágio (prism-aov.28, prism-aov.38).
    let all: Vec<KernelBinding> = bindings.iter().chain(&view_bindings).cloned().collect();
    crate::kernel::check_stage_limits(&format!("ComputeJob {job_name}"), &all)?;
    let workgroup_size = entry_info
        .resolve_workgroup_size(&constants, &refl.overrides)
        .map_err(err)?;
    Ok(ResolvedJob {
        bindings,
        resources,
        view_bindings,
        constants,
        workgroup_size,
        warnings,
    })
}

fn check_resource(
    job: &str,
    b: &BindingInfo,
    r: &JobResource,
) -> Result<KernelResource, ShaderDiagnostic> {
    let mismatch = |got: &str| {
        err(format!(
            "ComputeJob `{job}`: o binding `{}` é {} (`{}`), mas recebeu {got}",
            b.name,
            kind_text(&b.kind),
            b.ty
        ))
        .with_location(b.location.clone())
    };
    let res = r.resource.clone();
    match (&b.kind, &res) {
        (BindingKind::Storage { .. }, KernelResource::Buffer(_))
        | (BindingKind::Storage { .. }, KernelResource::DoubleBuffer { .. }) => {
            if let (Some(stride), Some(elem)) = (b.stride, r.elem_size)
                && stride != elem
            {
                return Err(mismatch(&format!(
                    "um buffer com elementos de {elem} bytes (o array do shader tem stride \
                     {stride})"
                )));
            }
            Ok(res)
        }
        (
            BindingKind::Texture { .. } | BindingKind::StorageTexture { .. },
            KernelResource::Image(_) | KernelResource::DoubleImage { .. },
        ) => Ok(res),
        (BindingKind::Sampler { .. }, KernelResource::Sampler(_)) => Ok(res),
        (BindingKind::Sampler { .. }, KernelResource::Image(id)) => {
            Ok(KernelResource::Sampler(*id))
        }
        (_, KernelResource::Buffer(_) | KernelResource::DoubleBuffer { .. }) => {
            Err(mismatch("um buffer"))
        }
        (_, KernelResource::Sampler(_)) => Err(mismatch("um sampler")),
        _ => Err(mismatch("uma imagem")),
    }
}

/// Diagnósticos de jobs dinâmicos já reportados (main world).
#[derive(Resource, Default)]
pub(crate) struct DynamicReports(HashSet<String>);

impl StepKernel for ComputeJob {
    fn kind_name(&self) -> Cow<'static, str> {
        self.name.clone().unwrap_or(Cow::Borrowed("compute_job"))
    }

    fn clone_box(&self) -> Box<dyn StepKernel> {
        Box::new(self.clone())
    }

    fn plan(&self, world: &mut World) -> StepPlan {
        let Some(kernel) = world
            .get_resource::<Assets<KernelAsset>>()
            .and_then(|a| a.get(&self.kernel))
            .cloned()
        else {
            return StepPlan::Pending;
        };
        if !world.contains_resource::<ShaderWatch>() {
            return StepPlan::Pending;
        }
        let name = self
            .name
            .clone()
            .map(Cow::into_owned)
            .or_else(|| kernel.path.clone())
            .unwrap_or_else(|| kernel.entry.clone());
        let result = world.resource_scope(|_, mut watch: Mut<ShaderWatch>| {
            watch.watch(&kernel.shader, self.defs.clone());
            match watch.status(kernel.shader.id(), &self.defs) {
                None | Some(WatchStatus::Pending) => Err(None),
                // O `ShaderWatch` já reportou (um import faltante vira erro depois da carência).
                Some(WatchStatus::Err(d)) if d.code.as_deref() == Some(MISSING_IMPORT) => Err(None),
                Some(WatchStatus::Err(d)) => Err(Some((d.message.clone(), None))),
                Some(WatchStatus::Ok(refl)) => {
                    match resolve_compute_job(&name, &kernel.entry, self, refl) {
                        Ok(r) => Ok(r),
                        Err(d) => Err(Some((d.message.clone(), Some(d)))),
                    }
                }
            }
        });
        match result {
            Err(None) => StepPlan::Pending,
            Err(Some((msg, diag))) => {
                if let Some(d) = diag {
                    let text = d.to_string();
                    let mut reports = world.get_resource_or_init::<DynamicReports>();
                    if reports.0.insert(text.clone()) {
                        error!("{text}");
                        world.write_message(ShaderError(d));
                    }
                }
                StepPlan::Error(msg)
            }
            Ok(r) => {
                for w in &r.warnings {
                    debug!("{w}");
                }
                let accesses = kernel_accesses(&r.bindings, &r.resources);
                let layout_text: Vec<String> = r
                    .bindings
                    .iter()
                    .chain(&r.view_bindings)
                    .map(|b| format!("{} {:?}", b.group, b.layout_entry()))
                    .collect();
                let has_view = !r.view_bindings.is_empty();
                let needs_prepass = r.view_bindings.iter().any(|b| {
                    matches!(
                        b.kind,
                        KernelBindingKind::View(ViewResource::Depth | ViewResource::Normal)
                    )
                });
                let mut layout_bindings = r.bindings;
                layout_bindings.extend(r.view_bindings);
                let key = hash_key((kernel.shader.id(), &kernel.entry, &layout_text));
                // Sem o hash do WGSL (prism-3xc.12): uma edição de corpo atualiza a cópia do
                // mesmo layout e o Bevy recompila o pipeline no mesmo id (B2), como num kernel
                // tipado; com o hash, cada edição criava um pipeline a mais, e cada edição
                // seguinte recompilava todos os anteriores (todos usam a mesma cópia).
                let variant_key = hash_key(&self.defs);
                let shader = kernel_shader_copy(world, &kernel.shader, key);
                StepPlan::Ready(Box::new(ReadyStep {
                    accesses,
                    has_view,
                    needs_prepass,
                    template: ExtractedStep {
                        name,
                        cache_key: 0,
                        shader,
                        entry: Cow::Owned(kernel.entry.clone()),
                        resources: r.resources,
                        dispatch: Dispatch::threads(0),
                        policy: PipelinePolicy::default(),
                        variant_key,
                        shader_defs: self.defs.clone(),
                        constants: r.constants,
                        workgroup_size: r.workgroup_size,
                        auto_swap: true,
                        swaps_before: Vec::new(),
                        swaps_after: Vec::new(),
                        layout: Some(std::sync::Arc::new(DynLayout {
                            key,
                            label: intern(&kernel.entry),
                            bindings: layout_bindings,
                        })),
                        debug: false,
                        prepare: prepare_dynamic_step,
                    },
                }))
            }
        }
    }
}

/// Cópias versionadas dos shaders dos kernels dinâmicos, uma por `(shader, layout)`
/// (`docs/phase-4-design.md` §3.1, linha "Layout / bindings").
///
/// No Bevy 0.20.1, um `Shader` modificado re-enfileira **no mesmo id** todo pipeline que o usa
/// (B2). Se o hot reload de um `.wesl` acrescenta um binding, o pipeline antigo do `ComputeJob`
/// (com o layout antigo) seria recompilado com a fonte nova e o wgpu acusaria "Error matching
/// shader requirements against the pipeline" (erro de validação, que derruba o app). Por isso o
/// pipeline de um `ComputeJob` usa uma **cópia** do shader por layout: mudar só o corpo atualiza
/// a cópia do mesmo layout (o Bevy recompila no lugar); mudar o layout cria outra cópia, e o
/// pipeline antigo continua com a fonte antiga, válido. A cópia tem um caminho de módulo irmão do
/// original (`.../x__prism_l<layout>`), então imports relativos continuam valendo; o portão de
/// shaders valida o original com os defs da cópia ([`prism_shader::ShaderGate::alias`]).
///
/// **Liberação (prism-3xc.12):** uma cópia que nenhum job usou por
/// [`ComputeJobCache::keep_frames`] frames é solta (o handle cai, o portão esquece o alias) e o
/// núcleo de pipelines do mesmo layout no render world sai junto ([`sync_dynamic_cores`]). A cópia
/// sai do `Assets<Shader>` explicitamente (os descritores do `PipelineCache` guardam handles
/// fortes). Os pipelines dela ficam no `PipelineCache` do Bevy 0.20.1 (que não remove
/// pipelines), mas o shader removido os devolve à fila (`PipelineCache::remove_shader`), o que
/// solta o pipeline do wgpu; a entrada fica esperando o shader, sem compilar (uma consulta por
/// frame).
#[derive(Resource, Default)]
pub(crate) struct KernelShaderCopies {
    copies: HashMap<(AssetId<Shader>, u64), ShaderCopy>,
    /// Layouts com cópia viva (os núcleos do render world fora daqui são soltos).
    live_layouts: HashSet<u64>,
    frame: u64,
}

struct ShaderCopy {
    handle: Handle<Shader>,
    hash: u64,
    last_used: u64,
}

/// Quanto tempo uma cópia de shader de `ComputeJob` (e o núcleo de pipelines do layout dela)
/// sobrevive sem nenhum job (prism-3xc.12). Recurso opcional do main world.
#[derive(Resource, Clone, Copy, Debug)]
pub struct ComputeJobCache {
    /// Frames sem uso até soltar (padrão: 120).
    pub keep_frames: u64,
}

impl Default for ComputeJobCache {
    fn default() -> Self {
        Self { keep_frames: 120 }
    }
}

/// Cópias de shader por layout vivas (main world; diagnóstico e testes).
pub fn compute_job_shader_copies(world: &World) -> usize {
    world
        .get_resource::<KernelShaderCopies>()
        .map_or(0, |c| c.copies.len())
}

/// Núcleos de pipelines de `ComputeJob` vivos (render world; diagnóstico e testes).
pub fn compute_job_pipeline_cores(render_world: &World) -> usize {
    render_world
        .get_resource::<DynamicPipelines>()
        .map_or(0, |d| d.cores.len())
}

/// Main world, todo frame: solta as cópias sem uso há mais de `keep_frames`.
pub(crate) fn sweep_kernel_shader_copies(world: &mut World) {
    let keep = world
        .get_resource::<ComputeJobCache>()
        .copied()
        .unwrap_or_default()
        .keep_frames;
    let Some(mut copies) = world.get_resource_mut::<KernelShaderCopies>() else {
        return;
    };
    copies.frame += 1;
    let now = copies.frame;
    if copies.copies.is_empty() {
        return;
    }
    let stale: Vec<(AssetId<Shader>, u64)> = copies
        .copies
        .iter()
        .filter(|(_, c)| now.saturating_sub(c.last_used) > keep)
        .map(|(k, _)| *k)
        .collect();
    if stale.is_empty() {
        return;
    }
    let mut freed = Vec::new();
    for k in &stale {
        if let Some(c) = copies.copies.remove(k) {
            freed.push(c.handle.id());
        }
    }
    let live: HashSet<u64> = copies.copies.keys().map(|(_, l)| *l).collect();
    copies.live_layouts = live;
    debug!(
        "prism: {} cópia(s) de shader de ComputeJob sem uso por {keep} frames soltas",
        freed.len()
    );
    // Remoção explícita: os descritores no `PipelineCache` guardam handles fortes da cópia, então
    // soltar o nosso não basta. Com o `AssetEvent::Removed`, o Bevy chama `remove_shader`, que
    // devolve os pipelines da cópia à fila (o pipeline do wgpu é solto).
    if let Some(mut shaders) = world.get_resource_mut::<Assets<Shader>>() {
        for id in &freed {
            let _ = shaders.remove(*id);
        }
    }
    if let Some(mut gate) = world.get_resource_mut::<prism_shader::ShaderGate>() {
        for id in freed {
            gate.forget(id);
        }
    }
}

/// Extract: solta os núcleos de pipelines cujo layout não tem mais cópia viva no main world.
pub(crate) fn sync_dynamic_cores(
    copies: prism_bevy_compat::render::Extract<Option<Res<KernelShaderCopies>>>,
    dp: Option<ResMut<DynamicPipelines>>,
) {
    let (Some(copies), Some(mut dp)) = (copies.as_ref(), dp) else {
        return;
    };
    if dp.cores.len() > copies.live_layouts.len() {
        dp.cores.retain(|k, _| copies.live_layouts.contains(k));
    }
}

fn source_hash(s: &Shader) -> u64 {
    hash_key((s.source.as_str(), &s.shader_defs))
}

/// A cópia de `original` para o layout `layout_key` (criada ou atualizada para a fonte atual).
fn kernel_shader_copy(
    world: &mut World,
    original: &Handle<Shader>,
    layout_key: u64,
) -> Handle<Shader> {
    use prism_bevy_compat::shader::ShaderImport;
    let Some(src) = world
        .get_resource::<Assets<Shader>>()
        .and_then(|a| a.get(original))
        .cloned()
    else {
        return original.clone();
    };
    let hash = source_hash(&src);
    let existing = {
        let mut copies = world.get_resource_or_init::<KernelShaderCopies>();
        let now = copies.frame;
        copies
            .copies
            .get_mut(&(original.id(), layout_key))
            .map(|c| {
                c.last_used = now;
                (c.handle.clone(), c.hash)
            })
    };
    if let Some((h, hsrc)) = &existing
        && *hsrc == hash
    {
        return h.clone();
    }
    let mut copy = src;
    let suffix = format!("__prism_l{layout_key:016x}");
    copy.import_path = match &copy.import_path {
        ShaderImport::AssetPath(p) => ShaderImport::AssetPath(format!("{p}{suffix}")),
        ShaderImport::Custom(p) => ShaderImport::Custom(format!("{p}{suffix}")),
    };
    let handle = match existing {
        Some((h, _)) => {
            let _ = world.resource_mut::<Assets<Shader>>().insert(h.id(), copy);
            h
        }
        None => {
            let h = world.resource_mut::<Assets<Shader>>().add(copy);
            if let Some(mut gate) = world.get_resource_mut::<prism_shader::ShaderGate>() {
                gate.alias(original.id(), h.id());
            }
            h
        }
    };
    let mut copies = world.resource_mut::<KernelShaderCopies>();
    let last_used = copies.frame;
    copies.copies.insert(
        (original.id(), layout_key),
        ShaderCopy {
            handle: handle.clone(),
            hash,
            last_used,
        },
    );
    copies.live_layouts.insert(layout_key);
    handle
}

/// Núcleos de pipelines dos kernels dinâmicos (render world), por shader + entry + layout.
/// Recriado no `RenderStartup` (recovery).
#[derive(Resource, Default)]
pub(crate) struct DynamicPipelines {
    cores: HashMap<u64, PipelineCore>,
}

fn prepare_dynamic_step(
    world: &mut World,
    step: &ExtractedStep,
    ctx: &mut PrepCtx<'_>,
) -> (JobStatus, Option<PreparedDispatch>) {
    let Some(layout) = step.layout.clone() else {
        return (JobStatus::Error("ComputeJob sem layout".into()), None);
    };
    let Some(mut dp) = world.remove_resource::<DynamicPipelines>() else {
        return (JobStatus::Pending, None);
    };
    let core = dp
        .cores
        .entry(layout.key)
        .or_insert_with(|| PipelineCore::new(layout.label, &layout.bindings));
    let r = prepare_with_core(world, core, step, ctx);
    world.insert_resource(dp);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wgsl_aliases() {
        assert_eq!(normalize_wgsl("vec4f"), "vec4<f32>");
        assert_eq!(normalize_wgsl("vec4< f32 >"), "vec4<f32>");
        assert_eq!(JobValue::from(Vec3::ONE).bytes.len(), 12);
        assert_eq!(JobValue::from(true).scalar, Some(1.0));
    }
}
