//! Capacidades da GPU (bead E2_CAP, `docs/proposal.md` §6.4) e política para plataformas sem
//! compute ([`ComputeFallback`]).
//!
//! [`GpuCapabilities`] é um recurso do **main world**, calculado a partir do `RenderDevice`
//! (features e limites), do `RenderAdapter` (capacidades downlevel e formatos) e do
//! `RenderAdapterInfo`. É recalculado quando o device muda (recover). Sem render (nenhum
//! adapter), vale [`GpuCapabilities::none`].
//!
//! ```no_run
//! # use bevy::prelude::*;
//! # use prism_gpu::capabilities::GpuCapabilities;
//! fn pick_path(caps: Res<GpuCapabilities>) {
//!     if caps.subgroups {
//!         info!("redução com subgroups ({}..{})", caps.subgroup_min_size, caps.subgroup_max_size);
//!     }
//! }
//! ```

use bevy::app::AppExit;
use bevy::prelude::*;
use prism_bevy_compat::error::{
    DownlevelFlags, RenderAdapter, RenderAdapterInfo, RenderDevice, TextureFormatFeatureFlags,
    WgpuFeatures, WgpuLimits, downlevel_capabilities, texture_format_features,
};
use prism_bevy_compat::render::{TextureFormat, TextureUsages};

/// Formatos consultados para [`GpuCapabilities::storage_formats`].
pub const STORAGE_FORMAT_CANDIDATES: &[TextureFormat] = &[
    TextureFormat::R32Float,
    TextureFormat::R32Uint,
    TextureFormat::R32Sint,
    TextureFormat::Rg32Float,
    TextureFormat::Rgba8Unorm,
    TextureFormat::Rgba8Snorm,
    TextureFormat::Rgba8Uint,
    TextureFormat::Bgra8Unorm,
    TextureFormat::Rgba16Float,
    TextureFormat::Rgba16Uint,
    TextureFormat::Rgba32Float,
    TextureFormat::Rgba32Uint,
    TextureFormat::R16Float,
    TextureFormat::Rg16Float,
    TextureFormat::Rgb10a2Unorm,
    TextureFormat::Rg11b10Ufloat,
];

/// Suporte a um formato como storage texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorageFormatSupport {
    /// O formato.
    pub format: TextureFormat,
    /// `texture_storage_*<.., read_write>` (além de `write`).
    pub read_write: bool,
    /// `texture_storage_*<.., read>`.
    pub read_only: bool,
}

/// O que a GPU atual suporta (main world). Ver o [módulo](self).
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct GpuCapabilities {
    /// Existe um device de render.
    pub has_device: bool,
    /// Nome do adapter (ex. "Apple M4 Pro").
    pub adapter_name: String,
    /// Backend (`Metal`, `Vulkan`, `Dx12`, `Gl`, `BrowserWebGpu`), como texto.
    pub backend: String,
    /// Compute shaders disponíveis (falso em WebGL2/GLES sem compute).
    pub compute: bool,
    /// `Features::SUBGROUP` (operações `subgroup*` em compute).
    pub subgroups: bool,
    /// Menor tamanho de subgroup possível (0 se `!subgroups`).
    pub subgroup_min_size: u32,
    /// Maior tamanho de subgroup possível (0 se `!subgroups`).
    pub subgroup_max_size: u32,
    /// Mesh shaders (`EXPERIMENTAL_MESH_SHADER`; nunca na web).
    pub mesh_shaders: bool,
    /// Timestamp queries entre passes (`TIMESTAMP_QUERY`).
    pub timestamps: bool,
    /// Timestamp queries dentro de passes (`TIMESTAMP_QUERY_INSIDE_PASSES`).
    pub timestamps_inside_passes: bool,
    /// `binding_array<texture_*>` (`TEXTURE_BINDING_ARRAY`).
    pub texture_binding_arrays: bool,
    /// `binding_array<buffer>` (`BUFFER_BINDING_ARRAY`).
    pub buffer_binding_arrays: bool,
    /// Binding arrays de storage (`STORAGE_RESOURCE_BINDING_ARRAY`).
    pub storage_binding_arrays: bool,
    /// Máximo de elementos em binding arrays por estágio (limite relevante para o bindless no
    /// Metal).
    pub max_binding_array_elements: u32,
    /// Máximo de workgroups por dimensão num dispatch.
    pub max_workgroups_per_dimension: u32,
    /// Máximo de invocações por workgroup (`x * y * z`).
    pub max_invocations_per_workgroup: u32,
    /// `@workgroup_size` máximo por eixo.
    pub max_workgroup_size: UVec3,
    /// Memória `var<workgroup>` máxima, em bytes.
    pub max_workgroup_storage_bytes: u32,
    /// Tamanho máximo de um binding de storage buffer, em bytes.
    pub max_storage_buffer_binding_size: u64,
    /// Storage buffers por estágio.
    pub max_storage_buffers_per_stage: u32,
    /// Storage textures por estágio (prism-aov.38).
    pub max_storage_textures_per_stage: u32,
    /// Uniform buffers por estágio (prism-aov.38).
    pub max_uniform_buffers_per_stage: u32,
    /// Formatos usáveis como storage texture (dos [`STORAGE_FORMAT_CANDIDATES`]).
    pub storage_formats: Vec<StorageFormatSupport>,
}

