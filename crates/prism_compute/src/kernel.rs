//! O trait [`Kernel`] (implementado por `#[derive(Kernel)]`), a descrição dos bindings
//! ([`KernelBinding`]), o gerador do módulo `prism_generated::<nome>` (decisão D4) e a validação
//! Rust↔shader.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::num::NonZeroU64;

use crate::double::{PingPongSide, SwapState};
use bevy::app::App;
use bevy::asset::AssetId;
use bevy::ecs::component::Component;
use bevy::image::Image;
use bevy::shader::ShaderRef;
use prism_bevy_compat::render::binding_types::{
    sampler, storage_buffer_read_only_sized, storage_buffer_sized, texture_2d, texture_3d,
    texture_depth_2d, texture_storage_2d, texture_storage_3d, uniform_buffer, uniform_buffer_sized,
};
use prism_bevy_compat::render::render_resource::{SamplerBindingType, TextureSampleType};
use prism_bevy_compat::render::{
    BindGroupLayoutDescriptor, BindGroupLayoutEntry, ShaderBuffer, ShaderStages,
    StorageTextureAccess, TextureFormat, ViewUniform,
};
use prism_gpu::layout::StructDef;
use prism_gpu::{GpuTexture, GpuType};
use prism_graph::GpuResource;
use prism_shader::{
    BINDING_MISMATCH, BindingInfo, EntryPointInfo, ExpectedBinding, ExpectedKind, OverrideInfo,
    ShaderDefVal, ShaderDiagnostic, ShaderReflection, Stage, StorageAccess, did_you_mean,
    validate_binding,
};

/// Grupo de bind dos recursos do kernel (`#[storage]`, `#[uniform]`, texturas): `@group(0)`.
pub const KERNEL_BIND_GROUP: u32 = 0;

pub use prism_graph::Access;

/// Grupo de bind dos bindings por view (`#[view]`): `@group(1)`.
pub const VIEW_BIND_GROUP: u32 = 1;

/// Marcador para os campos `#[view]` de um kernel (não guarda dados): o recurso vem da câmera
/// em que o job roda.
///
/// | Anotação | WESL gerado (`@group(1)`) |
/// |---|---|
/// | `#[view]` ou `#[view(uniform)]` | `var<uniform> nome: View;` (`bevy_render::view::View`) |
/// | `#[view(depth)]` | `var nome: texture_depth_2d;` (depth do prepass; `DepthPrepass` + `Msaa::Off`) |
/// | `#[view(normal)]` | `var nome: texture_2d<f32>;` (normais do prepass; `NormalPrepass` + `Msaa::Off`) |
/// | `#[view(info)]` | `var<uniform> nome: PrismViewInfo;` (slot da view no frame, tipo, câmera dona; ver [`PrismViewSlots`](crate::PrismViewSlots)) |
///
/// Um kernel com `#[view]` tem escopo por câmera: sem `GpuStage`, vai para `BeforePrepass`
/// (ou `AfterPrepass` se usa depth/normal). Numa câmera sem a textura pedida o job não roda.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ViewBinding;

/// Recurso por view de um binding `#[view(..)]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewResource {
    /// A view uniform da câmera (offset dinâmico no buffer `ViewUniforms`).
    Uniform,
    /// Depth do prepass (`texture_depth_2d`).
    Depth,
    /// Normais do prepass (`texture_2d<f32>`).
    Normal,
    /// `PrismViewInfo` (v0.3.2): o slot da view no frame, o tipo (câmera ou sombra), o slot e a
    /// posição da câmera dona. Para escrever resultados por view (um buffer de culling por
    /// câmera e por cascata de sombra).
    Info,
}

/// Tipo de recurso de um binding de kernel.
#[derive(Clone, Debug, PartialEq)]
pub enum KernelBindingKind {
    /// `GpuBuffer<T>` → `var<storage, ..> nome: array<T>` (ou `array<atomic<T>>`).
    Storage {
        /// Acesso.
        access: Access,
        /// `array<atomic<T>>` (só para `u32`/`i32`).
        atomic: bool,
    },
    /// `T: GpuType` → `var<uniform> nome: T`.
    Uniform,
    /// `Handle<Image>`/`GpuTexture` → `texture_storage_{2d,3d}<formato, acesso>`.
    StorageTexture {
        /// Acesso.
        access: Access,
        /// Formato dos texels.
        format: TextureFormat,
        /// `true` para 3D.
        d3: bool,
    },
    /// `Handle<Image>`/`GpuTexture` → `texture_{2d,3d}<f32>` (amostrável, filtrável).
    Texture {
        /// `true` para 3D.
        d3: bool,
    },
    /// Sampler da imagem do campo `#[texture(sampler)]` (filtrável).
    Sampler,
    /// Recurso da câmera (`#[view(..)]`), em `@group(1)`.
    View(ViewResource),
}

