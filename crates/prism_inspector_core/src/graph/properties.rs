//! Editing a graph's properties and settings (session G6, prism-c9z.52, c9z.57), as pure
//! functions: the Nodes tab turns what the user does into a [`PropertyPart`] or
//! [`SettingsPart`] and a [`ControlValue`], and these return the property or settings that
//! results, which go out as `SetProperty` and `SetSettings`. Tested with no UI.

use prism_nodes::edit::{PARAM_TYPES, default_lit};
use prism_nodes::{
    Blend, Cull, Dim, LightRef, Lit, Model, NormalSpace, Property, RenderMethod, Settings, Ty, Ui,
};

use super::controls::{ControlKind, ControlValue, kind_of, lit_like};

/// The part of a property a control edits.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PropertyPart {
    /// The default value.
    Default,
    /// The lower end of the UI range of a float param.
    Min,
    /// The upper end of the UI range.
    Max,
    /// The type (an index into [`PARAM_TYPES`] for a param or an instance value; into
    /// [`VARIANT_TYPES`] for a variant).
    Type,
    /// The dimension of a texture (an index into [`Dim::ALL`]).
    Dim,
    /// A texture is optional (`Option<Handle<Image>>` on a typed host).
    Optional,
    /// The variants of an enum: `Low, Medium, High` (empty makes it a plain variant).
    Values,
    /// The members a `Global` graph reads: `wind_strength: F32, wind_dir: Vec3`.
    Members,
}

/// Reads `name: Type, name: Type` (the members of a `Global`, the ports of a subgraph, the
/// attributes of a particle layout). `None` when a name is not a valid identifier, is repeated, or
/// a type is not one the format knows.
pub fn parse_named_types(text: &str) -> Option<Vec<(String, Ty)>> {
    let mut out: Vec<(String, Ty)> = Vec::new();
    for item in text.split(',').map(str::trim).filter(|i| !i.is_empty()) {
        let (name, ty) = item.split_once(':')?;
        let (name, ty) = (name.trim(), Ty::parse(ty.trim())?);
        if prism_nodes::edit::valid_property_name(name).is_err()
            || out.iter().any(|(n, _)| n == name)
        {
            return None;
        }
        out.push((name.to_string(), ty));
    }
    Some(out)
}

/// The text [`parse_named_types`] reads.
pub fn format_named_types<'a>(items: impl IntoIterator<Item = (&'a str, Ty)>) -> String {
    items
        .into_iter()
        .map(|(n, t)| format!("{n}: {}", t.name()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Which list of a graph's `kind` a control edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PortList {
    /// The inputs of a `kind: Subgraph`.
    Inputs,
    /// The outputs of a `kind: Subgraph`.
    Outputs,
    /// The attributes of a `kind: Particle`.
    Attributes,
}

impl PortList {
    /// The label of the control.
    pub fn label(self) -> &'static str {
        match self {
            PortList::Inputs => "inputs",
            PortList::Outputs => "outputs",
            PortList::Attributes => "attributes",
        }
    }

    /// The lists the kind of `graph` has.
    pub fn of(graph: &prism_nodes::Graph) -> &'static [PortList] {
        match graph.kind {
            prism_nodes::Kind::Subgraph { .. } => &[PortList::Inputs, PortList::Outputs],
            prism_nodes::Kind::Particle { .. } => &[PortList::Attributes],
            _ => &[],
        }
    }

    /// The list in `kind`, as `name: Type` items.
    pub fn items(self, kind: &prism_nodes::Kind) -> Option<Vec<(&str, Ty)>> {
        use prism_nodes::Kind;
        fn ports(v: &[prism_nodes::SubPort]) -> Vec<(&str, Ty)> {
            v.iter().map(|p| (p.name.as_str(), p.ty)).collect()
        }
        Some(match (self, kind) {
            (PortList::Inputs, Kind::Subgraph { inputs, .. }) => ports(inputs),
            (PortList::Outputs, Kind::Subgraph { outputs, .. }) => ports(outputs),
            (PortList::Attributes, Kind::Particle { attributes, .. }) => ports(attributes),
            _ => return None,
        })
    }

    /// `kind` with this list replaced by `text`, or `None` when the text does not read or the
    /// kind has no such list.
    pub fn edit(self, kind: &prism_nodes::Kind, text: &str) -> Option<prism_nodes::Kind> {
        use prism_nodes::{Kind, SubPort};
        let new: Vec<SubPort> = parse_named_types(text)?
            .into_iter()
            .map(|(name, ty)| SubPort { name, ty })
            .collect();
        Some(match (self, kind.clone()) {
            (PortList::Inputs, Kind::Subgraph { outputs, .. }) => Kind::Subgraph {
                inputs: new,
                outputs,
            },
            (PortList::Outputs, Kind::Subgraph { inputs, .. }) => Kind::Subgraph {
                inputs,
                outputs: new,
            },
            (PortList::Attributes, Kind::Particle { layout, .. }) => Kind::Particle {
                layout,
                attributes: new,
            },
            _ => return None,
        })
    }
}

