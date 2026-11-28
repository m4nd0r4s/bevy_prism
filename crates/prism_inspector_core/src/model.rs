//! Tipos do modelo do inspector (`docs/phase-4-design.md` §5.1): o que a UI e os testes leem.

use std::ops::Range;

use bevy::asset::{AssetPath, UntypedAssetId};
use bevy::prelude::*;
use prism_bevy_compat::render::ShaderBuffer;
use prism_compute::{GpuStage, JobStatus};
use prism_gpu::BufferElement;
use prism_material::fields::{MatType, MatValue, Section};

/// Um material (tipado ou dinâmico) vivo no app.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialEntry {
    /// O asset.
    pub id: UntypedAssetId,
    /// Caminho Rust do tipo (`game::Rock`) ou `DynamicSurfaceMaterial`.
    pub type_name: &'static str,
    /// Nome do material (`rock`).
    pub name: String,
    /// O `.mat.ron` de onde veio (`None` = criado em código: o "Save" vira "salvar como").
    pub path: Option<AssetPath<'static>>,
    /// Módulo WESL do usuário (`materials/rock.wesl`).
    pub shader: String,
    /// Modelo de shading (`Lit`, `Custom`, `Toon`, ..; `None` no `StandardMaterial`).
    pub model: Option<prism_material::ShadingModel>,
    /// `true` para o [`DynamicSurfaceMaterial`](prism_asset::DynamicSurfaceMaterial).
    pub dynamic: bool,
    /// Params (`params: ( .. )`).
    pub params: Vec<ParamInfo>,
    /// Texturas.
    pub textures: Vec<ParamInfo>,
    /// Variantes (e o `blend`).
    pub variants: Vec<ParamInfo>,
    /// Pipelines `prism_material_<nome>_*` (passes e estado).
    pub pipelines: Vec<PipelineInfo>,
    /// Editado pelo inspector depois do último save.
    pub unsaved: bool,
}

impl MaterialEntry {
    /// Um campo (param, textura ou variante) pelo nome.
    pub fn field(&self, name: &str) -> Option<&ParamInfo> {
        self.params
            .iter()
            .chain(&self.textures)
            .chain(&self.variants)
            .find(|p| p.name == name)
    }
}

/// Um campo editável de um material.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    /// Nome.
    pub name: String,
    /// Seção no `.mat.ron`.
    pub section: Section,
    /// Tipo.
    pub ty: MatType,
    /// Valor atual.
    pub value: MatValue,
    /// `#[param(range = a..=b)]` (ou `ui: ( x: Range(a, b) )` no dinâmico).
    pub range: Option<(f64, f64)>,
    /// Dica de UI (`#[param(ui = "..")]`): `slider`, `color`, ...
    pub ui: UiHint,
    /// De onde vem o valor.
    pub source: ValueSource,
}

/// Que widget usar para um campo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiHint {
    /// Pelo tipo: `f32` com faixa → slider, sem faixa → número, cor → cor, `vecN` → `vec_input`.
    Auto,
    /// Slider (exige faixa).
    Slider,
    /// Campo numérico.
    Number,
    /// Seletor de cor.
    Color,
}

impl UiHint {
    /// A partir do `ui = ".."` do derive.
    pub fn parse(s: Option<&str>) -> Self {
        match s {
            Some("slider") => Self::Slider,
            Some("number" | "drag") => Self::Number,
            Some("color") => Self::Color,
            _ => Self::Auto,
        }
    }
}

/// De onde vem o valor de um campo de um material com arquivo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueSource {
    /// Escrito no próprio `.mat.ron`.
    File,
    /// Herdado de um pai (o caminho do arquivo que define o valor).
    Inherited(AssetPath<'static>),
    /// O `Default` do tipo (ou o padrão do dinâmico).
    Default,
    /// Material sem arquivo (criado em código).
    Code,
}

/// Um pipeline de render ou de compute do Prism.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineInfo {
    /// Label (`prism_material_rock_main`, `prism_kernel_cull`).
    pub label: String,
    /// Estado.
    pub state: PipelineStatus,
}