impl GpuCapabilities {
    /// Sem device (nenhum adapter, ou o render não foi adicionado).
    pub fn none() -> Self {
        Self {
            has_device: false,
            adapter_name: String::new(),
            backend: String::new(),
            compute: false,
            subgroups: false,
            subgroup_min_size: 0,
            subgroup_max_size: 0,
            mesh_shaders: false,
            timestamps: false,
            timestamps_inside_passes: false,
            texture_binding_arrays: false,
            buffer_binding_arrays: false,
            storage_binding_arrays: false,
            max_binding_array_elements: 0,
            max_workgroups_per_dimension: 0,
            max_invocations_per_workgroup: 0,
            max_workgroup_size: UVec3::ZERO,
            max_workgroup_storage_bytes: 0,
            max_storage_buffer_binding_size: 0,
            max_storage_buffers_per_stage: 0,
            max_storage_textures_per_stage: 0,
            max_uniform_buffers_per_stage: 0,
            storage_formats: Vec::new(),
        }
    }

    /// Monta as capacidades a partir das partes do wgpu (testável sem GPU).
    pub fn from_parts(
        adapter_name: impl Into<String>,
        backend: impl Into<String>,
        features: WgpuFeatures,
        limits: &WgpuLimits,
        downlevel: DownlevelFlags,
        subgroup_sizes: (u32, u32),
        storage_formats: Vec<StorageFormatSupport>,
    ) -> Self {
        let compute = downlevel.contains(DownlevelFlags::COMPUTE_SHADERS)
            && limits.max_compute_workgroups_per_dimension > 0
            && limits.max_compute_invocations_per_workgroup > 0;
        let subgroups = features.contains(WgpuFeatures::SUBGROUP);
        Self {
            has_device: true,
            adapter_name: adapter_name.into(),
            backend: backend.into(),
            compute,
            subgroups,
            subgroup_min_size: if subgroups { subgroup_sizes.0 } else { 0 },
            subgroup_max_size: if subgroups { subgroup_sizes.1 } else { 0 },
            mesh_shaders: features.contains(WgpuFeatures::EXPERIMENTAL_MESH_SHADER),
            timestamps: features.contains(WgpuFeatures::TIMESTAMP_QUERY),
            timestamps_inside_passes: features
                .contains(WgpuFeatures::TIMESTAMP_QUERY_INSIDE_PASSES),
            texture_binding_arrays: features.contains(WgpuFeatures::TEXTURE_BINDING_ARRAY),
            buffer_binding_arrays: features.contains(WgpuFeatures::BUFFER_BINDING_ARRAY),
            storage_binding_arrays: features.contains(WgpuFeatures::STORAGE_RESOURCE_BINDING_ARRAY),
            max_binding_array_elements: limits.max_binding_array_elements_per_shader_stage,
            max_workgroups_per_dimension: limits.max_compute_workgroups_per_dimension,
            max_invocations_per_workgroup: limits.max_compute_invocations_per_workgroup,
            max_workgroup_size: UVec3::new(
                limits.max_compute_workgroup_size_x,
                limits.max_compute_workgroup_size_y,
                limits.max_compute_workgroup_size_z,
            ),
            max_workgroup_storage_bytes: limits.max_compute_workgroup_storage_size,
            max_storage_buffer_binding_size: limits.max_storage_buffer_binding_size,
            max_storage_buffers_per_stage: limits.max_storage_buffers_per_shader_stage,
            max_storage_textures_per_stage: limits.max_storage_textures_per_shader_stage,
            max_uniform_buffers_per_stage: limits.max_uniform_buffers_per_shader_stage,
            storage_formats: if compute { storage_formats } else { Vec::new() },
        }
    }