/// The types a variant can have.
pub const VARIANT_TYPES: [Ty; 3] = [Ty::BOOL, Ty::U32, Ty::I32];

/// The default of a property as a control, when it has one.
pub fn default_control(p: &Property) -> Option<ControlKind> {
    match p {
        Property::Param { default, ui, .. } => kind_of(default, ui.map(|Ui::Range(a, b)| (a, b))),
        Property::Instance { default, .. } => kind_of(default, None),
        Property::Variant {
            values, default, ..
        } => {
            if values.is_empty() {
                kind_of(default, None)
            } else {
                let i = match default {
                    Lit::U32(i) => *i as usize,
                    _ => 0,
                };
                Some(ControlKind::Choice {
                    options: values.clone(),
                    selected: Some(i.min(values.len() - 1)),
                })
            }
        }
        _ => None,
    }
}

fn valid_variant_name(n: &str) -> bool {
    let mut c = n.chars();
    c.next().is_some_and(|f| f.is_ascii_alphabetic())
        && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `p` with `part` set to `v`; `None` when the value does not fit that part of that property
/// (a number for a text part, a vector for the wrong width, repeated or invalid variant names).
pub fn edit_property(p: &Property, part: PropertyPart, v: ControlValue) -> Option<Property> {
    let mut p = p.clone();
    match (&mut p, part, v) {
        (
            Property::Param { default, .. } | Property::Instance { default, .. },
            PropertyPart::Default,
            v,
        ) => {
            *default = lit_like(default, &v)?;
        }
        (
            Property::Param { ui, ty, .. },
            part @ (PropertyPart::Min | PropertyPart::Max),
            ControlValue::Number(x),
        ) => {
            if *ty != Ty::F32 || !x.is_finite() {
                return None;
            }
            let Ui::Range(a, b) = ui.unwrap_or(Ui::Range(0.0, 1.0));
            let (a, b) = if part == PropertyPart::Min {
                (x, b.max(x))
            } else {
                (a.min(x), x)
            };
            *ui = Some(Ui::Range(a, b));
        }
        (
            Property::Param {
                ty, default, ui, ..
            },
            PropertyPart::Type,
            ControlValue::Choice(i),
        ) => {
            let new = *PARAM_TYPES.get(i)?;
            if new != *ty {
                *ty = new;
                *default = default_lit(new);
                // A range is a float's.
                *ui = None;
            }
        }
        (Property::Instance { ty, default, .. }, PropertyPart::Type, ControlValue::Choice(i)) => {
            let new = *PARAM_TYPES.get(i)?;
            if new != *ty {
                *ty = new;
                *default = default_lit(new);
            }
        }
        (Property::Texture { dim, .. }, PropertyPart::Dim, ControlValue::Choice(i)) => {
            *dim = *Dim::ALL.get(i)?;
        }
        (Property::Texture { optional, .. }, PropertyPart::Optional, ControlValue::Bool(b)) => {
            *optional = b;
        }
        (
            Property::Variant {
                ty,
                values,
                default,
                ..
            },
            PropertyPart::Default,
            v,
        ) => {
            if values.is_empty() {
                *default = lit_like(default, &v)?;
            } else {
                let ControlValue::Choice(i) = v else {
                    return None;
                };
                if i >= values.len() {
                    return None;
                }
                *default = Lit::U32(i as u32);
                *ty = Ty::U32;
            }
        }
        (
            Property::Variant {
                ty,
                values,
                default,
                ..
            },
            PropertyPart::Type,
            ControlValue::Choice(i),
        ) => {
            let new = *VARIANT_TYPES.get(i)?;
            *ty = new;
            values.clear();
            *default = default_lit(new);
        }
        (
            Property::Variant {
                ty,
                values,
                default,
                ..
            },
            PropertyPart::Values,
            ControlValue::Text(t),
        ) => {
            let names: Vec<String> = t
                .split(',')
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty())
                .collect();
            if names.iter().any(|n| !valid_variant_name(n)) {
                return None;
            }
            let mut seen = std::collections::BTreeSet::new();
            if !names.iter().all(|n| seen.insert(n.clone())) {
                return None;
            }
            if names.is_empty() {
                *values = Vec::new();
                *ty = Ty::BOOL;
                *default = Lit::Bool(false);
            } else {
                let keep = match default {
                    Lit::U32(i) if (*i as usize) < names.len() => *i,
                    _ => 0,
                };
                *values = names;
                *ty = Ty::U32;
                *default = Lit::U32(keep);
            }
        }
        (Property::Global { fields, .. }, PropertyPart::Members, ControlValue::Text(t)) => {
            let members = parse_named_types(&t)?;
            // A global's members are scalars and vectors.
            if members
                .iter()
                .any(|(_, ty)| ty.is_texture() || ty.width().is_none())
            {
                return None;
            }
            *fields = members;
        }
        _ => return None,
    }
    Some(p)
}