/// Estado de um pipeline no `PipelineCache`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PipelineStatus {
    /// Na fila ou compilando.
    Pending,
    /// Pronto.
    Ok,
    /// Erro (a mensagem do Bevy/wgpu).
    Err(String),
}

/// Um job de compute (kernel tipado, `ComputeJob` ou passo de sequência com entidade).
#[derive(Clone, Debug, PartialEq)]
pub struct JobEntry {
    /// A entidade.
    pub entity: Entity,
    /// Nome exibido (o mesmo dos timings e do label `prism_kernel_*`).
    pub name: String,
    /// Tipo do kernel (`CullGrass`, `ComputeJob(erosion)`).
    pub kind: String,
    /// Estado.
    pub status: JobStatus,
    /// Estágio (explícito ou inferido) no grafo deste frame.
    pub stage: Option<GpuStage>,
    /// Por view (`#[view]`) ou global.
    pub per_view: bool,
    /// Pausado (`Paused`), pelo usuário ou pelo inspector.
    pub paused: bool,
    /// Em quarentena por um erro de GPU atribuído a ele (§4.6).
    pub quarantined: bool,
    /// Tempo de GPU do último frame resolvido (ms), com os timings ligados.
    pub gpu_ms: Option<f64>,
    /// Média dos últimos tempos (ms).
    pub mean_ms: Option<f64>,
    /// Histórico recente dos tempos (ms), do mais antigo ao mais novo (para o gráfico).
    pub history: Vec<f32>,
    /// Recursos lidos/escritos (nomes curtos do grafo).
    pub resources: Vec<String>,
}

/// Um buffer (`ShaderBuffer`) vivo.
#[derive(Clone, Debug, PartialEq)]
pub struct BufferEntry {
    /// O asset.
    pub id: AssetId<ShaderBuffer>,
    /// Nome: o do `GpuResourceNames`, senão o label do buffer.
    pub name: String,
    /// Tamanho em bytes.
    pub size: u64,
    /// Tipo do elemento (se criado pelo `GpuAssets`).
    pub element: Option<BufferElement>,
    /// Campos do elemento (struct-aware, pela reflection da declaração WGSL).
    pub fields: Vec<FieldLayout>,
    /// Número de elementos (`size / stride`).
    pub len: u64,
    /// Tem cópia na CPU (`keep_cpu_copy`).
    pub cpu_copy: bool,
    /// Jobs/sistemas que leem ou escrevem (nós do grafo).
    pub consumers: Vec<String>,
    /// A última leitura pedida com [`InspectorCommand::ReadBuffer`](crate::InspectorCommand).
    pub view: Option<BufferView>,
}

/// Um campo do elemento de um buffer (ou de um struct de shader).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldLayout {
    /// Nome (`position`, `velocity.x` não: só o primeiro nível).
    pub name: String,
    /// Tipo WGSL (`vec3<f32>`).
    pub ty: String,
    /// Offset em bytes dentro do elemento.
    pub offset: u64,
    /// Tamanho em bytes.
    pub size: u64,
}

/// Linhas lidas de um buffer.
#[derive(Clone, Debug, PartialEq)]
pub struct BufferView {
    /// Elementos pedidos.
    pub rows: Range<u64>,
    /// Bytes do primeiro elemento pedido em diante (`None` até chegar a primeira leitura).
    pub bytes: Option<Vec<u8>>,
    /// Frame (`FrameCount`) cujo estado está em `bytes`.
    pub frame: u32,
    /// Valores `f32` com NaN/Inf nas linhas lidas.
    pub nan_count: u32,
}

