//! The graph model (proposal §2): what a `.pgraph` holds, as plain data.
//!
//! Everything here is editor- and compiler-neutral. [`Src`] remembers where a piece came from in
//! the file (for diagnostics) and never takes part in equality, so a graph read from text equals
//! the same graph built in code.

use crate::lit::Lit;
use crate::ty::{Dim, Ty};

/// The format version the writer writes and the reader reads as is (proposal §2.8).
pub const CURRENT_VERSION: u32 = 1;

/// The compile target a graph is pinned to by default (`contract: "surface@1"`).
pub const SURFACE_CONTRACT: &str = "surface@1";

/// Where a piece of the graph sits in the file it was read from: 1-based line and column and the
/// length in characters. All zero for a graph built in code. **Never part of equality.**
#[derive(Clone, Copy, Debug, Default)]
pub struct Src {
    /// 1-based line, 0 when unknown.
    pub line: u32,
    /// 1-based column.
    pub col: u32,
    /// Length in characters (for the `^^^^` underline).
    pub len: u32,
}

impl PartialEq for Src {
    fn eq(&self, _: &Src) -> bool {
        true
    }
}
impl Eq for Src {}

impl Src {
    /// `true` if the position is known.
    pub fn is_known(&self) -> bool {
        self.line > 0
    }
}

/// A `.pgraph`: a `kind` (the contract it targets), settings, properties, nodes, comments and
/// groups.
#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    /// The format version (a canonical write always writes [`CURRENT_VERSION`]).
    pub version: u32,
    /// The contract this graph targets.
    pub kind: Kind,
    /// The compile target pin (`"surface@1"`).
    pub contract: String,
    /// The graph's name (`prism_generated::<name>` when it owns the layout).
    pub name: String,
    /// `Some("rock")`: a Rust type owns the layout and the properties only describe what the
    /// graph reads. `None`: the graph owns the layout (a dynamic material).
    pub host: Option<String>,
    /// Material settings.
    pub settings: Settings,
    /// The layout, in declaration order.
    pub properties: Vec<Property>,
    /// The nodes (the canonical writer sorts them by id).
    pub nodes: Vec<Node>,
    /// Titled sets of nodes (editor state).
    pub groups: Vec<Group>,
    /// Sticky notes (editor state).
    pub comments: Vec<Comment>,
    /// What the editor remembers of the previews (the light, the default size): editor state,
    /// it never reaches the compiler (prism-c9z.68).
    pub preview: Option<PreviewPrefs>,
}

impl Graph {
    /// An empty graph of `kind` named `name`.
    pub fn new(name: &str, kind: Kind) -> Self {
        Self {
            version: CURRENT_VERSION,
            contract: kind.default_contract().to_string(),
            kind,
            name: name.to_string(),
            host: None,
            settings: Settings::default(),
            properties: Vec::new(),
            nodes: Vec::new(),
            groups: Vec::new(),
            comments: Vec::new(),
            preview: None,
        }
    }

    /// The node `id`.
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// The property `name`.
    pub fn property(&self, name: &str) -> Option<&Property> {
        self.properties.iter().find(|p| p.name() == name)
    }

    /// The module whose bindings the graph reads: `prism_generated::<module_name>`.
    pub fn module_name(&self) -> &str {
        self.host.as_deref().unwrap_or(&self.name)
    }
}

/// The contract a graph targets (§3.4).
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// `surface()` and `vertex()` of the 3D `SurfaceMaterial`.
    Surface,
    /// `post()` of a typed `PostProcessMaterial` (G8).
    Post,
    /// `spawn()` and `update()` of a typed `ParticleModule` (G8). The graph declares the host's
    /// layout: the WESL path of its struct and its attributes (what `LayoutDesc::attributes()`
    /// lists), one port of `SpawnOutput` and `UpdateOutput` each.
    Particle {
        /// The WESL path of the layout's struct (`prism_generated::ember::Ember`). `None` is the
        /// standard layout (`bevy_prism::vfx::Particle`).
        layout: Option<String>,
        /// The attributes of the layout (name and type), in declaration order.
        attributes: Vec<SubPort>,
    },
    /// A reusable `light()` and `ambient()`, shared by materials through `model: Graph("path")`.
    Light,
    /// A function used by other graphs as a node.
    Subgraph {
        /// Input ports.
        inputs: Vec<SubPort>,
        /// Output ports.
        outputs: Vec<SubPort>,
    },
}

impl Kind {
    /// The name in the file.
    pub fn name(&self) -> &'static str {
        match self {
            Kind::Surface => "Surface",
            Kind::Post => "Post",
            Kind::Particle { .. } => "Particle",
            Kind::Light => "Light",
            Kind::Subgraph { .. } => "Subgraph",
        }
    }

    /// The contract a new graph of this kind is pinned to.
    pub fn default_contract(&self) -> &'static str {
        match self {
            Kind::Surface => SURFACE_CONTRACT,
            Kind::Post => "post@1",
            Kind::Particle { .. } => "particle@1",
            Kind::Light => "light@1",
            Kind::Subgraph { .. } => "subgraph@1",
        }
    }
}

/// The WESL path of the standard particle layout's struct (`StdParticle`).
pub const STANDARD_PARTICLE: &str = "bevy_prism::vfx::Particle";

impl Kind {
    /// A particle graph of the standard layout, with no attributes declared yet.
    pub fn particle() -> Kind {
        Kind::Particle {
            layout: None,
            attributes: Vec::new(),
        }
    }