/// Um binding declarado em Rust (gerado por `#[derive(Kernel)]`).
#[derive(Clone, Debug)]
pub struct KernelBinding {
    /// Nome da `var` no módulo gerado (= nome do campo).
    pub name: &'static str,
    /// `@group(N)`: [`KERNEL_BIND_GROUP`] ou, para `#[view]`, [`VIEW_BIND_GROUP`].
    pub group: u32,
    /// `@binding(N)` atribuído pelo Prism (ordem dos campos, por grupo).
    pub binding: u32,
    /// Tipo de recurso.
    pub kind: KernelBindingKind,
    /// Tipo WGSL do elemento (storage) ou do uniform (`Boid`, `vec4<f32>`); vazio para texturas.
    pub wgsl_type: String,
    /// Bytes por elemento (storage).
    pub elem_size: Option<u64>,
    /// Tamanho do uniform.
    pub size: Option<u64>,
    /// Tipo Rust do campo, para as mensagens.
    pub rust_type: &'static str,
    /// Posição do campo no código Rust (`arquivo:linha`).
    pub rust_location: &'static str,
    /// Structs de que o tipo depende (importados do módulo do `GpuType` ou declarados inline).
    pub structs: Vec<StructDef>,
    /// Declarado fora do módulo gerado (os `MaterialGlobals` de `#[kernel(globals(..))]`, em
    /// `bevy_prism::globals::<nome>`): entra no layout, mas não em `prism_generated::<kernel>`.
    pub external: bool,
}

impl KernelBinding {
    /// `#[storage(..)] campo: GpuBuffer<T>`.
    pub fn storage<T: GpuType>(
        name: &'static str,
        binding: u32,
        access: Access,
        atomic: bool,
        rust_type: &'static str,
        rust_location: &'static str,
    ) -> Self {
        let mut structs = Vec::new();
        T::collect_structs(&mut structs);
        Self {
            name,
            group: KERNEL_BIND_GROUP,
            binding,
            kind: KernelBindingKind::Storage { access, atomic },
            wgsl_type: T::wgsl_type().into_owned(),
            elem_size: Some(T::SIZE),
            size: None,
            rust_type,
            rust_location,
            structs,
            external: false,
        }
    }

    /// `#[uniform] campo: T`.
    pub fn uniform<T: GpuType>(
        name: &'static str,
        binding: u32,
        rust_type: &'static str,
        rust_location: &'static str,
    ) -> Self {
        let mut structs = Vec::new();
        T::collect_structs(&mut structs);
        Self {
            name,
            group: KERNEL_BIND_GROUP,
            binding,
            kind: KernelBindingKind::Uniform,
            wgsl_type: T::wgsl_type().into_owned(),
            elem_size: None,
            size: Some(T::SIZE),
            rust_type,
            rust_location,
            structs,
            external: false,
        }
    }

    /// `#[storage_texture(acesso, format = "..", dim = "2d|3d")]`.
    ///
    /// # Panics
    ///
    /// Se `format` não for um formato de storage texture do WGSL (o derive já valida).
    pub fn storage_texture(
        name: &'static str,
        binding: u32,
        access: Access,
        format: &str,
        d3: bool,
        rust_type: &'static str,
        rust_location: &'static str,
    ) -> Self {
        let format = parse_storage_format(format)
            .unwrap_or_else(|| panic!("formato de storage texture desconhecido: `{format}`"));
        Self::opaque(
            name,
            binding,
            KernelBindingKind::StorageTexture { access, format, d3 },
            rust_type,
            rust_location,
        )
    }

    /// `#[texture(dim = "2d|3d")]`.
    pub fn texture(
        name: &'static str,
        binding: u32,
        d3: bool,
        rust_type: &'static str,
        rust_location: &'static str,
    ) -> Self {
        Self::opaque(
            name,
            binding,
            KernelBindingKind::Texture { d3 },
            rust_type,
            rust_location,
        )
    }

    /// Sampler de um `#[texture(sampler)]`.
    pub fn sampler(
        name: &'static str,
        binding: u32,
        rust_type: &'static str,
        rust_location: &'static str,
    ) -> Self {
        Self::opaque(
            name,
            binding,
            KernelBindingKind::Sampler,
            rust_type,
            rust_location,
        )
    }

    /// `#[view(uniform|depth|normal)]` (em `@group(1)`).
    pub fn view(
        name: &'static str,
        binding: u32,
        resource: ViewResource,
        rust_type: &'static str,
        rust_location: &'static str,
    ) -> Self {
        let mut b = Self::opaque(
            name,
            binding,
            KernelBindingKind::View(resource),
            rust_type,
            rust_location,
        );
        b.group = VIEW_BIND_GROUP;
        match resource {
            ViewResource::Uniform => b.wgsl_type = "View".into(),
            ViewResource::Info => {
                b.wgsl_type = "PrismViewInfo".into();
                b.size = Some(crate::views::VIEW_INFO_SIZE);
            }
            _ => {}
        }
        b
    }