    /// Lê do device/adapter em uso.
    pub fn from_device(
        device: &RenderDevice,
        adapter: Option<&RenderAdapter>,
        info: Option<&RenderAdapterInfo>,
    ) -> Self {
        let downlevel = adapter.map_or(DownlevelFlags::all(), |a| downlevel_capabilities(a).flags);
        let storage_formats = adapter
            .map(|a| {
                STORAGE_FORMAT_CANDIDATES
                    .iter()
                    .filter_map(|&format| {
                        let f = texture_format_features(a, format);
                        f.allowed_usages
                            .contains(TextureUsages::STORAGE_BINDING)
                            .then(|| StorageFormatSupport {
                                format,
                                read_write: f
                                    .flags
                                    .contains(TextureFormatFeatureFlags::STORAGE_READ_WRITE),
                                read_only: f
                                    .flags
                                    .contains(TextureFormatFeatureFlags::STORAGE_READ_ONLY),
                            })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self::from_parts(
            info.map_or_else(String::new, |i| i.name.clone()),
            info.map_or_else(String::new, |i| format!("{:?}", i.backend)),
            device.features(),
            &device.limits(),
            downlevel,
            info.map_or((0, 0), |i| (i.subgroup_min_size, i.subgroup_max_size)),
            storage_formats,
        )
    }

    /// Suporte ao `format` como storage texture, se suportado.
    pub fn storage_format(&self, format: TextureFormat) -> Option<StorageFormatSupport> {
        self.storage_formats
            .iter()
            .copied()
            .find(|s| s.format == format)
    }
}

impl Default for GpuCapabilities {
    fn default() -> Self {
        Self::none()
    }
}

/// O que fazer quando a plataforma não tem compute shaders (WebGL2, GPUs antigas, sem GPU).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ComputeFallback {
    /// Loga um erro e sai do app (`AppExit::error()`).
    Error,
    /// Loga um aviso uma vez e continua; os kernels ficam sem rodar (padrão).
    #[default]
    Warn,
    /// Desliga o compute: insere [`ComputeDisabled`] (o `prism_compute` pausa todos os jobs) e
    /// loga um aviso. Use quando o jogo tem um caminho alternativo na CPU.
    Disable,
}

/// Decisão da política para as capacidades dadas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FallbackAction {
    /// Compute disponível: nada a fazer.
    None,
    /// Sair do app com erro.
    Exit(String),
    /// Só avisar.
    Warn(String),
    /// Desligar o compute (inserir [`ComputeDisabled`]).
    Disable(String),
}

impl ComputeFallback {
    /// Decide o que fazer (lógica pura, testada sem GPU).
    pub fn decide(self, caps: &GpuCapabilities) -> FallbackAction {
        if caps.compute {
            return FallbackAction::None;
        }
        let why = if caps.has_device {
            format!(
                "o adapter '{}' ({}) não suporta compute shaders",
                caps.adapter_name, caps.backend
            )
        } else {
            "não há device de GPU".to_string()
        };
        match self {
            ComputeFallback::Error => FallbackAction::Exit(why),
            ComputeFallback::Warn => FallbackAction::Warn(why),
            ComputeFallback::Disable => FallbackAction::Disable(why),
        }
    }
}

/// Inserido pela política [`ComputeFallback::Disable`] quando não há compute. Enquanto existir,
/// o `prism_compute` mantém todos os jobs pausados.
#[derive(Resource, Clone, Debug)]
pub struct ComputeDisabled {
    /// Motivo.
    pub reason: String,
}

/// Recalcula [`GpuCapabilities`] quando o `RenderDevice` do main world muda (inicialização e
/// recover).
fn update_capabilities(
    device: Option<Res<RenderDevice>>,
    adapter: Option<Res<RenderAdapter>>,
    info: Option<Res<RenderAdapterInfo>>,
    mut caps: ResMut<GpuCapabilities>,
) {
    let Some(device) = device else { return };
    if !device.is_changed() && caps.has_device {
        return;
    }
    caps.set_if_neq(GpuCapabilities::from_device(
        &device,
        adapter.as_deref(),
        info.as_deref(),
    ));
    publish_stage_limits(&caps);
}

/// Aplica a [`ComputeFallback`] quando as capacidades mudam.
fn apply_fallback(
    caps: Res<GpuCapabilities>,
    policy: Res<ComputeFallback>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
    mut last: Local<Option<FallbackAction>>,
) {
    if !caps.is_changed() && !policy.is_changed() && last.is_some() {
        return;
    }
    let action = policy.decide(&caps);
    if last.as_ref() == Some(&action) {
        return;
    }
    match &action {
        FallbackAction::None => {
            commands.remove_resource::<ComputeDisabled>();
        }
        FallbackAction::Exit(why) => {
            error!("prism: {why}; saindo (ComputeFallback::Error)");
            exit.write(AppExit::error());
        }
        FallbackAction::Warn(why) => {
            warn!("prism: {why}; os kernels não vão rodar (ComputeFallback::Warn)");
        }
        FallbackAction::Disable(why) => {
            warn!("prism: {why}; compute desligado (ComputeFallback::Disable)");
            commands.insert_resource(ComputeDisabled {
                reason: why.clone(),
            });
        }
    }
    *last = Some(action);
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<GpuCapabilities>()
        .init_resource::<ComputeFallback>()
        .add_systems(First, (update_capabilities, apply_fallback).chain());
}

/// Calcula as capacidades já no `finish`, para estarem certas no `Startup`.
pub(crate) fn finish(app: &mut App) {
    let world = app.world();
    let caps = world.get_resource::<RenderDevice>().map(|d| {
        GpuCapabilities::from_device(
            d,
            world.get_resource::<RenderAdapter>(),
            world.get_resource::<RenderAdapterInfo>(),
        )
    });
    if let Some(caps) = caps {
        publish_stage_limits(&caps);
        app.insert_resource(caps);
    }
}

/// Limite do WebGPU para storage buffers por estágio (`maxStorageBuffersPerShaderStage`, o
/// mínimo garantido). Partilhado entre `#[storage]`, instâncias, globals e os buffers do próprio
/// Bevy (luzes clusterizadas, `mesh[]`, OIT) no mesmo estágio.
pub const WEBGPU_MAX_STORAGE_BUFFERS_PER_STAGE: u32 = 8;
/// Limite do WebGPU para storage textures por estágio (`maxStorageTexturesPerShaderStage`).
pub const WEBGPU_MAX_STORAGE_TEXTURES_PER_STAGE: u32 = 4;
/// Limite do WebGPU para uniform buffers por estágio (`maxUniformBuffersPerShaderStage`).
pub const WEBGPU_MAX_UNIFORM_BUFFERS_PER_STAGE: u32 = 12;

/// Recurso contado por estágio contra um limite do device (R5, prism-aov.28 e prism-aov.38).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StageResource {
    /// Storage buffers (`max_storage_buffers_per_shader_stage`).
    StorageBuffers,
    /// Storage textures (`max_storage_textures_per_shader_stage`).
    StorageTextures,
    /// Uniform buffers (`max_uniform_buffers_per_shader_stage`).
    UniformBuffers,
}

impl StageResource {
    /// Os três recursos.
    pub const ALL: [Self; 3] = [
        Self::StorageBuffers,
        Self::StorageTextures,
        Self::UniformBuffers,
    ];

