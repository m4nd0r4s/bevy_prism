//! Inspector model types (`docs/phase-4-design.md` §5.1): what the UI and the tests read.

use std::ops::Range;

use bevy::asset::{AssetPath, UntypedAssetId};
use bevy::prelude::*;
use prism_bevy_compat::render::ShaderBuffer;
use prism_compute::{GpuStage, JobStatus};
use prism_gpu::BufferElement;
use prism_material::fields::{MatType, MatValue, Section};

/// A (typed or dynamic) material alive in the app.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialEntry {
    /// The asset.
    pub id: UntypedAssetId,
    /// Rust path of the type (`game::Rock`) or `DynamicSurfaceMaterial`.
    pub type_name: &'static str,
    /// Material name (`rock`).
    pub name: String,
    /// The `.mat.ron` it came from (`None` = created in code: "Save" becomes "Save as").
    pub path: Option<AssetPath<'static>>,
    /// The user's WESL module (`materials/rock.wesl`).
    pub shader: String,
    /// Shading model (`Lit`, `Custom`, `Toon`, ..; `None` for `StandardMaterial` and the 2D
    /// kinds, which have no lighting).
    pub model: Option<prism_material::ShadingModel>,
    /// Where it draws: a `Mesh3d` (also `StandardMaterial`), a `Mesh2d` or a `Sprite`.
    pub kind: prism_material::MaterialKind,
    /// `true` for the [`DynamicSurfaceMaterial`](prism_asset::DynamicSurfaceMaterial).
    pub dynamic: bool,
    /// Params (`params: ( .. )`).
    pub params: Vec<ParamInfo>,
    /// Textures.
    pub textures: Vec<ParamInfo>,
    /// Variants (and the `blend`).
    pub variants: Vec<ParamInfo>,
    /// `prism_material_<name>_*` pipelines (passes and state).
    pub pipelines: Vec<PipelineInfo>,
    /// Edited by the inspector since the last save.
    pub unsaved: bool,
}

impl MaterialEntry {
    /// A field (param, texture or variant) by name.
    pub fn field(&self, name: &str) -> Option<&ParamInfo> {
        self.params
            .iter()
            .chain(&self.textures)
            .chain(&self.variants)
            .find(|p| p.name == name)
    }
}

/// An editable field of a material.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    /// Name.
    pub name: String,
    /// Section in the `.mat.ron`.
    pub section: Section,
    /// Type.
    pub ty: MatType,
    /// Current value.
    pub value: MatValue,
    /// `#[param(range = a..=b)]` (or `ui: ( x: Range(a, b) )` for the dynamic one).
    pub range: Option<(f64, f64)>,
    /// UI hint (`#[param(ui = "..")]`): `slider`, `color`, ...
    pub ui: UiHint,
    /// Where the value comes from.
    pub source: ValueSource,
    /// What a reset goes back to: the inherited (parent) value, else the type's `Default`. A field
    /// whose value differs from it is *modified* (the Details panel's bar and reset arrow).
    pub default: Option<MatValue>,
    /// The value the field has in its file (what *Reset to file value* goes back to): `None` when
    /// the material has no file to go back to (created in code) and was not edited. Known from the
    /// first edit on, and without one the current value is the file's.
    pub file_value: Option<MatValue>,
    /// The field's `///` doc comment (the tooltip); empty without one or for a dynamic material.
    pub doc: &'static str,
    /// `#[param(group = "Wind")]`, the category of the Details panel (`None`: by type).
    pub group: Option<&'static str>,
}

impl ParamInfo {
    /// The value differs from what a reset goes back to.
    pub fn is_modified(&self) -> bool {
        self.default.as_ref().is_some_and(|d| *d != self.value)
    }
}

/// Which widget to use for a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiHint {
    /// By type: `f32` with a range → slider, without a range → number, color → color, `vecN` → `vec_input`.
    Auto,
    /// Slider (requires a range).
    Slider,
    /// Numeric field.
    Number,
    /// Color picker.
    Color,
}