    /// Um `MaterialGlobals` de `#[kernel(globals(G))]` no `@group(0) @binding(binding)`: o
    /// shader o importa de `bevy_prism::globals::<nome>` (com os defs
    /// [`globals_shader_defs`](prism_gpu::globals::globals_shader_defs)) e o recurso é o buffer
    /// partilhado [`globals_handle`](prism_gpu::globals::globals_handle).
    pub fn global<G: prism_gpu::MaterialGlobals>(
        binding: u32,
        rust_type: &'static str,
        rust_location: &'static str,
    ) -> Self {
        let mut b = Self::storage::<G::Gpu>(
            G::NAME,
            binding,
            Access::Read,
            false,
            rust_type,
            rust_location,
        );
        b.structs.clear();
        b.elem_size = None;
        b.size = Some(<G::Gpu as prism_gpu::GpuLayout>::SIZE);
        b.external = true;
        b
    }

    /// `true` para `#[view(..)]`.
    pub fn is_view(&self) -> bool {
        matches!(self.kind, KernelBindingKind::View(_))
    }

    fn opaque(
        name: &'static str,
        binding: u32,
        kind: KernelBindingKind,
        rust_type: &'static str,
        rust_location: &'static str,
    ) -> Self {
        Self {
            name,
            group: KERNEL_BIND_GROUP,
            binding,
            kind,
            wgsl_type: String::new(),
            elem_size: None,
            size: None,
            rust_type,
            rust_location,
            structs: Vec::new(),
            external: false,
        }
    }

    /// Declaração WESL da `var` (sem imports).
    pub fn wgsl_declaration(&self) -> String {
        let head = format!("@group({}) @binding({})", self.group, self.binding);
        let n = self.name;
        match &self.kind {
            KernelBindingKind::Storage { access, atomic } => {
                let acc = match access {
                    Access::Read => "read",
                    Access::Write | Access::ReadWrite => "read_write",
                };
                let elem = if *atomic {
                    format!("atomic<{}>", self.wgsl_type)
                } else {
                    self.wgsl_type.clone()
                };
                format!("{head} var<storage, {acc}> {n}: array<{elem}>;")
            }
            KernelBindingKind::Uniform => format!("{head} var<uniform> {n}: {};", self.wgsl_type),
            KernelBindingKind::StorageTexture { access, format, d3 } => {
                let acc = match access {
                    Access::Read => "read",
                    Access::Write => "write",
                    Access::ReadWrite => "read_write",
                };
                let dim = if *d3 { "3d" } else { "2d" };
                let fmt = storage_format_name(*format).unwrap_or("rgba32float");
                format!("{head} var {n}: texture_storage_{dim}<{fmt}, {acc}>;")
            }
            KernelBindingKind::Texture { d3 } => {
                let dim = if *d3 { "3d" } else { "2d" };
                format!("{head} var {n}: texture_{dim}<f32>;")
            }
            KernelBindingKind::Sampler => format!("{head} var {n}: sampler;"),
            KernelBindingKind::View(ViewResource::Uniform) => {
                format!("{head} var<uniform> {n}: View;")
            }
            KernelBindingKind::View(ViewResource::Depth) => {
                format!("{head} var {n}: texture_depth_2d;")
            }
            KernelBindingKind::View(ViewResource::Normal) => {
                format!("{head} var {n}: texture_2d<f32>;")
            }
            KernelBindingKind::View(ViewResource::Info) => {
                format!("{head} var<uniform> {n}: PrismViewInfo;")
            }
        }
    }

    /// Entrada do layout do bind group (visibilidade `COMPUTE`).
    pub fn layout_entry(&self) -> BindGroupLayoutEntry {
        let builder = match &self.kind {
            KernelBindingKind::Storage {
                access: Access::Read,
                ..
            } => storage_buffer_read_only_sized(false, None),
            KernelBindingKind::Storage { .. } => storage_buffer_sized(false, None),
            KernelBindingKind::Uniform => {
                uniform_buffer_sized(false, self.size.and_then(NonZeroU64::new))
            }
            KernelBindingKind::StorageTexture { access, format, d3 } => {
                let acc = match access {
                    Access::Read => StorageTextureAccess::ReadOnly,
                    Access::Write => StorageTextureAccess::WriteOnly,
                    Access::ReadWrite => StorageTextureAccess::ReadWrite,
                };
                if *d3 {
                    texture_storage_3d(*format, acc)
                } else {
                    texture_storage_2d(*format, acc)
                }
            }
            KernelBindingKind::Texture { d3 } => {
                let st = TextureSampleType::Float { filterable: true };
                if *d3 { texture_3d(st) } else { texture_2d(st) }
            }
            KernelBindingKind::Sampler => sampler(SamplerBindingType::Filtering),
            KernelBindingKind::View(ViewResource::Uniform) => uniform_buffer::<ViewUniform>(true),
            KernelBindingKind::View(ViewResource::Depth) => texture_depth_2d(),
            KernelBindingKind::View(ViewResource::Normal) => {
                texture_2d(TextureSampleType::Float { filterable: true })
            }
            KernelBindingKind::View(ViewResource::Info) => {
                uniform_buffer_sized(false, NonZeroU64::new(crate::views::VIEW_INFO_SIZE))
            }
        };
        builder.build(self.binding, ShaderStages::COMPUTE)
    }