    fn index(self) -> usize {
        match self {
            Self::StorageBuffers => 0,
            Self::StorageTextures => 1,
            Self::UniformBuffers => 2,
        }
    }

    /// Nome no plural ("storage buffers").
    pub fn label(self) -> &'static str {
        match self {
            Self::StorageBuffers => "storage buffers",
            Self::StorageTextures => "storage textures",
            Self::UniformBuffers => "uniform buffers",
        }
    }

    /// O mínimo garantido pelo WebGPU.
    pub fn webgpu_limit(self) -> u32 {
        match self {
            Self::StorageBuffers => WEBGPU_MAX_STORAGE_BUFFERS_PER_STAGE,
            Self::StorageTextures => WEBGPU_MAX_STORAGE_TEXTURES_PER_STAGE,
            Self::UniformBuffers => WEBGPU_MAX_UNIFORM_BUFFERS_PER_STAGE,
        }
    }

    fn help(self) -> &'static str {
        match self {
            Self::StorageBuffers => {
                "junte buffers (um `GpuBuffer` de struct no lugar de vários), troque um \
                 `#[storage]` por `#[texture]`/`#[param]`, ou use menos globals"
            }
            Self::StorageTextures => {
                "junte as imagens numa textura maior (ou 3D), ou leia com `#[texture]` \
                 (amostrável) em vez de `#[storage_texture]`"
            }
            Self::UniformBuffers => {
                "junte os uniforms num só `#[uniform]` de struct (os `#[param]` de um material já \
                 são um só)"
            }
        }
    }
}

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

