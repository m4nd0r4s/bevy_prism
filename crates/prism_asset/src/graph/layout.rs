//! From a graph's properties and settings to a dynamic material's layout (proposal §2.9): the
//! [`GraphSeed`] a `.mat.ron` with `graph:` (or a `.pgraph` itself) starts from.

use bevy::prelude::*;
use prism_material::material::{Blend, Cull, RenderMethod, ShadingModel, SurfaceFeatures};
use prism_nodes::{Graph, Lit, Property, Ty, Ui};

use crate::dynamic::{GraphSeed, SurfaceTextureDim, intern_variants};
use crate::error::MatError;
use crate::value::{MatType, MatValue};

fn at(path: &str, src: prism_nodes::Src, message: String) -> MatError {
    MatError::At {
        file: path.to_string(),
        line: src.line.max(1) as usize,
        col: src.col.max(1) as usize,
        message,
    }
}

fn mat_type(ty: Ty) -> Option<MatType> {
    Some(match ty {
        Ty::F32 => MatType::F32,
        Ty::U32 => MatType::U32,
        Ty::I32 => MatType::I32,
        Ty::VEC2 => MatType::Vec2,
        Ty::VEC3 => MatType::Vec3,
        Ty::VEC4 => MatType::Vec4,
        Ty::Color => MatType::Color,
        Ty::Mat(4) => MatType::Mat4,
        _ => return None,
    })
}

fn mat_value(ty: Ty, l: &Lit) -> Option<MatValue> {
    let v = |i: usize| match l {
        Lit::Vec(v) => v.get(i).copied(),
        Lit::Rgba(v) => v.get(i).copied(),
        _ => None,
    };
    Some(match (ty, l) {
        (Ty::F32, Lit::F32(x)) => MatValue::F32(*x),
        (Ty::U32, Lit::U32(x)) => MatValue::U32(*x),
        (Ty::I32, Lit::I32(x)) => MatValue::I32(*x),
        (Ty::VEC2, _) => MatValue::Vec2(Vec2::new(v(0)?, v(1)?)),
        (Ty::VEC3, _) => MatValue::Vec3(Vec3::new(v(0)?, v(1)?, v(2)?)),
        (Ty::VEC4, _) => MatValue::Vec4(Vec4::new(v(0)?, v(1)?, v(2)?, v(3)?)),
        (Ty::Color, _) => MatValue::Color(LinearRgba::new(v(0)?, v(1)?, v(2)?, v(3)?)),
        (Ty::Mat(4), Lit::Mat4(m)) => MatValue::Mat4(Mat4::from_cols_array(m)),
        _ => return None,
    })
}

fn blend(b: prism_nodes::Blend) -> Blend {
    use prism_nodes::Blend as B;
    match b {
        B::Opaque => Blend::Opaque,
        B::Masked(c) => Blend::Masked(c),
        B::AlphaBlend => Blend::AlphaBlend,
        B::Premultiplied => Blend::Premultiplied,
        B::Additive => Blend::Additive,
        B::Multiply => Blend::Multiply,
        B::AlphaToCoverage => Blend::AlphaToCoverage,
    }
}