/// The lighting models the settings editor offers, in the order of [`SettingsPart::Model`].
pub const MODELS: [&str; 7] = [
    "Lit", "Unlit", "Toon", "Foliage", "Cloth", "Custom", "Graph",
];
/// The blend modes, in the order of [`SettingsPart::Blend`].
pub const BLENDS: [&str; 7] = [
    "Opaque",
    "Masked",
    "AlphaBlend",
    "Premultiplied",
    "Additive",
    "Multiply",
    "AlphaToCoverage",
];
/// The culled faces.
pub const CULLS: [&str; 3] = ["Back", "Front", "None"];
/// The opaque render paths.
pub const RENDER_METHODS: [&str; 3] = ["Auto", "Forward", "Deferred"];
/// The spaces of the surface normal.
pub const NORMAL_SPACES: [&str; 2] = ["Tangent", "World"];

/// The index of the model in [`MODELS`].
pub fn model_index(m: &Model) -> usize {
    match m {
        Model::Lit => 0,
        Model::Unlit => 1,
        Model::Toon => 2,
        Model::Foliage => 3,
        Model::Cloth => 4,
        Model::Custom => 5,
        Model::Graph(_) => 6,
    }
}

/// The index of the blend in [`BLENDS`].
pub fn blend_index(b: &Blend) -> usize {
    match b {
        Blend::Opaque => 0,
        Blend::Masked(_) => 1,
        Blend::AlphaBlend => 2,
        Blend::Premultiplied => 3,
        Blend::Additive => 4,
        Blend::Multiply => 5,
        Blend::AlphaToCoverage => 6,
    }
}

/// The part of the settings a control edits.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SettingsPart {
    /// The lighting model (an index into [`MODELS`]).
    Model,
    /// The shared light graph of `model: Graph("path")` (`Choice(0)` is this graph's own chains;
    /// `i` is the `i`-th light graph of `light_graphs` given to [`edit_settings`]).
    LightGraph,
    /// The hand-written light module of `model: Custom` (`Choice(0)` none; `i` the `i`-th of
    /// `light_modules`).
    LightModule,
    /// The blend (an index into [`BLENDS`]).
    Blend,
    /// The cutoff of `Masked`.
    Cutoff,
    /// The culled face.
    Cull,
    /// `double_sided`.
    DoubleSided,
    /// `prepass`.
    Prepass,
    /// `shadows`.
    Shadows,
    /// `oit`.
    Oit,
    /// `reads_scene_color`.
    ReadsSceneColor,
    /// `fog`.
    Fog,
    /// `depth_write`.
    DepthWrite,
    /// `depth_test`.
    DepthTest,
    /// The opaque render path.
    RenderMethod,
    /// `sort_bias`.
    SortBias,
    /// A PBR feature (`clearcoat`, `anisotropy`, `transmission`, `subsurface`).
    Feature(&'static str),
    /// The space of the normal.
    NormalSpace,
}