    /// The module and the struct of a particle graph's layout (`("prism_generated::ember",
    /// "Ember")`), or `None` for another kind.
    pub fn particle_layout(&self) -> Option<(String, String)> {
        let Kind::Particle { layout, .. } = self else {
            return None;
        };
        let path = layout.as_deref().unwrap_or(STANDARD_PARTICLE);
        Some(match path.rsplit_once("::") {
            Some((m, s)) => (m.to_string(), s.to_string()),
            None => (String::new(), path.to_string()),
        })
    }
}

/// A port of a `Subgraph` kind (and an attribute of a `Particle` kind).
#[derive(Clone, Debug, PartialEq)]
pub struct SubPort {
    /// Name.
    pub name: String,
    /// Type.
    pub ty: Ty,
}

/// Material settings (`settings: (model: Lit, ..)`).
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// The lighting model.
    pub model: Model,
    /// Blend mode (the default of the material's instances).
    pub blend: Blend,
    /// Culled face.
    pub cull: Cull,
    /// Flip the normal of back faces.
    pub double_sided: bool,
    /// Draw in the prepass.
    pub prepass: bool,
    /// Cast shadows.
    pub shadows: bool,
    /// Order-independent transparency.
    pub oit: bool,
    /// The material reads the scene color (`bevy_prism::scene`).
    pub reads_scene_color: bool,
    /// Receive fog (`StandardMaterial::fog_enabled`).
    pub fog: bool,
    /// Write depth.
    pub depth_write: bool,
    /// Test depth (`false` draws over everything).
    pub depth_test: bool,
    /// The opaque render path.
    pub render_method: RenderMethod,
    /// The order of transparent objects (`Material::depth_bias`).
    pub sort_bias: f32,
    /// The expensive PBR features the `SurfaceOutput`'s feature ports need.
    pub features: Features,
    /// The space of `SurfaceOutput.normal` (a setting, not a port).
    pub normal_space: NormalSpace,
    /// The hand-written `light()` that `model: Custom` forwards to.
    pub light: Option<LightRef>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            model: Model::Lit,
            blend: Blend::Opaque,
            cull: Cull::Back,
            double_sided: false,
            prepass: true,
            shadows: true,
            oit: true,
            reads_scene_color: false,
            fog: true,
            depth_write: true,
            depth_test: true,
            render_method: RenderMethod::Auto,
            sort_bias: 0.0,
            features: Features::default(),
            normal_space: NormalSpace::Tangent,
            light: None,
        }
    }
}

/// The opaque render path (`render_method` of a `.mat.ron`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RenderMethod {
    /// Bevy's default (forward with a feature the G-buffer does not store).
    #[default]
    Auto,
    /// Always forward.
    Forward,
    /// Deferred (if the camera has it).
    Deferred,
}

/// The PBR features a material turns on (`features: [clearcoat, ..]`): each one is the set of
/// `STANDARD_MATERIAL_*` defs that make the `SurfaceOutput` port of the same name count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Features {
    /// `clearcoat`, `clearcoat_roughness`.
    pub clearcoat: bool,
    /// `anisotropy`, `anisotropy_dir`.
    pub anisotropy: bool,
    /// `transmission`, `thickness`, `ior`.
    pub transmission: bool,
    /// `subsurface`.
    pub subsurface: bool,
}

impl Features {
    /// The feature the `SurfaceOutput` port `port` needs, if it needs one.
    pub fn for_port(port: &str) -> Option<&'static str> {
        match port {
            "clearcoat" | "clearcoat_roughness" => Some("clearcoat"),
            "anisotropy" | "anisotropy_dir" => Some("anisotropy"),
            "transmission" | "thickness" | "ior" => Some("transmission"),
            "subsurface" => Some("subsurface"),
            _ => None,
        }
    }

    /// Is the feature `name` on?
    pub fn has(&self, name: &str) -> bool {
        match name {
            "clearcoat" => self.clearcoat,
            "anisotropy" => self.anisotropy,
            "transmission" => self.transmission,
            "subsurface" => self.subsurface,
            _ => false,
        }
    }

    /// The names of the features that are on, in a fixed order.
    pub fn names(&self) -> Vec<&'static str> {
        ["clearcoat", "anisotropy", "transmission", "subsurface"]
            .into_iter()
            .filter(|n| self.has(n))
            .collect()
    }
}

/// The lighting model.
#[derive(Clone, Debug, PartialEq)]
pub enum Model {
    /// Bevy's PBR.
    Lit,
    /// No lighting.
    Unlit,
    /// Built-in toon.
    Toon,
    /// Built-in foliage.
    Foliage,
    /// Built-in cloth.
    Cloth,
    /// A hand-written `light()` (`light: Wesl(..)`): the graph forwards to it.
    Custom,
    /// A light authored as nodes, in this graph (`Graph`) or in a shared `kind: Light` graph
    /// (`Graph("materials/lights/toon.pgraph")`).
    Graph(Option<String>),
}

/// Blend mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Blend {
    /// Opaque.
    Opaque,
    /// Alpha test with a cutoff.
    Masked(f32),
    /// Alpha blend.
    AlphaBlend,
    /// Premultiplied alpha.
    Premultiplied,
    /// Additive.
    Additive,
    /// Multiply.
    Multiply,
    /// Alpha to coverage.
    AlphaToCoverage,
}

/// Culled face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cull {
    /// Back faces.
    Back,
    /// Front faces.
    Front,
    /// Nothing.
    None,
}

/// Space of the surface normal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NormalSpace {
    /// A tangent-space normal map value (`NORMAL_SPACE_TANGENT`).
    Tangent,
    /// A world-space normal (`NORMAL_SPACE_WORLD`).
    World,
}

/// A reference to a hand-written light module.
#[derive(Clone, Debug, PartialEq)]
pub enum LightRef {
    /// `Wesl("materials/toon_light.wesl")`.
    Wesl(String),
}