impl UiHint {
    /// From the derive's `ui = ".."`.
    pub fn parse(s: Option<&str>) -> Self {
        match s {
            Some("slider") => Self::Slider,
            Some("number" | "drag") => Self::Number,
            Some("color") => Self::Color,
            _ => Self::Auto,
        }
    }
}

/// Where the value of a field of a file-backed material comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueSource {
    /// Written in the `.mat.ron` itself.
    File,
    /// Inherited from a parent (the path of the file that defines the value).
    Inherited(AssetPath<'static>),
    /// The type's `Default` (or the dynamic material's default).
    Default,
    /// Material without a file (created in code).
    Code,
}

/// A Prism render or compute pipeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineInfo {
    /// Label (`prism_material_rock_main`, `prism_kernel_cull`).
    pub label: String,
    /// State.
    pub state: PipelineStatus,
}

/// State of a pipeline in the `PipelineCache`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PipelineStatus {
    /// Queued or compiling.
    Pending,
    /// Ready.
    Ok,
    /// Error (the Bevy/wgpu message).
    Err(String),
}

/// A compute job (typed kernel, `ComputeJob` or sequence step with an entity).
#[derive(Clone, Debug, PartialEq)]
pub struct JobEntry {
    /// The entity.
    pub entity: Entity,
    /// Display name (the same as in the timings and the `prism_kernel_*` label).
    pub name: String,
    /// Kernel type (`CullGrass`, `ComputeJob(erosion)`).
    pub kind: String,
    /// The dispatch size (`64 × 1 × 1 threads`, `4096 elements`), `—` without one.
    pub dispatch: String,
    /// How many axes the dispatch uses (1 to 3).
    pub dispatch_dims: u8,
    /// Paused by the inspector (a click, `P`), not by the game: only these resume with *Step*.
    pub paused_by_inspector: bool,
    /// State.
    pub status: JobStatus,
    /// Stage (explicit or inferred) in this frame's graph.
    pub stage: Option<GpuStage>,
    /// Per view (`#[view]`) or global.
    pub per_view: bool,
    /// Paused (`Paused`), by the user or by the inspector.
    pub paused: bool,
    /// In quarantine because of a GPU error attributed to it (§4.6).
    pub quarantined: bool,
    /// GPU time of the last resolved frame (ms), with timings enabled.
    pub gpu_ms: Option<f64>,
    /// Mean of the recent times (ms).
    pub mean_ms: Option<f64>,
    /// Recent time history (ms), oldest to newest (for the chart).
    pub history: Vec<f32>,
    /// Resources read/written (short graph names).
    pub resources: Vec<String>,
}

/// A live buffer (`ShaderBuffer`).
#[derive(Clone, Debug, PartialEq)]
pub struct BufferEntry {
    /// The asset.
    pub id: AssetId<ShaderBuffer>,
    /// Name: the one from `GpuResourceNames`, otherwise the buffer's label.
    pub name: String,
    /// Size in bytes.
    pub size: u64,
    /// Element type (if created by `GpuAssets`).
    pub element: Option<BufferElement>,
    /// Element fields (struct-aware, via reflection of the WGSL declaration).
    pub fields: Vec<FieldLayout>,
    /// Number of elements (`size / stride`).
    pub len: u64,
    /// Has a CPU copy (`keep_cpu_copy`).
    pub cpu_copy: bool,
    /// Jobs/systems that read or write it (graph nodes).
    pub consumers: Vec<String>,
    /// The last read requested with [`InspectorCommand::ReadBuffer`](crate::InspectorCommand).
    pub view: Option<BufferView>,
}

/// A field of a buffer element (or of a shader struct).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldLayout {
    /// Name (`position`, not `velocity.x`: top level only).
    pub name: String,
    /// WGSL type (`vec3<f32>`).
    pub ty: String,
    /// Byte offset inside the element.
    pub offset: u64,
    /// Size in bytes.
    pub size: u64,
}