    /// O que o Rust fornece, para [`validate_binding`].
    pub fn expected(&self) -> ExpectedBinding {
        let e = match &self.kind {
            KernelBindingKind::Storage { access, .. } => ExpectedBinding::storage(
                self.name,
                *access == Access::Read,
                self.elem_size.unwrap_or(0),
            ),
            KernelBindingKind::Uniform => {
                ExpectedBinding::uniform(self.name, self.size.unwrap_or(0))
            }
            KernelBindingKind::StorageTexture { access, format, .. } => ExpectedBinding::new(
                self.name,
                ExpectedKind::StorageTexture {
                    format: Some(*format),
                    access: Some(match access {
                        Access::Read => StorageAccess::ReadOnly,
                        Access::Write => StorageAccess::WriteOnly,
                        Access::ReadWrite => StorageAccess::ReadWrite,
                    }),
                },
            ),
            KernelBindingKind::Texture { .. } => {
                ExpectedBinding::new(self.name, ExpectedKind::Texture)
            }
            KernelBindingKind::Sampler => ExpectedBinding::new(self.name, ExpectedKind::Sampler),
            KernelBindingKind::View(ViewResource::Uniform | ViewResource::Info) => {
                ExpectedBinding::new(self.name, ExpectedKind::Uniform)
            }
            KernelBindingKind::View(_) => ExpectedBinding::new(self.name, ExpectedKind::Texture),
        };
        e.with_rust_type(self.rust_type)
            .with_rust_location(self.rust_location)
    }
}

/// Recurso de uma instância do kernel para um binding do `@group(0)` (na ordem de
/// [`Kernel::bindings`], sem os `#[view]`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum KernelResource {
    /// Storage buffer.
    Buffer(AssetId<ShaderBuffer>),
    /// Bytes de um uniform (cópia do `GpuType`).
    Uniform(Vec<u8>),
    /// Textura (amostrada ou storage).
    Image(AssetId<Image>),
    /// Sampler da imagem.
    Sampler(AssetId<Image>),
    /// Um lado de um [`DoubleBuffer`](crate::DoubleBuffer) (`#[storage(ping_pong)]`): o buffer
    /// é escolhido pela paridade no momento em que o dispatch é gravado.
    DoubleBuffer {
        /// Os dois buffers (lado 0, lado 1).
        ids: [AssetId<ShaderBuffer>; 2],
        /// Paridade partilhada.
        swap: SwapState,
        /// Lado ligado a este binding.
        side: PingPongSide,
    },
    /// Um lado de uma [`DoubleTexture`](crate::DoubleTexture).
    DoubleImage {
        /// As duas texturas.
        ids: [AssetId<Image>; 2],
        /// Paridade partilhada.
        swap: SwapState,
        /// Lado ligado a este binding.
        side: PingPongSide,
    },
}

impl KernelResource {
    /// Bytes de um uniform `GpuType`.
    pub fn uniform<T: GpuType>(value: &T) -> Self {
        Self::Uniform(bytemuck::bytes_of(value).to_vec())
    }

    /// Paridade de um recurso duplo.
    pub fn swap_state(&self) -> Option<&SwapState> {
        match self {
            Self::DoubleBuffer { swap, .. } | Self::DoubleImage { swap, .. } => Some(swap),
            _ => None,
        }
    }
}

/// Paridades distintas usadas por `resources`, na ordem da primeira aparição.
pub(crate) fn swap_states(resources: &[KernelResource]) -> Vec<SwapState> {
    let mut out: Vec<SwapState> = Vec::new();
    for s in resources.iter().filter_map(KernelResource::swap_state) {
        if !out.contains(s) {
            out.push(s.clone());
        }
    }
    out
}

/// Nome `&'static` para um binding descoberto em tempo de execução (`ComputeJob`). Os nomes são
/// internados (um por nome distinto no processo), o que mantém [`KernelBinding::name`] estático.
pub(crate) fn intern(name: &str) -> &'static str {
    use std::collections::HashSet;
    use std::sync::{Mutex, PoisonError};
    static NAMES: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut guard = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    let set = guard.get_or_insert_with(HashSet::new);
    if let Some(n) = set.get(name) {
        return n;
    }
    let leaked: &'static str = Box::leak(name.to_string().into_boxed_str());
    set.insert(leaked);
    leaked
}

/// Tipos aceitos em `#[storage_texture]`/`#[texture]`.
pub trait KernelImage {
    /// Id da imagem.
    fn image_id(&self) -> AssetId<Image>;
}

impl KernelImage for bevy::asset::Handle<Image> {
    fn image_id(&self) -> AssetId<Image> {
        self.id()
    }
}

impl KernelImage for GpuTexture {
    fn image_id(&self) -> AssetId<Image> {
        self.0.id()
    }
}