/// A value the material exposes (§2.3).
#[derive(Clone, Debug, PartialEq)]
pub enum Property {
    /// `#[param]`: a uniform value.
    Param {
        /// Name (`<name>::params.<name>` in WESL).
        name: String,
        /// Type (`Color` is a linear `vec4<f32>`).
        ty: Ty,
        /// Default value.
        default: Lit,
        /// Inspector metadata.
        ui: Option<Ui>,
        /// Position in the file.
        src: Src,
    },
    /// `#[texture]`.
    Texture {
        /// Name.
        name: String,
        /// Dimension.
        dim: Dim,
        /// `Option<Handle<Image>>` on a typed host.
        optional: bool,
        /// Position in the file.
        src: Src,
    },
    /// `#[variant]`: a shader def, read with `StaticSwitch`.
    Variant {
        /// Name (the def is the upper-case name).
        name: String,
        /// `Bool`, `U32` or `I32` (`U32` for an enum).
        ty: Ty,
        /// The variants of an enum (`values: ["Low", "Medium", "High"]`; `ty` is `U32` and the
        /// default is the index): the defs are `<NAME>` (the index) and one `<NAME>_<VARIANT>`
        /// flag each, read with `StaticSwitchEnum`. Empty for a `Bool`, `U32` or `I32`.
        values: Vec<String>,
        /// Default value.
        default: Lit,
        /// Position in the file.
        src: Src,
    },
    /// `#[instance]`: a per-entity value (`<name>::instance_at(in.tag).<field>`).
    Instance {
        /// Name.
        name: String,
        /// Type.
        ty: Ty,
        /// Default value.
        default: Lit,
        /// Position in the file.
        src: Src,
    },
    /// `globals(..)`: a `MaterialGlobals` buffer, by its name. The graph does not see the Rust
    /// struct, so it declares the members it reads, with their types; the node
    /// `Property("weather")` has one output per member.
    Global {
        /// Name.
        name: String,
        /// The members the graph reads, with their types.
        fields: Vec<(String, Ty)>,
        /// Position in the file.
        src: Src,
    },
    /// `#[curve]` of a `ParticleModule`: a baked table the generated module samples with
    /// `<name>(t)`. Read with `Curve("name")`.
    Curve {
        /// Name.
        name: String,
        /// `F32`, `Vec2` or `Vec3`: the type of `ParticleCurve<T>`.
        ty: Ty,
        /// Position in the file.
        src: Src,
    },
    /// `#[gradient]` of a `ParticleModule`: a baked color table (`vec4<f32>`). Read with
    /// `Gradient("name")`.
    Gradient {
        /// Name.
        name: String,
        /// Position in the file.
        src: Src,
    },
}

impl Property {
    /// The property's name.
    pub fn name(&self) -> &str {
        match self {
            Property::Param { name, .. }
            | Property::Texture { name, .. }
            | Property::Variant { name, .. }
            | Property::Instance { name, .. }
            | Property::Global { name, .. }
            | Property::Curve { name, .. }
            | Property::Gradient { name, .. } => name,
        }
    }

    /// Where it was read from.
    pub fn src(&self) -> Src {
        match self {
            Property::Param { src, .. }
            | Property::Texture { src, .. }
            | Property::Variant { src, .. }
            | Property::Instance { src, .. }
            | Property::Global { src, .. }
            | Property::Curve { src, .. }
            | Property::Gradient { src, .. } => *src,
        }
    }

    /// The format's name of the kind (`Param`).
    pub fn kind_name(&self) -> &'static str {
        match self {
            Property::Param { .. } => "Param",
            Property::Texture { .. } => "Texture",
            Property::Variant { .. } => "Variant",
            Property::Instance { .. } => "Instance",
            Property::Global { .. } => "Global",
            Property::Curve { .. } => "Curve",
            Property::Gradient { .. } => "Gradient",
        }
    }
}

/// Inspector metadata of a param.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ui {
    /// `Range(a, b)`.
    Range(f32, f32),
}

/// A node: an operation with named input ports and a stable id.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// Stable id (a short string).
    pub id: String,
    /// What it does.
    pub op: Op,
    /// Names the variable it becomes and its title.
    pub label: Option<String>,
    /// Input wires, by port name, in file order.
    pub inputs: Ports,
    /// Canvas position (never reaches the compiler).
    pub at: (f32, f32),
    /// The choices made for the node's thumbnail (the eye, the size, the shape): editor state,
    /// like `at` (prism-c9z.68).
    pub look: Option<NodeView>,
    /// **Muted** (bypassed, proposal §4.2 and M1): the compiler replaces the node by the value of
    /// its first input that converts to its output type, a `Const` by zero. Graph semantics, not
    /// view state: it changes the generated text and is saved (`mute: true`).
    pub mute: bool,
    /// Position in the file.
    pub src: Src,
}

impl Node {
    /// A node with no inputs at the origin.
    pub fn new(id: &str, op: Op) -> Self {
        Self {
            id: id.to_string(),
            op,
            label: None,
            inputs: Ports::default(),
            at: (0.0, 0.0),
            look: None,
            mute: false,
            src: Src::default(),
        }
    }

    /// Muted (see [`Node::mute`]).
    pub fn muted(mut self) -> Self {
        self.mute = true;
        self
    }

    /// With the label `label`.
    pub fn label(mut self, label: &str) -> Self {
        self.label = Some(label.to_string());
        self
    }

    /// With input `port` wired to `wire`.
    pub fn with(mut self, port: &str, wire: Wire) -> Self {
        self.inputs.set(port, wire);
        self
    }

    /// With the canvas position `(x, y)`.
    pub fn at(mut self, x: f32, y: f32) -> Self {
        self.at = (x, y);
        self
    }
}