/// `s` with `part` set to `v`. `light_graphs` and `light_modules` are the asset paths the
/// pickers list (the `kind: Light` graphs and the hand-written light modules found).
pub fn edit_settings(
    s: &Settings,
    part: SettingsPart,
    v: ControlValue,
    light_graphs: &[String],
    light_modules: &[String],
) -> Option<Settings> {
    let mut s = s.clone();
    let b = |v: &ControlValue| match v {
        ControlValue::Bool(b) => Some(*b),
        _ => None,
    };
    match (part, &v) {
        (SettingsPart::Model, ControlValue::Choice(i)) => {
            s.model = match i {
                0 => Model::Lit,
                1 => Model::Unlit,
                2 => Model::Toon,
                3 => Model::Foliage,
                4 => Model::Cloth,
                5 => Model::Custom,
                6 => match &s.model {
                    Model::Graph(p) => Model::Graph(p.clone()),
                    _ => Model::Graph(None),
                },
                _ => return None,
            }
        }
        (SettingsPart::LightGraph, ControlValue::Choice(i)) => {
            s.model = Model::Graph(match i {
                0 => None,
                i => Some(light_graphs.get(i - 1)?.clone()),
            })
        }
        (SettingsPart::LightModule, ControlValue::Choice(i)) => {
            s.light = match i {
                0 => None,
                i => Some(LightRef::Wesl(light_modules.get(i - 1)?.clone())),
            };
            if s.light.is_some() {
                s.model = Model::Custom;
            }
        }
        (SettingsPart::Blend, ControlValue::Choice(i)) => {
            let cutoff = match s.blend {
                Blend::Masked(c) => c,
                _ => 0.5,
            };
            s.blend = match i {
                0 => Blend::Opaque,
                1 => Blend::Masked(cutoff),
                2 => Blend::AlphaBlend,
                3 => Blend::Premultiplied,
                4 => Blend::Additive,
                5 => Blend::Multiply,
                6 => Blend::AlphaToCoverage,
                _ => return None,
            }
        }
        (SettingsPart::Cutoff, ControlValue::Number(x)) => {
            if !matches!(s.blend, Blend::Masked(_)) || !x.is_finite() {
                return None;
            }
            s.blend = Blend::Masked(x.clamp(0.0, 1.0));
        }
        (SettingsPart::Cull, ControlValue::Choice(i)) => {
            s.cull = *[Cull::Back, Cull::Front, Cull::None].get(*i)?;
        }
        (SettingsPart::DoubleSided, _) => s.double_sided = b(&v)?,
        (SettingsPart::Prepass, _) => s.prepass = b(&v)?,
        (SettingsPart::Shadows, _) => s.shadows = b(&v)?,
        (SettingsPart::Oit, _) => s.oit = b(&v)?,
        (SettingsPart::ReadsSceneColor, _) => s.reads_scene_color = b(&v)?,
        (SettingsPart::Fog, _) => s.fog = b(&v)?,
        (SettingsPart::DepthWrite, _) => s.depth_write = b(&v)?,
        (SettingsPart::DepthTest, _) => s.depth_test = b(&v)?,
        (SettingsPart::RenderMethod, ControlValue::Choice(i)) => {
            s.render_method = *[
                RenderMethod::Auto,
                RenderMethod::Forward,
                RenderMethod::Deferred,
            ]
            .get(*i)?;
        }
        (SettingsPart::SortBias, ControlValue::Number(x)) => {
            if !x.is_finite() {
                return None;
            }
            s.sort_bias = *x;
        }
        (SettingsPart::Feature(name), _) => {
            let on = b(&v)?;
            match name {
                "clearcoat" => s.features.clearcoat = on,
                "anisotropy" => s.features.anisotropy = on,
                "transmission" => s.features.transmission = on,
                "subsurface" => s.features.subsurface = on,
                _ => return None,
            }
        }
        (SettingsPart::NormalSpace, ControlValue::Choice(i)) => {
            s.normal_space = *[NormalSpace::Tangent, NormalSpace::World].get(*i)?;
        }
        _ => return None,
    }
    Some(s)
}