/// Rows read from a buffer.
#[derive(Clone, Debug, PartialEq)]
pub struct BufferView {
    /// Requested elements.
    pub rows: Range<u64>,
    /// Bytes from the first requested element onwards (`None` until the first read arrives).
    pub bytes: Option<Vec<u8>>,
    /// Frame (`FrameCount`) whose state is in `bytes`.
    pub frame: u32,
    /// `f32` values with NaN/Inf in the rows read.
    pub nan_count: u32,
    /// The buffer cannot be read ("not readable (no COPY_SRC)"): `bytes` stays `None`.
    pub error: Option<String>,
}

/// A live texture (`Image`).
#[derive(Clone, Debug, PartialEq)]
pub struct TextureEntry {
    /// The asset.
    pub id: AssetId<Image>,
    /// Asset path or `Image#<index>`.
    pub name: String,
    /// Width, height, layers/depth.
    pub size: UVec3,
    /// Format (`Rgba8UnormSrgb`).
    pub format: String,
    /// Mip levels.
    pub mips: u32,
    /// Has the data on the CPU (the value under the cursor comes from the CPU). False for a render
    /// or storage target: the CPU copy is only the initial fill and does not track the GPU.
    pub cpu_data: bool,
    /// Render target or storage write target (GPU only).
    pub gpu_written: bool,
    /// A page of a text glyph atlas (`bevy::text::FontAtlasSet`): white glyphs with coverage in
    /// alpha, the rest transparent. In the viewer it is almost all checkerboard.
    pub font_atlas: bool,
    /// How a shader views it (2D, array, 3D, cube).
    pub view: ViewDimension,
    /// How a shader samples its format.
    pub sample: SampleKind,
    /// How many channels the format has (1 to 4).
    pub channels: u8,
    /// Graph nodes that read/write it.
    pub consumers: Vec<String>,
}

/// Where a [`TexelValue`] came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TexelSource {
    /// The image's CPU copy (immediate).
    Cpu,
    /// A one-texel readback from the GPU.
    Gpu,
    /// A GPU readback was requested and has not arrived yet (2-3 frames).
    Pending,
    /// The texel cannot be read; the text says why (no `COPY_SRC`, out of range, format, ..).
    Unavailable(String),
}

/// Value of a texel read with [`InspectorCommand::ReadTexel`](crate::InspectorCommand).
#[derive(Clone, Debug, PartialEq)]
pub struct TexelValue {
    /// The image.
    pub image: AssetId<Image>,
    /// Pixel.
    pub pos: UVec2,
    /// Requested mip.
    pub mip: u32,
    /// Layer (array texture) or slice (3D texture).
    pub layer: u32,
    /// Value (linear; channels the format lacks are 0 for green and blue and 1 for alpha).
    /// `None` until the value is available.
    pub value: Option<LinearRgba>,
    /// Where the value comes from.
    pub source: TexelSource,
    /// How many channels the format has (1 to 4): only those are meaningful.
    pub channels: u8,
    /// Integer format: the value is an exact integer.
    pub integer: bool,
}

impl TexelValue {
    /// The readout text: `(x, y[, layer z]) = r g b a` with only the channels the format has,
    /// or the reason there is no value.
    pub fn describe(&self) -> String {
        let at = if self.layer > 0 {
            format!("({}, {}, layer {})", self.pos.x, self.pos.y, self.layer)
        } else {
            format!("({}, {})", self.pos.x, self.pos.y)
        };
        match (&self.source, self.value) {
            (TexelSource::Unavailable(why), _) => format!("{at} = {why}"),
            (TexelSource::Pending, _) | (_, None) => format!("{at} = reading from the GPU..."),
            (src, Some(c)) => {
                let all = [c.red, c.green, c.blue, c.alpha];
                let vals: Vec<String> = all
                    .iter()
                    .take(usize::from(self.channels).clamp(1, 4))
                    .map(|v| {
                        if self.integer {
                            format!("{v:.0}")
                        } else {
                            format!("{v:.4}")
                        }
                    })
                    .collect();
                let tag = if *src == TexelSource::Gpu {
                    " (GPU)"
                } else {
                    ""
                };
                format!("{at} = {}{tag}", vals.join(" "))
            }
        }
    }
}