/// An input of a node: another node (and optionally one of its outputs) or a constant.
#[derive(Clone, Debug, PartialEq)]
pub enum Wire {
    /// `From("node")` or `From("node", "port")`.
    From(String, Option<String>),
    /// `Const(0.5)`.
    Const(Lit),
}

impl Wire {
    /// `From(node)`.
    pub fn from(node: &str) -> Self {
        Wire::From(node.to_string(), None)
    }

    /// `From(node, port)`.
    pub fn port(node: &str, port: &str) -> Self {
        Wire::From(node.to_string(), Some(port.to_string()))
    }
}

/// One entry of `in: (a: .., b: ..)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Port {
    /// Port name.
    pub name: String,
    /// What feeds it.
    pub wire: Wire,
    /// Position of `name: wire` in the file.
    pub src: Src,
}

/// `in: (a: From("x"), b: Const(2.0))`: a keyed port map, in file order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ports(pub Vec<Port>);

impl Ports {
    /// The wire of input `name`.
    pub fn get(&self, name: &str) -> Option<&Port> {
        self.0.iter().find(|p| p.name == name)
    }

    /// Sets (or replaces) input `name`.
    pub fn set(&mut self, name: &str, wire: Wire) {
        match self.0.iter_mut().find(|p| p.name == name) {
            Some(p) => p.wire = wire,
            None => self.0.push(Port {
                name: name.to_string(),
                wire,
                src: Src::default(),
            }),
        }
    }

    /// `true` if no input is wired.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Comparison of `Compare`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cmp {
    /// `<`.
    Lt,
    /// `<=`.
    Le,
    /// `==`.
    Eq,
    /// `!=`.
    Ne,
    /// `>=`.
    Ge,
    /// `>`.
    Gt,
}

impl Cmp {
    /// All comparisons.
    pub const ALL: [Cmp; 6] = [Cmp::Lt, Cmp::Le, Cmp::Eq, Cmp::Ne, Cmp::Ge, Cmp::Gt];

    /// The name in the file.
    pub fn name(self) -> &'static str {
        match self {
            Cmp::Lt => "Lt",
            Cmp::Le => "Le",
            Cmp::Eq => "Eq",
            Cmp::Ne => "Ne",
            Cmp::Ge => "Ge",
            Cmp::Gt => "Gt",
        }
    }

    /// The WGSL operator.
    pub fn symbol(self) -> &'static str {
        match self {
            Cmp::Lt => "<",
            Cmp::Le => "<=",
            Cmp::Eq => "==",
            Cmp::Ne => "!=",
            Cmp::Ge => ">=",
            Cmp::Gt => ">",
        }
    }
}