static DEVICE_LIMITS: [AtomicU32; 3] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];
static OVERRIDE_LIMITS: [AtomicU32; 3] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];

fn publish_stage_limits(caps: &GpuCapabilities) {
    DEVICE_LIMITS[0].store(caps.max_storage_buffers_per_stage, Relaxed);
    DEVICE_LIMITS[1].store(caps.max_storage_textures_per_stage, Relaxed);
    DEVICE_LIMITS[2].store(caps.max_uniform_buffers_per_stage, Relaxed);
}

/// Limite por estágio de `kind` usado nas validações do Prism (kernels e o `specialize` dos
/// surface materials): o do device ou o de [`set_stage_limit_override`]. `None` antes de haver
/// device.
///
/// É global ao processo (o `specialize` de um material não tem acesso ao `World`).
pub fn stage_limit(kind: StageResource) -> Option<u32> {
    match OVERRIDE_LIMITS[kind.index()].load(Relaxed) {
        0 => Some(DEVICE_LIMITS[kind.index()].load(Relaxed)).filter(|l| *l > 0),
        l => Some(l),
    }
}

/// Força o limite de [`stage_limit`] para `kind` (por exemplo, o
/// [`StageResource::webgpu_limit`], para validar no desktop o que vai rodar na web); `None` volta
/// ao do device. Global ao processo.
pub fn set_stage_limit_override(kind: StageResource, limit: Option<u32>) {
    OVERRIDE_LIMITS[kind.index()].store(limit.unwrap_or(0), Relaxed);
}

/// [`stage_limit`] de storage buffers (R5).
pub fn storage_buffer_limit() -> Option<u32> {
    stage_limit(StageResource::StorageBuffers)
}

/// [`set_stage_limit_override`] de storage buffers.
pub fn set_storage_buffer_limit_override(limit: Option<u32>) {
    set_stage_limit_override(StageResource::StorageBuffers, limit);
}

/// Mensagem de erro (com a lista) quando `bindings` (descrições, uma por storage buffer de
/// `stage`) passam de `limit`. `owner` é o kernel ou material.
pub fn storage_buffer_limit_message(
    owner: &str,
    stage: &str,
    bindings: &[String],
    limit: u32,
) -> Option<String> {
    stage_limit_message(owner, stage, StageResource::StorageBuffers, bindings, limit)
}