/// How an image is viewed by a shader (the texture view's dimension).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewDimension {
    /// `texture_1d`.
    D1,
    /// `texture_2d`.
    #[default]
    D2,
    /// `texture_2d_array` (more than one layer).
    D2Array,
    /// `texture_3d`.
    D3,
    /// `texture_cube`.
    Cube,
    /// `texture_cube_array`.
    CubeArray,
}

/// How a shader samples the format.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SampleKind {
    /// Float, filterable (`textureSample`).
    #[default]
    FilterableFloat,
    /// Float, not filterable (`R32Float`, `Rgba32Float`: `textureLoad` only).
    UnfilterableFloat,
    /// Unsigned integer.
    Uint,
    /// Signed integer.
    Sint,
    /// Depth.
    Depth,
    /// Compressed or multi-planar: no viewer.
    Other,
}

/// The frame's GPU graph (`PrismGraph`), for the Graph panel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GraphSnapshot {
    /// Nodes, in `PrismGraph` order.
    pub nodes: Vec<GraphNodeInfo>,
    /// Edges `(from, to, reason)` (indices into `nodes`).
    pub edges: Vec<(usize, usize, String)>,
    /// Graph diagnostics (text).
    pub diagnostics: Vec<String>,
}

impl GraphSnapshot {
    /// Index of the node `name`.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }
}

/// A graph node.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphNodeInfo {
    /// Display name.
    pub name: String,
    /// Kind (`dispatch`, `render`, `consumer`).
    pub kind: String,
    /// Stage.
    pub stage: GpuStage,
    /// Global execution position.
    pub rank: u32,
    /// Batch (compute pass) within the stage.
    pub batch: u32,
    /// Inferred stage (not explicit).
    pub inferred: bool,
}

/// Where an error came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ErrorSource {
    /// Prism's `ShaderError` (gate, reflection, binding validation).
    Shader,
    /// Pipeline in `Err` in the `PipelineCache`.
    Pipeline,
    /// wgpu error (`RenderError`) delivered to Prism's handler.
    Gpu,
    /// A job's `JobStatus::Error`.
    Job,
    /// Asset load failure (`.mat.ron`, `.kernel.ron`).
    Asset,
}

/// An error (grouped by owner + message).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorEntry {
    /// Source.
    pub source: ErrorSource,
    /// Owner: `material rock`, `job grass_cull`, `kernel cull`, or `no owner`.
    pub owner: String,
    /// Message (first line).
    pub message: String,
    /// Full text (rustc-style diagnostic, wgpu description).
    pub detail: String,
    /// File (asset path).
    pub file: Option<String>,
    /// Line (1-based).
    pub line: Option<u32>,
    /// Column (1-based).
    pub column: Option<u32>,
    /// How many times it appeared.
    pub count: u32,
    /// Frame of the first occurrence.
    pub first_frame: u32,
    /// Frame of the last occurrence.
    pub last_frame: u32,
    /// The owner was put in quarantine (§4.6).
    pub quarantined: bool,
}

impl ErrorEntry {
    /// `file:line:column` (whatever is available).
    pub fn location(&self) -> Option<String> {
        let f = self.file.as_ref()?;
        Some(match (self.line, self.column) {
            (Some(l), Some(c)) => format!("{f}:{l}:{c}"),
            (Some(l), None) => format!("{f}:{l}"),
            _ => f.clone(),
        })
    }
}