/// What a node does (§2.4). The compiler knows the intrinsics; anything else is a `Call` to a
/// WESL function with a signature from the [`NodeLibrary`](crate::NodeLibrary).
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    // Sources.
    /// `Input("world_position")`: a field of `SurfaceInput` (or `VertexInput` in a vertex chain).
    Input(String),
    /// `Property("scale")`: reads a property.
    Property(String),
    /// `Const(2.0)`.
    Const(Lit),

    // Arithmetic and math intrinsics.
    /// `a + b`.
    Add,
    /// `a - b`.
    Sub,
    /// `a * b`.
    Mul,
    /// `a / b`.
    Div,
    /// `a % b`.
    Mod,
    /// `-v`.
    Neg,
    /// `abs`.
    Abs,
    /// `sign`.
    Sign,
    /// `floor`.
    Floor,
    /// `ceil`.
    Ceil,
    /// `round`.
    Round,
    /// `fract`.
    Fract,
    /// `min`.
    Min,
    /// `max`.
    Max,
    /// `clamp(x, lo, hi)`.
    Clamp,
    /// `saturate`.
    Saturate,
    /// `mix(a, b, t)`.
    Mix,
    /// `step(edge, x)`.
    Step,
    /// `smoothstep(e0, e1, x)`.
    Smoothstep,
    /// `pow(a, b)`.
    Pow,
    /// `sqrt`.
    Sqrt,
    /// `exp`.
    Exp,
    /// `log`.
    Log,
    /// `sin`.
    Sin,
    /// `cos`.
    Cos,
    /// `tan`.
    Tan,
    /// `atan2(y, x)`.
    Atan2,
    /// `dot`.
    Dot,
    /// `cross`.
    Cross,
    /// `normalize`.
    Normalize,
    /// `length`.
    Length,
    /// `distance`.
    Distance,
    /// `reflect(i, n)`.
    Reflect,
    /// `refract(i, n, eta)`.
    Refract,

    // Shaping.
    /// `Swizzle("rgb")`: any mask of `xyzw` or `rgba`, repeats allowed.
    Swizzle(String),
    /// A `vec2`..`vec4` from components `x`, `y`, `z`, `w`.
    Combine,
    /// A vector to its components `x`, `y`, `z`, `w`.
    Split,
    /// `Cast(F32)`: converts a scalar or vector to another scalar kind of the same width.
    Cast(Ty),
    /// `i32(x)` from `f32`.
    ToInt,
    /// `select(f, t, cond)`.
    Select,
    /// `Compare(Lt)`.
    Compare(Cmp),

    // Textures.
    /// `textureSample(tex, tex_sampler, uv)` (fragment only).
    SampleTexture2d,
    /// `textureSampleLevel(tex, tex_sampler, uv, level)` (any stage).
    SampleTexture2dLevel,
    /// `textureSample(tex, tex_sampler, dir)` on a cube texture (fragment only).
    SampleTextureCube,
    /// `textureSampleLevel` on a cube texture (any stage).
    SampleTextureCubeLevel,
    /// `textureSample(tex, tex_sampler, uvw)` on a 3D texture (fragment only).
    SampleTexture3d,
    /// `textureSampleLevel` on a 3D texture (any stage).
    SampleTexture3dLevel,
    /// `textureSample(tex, tex_sampler, uv, layer)` on a 2D array texture (fragment only).
    SampleTexture2dArray,
    /// `textureSampleLevel` on a 2D array texture (any stage).
    SampleTexture2dArrayLevel,

    // Static.
    /// `StaticSwitch("TRIPLANAR")`: `on` when the `@if` condition holds, `off` otherwise.
    StaticSwitch(String),
    /// `StaticSwitchEnum("quality")`: one input per variant of the enum variant property
    /// `quality`, named as the variants; the input of the current variant is the value. It
    /// compiles to nested `StaticSwitch`es over the `QUALITY_<VARIANT>` defs.
    StaticSwitchEnum(String),
    /// A value of the vertex chain, read in the fragment chain (`Varyings`).
    Varying,

    // Structure.
    /// Emits no code.
    Reroute,
    /// `Call("bevy_prism::noise::fbm3")`: a WESL function.
    Call(String),
    /// `Expression("a * 2.0", F32)`: one WESL expression over the inputs `a`, `b`, `c`, `d`,
    /// pasted as written.
    Expression(String, Ty),
    /// `Subgraph("materials/lib/wet_grade.pgraph")`: a graph of `kind: Subgraph` used as a node
    /// (G3). It compiles to a WESL function in the module of the graph that uses it.
    Subgraph(String),
    /// `SubInput("base")`: an input of a subgraph (a parameter of its function).
    SubInput(String),
    /// `SubOutput("roughness")`: an output of a subgraph, one input `v` (a member of the returned
    /// struct, or the return value of a subgraph with one output).
    SubOutput(String),

    // The rest of the basic set (§2.4.1).
    /// `1.0 - x`.
    OneMinus,
    /// `1.0 / x`.
    Reciprocal,
    /// `fma(a, b, c)`: `a * b + c`.
    Fma,
    /// `trunc`.
    Trunc,
    /// `inverseSqrt`.
    InverseSqrt,
    /// `exp2`.
    Exp2,
    /// `log2`.
    Log2,
    /// `asin`.
    Asin,
    /// `acos`.
    Acos,
    /// `atan`.
    Atan,
    /// `sinh`.
    Sinh,
    /// `cosh`.
    Cosh,
    /// `tanh`.
    Tanh,
    /// `degrees`.
    Degrees,
    /// `radians`.
    Radians,
    /// `faceForward(n, i, nref)`.
    FaceForward,
    /// `transpose`.
    Transpose,
    /// `determinant`.
    Determinant,
    /// A matrix from its columns `c0`, `c1`, ..
    MakeMatrix,
    /// A matrix to its columns.
    SplitMatrix,
    /// A vector and one more component: `vec3(v, x)` from a `vec2` and an `f32`.
    Append,
    /// `Bitcast(F32)`: `bitcast<f32>(v)` over `f32`, `i32` and `u32`.
    Bitcast(Ty),
    /// `a && b` (and `a & b` over vectors).
    And,
    /// `a || b` (and `a | b` over vectors).
    Or,
    /// `!x`.
    Not,
    /// `any(v)`.
    Any,
    /// `all(v)`.
    All,
    /// π.
    Pi,
    /// τ, 2π.
    Tau,
    /// e.
    E,
    /// The golden ratio.
    Golden,
    /// `Transform(Object, World, Position)`: a position, a direction or a normal from one space to
    /// another, over the contract's matrices (the mesh's in `vertex()`, the view's in either chain,
    /// the fragment's normal and tangent for tangent space).
    Transform(Space, Space, XKind),
    /// `dpdx` (fragment only).
    Ddx,
    /// `dpdy` (fragment only).
    Ddy,
    /// `fwidth` (fragment only).
    Fwidth,
    /// Bevy's `globals.time` (`in.time`).
    Time,
    /// `sin(time)`.
    SinTime,
    /// The direction from the fragment to the camera (`in.view_dir`; fragment only).
    ViewDirection,
    /// The fragment's position in the viewport, in `[0, 1]` (`in.screen_uv`; fragment only).
    ScreenPosition,
    /// Schlick's `pow(1 - saturate(dot(n, v)), power)`.
    Fresnel,

    // Outputs.
    /// The entry of `surface()`: one input per `Surface` field.
    SurfaceOutput,
    /// The entry of `vertex()`: one input per `VertexOut` field.
    VertexOutput,

    // The light chains (§3.5).
    /// The entry of `light()`.
    LightOutput,
    /// The entry of `ambient()`.
    AmbientOutput,
    /// `SurfaceValue("base_color")`: a field of the `Surface` that `surface()` returned.
    SurfaceValue(String),
    /// `LightInput("L")`: a field of `LightInput`.
    LightInput(String),
    /// `AmbientInput("N")`: a field of `AmbientInput`.
    AmbientInput(String),

    // The post and particle targets (G8).
    /// The entry of `post()`: one input, `color`.
    PostOutput,
    /// The entry of `spawn()`: one input per attribute of the layout; unconnected means
    /// unchanged (`in.particle`).
    SpawnOutput,
    /// The entry of `update()`: one input per attribute of the layout; unconnected means
    /// unchanged (`p`).
    UpdateOutput,
    /// `Attribute("vel")`: an attribute of the particle being spawned (`in.particle`) or updated
    /// (`p`), as it was when the hook started.
    Attribute(String),
    /// `Curve("size_over_life")`: samples a `#[curve]` of the module at `t` (the particle's life,
    /// `Input("life01")`, by default).
    Curve(String),
    /// `Gradient("color_over_life")`: samples a `#[gradient]` of the module at `t`.
    Gradient(String),
    /// `PlayerParam("speed")`: the value of a `#[param]` bound **per instance** by a `Vfx`
    /// (`<field>_for(in.instance)`), the property's own value otherwise.
    PlayerParam(String),
}