/// Definição tipada de um kernel de compute (decisão D2: definição; a execução é o componente
/// [`Dispatch`](crate::Dispatch) + [`RunEvery`](crate::RunEvery)/[`RunOnce`](crate::RunOnce)).
///
/// Implementado por `#[derive(Kernel)]`, que também implementa `Component` (não derive
/// `Component` junto):
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_compute::prelude::*;
/// use prism_gpu::prelude::*;
///
/// #[gpu_type(module = "game::boids", auto_pad)]
/// #[derive(Clone, Copy)]
/// pub struct Boid { pub position: Vec2, pub velocity: Vec2 }
///
/// #[gpu_type(auto_pad, uniform)]
/// #[derive(Clone, Copy)]
/// pub struct BoidParams { pub dt: f32, pub count: u32 }
///
/// #[derive(Kernel, Clone)]
/// #[kernel(shader = "shaders/boids.wesl", entry = "simulate", constants(WG = 64))]
/// struct SimulateBoids {
///     #[storage(read_write)] boids: GpuBuffer<Boid>,
///     #[storage(read_write, atomic)] count: GpuBuffer<u32>,
///     #[uniform] params: BoidParams,
///     #[storage_texture(write, format = "rgba32float")] canvas: GpuTexture,
///     #[texture(sampler)] flow: Handle<Image>,
///     #[variant] use_obstacles: bool,      // shader def USE_OBSTACLES → @if(USE_OBSTACLES)
///     not_a_binding: f32,                 // campos sem anotação são ignorados
/// }
///
/// App::new()
///     .add_plugins((DefaultPlugins, PrismComputePlugin))
///     .add_kernel::<SimulateBoids>() // registra o módulo `prism_generated::simulate_boids`
///     .run();
/// ```
///
/// O shader importa os bindings do módulo gerado (sem números):
///
/// ```wesl
/// import prism_generated::simulate_boids::{boids, count, params};
/// override WG: u32 = 64;
/// @compute @workgroup_size(WG) fn simulate(@builtin(global_invocation_id) id: vec3<u32>) { .. }
/// ```
///
/// Anotações de campo:
///
/// | Anotação | Tipo do campo | WESL gerado |
/// |---|---|---|
/// | `#[storage(read\|write\|read_write)]` (+ `atomic`) | `GpuBuffer<T>` | `var<storage, read\|read_write> x: array<T>` |
/// | `#[storage(ping_pong)]` | [`DoubleBuffer<T>`](crate::DoubleBuffer) | `x_in: array<T>` (read) + `x_out: array<T>` (read_write), auto-swap |
/// | `#[uniform]` | `T: GpuType` (válido em uniform) | `var<uniform> x: T` |
/// | `#[storage_texture(acesso, format = "..", dim = "2d\|3d")]` | `Handle<Image>`/`GpuTexture` | `texture_storage_2d<fmt, acesso>` |
/// | `#[storage_texture(ping_pong, format = "..")]` | [`DoubleTexture`](crate::DoubleTexture) | `x_in: texture_2d<f32>` + `x_out: texture_storage_2d<fmt, write>` |
/// | `#[texture(sampler, dim = "..")]` | `Handle<Image>`/`GpuTexture` | `texture_2d<f32>` (+ `x_sampler: sampler`) |
/// | `#[variant]` | `bool`, `u32`, `i32`, enum `GpuType` | shader def `CAMPO` (ver [`prism_shader::ShaderDefSource`]) |
pub trait Kernel: Component + Clone + Send + Sync + 'static {
    /// Nome do kernel em snake_case (`simulate_boids`).
    const NAME: &'static str;
    /// Caminho do módulo de bindings gerado (`prism_generated::simulate_boids`).
    const MODULE: &'static str;

    /// O shader do kernel.
    fn shader() -> ShaderRef;
    /// Nome do entry point `@compute`.
    fn entry_point() -> &'static str;
    /// Bindings declarados em Rust, na ordem dos slots.
    fn bindings() -> Vec<KernelBinding>;
    /// Recursos desta instância, na ordem de [`Self::bindings`] (só os do `@group(0)`).
    fn resources(&self) -> Vec<KernelResource>;
    /// Constantes `override` do pipeline (`constants(WG = 64)`).
    fn constants(&self) -> Vec<(String, f64)> {
        Vec::new()
    }
    /// `shader_defs` dos campos `#[variant]`.
    fn shader_defs(&self) -> Vec<ShaderDefVal> {
        Vec::new()
    }
    /// Chave do pipeline especializado (hash dos `shader_defs`).
    fn variant_key(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.shader_defs().hash(&mut h);
        h.finish()
    }
    /// `(módulo, fonte WESL)` do módulo de bindings gerado (decisão D4).
    fn generated_module() -> (&'static str, String) {
        (
            Self::MODULE,
            generate_module_source(Self::NAME, &Self::bindings()),
        )
    }
    /// Publica os módulos dos `GpuType` usados nos bindings (`register_gpu_type`).
    fn register_types(_app: &mut App) {}
}

/// Layout do bind group derivado das anotações Rust (as mesmas que geram o módulo).
pub fn bind_group_layout(
    label: &'static str,
    bindings: &[KernelBinding],
) -> BindGroupLayoutDescriptor {
    let entries: Vec<BindGroupLayoutEntry> = bindings
        .iter()
        .filter(|b| b.group == KERNEL_BIND_GROUP)
        .map(KernelBinding::layout_entry)
        .collect();
    BindGroupLayoutDescriptor::new(label, &entries)
}