/// Uma textura (`Image`) viva.
#[derive(Clone, Debug, PartialEq)]
pub struct TextureEntry {
    /// O asset.
    pub id: AssetId<Image>,
    /// Caminho de asset ou `Image#<índice>`.
    pub name: String,
    /// Largura, altura, camadas/profundidade.
    pub size: UVec3,
    /// Formato (`Rgba8UnormSrgb`).
    pub format: String,
    /// Níveis de mip.
    pub mips: u32,
    /// Tem os dados na CPU (o valor sob o cursor sai da CPU). Falso num alvo de render ou de
    /// storage: a cópia na CPU é só o preenchimento inicial e não acompanha a GPU.
    pub cpu_data: bool,
    /// Alvo de render ou de escrita em storage (só GPU).
    pub gpu_written: bool,
    /// Página de um atlas de glifos do texto (`bevy::text::FontAtlasSet`): glifos brancos com a
    /// cobertura no alfa, o resto transparente. No visualizador quase tudo é xadrez.
    pub font_atlas: bool,
    /// Nós do grafo que leem/escrevem.
    pub consumers: Vec<String>,
}

/// Valor de um texel lido com [`InspectorCommand::ReadTexel`](crate::InspectorCommand).
#[derive(Clone, Debug, PartialEq)]
pub struct TexelValue {
    /// A imagem.
    pub image: AssetId<Image>,
    /// Pixel.
    pub pos: UVec2,
    /// Mip e camada pedidos.
    pub mip: u32,
    /// Camada.
    pub layer: u32,
    /// Valor (linear), `None` se a textura não tem dados na CPU.
    pub value: Option<LinearRgba>,
}

/// O grafo da GPU do frame (`PrismGraph`), para o painel Graph.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GraphSnapshot {
    /// Nós, na ordem do `PrismGraph`.
    pub nodes: Vec<GraphNodeInfo>,
    /// Arestas `(de, para, motivo)` (índices em `nodes`).
    pub edges: Vec<(usize, usize, String)>,
    /// Diagnósticos do grafo (texto).
    pub diagnostics: Vec<String>,
}

impl GraphSnapshot {
    /// Índice do nó `name`.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }
}

/// Um nó do grafo.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphNodeInfo {
    /// Nome exibido.
    pub name: String,
    /// Tipo (`dispatch`, `render`, `consumer`).
    pub kind: String,
    /// Estágio.
    pub stage: GpuStage,
    /// Posição global de execução.
    pub rank: u32,
    /// Lote (compute pass) no estágio.
    pub batch: u32,
    /// Estágio inferido (não explícito).
    pub inferred: bool,
}

/// De onde veio um erro.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorSource {
    /// `ShaderError` do Prism (portão, reflection, validação de bindings).
    Shader,
    /// Pipeline em `Err` no `PipelineCache`.
    Pipeline,
    /// Erro do wgpu (`RenderError`) entregue ao handler do Prism.
    Gpu,
    /// `JobStatus::Error` de um job.
    Job,
    /// Falha de carga de asset (`.mat.ron`, `.kernel.ron`).
    Asset,
}

/// Um erro (agrupado por dono + mensagem).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorEntry {
    /// Origem.
    pub source: ErrorSource,
    /// Dono: `material rock`, `job grass_cull`, `kernel cull`, ou `sem dono`.
    pub owner: String,
    /// Mensagem (primeira linha).
    pub message: String,
    /// Texto completo (diagnóstico do rustc, descrição do wgpu).
    pub detail: String,
    /// Arquivo (caminho de asset).
    pub file: Option<String>,
    /// Linha (1-based).
    pub line: Option<u32>,
    /// Coluna (1-based).
    pub column: Option<u32>,
    /// Quantas vezes apareceu.
    pub count: u32,
    /// Frame da primeira e da última vez.
    pub first_frame: u32,
    /// Frame da última vez.
    pub last_frame: u32,
    /// O dono foi posto em quarentena (§4.6).
    pub quarantined: bool,
}

impl ErrorEntry {
    /// `arquivo:linha:coluna` (o que houver).
    pub fn location(&self) -> Option<String> {
        let f = self.file.as_ref()?;
        Some(match (self.line, self.column) {
            (Some(l), Some(c)) => format!("{f}:{l}:{c}"),
            (Some(l), None) => format!("{f}:{l}"),
            _ => f.clone(),
        })
    }
}