impl Op {
    /// The name in the file (`Mul`, `Input`).
    pub fn name(&self) -> &'static str {
        match self {
            Op::Input(_) => "Input",
            Op::Property(_) => "Property",
            Op::Const(_) => "Const",
            Op::Add => "Add",
            Op::Sub => "Sub",
            Op::Mul => "Mul",
            Op::Div => "Div",
            Op::Mod => "Mod",
            Op::Neg => "Neg",
            Op::Abs => "Abs",
            Op::Sign => "Sign",
            Op::Floor => "Floor",
            Op::Ceil => "Ceil",
            Op::Round => "Round",
            Op::Fract => "Fract",
            Op::Min => "Min",
            Op::Max => "Max",
            Op::Clamp => "Clamp",
            Op::Saturate => "Saturate",
            Op::Mix => "Mix",
            Op::Step => "Step",
            Op::Smoothstep => "Smoothstep",
            Op::Pow => "Pow",
            Op::Sqrt => "Sqrt",
            Op::Exp => "Exp",
            Op::Log => "Log",
            Op::Sin => "Sin",
            Op::Cos => "Cos",
            Op::Tan => "Tan",
            Op::Atan2 => "Atan2",
            Op::Dot => "Dot",
            Op::Cross => "Cross",
            Op::Normalize => "Normalize",
            Op::Length => "Length",
            Op::Distance => "Distance",
            Op::Reflect => "Reflect",
            Op::Refract => "Refract",
            Op::Swizzle(_) => "Swizzle",
            Op::Combine => "Combine",
            Op::Split => "Split",
            Op::Cast(_) => "Cast",
            Op::ToInt => "ToInt",
            Op::Select => "Select",
            Op::Compare(_) => "Compare",
            Op::SampleTexture2d => "SampleTexture2d",
            Op::SampleTexture2dLevel => "SampleTexture2dLevel",
            Op::SampleTextureCube => "SampleTextureCube",
            Op::SampleTextureCubeLevel => "SampleTextureCubeLevel",
            Op::SampleTexture3d => "SampleTexture3d",
            Op::SampleTexture3dLevel => "SampleTexture3dLevel",
            Op::SampleTexture2dArray => "SampleTexture2dArray",
            Op::SampleTexture2dArrayLevel => "SampleTexture2dArrayLevel",
            Op::StaticSwitch(_) => "StaticSwitch",
            Op::StaticSwitchEnum(_) => "StaticSwitchEnum",
            Op::Varying => "Varying",
            Op::Reroute => "Reroute",
            Op::Call(_) => "Call",
            Op::Expression(..) => "Expression",
            Op::Subgraph(_) => "Subgraph",
            Op::SubInput(_) => "SubInput",
            Op::SubOutput(_) => "SubOutput",
            Op::OneMinus => "OneMinus",
            Op::Reciprocal => "Reciprocal",
            Op::Fma => "Fma",
            Op::Trunc => "Trunc",
            Op::InverseSqrt => "InverseSqrt",
            Op::Exp2 => "Exp2",
            Op::Log2 => "Log2",
            Op::Asin => "Asin",
            Op::Acos => "Acos",
            Op::Atan => "Atan",
            Op::Sinh => "Sinh",
            Op::Cosh => "Cosh",
            Op::Tanh => "Tanh",
            Op::Degrees => "Degrees",
            Op::Radians => "Radians",
            Op::FaceForward => "FaceForward",
            Op::Transpose => "Transpose",
            Op::Determinant => "Determinant",
            Op::MakeMatrix => "MakeMatrix",
            Op::SplitMatrix => "SplitMatrix",
            Op::Append => "Append",
            Op::Bitcast(_) => "Bitcast",
            Op::And => "And",
            Op::Or => "Or",
            Op::Not => "Not",
            Op::Any => "Any",
            Op::All => "All",
            Op::Pi => "Pi",
            Op::Tau => "Tau",
            Op::E => "E",
            Op::Golden => "Golden",
            Op::Transform(..) => "Transform",
            Op::Ddx => "Ddx",
            Op::Ddy => "Ddy",
            Op::Fwidth => "Fwidth",
            Op::Time => "Time",
            Op::SinTime => "SinTime",
            Op::ViewDirection => "ViewDirection",
            Op::ScreenPosition => "ScreenPosition",
            Op::Fresnel => "Fresnel",
            Op::SurfaceOutput => "SurfaceOutput",
            Op::VertexOutput => "VertexOutput",
            Op::LightOutput => "LightOutput",
            Op::AmbientOutput => "AmbientOutput",
            Op::SurfaceValue(_) => "SurfaceValue",
            Op::LightInput(_) => "LightInput",
            Op::AmbientInput(_) => "AmbientInput",
            Op::PostOutput => "PostOutput",
            Op::SpawnOutput => "SpawnOutput",
            Op::UpdateOutput => "UpdateOutput",
            Op::Attribute(_) => "Attribute",
            Op::Curve(_) => "Curve",
            Op::Gradient(_) => "Gradient",
            Op::PlayerParam(_) => "PlayerParam",
        }
    }

    /// The ops that take no argument, by name (what `op: Mul` can name).
    pub const UNIT_OPS: &'static [(&'static str, Op)] = &[
        ("Add", Op::Add),
        ("Sub", Op::Sub),
        ("Mul", Op::Mul),
        ("Div", Op::Div),
        ("Mod", Op::Mod),
        ("Neg", Op::Neg),
        ("Abs", Op::Abs),
        ("Sign", Op::Sign),
        ("Floor", Op::Floor),
        ("Ceil", Op::Ceil),
        ("Round", Op::Round),
        ("Fract", Op::Fract),
        ("Min", Op::Min),
        ("Max", Op::Max),
        ("Clamp", Op::Clamp),
        ("Saturate", Op::Saturate),
        ("Mix", Op::Mix),
        ("Step", Op::Step),
        ("Smoothstep", Op::Smoothstep),
        ("Pow", Op::Pow),
        ("Sqrt", Op::Sqrt),
        ("Exp", Op::Exp),
        ("Log", Op::Log),
        ("Sin", Op::Sin),
        ("Cos", Op::Cos),
        ("Tan", Op::Tan),
        ("Atan2", Op::Atan2),
        ("Dot", Op::Dot),
        ("Cross", Op::Cross),
        ("Normalize", Op::Normalize),
        ("Length", Op::Length),
        ("Distance", Op::Distance),
        ("Reflect", Op::Reflect),
        ("Refract", Op::Refract),
        ("Combine", Op::Combine),
        ("Split", Op::Split),
        ("ToInt", Op::ToInt),
        ("Select", Op::Select),
        ("SampleTexture2d", Op::SampleTexture2d),
        ("SampleTexture2dLevel", Op::SampleTexture2dLevel),
        ("SampleTextureCube", Op::SampleTextureCube),
        ("SampleTextureCubeLevel", Op::SampleTextureCubeLevel),
        ("SampleTexture3d", Op::SampleTexture3d),
        ("SampleTexture3dLevel", Op::SampleTexture3dLevel),
        ("SampleTexture2dArray", Op::SampleTexture2dArray),
        ("SampleTexture2dArrayLevel", Op::SampleTexture2dArrayLevel),
        ("Varying", Op::Varying),
        ("Reroute", Op::Reroute),
        ("OneMinus", Op::OneMinus),
        ("Reciprocal", Op::Reciprocal),
        ("Fma", Op::Fma),
        ("Trunc", Op::Trunc),
        ("InverseSqrt", Op::InverseSqrt),
        ("Exp2", Op::Exp2),
        ("Log2", Op::Log2),
        ("Asin", Op::Asin),
        ("Acos", Op::Acos),
        ("Atan", Op::Atan),
        ("Sinh", Op::Sinh),
        ("Cosh", Op::Cosh),
        ("Tanh", Op::Tanh),
        ("Degrees", Op::Degrees),
        ("Radians", Op::Radians),
        ("FaceForward", Op::FaceForward),
        ("Transpose", Op::Transpose),
        ("Determinant", Op::Determinant),
        ("MakeMatrix", Op::MakeMatrix),
        ("SplitMatrix", Op::SplitMatrix),
        ("Append", Op::Append),
        ("And", Op::And),
        ("Or", Op::Or),
        ("Not", Op::Not),
        ("Any", Op::Any),
        ("All", Op::All),
        ("Pi", Op::Pi),
        ("Tau", Op::Tau),
        ("E", Op::E),
        ("Golden", Op::Golden),
        ("Ddx", Op::Ddx),
        ("Ddy", Op::Ddy),
        ("Fwidth", Op::Fwidth),
        ("Time", Op::Time),
        ("SinTime", Op::SinTime),
        ("ViewDirection", Op::ViewDirection),
        ("ScreenPosition", Op::ScreenPosition),
        ("Fresnel", Op::Fresnel),
        ("SurfaceOutput", Op::SurfaceOutput),
        ("VertexOutput", Op::VertexOutput),
        ("LightOutput", Op::LightOutput),
        ("AmbientOutput", Op::AmbientOutput),
        ("PostOutput", Op::PostOutput),
        ("SpawnOutput", Op::SpawnOutput),
        ("UpdateOutput", Op::UpdateOutput),
    ];

    /// The ops that take arguments (what `op: Input("x")` can name).
    pub const ARG_OPS: &'static [&'static str] = &[
        "Input",
        "Property",
        "Const",
        "Swizzle",
        "Cast",
        "Compare",
        "Bitcast",
        "Transform",
        "StaticSwitch",
        "StaticSwitchEnum",
        "Call",
        "Expression",
        "SurfaceValue",
        "LightInput",
        "AmbientInput",
        "Subgraph",
        "SubInput",
        "SubOutput",
        "Attribute",
        "Curve",
        "Gradient",
        "PlayerParam",
    ];

    /// The dimension of the texture a sampling op reads and whether it is the `Level` form (any
    /// stage), or `None` for another op.
    pub fn sample(&self) -> Option<(Dim, bool)> {
        Some(match self {
            Op::SampleTexture2d => (Dim::D2, false),
            Op::SampleTexture2dLevel => (Dim::D2, true),
            Op::SampleTextureCube => (Dim::Cube, false),
            Op::SampleTextureCubeLevel => (Dim::Cube, true),
            Op::SampleTexture3d => (Dim::D3, false),
            Op::SampleTexture3dLevel => (Dim::D3, true),
            Op::SampleTexture2dArray => (Dim::D2Array, false),
            Op::SampleTexture2dArrayLevel => (Dim::D2Array, true),
            _ => return None,
        })
    }

    /// Every op name, for "did you mean".
    pub fn all_names() -> Vec<&'static str> {
        Op::UNIT_OPS
            .iter()
            .map(|(n, _)| *n)
            .chain(Op::ARG_OPS.iter().copied())
            .collect()
    }

    /// `true` for the output nodes (the entry points of the chains).
    pub fn is_output(&self) -> bool {
        matches!(
            self,
            Op::SurfaceOutput
                | Op::VertexOutput
                | Op::LightOutput
                | Op::AmbientOutput
                | Op::SubOutput(_)
                | Op::PostOutput
                | Op::SpawnOutput
                | Op::UpdateOutput
        )
    }

    /// `true` for the nodes that belong to a `Post` graph only.
    pub fn is_post(&self) -> bool {
        matches!(self, Op::PostOutput)
    }

    /// `true` for the nodes that belong to a `Particle` graph only.
    pub fn is_particle(&self) -> bool {
        matches!(
            self,
            Op::SpawnOutput
                | Op::UpdateOutput
                | Op::Attribute(_)
                | Op::Curve(_)
                | Op::Gradient(_)
                | Op::PlayerParam(_)
        )
    }

    /// `true` for the nodes reserved for the light chains (G3).
    pub fn is_light_chain(&self) -> bool {
        matches!(
            self,
            Op::LightOutput
                | Op::AmbientOutput
                | Op::SurfaceValue(_)
                | Op::LightInput(_)
                | Op::AmbientInput(_)
        )
    }
}