/// Layout do `@group(1)` (bindings `#[view]`), se o kernel tiver algum.
pub fn view_bind_group_layout(
    label: &'static str,
    bindings: &[KernelBinding],
) -> Option<BindGroupLayoutDescriptor> {
    let entries: Vec<BindGroupLayoutEntry> = bindings
        .iter()
        .filter(|b| b.group == VIEW_BIND_GROUP)
        .map(KernelBinding::layout_entry)
        .collect();
    (!entries.is_empty()).then(|| BindGroupLayoutDescriptor::new(label, &entries))
}

/// Acessos de GPU de uma instância (para o grafo): storage buffers e storage textures com o
/// acesso declarado, texturas amostradas como leitura. Uniforms (cópias), samplers e bindings
/// `#[view]` não entram.
pub fn kernel_accesses(
    bindings: &[KernelBinding],
    resources: &[KernelResource],
) -> Vec<(GpuResource, Access)> {
    let mut out: Vec<(GpuResource, Access)> = Vec::new();
    let mut push = |r: GpuResource, a: Access| match out.iter_mut().find(|(x, _)| *x == r) {
        Some((_, acc)) => *acc = acc.union(a),
        None => out.push((r, a)),
    };
    for (b, r) in bindings
        .iter()
        .filter(|b| b.group == KERNEL_BIND_GROUP)
        .zip(resources)
    {
        match (&b.kind, r) {
            (KernelBindingKind::Storage { access, .. }, KernelResource::Buffer(id)) => {
                push(GpuResource::Buffer(*id), *access);
            }
            (KernelBindingKind::StorageTexture { access, .. }, KernelResource::Image(id)) => {
                push(GpuResource::Image(*id), *access);
            }
            (KernelBindingKind::Texture { .. }, KernelResource::Image(id)) => {
                push(GpuResource::Image(*id), Access::Read);
            }
            // Ping-pong: a paridade muda a cada execução, então os dois lados contam como
            // leitura e escrita.
            (KernelBindingKind::Storage { .. }, KernelResource::DoubleBuffer { ids, .. }) => {
                for id in ids {
                    push(GpuResource::Buffer(*id), Access::ReadWrite);
                }
            }
            (
                KernelBindingKind::StorageTexture { .. } | KernelBindingKind::Texture { .. },
                KernelResource::DoubleImage { ids, .. },
            ) => {
                for id in ids {
                    push(GpuResource::Image(*id), Access::ReadWrite);
                }
            }
            _ => {}
        }
    }
    out
}

/// Gera a fonte do módulo `prism_generated::<name>`:
///
/// ```text
/// // Gerado pelo Prism a partir de `#[derive(Kernel)]` (kernel `simulate_boids`). Não edite.
/// import game::boids::Boid;
///
/// @group(0) @binding(0) var<storage, read_write> boids: array<Boid>;
/// ```
///
/// Structs de `GpuType`s com `module` são importados; os sem módulo são declarados aqui.
pub fn generate_module_source(name: &str, bindings: &[KernelBinding]) -> String {
    let mut imports: Vec<String> = Vec::new();
    let mut inline: Vec<&StructDef> = Vec::new();
    if bindings
        .iter()
        .any(|b| b.kind == KernelBindingKind::View(ViewResource::Uniform))
    {
        imports.push("import bevy_render::view::View;".into());
    }
    for b in bindings.iter().filter(|b| !b.external) {
        for d in &b.structs {
            match d.module {
                Some(m) => {
                    let line = format!("import {m}::{};", d.name);
                    if !imports.contains(&line) {
                        imports.push(line);
                    }
                }
                None => {
                    if !inline.iter().any(|x| x.name == d.name) {
                        inline.push(d);
                    }
                }
            }
        }
    }
    let mut s = format!(
        "// Gerado pelo Prism a partir de `#[derive(Kernel)]` (kernel `{name}`). Não edite.\n"
    );
    for i in &imports {
        s.push_str(i);
        s.push('\n');
    }
    s.push('\n');
    if bindings
        .iter()
        .any(|b| b.kind == KernelBindingKind::View(ViewResource::Info))
    {
        s.push_str(crate::views::VIEW_INFO_WGSL);
        s.push('\n');
    }
    for d in inline {
        s.push_str(&d.source);
        s.push('\n');
    }
    for b in bindings.iter().filter(|b| !b.external) {
        s.push_str(&b.wgsl_declaration());
        s.push('\n');
    }
    s
}

/// Resultado da validação de uma variante contra a reflection.
#[derive(Clone, Debug)]
pub struct ValidatedVariant {
    /// Entry point refletido.
    pub entry: EntryPointInfo,
    /// Overrides do shader composto.
    pub overrides: Vec<OverrideInfo>,
    /// Avisos (ex.: binding Rust não usado pelo shader).
    pub warnings: Vec<ShaderDiagnostic>,
}