impl GraphSeed {
    /// The layout of `g`, read from `path`. A graph with a host does not own a layout (it is a
    /// typed material's shader). A graph with no `name` is named after the file.
    pub fn from_graph(g: &Graph, path: &str) -> Result<Self, MatError> {
        if let Some(host) = &g.host {
            return Err(MatError::Other(format!(
                "{path}: the graph has `host: \"{host}\"`: the Rust type `{host}` owns its layout. \
                 Use the graph as that type's shader (`#[material(shader = \"{path}\")]`), or set \
                 `host: None` to make a material of its own"
            )));
        }
        if !matches!(g.kind, prism_nodes::Kind::Surface) {
            let how = match g.kind {
                prism_nodes::Kind::Light => {
                    format!("a material uses it with `model: Graph(\"{path}\")`")
                }
                prism_nodes::Kind::Subgraph { .. } => {
                    format!("a graph uses it as a `Subgraph(\"{path}\")` node")
                }
                _ => "a post effect or a particle module is a typed host: use the graph as its shader (`#[post(shader = \"..\")]`, `#[particles(shader = \"..\")]`)".to_string(),
            };
            return Err(MatError::Other(format!(
                "{path}: a `kind: {}` graph is not a material: {how}",
                g.kind.name()
            )));
        }
        let mut seed = GraphSeed {
            path: path.to_string(),
            name: if g.name.is_empty() {
                prism_nodes::default_name(path)
            } else {
                g.name.clone()
            },
            params: Vec::new(),
            textures: Vec::new(),
            variants: Vec::new(),
            instances: Vec::new(),
            globals: Vec::new(),
            ui: Vec::new(),
            model: match &g.settings.model {
                prism_nodes::Model::Lit => ShadingModel::Lit,
                prism_nodes::Model::Unlit => ShadingModel::Unlit,
                prism_nodes::Model::Toon => ShadingModel::Toon,
                prism_nodes::Model::Foliage => ShadingModel::Foliage,
                prism_nodes::Model::Cloth => ShadingModel::Cloth,
                // `light()` is hand-written (`Custom`, forwarded to) or authored as nodes (`Graph`).
                prism_nodes::Model::Custom | prism_nodes::Model::Graph(_) => ShadingModel::Custom,
            },
            cull: match g.settings.cull {
                prism_nodes::Cull::Back => Cull::Back,
                prism_nodes::Cull::Front => Cull::Front,
                prism_nodes::Cull::None => Cull::None,
            },
            blend: blend(g.settings.blend),
            double_sided: g.settings.double_sided,
            flags: [
                g.settings.reads_scene_color,
                g.settings.prepass,
                g.settings.shadows,
                g.settings.oit,
            ],
            fog: g.settings.fog,
            depth_write: g.settings.depth_write,
            depth_test: g.settings.depth_test,
            render_method: match g.settings.render_method {
                prism_nodes::RenderMethod::Auto => RenderMethod::Auto,
                prism_nodes::RenderMethod::Forward => RenderMethod::Forward,
                prism_nodes::RenderMethod::Deferred => RenderMethod::Deferred,
            },
            sort_bias: g.settings.sort_bias,
            features: SurfaceFeatures {
                clearcoat: g.settings.features.clearcoat,
                anisotropy: g.settings.features.anisotropy,
                transmission: g.settings.features.transmission,
                subsurface: g.settings.features.subsurface,
            },
        };
        for p in &g.properties {
            match p {
                Property::Param {
                    name,
                    ty,
                    default,
                    ui,
                    src,
                } => {
                    let Some(mt) = mat_type(*ty) else {
                        return Err(at(
                            path,
                            *src,
                            format!(
                                "param `{name}`: a `{}` cannot go in a dynamic material's uniform \
                                 (`F32`, `U32`, `I32`, `Vec2`, `Vec3`, `Vec4`, `Color` and `Mat4` can)",
                                ty.name()
                            ),
                        ));
                    };
                    let value = mat_value(*ty, default).ok_or_else(|| {
                        at(
                            path,
                            *src,
                            format!("param `{name}`: the default does not fit `{}`", ty.name()),
                        )
                    })?;
                    seed.params.push((name.clone(), mt, value));
                    if let Some(Ui::Range(a, b)) = ui {
                        seed.ui.push((name.clone(), (f64::from(*a), f64::from(*b))));
                    }
                }
                Property::Texture { name, dim, .. } => {
                    seed.textures.push((
                        name.clone(),
                        match dim {
                            prism_nodes::Dim::D2 => SurfaceTextureDim::D2,
                            prism_nodes::Dim::D3 => SurfaceTextureDim::D3,
                            prism_nodes::Dim::Cube => SurfaceTextureDim::Cube,
                            prism_nodes::Dim::D2Array => SurfaceTextureDim::D2Array,
                        },
                    ));
                }
                Property::Variant {
                    name,
                    ty,
                    values,
                    default,
                    src,
                } => {
                    if !values.is_empty() {
                        let Lit::U32(i) = default else {
                            return Err(at(path, *src, format!("variant `{name}`: bad default")));
                        };
                        let Some(v) = values.get(*i as usize) else {
                            return Err(at(path, *src, format!("variant `{name}`: bad default")));
                        };
                        seed.variants.push((
                            name.clone(),
                            MatType::Enum(intern_variants(values)),
                            MatValue::Enum(v.clone()),
                        ));
                        continue;
                    }
                    let mt = mat_type(*ty).filter(|t| matches!(t, MatType::U32 | MatType::I32));
                    let value = match (default, mt) {
                        (Lit::Bool(b), _) => (MatType::Bool, MatValue::Bool(*b)),
                        (l, Some(t)) => match mat_value(*ty, l) {
                            Some(v) => (t, v),
                            None => {
                                return Err(at(
                                    path,
                                    *src,
                                    format!("variant `{name}`: bad default"),
                                ));
                            }
                        },
                        _ => return Err(at(path, *src, format!("variant `{name}`: bad default"))),
                    };
                    seed.variants.push((name.clone(), value.0, value.1));
                }
                Property::Instance {
                    name,
                    ty,
                    default,
                    src,
                } => {
                    let Some(mt) = mat_type(*ty) else {
                        return Err(at(
                            path,
                            *src,
                            format!(
                                "instance `{name}`: a `{}` cannot go in the instance array",
                                ty.name()
                            ),
                        ));
                    };
                    let value = mat_value(*ty, default).ok_or_else(|| {
                        at(
                            path,
                            *src,
                            format!(
                                "instance `{name}`: the default does not fit `{}`",
                                ty.name()
                            ),
                        )
                    })?;
                    seed.instances.push((name.clone(), mt, value));
                }
                Property::Global { name, .. } => {
                    seed.globals.push(name.clone());
                }
                // Curves and gradients are the tables of a particle module: a surface graph has
                // none (the compiler reports it where it is read).
                Property::Curve { name, src, .. } | Property::Gradient { name, src } => {
                    return Err(at(
                        path,
                        *src,
                        format!(
                            "`{name}` is a particle table: a material has no curves or gradients"
                        ),
                    ));
                }
            }
        }
        Ok(seed)
    }
}