/// A space `Transform` converts between.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Space {
    /// The mesh's local space (`vertex()` only: the fragment has no mesh matrix).
    Object,
    /// World space.
    World,
    /// The camera's view space (`-z` forward).
    View,
    /// Clip space (positions only; a `vec4`).
    Clip,
    /// The fragment's tangent space (directions and normals; fragment only).
    Tangent,
}

impl Space {
    /// All spaces.
    pub const ALL: [Space; 5] = [
        Space::Object,
        Space::World,
        Space::View,
        Space::Clip,
        Space::Tangent,
    ];

    /// The space named `s` (`world`; the case does not matter).
    pub fn parse(s: &str) -> Option<Space> {
        Self::ALL
            .into_iter()
            .find(|sp| sp.name().eq_ignore_ascii_case(s))
    }

    /// The name in the file (`World`).
    pub fn name(self) -> &'static str {
        match self {
            Space::Object => "Object",
            Space::World => "World",
            Space::View => "View",
            Space::Clip => "Clip",
            Space::Tangent => "Tangent",
        }
    }
}

/// What a `Transform` converts: a point moves with the translation, a direction does not, a normal
/// follows the inverse transpose and is normalized.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum XKind {
    /// A position.
    Position,
    /// A direction (a vector with no position).
    Direction,
    /// A surface normal.
    Normal,
}