/// Valida os bindings Rust e o entry point contra a reflection do shader composto.
///
/// Erros: entry point inexistente/não `@compute`; binding do shader que o Rust não declara;
/// binding no grupo/slot errado; tipo/acesso/stride/formato incompatível ([`validate_binding`]).
/// Bindings Rust que o shader não usa não são erro (o layout pode ter entradas a mais).
pub fn validate_kernel(
    kernel_name: &str,
    module: &str,
    entry_point: &str,
    bindings: &[KernelBinding],
    refl: &ShaderReflection,
) -> Result<ValidatedVariant, ShaderDiagnostic> {
    let entry = check_entry_point(kernel_name, entry_point, refl)?;

    let mut warnings = Vec::new();
    for r in &refl.bindings {
        let Some(b) = bindings.iter().find(|b| b.name == r.name) else {
            return Err(unknown_binding(kernel_name, module, bindings, r));
        };
        if r.group != b.group || r.binding != b.binding {
            return Err(ShaderDiagnostic::error(format!(
                "o binding `{}` está em @group({}) @binding({}), mas o kernel `{kernel_name}` o \
                 declara em @group({}) @binding({})",
                r.name, r.group, r.binding, b.group, b.binding
            ))
            .with_code(BINDING_MISMATCH)
            .with_location(r.location.clone())
            .with_help(format!(
                "importe o binding do módulo gerado: `import {module}::{};`",
                r.name
            )));
        }
        validate_binding(&b.expected(), r)?;
    }
    for b in bindings {
        if refl.binding(b.name).is_none() {
            warnings.push(
                ShaderDiagnostic::warning(format!(
                    "o binding `{}` do kernel `{kernel_name}` não é usado pelo shader",
                    b.name
                ))
                .with_code(BINDING_MISMATCH),
            );
        }
    }
    Ok(ValidatedVariant {
        entry,
        overrides: refl.overrides.clone(),
        warnings,
    })
}

/// Descrição de um binding de kernel para as mensagens de limite.
fn describe_binding(b: &KernelBinding, default_ty: &str) -> String {
    format!(
        "@group({}) @binding({}) `{}`: {}{}",
        b.group,
        b.binding,
        b.name,
        if b.rust_type.is_empty() {
            default_ty
        } else {
            b.rust_type
        },
        if b.rust_location.is_empty() {
            String::new()
        } else {
            format!(" ({})", b.rust_location)
        }
    )
}

/// R5: os storage buffers do kernel (no estágio compute, todos os grupos, inclusive globals)
/// cabem em `limit` (`max_storage_buffers_per_shader_stage`)? O erro lista os bindings.
pub fn check_storage_buffer_limit(
    kernel_name: &str,
    bindings: &[KernelBinding],
    limit: u32,
) -> Result<(), ShaderDiagnostic> {
    check_stage_limit(
        kernel_name,
        bindings,
        prism_gpu::capabilities::StageResource::StorageBuffers,
        limit,
    )
}

/// Os bindings do kernel que contam contra o limite `kind` no estágio compute.
fn bindings_of_kind(
    bindings: &[KernelBinding],
    kind: prism_gpu::capabilities::StageResource,
) -> Vec<String> {
    use prism_gpu::capabilities::StageResource;
    bindings
        .iter()
        .filter_map(|b| match (kind, &b.kind) {
            (StageResource::StorageBuffers, KernelBindingKind::Storage { .. }) => {
                Some(describe_binding(b, "storage"))
            }
            (StageResource::StorageTextures, KernelBindingKind::StorageTexture { .. }) => {
                Some(describe_binding(b, "storage texture"))
            }
            (
                StageResource::UniformBuffers,
                KernelBindingKind::Uniform
                | KernelBindingKind::View(ViewResource::Uniform | ViewResource::Info),
            ) => Some(describe_binding(b, "uniform")),
            _ => None,
        })
        .collect()
}

/// R5 (prism-aov.38): os recursos `kind` do kernel cabem em `limit` no estágio compute? O erro
/// lista os bindings.
pub fn check_stage_limit(
    kernel_name: &str,
    bindings: &[KernelBinding],
    kind: prism_gpu::capabilities::StageResource,
    limit: u32,
) -> Result<(), ShaderDiagnostic> {
    match prism_gpu::capabilities::stage_limit_message(
        &format!("kernel `{kernel_name}`"),
        "compute",
        kind,
        &bindings_of_kind(bindings, kind),
        limit,
    ) {
        None => Ok(()),
        Some(msg) => Err(ShaderDiagnostic::error(msg).with_code(BINDING_MISMATCH)),
    }
}

/// R5: os três limites por estágio (storage buffers, storage textures e uniform buffers) com os
/// limites atuais do device ([`prism_gpu::capabilities::stage_limit`]).
pub fn check_stage_limits(
    kernel_name: &str,
    bindings: &[KernelBinding],
) -> Result<(), ShaderDiagnostic> {
    for kind in prism_gpu::capabilities::StageResource::ALL {
        if let Some(limit) = prism_gpu::capabilities::stage_limit(kind) {
            check_stage_limit(kernel_name, bindings, kind, limit)?;
        }
    }
    Ok(())
}