/// Mensagem de erro (com a lista) quando `bindings` (descrições, uma por recurso `kind` de
/// `stage`) passam de `limit`. `owner` é o kernel ou material.
pub fn stage_limit_message(
    owner: &str,
    stage: &str,
    kind: StageResource,
    bindings: &[String],
    limit: u32,
) -> Option<String> {
    if bindings.len() as u32 <= limit {
        return None;
    }
    let mut s = format!(
        "{owner}: {} {} no estágio {stage}, acima do limite ({limit} por estágio):",
        bindings.len(),
        kind.label()
    );
    for b in bindings {
        s.push_str("\n  - ");
        s.push_str(b);
    }
    s.push_str(&format!(
        "\n  = help: {}; o WebGPU garante só {} {} por estágio",
        kind.help(),
        kind.webgpu_limit(),
        kind.label()
    ));
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn webgl2() -> GpuCapabilities {
        // Perfil típico de WebGL2: limites `downlevel_webgl2_defaults` (compute = 0) e sem a flag
        // `COMPUTE_SHADERS`.
        GpuCapabilities::from_parts(
            "ANGLE (WebGL2)",
            "Gl",
            WgpuFeatures::empty(),
            &WgpuLimits::downlevel_webgl2_defaults(),
            DownlevelFlags::empty(),
            (0, 0),
            vec![StorageFormatSupport {
                format: TextureFormat::R32Float,
                read_write: false,
                read_only: false,
            }],
        )
    }

    fn desktop() -> GpuCapabilities {
        GpuCapabilities::from_parts(
            "Fake GPU",
            "Vulkan",
            WgpuFeatures::SUBGROUP | WgpuFeatures::TIMESTAMP_QUERY,
            &WgpuLimits::default(),
            DownlevelFlags::all(),
            (32, 64),
            vec![],
        )
    }

    #[test]
    fn fake_webgl2_has_no_compute() {
        let c = webgl2();
        assert!(c.has_device && !c.compute && !c.subgroups && !c.mesh_shaders);
        assert_eq!(c.max_workgroups_per_dimension, 0);
        assert!(c.storage_formats.is_empty());
        assert_eq!(c.subgroup_max_size, 0);
    }

    #[test]
    fn fake_desktop_caps() {
        let c = desktop();
        assert!(c.compute && c.subgroups && c.timestamps && !c.timestamps_inside_passes);
        assert_eq!((c.subgroup_min_size, c.subgroup_max_size), (32, 64));
        assert_eq!(c.max_workgroup_size, UVec3::new(256, 256, 64));
        assert_eq!(c.max_invocations_per_workgroup, 256);
        assert_eq!(c.max_workgroups_per_dimension, 65535);
    }

    #[test]
    fn fallback_policy() {
        let none = GpuCapabilities::none();
        let gl = webgl2();
        assert_eq!(
            ComputeFallback::Error.decide(&desktop()),
            FallbackAction::None
        );
        assert!(
            matches!(ComputeFallback::Error.decide(&gl), FallbackAction::Exit(m) if m.contains("ANGLE"))
        );
        assert!(matches!(
            ComputeFallback::Warn.decide(&gl),
            FallbackAction::Warn(_)
        ));
        assert!(
            matches!(ComputeFallback::Disable.decide(&none), FallbackAction::Disable(m) if m.contains("não há device"))
        );
    }

    #[test]
    fn fallback_systems_insert_disabled_and_exit() {
        for (policy, disabled, exits) in [
            (ComputeFallback::Disable, true, 0),
            (ComputeFallback::Warn, false, 0),
            (ComputeFallback::Error, false, 1),
        ] {
            let mut app = App::new();
            app.add_plugins(MinimalPlugins)
                .insert_resource(policy)
                .insert_resource(webgl2())
                .add_message::<AppExit>()
                .add_systems(Update, apply_fallback);
            app.update();
            assert_eq!(
                app.world().contains_resource::<ComputeDisabled>(),
                disabled,
                "{policy:?}"
            );
            assert_eq!(app.world().resource::<Messages<AppExit>>().len(), exits);
            // Compute volta (ex.: outro device): o recurso sai.
            app.insert_resource(desktop());
            app.update();
            assert!(!app.world().contains_resource::<ComputeDisabled>());
        }
    }
}