impl XKind {
    /// All kinds.
    pub const ALL: [XKind; 3] = [XKind::Position, XKind::Direction, XKind::Normal];

    /// The name in the file.
    pub fn name(self) -> &'static str {
        match self {
            XKind::Position => "Position",
            XKind::Direction => "Direction",
            XKind::Normal => "Normal",
        }
    }
}

/// A titled set of node ids (editor state; the frame is derived from the members).
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// Title.
    pub title: String,
    /// Member ids.
    pub nodes: Vec<String>,
    /// `Hex("#5b8def")`.
    pub color: Option<String>,
}

/// A sticky note (editor state).
#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    /// Text.
    pub text: String,
    /// Canvas position.
    pub at: (f32, f32),
    /// Canvas size.
    pub size: (f32, f32),
}

/// The thumbnail choices of one node, as the editor saves them (prism-c9z.68): `eye` shows or hides
/// the thumbnail, `size` is `Small` or `Large`, `shape` is `Quad` or `Sphere`. Each is optional:
/// what is not written is the node's default. Editor state, like `at`: it never reaches the
/// compiler.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeView {
    /// The eye: `Some(false)` hides the thumbnail, `Some(true)` shows it.
    pub eye: Option<bool>,
    /// `Small` or `Large`.
    pub size: Option<String>,
    /// `Quad` or `Sphere`.
    pub shape: Option<String>,
}

/// The sizes and shapes the format accepts.
pub const THUMB_SIZES: [&str; 2] = ["Small", "Large"];
/// The shapes the format accepts.
pub const THUMB_SHAPES: [&str; 2] = ["Quad", "Sphere"];

/// The meshes the main preview can draw the material on (prism-az1.9, M5 of the proposal).
pub const PREVIEW_MESHES: [&str; 4] = ["Sphere", "Cube", "Plane", "Torus"];
/// The light presets of the main preview.
pub const PREVIEW_LIGHTS: [&str; 4] = ["Studio", "Sun", "Rim", "Flat"];
/// The backgrounds of the main preview.
pub const PREVIEW_BACKGROUNDS: [&str; 4] = ["Dark", "Light", "Checker", "Gradient"];

/// What the editor remembers about a graph's previews: the light the light nodes' thumbnails and the
/// material sphere are lit by (azimuth and elevation, degrees), the size a thumbnail has unless
/// its node chose its own, and the state of the **main preview** of the graph workspace (U7, M5): the
/// mesh, the light preset, the background and the node pinned on it. Editor state: it never
/// reaches the compiler, and a file without any of it loads as before.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreviewPrefs {
    /// Azimuth and elevation of the light, in degrees.
    pub light: Option<(f32, f32)>,
    /// `Small` or `Large`.
    pub size: Option<String>,
    /// The mesh of the main preview (one of [`PREVIEW_MESHES`]).
    pub mesh: Option<String>,
    /// The light preset of the main preview (one of [`PREVIEW_LIGHTS`]).
    pub lighting: Option<String>,
    /// The background of the main preview (one of [`PREVIEW_BACKGROUNDS`]).
    pub background: Option<String>,
    /// The node whose value the main preview shows ("Pin preview"); `None` shows the material.
    pub pin: Option<String>,
}

impl PreviewPrefs {
    /// Nothing is set (the field is not written).
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}