/// O entry point `entry_point` existe e é `@compute` (erro com "você quis dizer").
pub(crate) fn check_entry_point(
    kernel_name: &str,
    entry_point: &str,
    refl: &ShaderReflection,
) -> Result<EntryPointInfo, ShaderDiagnostic> {
    match refl.entry_point(entry_point) {
        Some(e) if e.stage == Stage::Compute => Ok(e.clone()),
        Some(_) => Err(ShaderDiagnostic::error(format!(
            "o entry point `{entry_point}` do kernel `{kernel_name}` não é `@compute`"
        ))
        .with_code(BINDING_MISMATCH)),
        None => {
            let names: Vec<&str> = refl
                .entry_points
                .iter()
                .filter(|e| e.stage == Stage::Compute)
                .map(|e| e.name.as_str())
                .collect();
            let mut d = ShaderDiagnostic::error(format!(
                "o shader do kernel `{kernel_name}` não tem o entry point `@compute fn {entry_point}`"
            ))
            .with_code(BINDING_MISMATCH);
            if let Some(s) = did_you_mean(entry_point, names.iter().copied()) {
                d = d.with_help(format!("você quis dizer `{s}`?"));
            } else if !names.is_empty() {
                d = d.with_note(format!("entry points @compute: {}", names.join(", ")));
            }
            Err(d)
        }
    }
}

fn unknown_binding(
    kernel_name: &str,
    module: &str,
    bindings: &[KernelBinding],
    r: &BindingInfo,
) -> ShaderDiagnostic {
    let mut d = ShaderDiagnostic::error(format!(
        "o shader usa o binding `{}` (@group({}) @binding({})), que o kernel `{kernel_name}` não declara",
        r.name, r.group, r.binding
    ))
    .with_code(BINDING_MISMATCH)
    .with_location(r.location.clone());
    if let Some(s) = did_you_mean(&r.name, bindings.iter().map(|b| b.name)) {
        d = d.with_help(format!("você quis dizer `{s}`? (bindings em `{module}`)"));
    } else {
        d = d.with_help(format!(
            "declare o campo no struct do kernel ou use só bindings de `{module}`"
        ));
    }
    d
}

/// Formato de storage texture pelo nome WGSL (`"rgba32float"`).
pub fn parse_storage_format(name: &str) -> Option<TextureFormat> {
    STORAGE_FORMATS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, f)| *f)
}

/// Nome WGSL de um formato de storage texture.
pub fn storage_format_name(format: TextureFormat) -> Option<&'static str> {
    STORAGE_FORMATS
        .iter()
        .find(|(_, f)| *f == format)
        .map(|(n, _)| *n)
}

const STORAGE_FORMATS: &[(&str, TextureFormat)] = &[
    ("rgba8unorm", TextureFormat::Rgba8Unorm),
    ("rgba8snorm", TextureFormat::Rgba8Snorm),
    ("rgba8uint", TextureFormat::Rgba8Uint),
    ("rgba8sint", TextureFormat::Rgba8Sint),
    ("rgba16uint", TextureFormat::Rgba16Uint),
    ("rgba16sint", TextureFormat::Rgba16Sint),
    ("rgba16float", TextureFormat::Rgba16Float),
    ("r32uint", TextureFormat::R32Uint),
    ("r32sint", TextureFormat::R32Sint),
    ("r32float", TextureFormat::R32Float),
    ("rg32uint", TextureFormat::Rg32Uint),
    ("rg32sint", TextureFormat::Rg32Sint),
    ("rg32float", TextureFormat::Rg32Float),
    ("rgba32uint", TextureFormat::Rgba32Uint),
    ("rgba32sint", TextureFormat::Rgba32Sint),
    ("rgba32float", TextureFormat::Rgba32Float),
    ("bgra8unorm", TextureFormat::Bgra8Unorm),
    ("r8unorm", TextureFormat::R8Unorm),
    ("r8snorm", TextureFormat::R8Snorm),
    ("r8uint", TextureFormat::R8Uint),
    ("r8sint", TextureFormat::R8Sint),
    ("rg8unorm", TextureFormat::Rg8Unorm),
    ("rg8snorm", TextureFormat::Rg8Snorm),
    ("rg8uint", TextureFormat::Rg8Uint),
    ("rg8sint", TextureFormat::Rg8Sint),
    ("r16uint", TextureFormat::R16Uint),
    ("r16sint", TextureFormat::R16Sint),
    ("r16float", TextureFormat::R16Float),
    ("rg16uint", TextureFormat::Rg16Uint),
    ("rg16sint", TextureFormat::Rg16Sint),
    ("rg16float", TextureFormat::Rg16Float),
    ("rgb10a2unorm", TextureFormat::Rgb10a2Unorm),
    ("rgb10a2uint", TextureFormat::Rgb10a2Uint),
    ("rg11b10ufloat", TextureFormat::Rg11b10Ufloat),
];
