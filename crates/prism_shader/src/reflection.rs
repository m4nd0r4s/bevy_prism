//! Reflection do módulo **composto** (WESL → WGSL → naga) e mapeamento de erros para o `.wesl`
//! original (spike H, `docs/phase-1-design.md` §3).

use std::ops::Range;

use bevy::asset::AssetId;
use bevy::prelude::*;
use prism_bevy_compat::shader::{
    self as compat, ComposeError, Composition, ShaderDefVal, TextureFormat, naga, wesl,
};
use wesl::sourcemap::{BasicSourceMap, SourceMap};
use wesl::syntax::{DeclarationKind, GlobalDeclaration, ModulePath, TranslationUnit};

use crate::diagnostic::{ShaderDiagnostic, SourceLocation, did_you_mean};

/// Código dos diagnósticos de import de módulo inexistente.
pub const MISSING_IMPORT: &str = "prism::missing_import";
/// Código dos diagnósticos de incompatibilidade Rust↔shader num binding.
pub const BINDING_MISMATCH: &str = "prism::binding";

/// Resultado da reflection de um shader composto com um conjunto de `shader_defs`.
///
/// Reflete o que o pipeline **de fato usa**: a composição do Bevy remove (strip) o que não é
/// alcançável a partir dos entry points, então bindings e overrides não usados não aparecem
/// aqui (ver [`ShaderReflection::stripped_bindings`]).
#[derive(Clone, Debug, Default)]
pub struct ShaderReflection {
    /// Bindings de recursos (`@group/@binding`).
    pub bindings: Vec<BindingInfo>,
    /// Entry points.
    pub entry_points: Vec<EntryPointInfo>,
    /// Constantes `override`.
    pub overrides: Vec<OverrideInfo>,
    /// Structs, com offsets e tamanhos dos membros (layout do naga).
    pub structs: Vec<StructInfo>,
    /// Nomes de `var`s com `@binding` declarados nos módulos compostos mas removidos pelo strip.
    pub stripped_bindings: Vec<String>,
    /// WGSL composto (o mesmo que o Bevy entrega ao wgpu).
    pub wgsl: String,
}

/// Um binding de recurso.
#[derive(Clone, Debug, PartialEq)]
pub struct BindingInfo {
    /// Grupo (`@group`), já resolvido (inclui `constants::X`).
    pub group: u32,
    /// Slot (`@binding`).
    pub binding: u32,
    /// Nome original (desmangled), ex.: `boids`.
    pub name: String,
    /// Módulo de origem, ex.: `Some("game::bindings")`; `None` para o shader raiz.
    pub module: Option<String>,
    /// Nome no WGSL composto, ex.: `game_bindings_boids`.
    pub composed_name: String,
    /// Tipo de recurso.
    pub kind: BindingKind,
    /// Tipo WGSL com nomes desmangled, ex.: `array<Boid>`.
    pub ty: String,
    /// Tamanho em bytes do tipo (`None` para arrays de tamanho dinâmico e recursos opacos).
    /// Para um struct terminado em array dinâmico, é o tamanho mínimo.
    pub size: Option<u64>,
    /// Stride do array (de topo, ou do array dinâmico final de um struct).
    pub stride: Option<u64>,
    /// Posição da declaração no arquivo original.
    pub location: Option<SourceLocation>,
}

/// Tipo de recurso de um binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BindingKind {
    /// `var<uniform>`.
    Uniform,
    /// `var<storage, ...>`.
    Storage {
        /// `true` para `var<storage, read>`.
        read_only: bool,
    },
    /// `texture_storage_*`.
    StorageTexture {
        /// Formato dos texels.
        format: TextureFormat,
        /// Acesso declarado.
        access: StorageAccess,
        /// Dimensão.
        dim: Dim,
    },
    /// Textura amostrada (`texture_2d<f32>`, `texture_depth_2d`, ...).
    Texture {
        /// Dimensão.
        dim: Dim,
        /// Tipo de amostra.
        sample: SampleKind,
        /// Textura multisample.
        multisampled: bool,
    },
    /// `sampler`.
    Sampler {
        /// `true` para `sampler_comparison`.
        comparison: bool,
    },
    /// Outro recurso (ex.: acceleration structure, textura externa).
    Other,
}

/// Acesso de uma storage texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageAccess {
    /// `read`.
    ReadOnly,
    /// `write`.
    WriteOnly,
    /// `read_write`.
    ReadWrite,
    /// `atomic`.
    Atomic,
}

/// Dimensão de uma textura.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dim {
    /// 1D.
    D1,
    /// 2D.
    D2,
    /// Array 2D.
    D2Array,
    /// 3D.
    D3,
    /// Cube map.
    Cube,
    /// Array de cube maps.
    CubeArray,
}

/// Tipo das amostras de uma textura amostrada.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleKind {
    /// `f32`.
    Float,
    /// `i32`.
    Sint,
    /// `u32`.
    Uint,
    /// Textura de profundidade.
    Depth,
}

/// Estágio de um entry point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stage {
    /// `@vertex`.
    Vertex,
    /// `@fragment`.
    Fragment,
    /// `@compute`.
    Compute,
    /// `@task`.
    Task,
    /// `@mesh`.
    Mesh,
    /// Outros estágios (ray tracing).
    Other,
}

/// Um entry point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryPointInfo {
    /// Nome da função.
    pub name: String,
    /// Estágio.
    pub stage: Stage,
    /// `@workgroup_size` (`[0, 0, 0]` fora de compute/task/mesh). Uma dimensão dada por uma
    /// constante `override` aparece como `0` aqui; ver [`Self::workgroup_size_overrides`].
    pub workgroup_size: [u32; 3],
    /// Para cada dimensão de `@workgroup_size` dada por uma constante `override`, o nome dela
    /// (ex.: `@workgroup_size(WG)` → `[Some("WG"), None, None]`). Uma expressão mais complexa
    /// que uma referência direta aparece como `Some("?")`.
    pub workgroup_size_overrides: [Option<String>; 3],
}

impl EntryPointInfo {
    /// Resolve o `@workgroup_size` com os valores das constantes `override` dados (os do
    /// pipeline) e, na falta deles, com os padrões declarados em `overrides`.
    ///
    /// Devolve `Err` com a mensagem se alguma dimensão não puder ser resolvida.
    pub fn resolve_workgroup_size(
        &self,
        constants: &[(String, f64)],
        overrides: &[OverrideInfo],
    ) -> Result<[u32; 3], String> {
        let mut out = self.workgroup_size;
        for (dim, ov) in self.workgroup_size_overrides.iter().enumerate() {
            let Some(name) = ov else { continue };
            let value = constants
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| *v)
                .or_else(|| {
                    overrides
                        .iter()
                        .find(|o| &o.name == name)
                        .and_then(|o| o.default)
                });
            match value {
                Some(v) if v >= 1.0 && v.fract() == 0.0 && v <= f64::from(u32::MAX) => {
                    out[dim] = v as u32;
                }
                Some(v) => {
                    return Err(format!(
                        "`@workgroup_size` de `{}`: valor inválido {v} para `{name}`",
                        self.name
                    ));
                }
                None => {
                    return Err(format!(
                        "`@workgroup_size` de `{}`: não consigo resolver `{name}` (dê um valor à \
                         constante override ou use um literal)",
                        self.name
                    ));
                }
            }
        }
        Ok(out)
    }
}

/// Uma constante `override`.
#[derive(Clone, Debug, PartialEq)]
pub struct OverrideInfo {
    /// Nome original.
    pub name: String,
    /// `@id(N)`, se houver.
    pub id: Option<u16>,
    /// Tipo WGSL.
    pub ty: String,
    /// `true` se tem valor padrão.
    pub has_default: bool,
    /// Valor padrão, se for um literal (ou uma referência a outra constante com literal).
    pub default: Option<f64>,
}

/// Um struct e o seu layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructInfo {
    /// Nome original (desmangled).
    pub name: String,
    /// Módulo de origem (`None` para o shader raiz).
    pub module: Option<String>,
    /// Tamanho em bytes.
    pub size: u64,
    /// Alinhamento em bytes.
    pub align: u64,
    /// Membros.
    pub members: Vec<MemberInfo>,
}

/// Um membro de struct.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberInfo {
    /// Nome.
    pub name: String,
    /// Tipo WGSL (desmangled).
    pub ty: String,
    /// Offset em bytes.
    pub offset: u64,
    /// Tamanho em bytes.
    pub size: u64,
    /// Alinhamento em bytes.
    pub align: u64,
}

impl ShaderReflection {
    /// Binding pelo nome original (`boids`) ou pelo nome composto (`game_bindings_boids`).
    pub fn binding(&self, name: &str) -> Option<&BindingInfo> {
        self.bindings
            .iter()
            .find(|b| b.name == name || b.composed_name == name)
    }

    /// Binding em `(group, binding)`.
    pub fn binding_at(&self, group: u32, binding: u32) -> Option<&BindingInfo> {
        self.bindings
            .iter()
            .find(|b| b.group == group && b.binding == binding)
    }

    /// Entry point pelo nome.
    pub fn entry_point(&self, name: &str) -> Option<&EntryPointInfo> {
        self.entry_points.iter().find(|e| e.name == name)
    }

    /// Struct pelo nome original.
    pub fn struct_named(&self, name: &str) -> Option<&StructInfo> {
        self.structs.iter().find(|s| s.name == name)
    }

    /// Como [`binding`](Self::binding), mas devolve um diagnóstico quando o nome não existe:
    /// um **aviso** se o binding foi declarado e removido pelo strip (não usado pelo shader),
    /// senão um **erro** com sugestão "você quis dizer" (distância de edição).
    pub fn require_binding(&self, name: &str) -> Result<&BindingInfo, ShaderDiagnostic> {
        if let Some(b) = self.binding(name) {
            return Ok(b);
        }
        if self.stripped_bindings.iter().any(|s| s == name) {
            return Err(ShaderDiagnostic::warning(format!(
                "o binding `{name}` é declarado mas não é usado por nenhum entry point"
            ))
            .with_code(BINDING_MISMATCH)
            .with_note("a composição do Bevy remove (strip) declarações não alcançáveis")
            .with_help("use o binding no shader ou remova-o do lado Rust"));
        }
        let mut d = ShaderDiagnostic::error(format!("o shader não tem binding `{name}`"))
            .with_code(BINDING_MISMATCH);
        let names = self.bindings.iter().map(|b| b.name.as_str());
        if let Some(s) = did_you_mean(
            name,
            names.chain(self.stripped_bindings.iter().map(String::as_str)),
        ) {
            d = d.with_help(format!("você quis dizer `{s}`?"));
        } else if !self.bindings.is_empty() {
            let list: Vec<_> = self
                .bindings
                .iter()
                .map(|b| format!("`{}`", b.name))
                .collect();
            d = d.with_note(format!("bindings do shader: {}", list.join(", ")));
        }
        Err(d)
    }
}

/// Opções de [`reflect_with`].
#[derive(Clone, Debug)]
pub struct ReflectOptions {
    /// Capacidades usadas na validação do naga. Para rejeitar o mesmo que o device, use as
    /// capacidades derivadas das features do `RenderDevice`. Padrão: todas.
    pub capabilities: naga::valid::Capabilities,
}

impl Default for ReflectOptions {
    fn default() -> Self {
        Self {
            capabilities: naga::valid::Capabilities::all(),
        }
    }
}

/// Compõe o shader (mesmo resolver e opções do Bevy) com os `shader_defs` dados, valida com o
/// naga e extrai a reflection.
///
/// Os erros vêm como [`ShaderDiagnostic`] apontando para o arquivo/linha **originais**.
pub fn reflect(
    shaders: &Assets<Shader>,
    shader: &Handle<Shader>,
    shader_defs: &[ShaderDefVal],
) -> Result<ShaderReflection, ShaderDiagnostic> {
    reflect_with(
        shaders,
        shader.id(),
        shader_defs,
        &ReflectOptions::default(),
    )
}

/// Variante de [`reflect`] com `AssetId` e [`ReflectOptions`].
pub fn reflect_with(
    shaders: &Assets<Shader>,
    id: AssetId<Shader>,
    shader_defs: &[ShaderDefVal],
    options: &ReflectOptions,
) -> Result<ShaderReflection, ShaderDiagnostic> {
    let composition =
        compat::compose(shaders, id, shader_defs).map_err(|e| compose_diagnostic(e, shaders))?;
    reflect_composition(&composition, options)
}

/// Reflection a partir de uma composição já feita.
pub fn reflect_composition(
    composition: &Composition,
    options: &ReflectOptions,
) -> Result<ShaderReflection, ShaderDiagnostic> {
    let mapper = Mapper::new(composition);
    let wgsl = &composition.wgsl;
    let module = naga::front::wgsl::parse_str(wgsl).map_err(|e| mapper.parse_error(&e))?;
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), options.capabilities)
        .validate(&module)
        .map_err(|e| mapper.validation_error(&e))?;
    let mut layouter = naga::proc::Layouter::default();
    layouter.update(module.to_ctx()).map_err(|e| {
        ShaderDiagnostic::error(format!("falha no layout do naga: {e}"))
            .with_file(composition.main_display.clone())
    })?;
    Ok(extract(&module, &layouter, &mapper, wgsl.clone()))
}

fn extract(
    module: &naga::Module,
    layouter: &naga::proc::Layouter,
    mapper: &Mapper<'_>,
    wgsl: String,
) -> ShaderReflection {
    use naga::common::wgsl::TypeContext;
    let ty_str = |h| mapper.demangle(&module.types.type_to_string(h));
    let size = |h: naga::Handle<naga::Type>| u64::from(layouter[h].size);
    let align = |h: naga::Handle<naga::Type>| u64::from(layouter[h].alignment.round_up(1));

    let mut bindings = Vec::new();
    for (_, gv) in module.global_variables.iter() {
        let Some(rb) = &gv.binding else { continue };
        let composed_name = gv.name.clone().unwrap_or_default();
        let (path, name) = mapper.origin(&composed_name);
        let inner = &module.types[gv.ty].inner;
        let kind = binding_kind(gv.space, inner, &module.types);
        let (size_v, stride) = match inner {
            naga::TypeInner::Array {
                size: naga::ArraySize::Dynamic,
                stride,
                ..
            } => (None, Some(u64::from(*stride))),
            naga::TypeInner::Array { stride, .. } => (Some(size(gv.ty)), Some(u64::from(*stride))),
            naga::TypeInner::Struct { members, .. } => {
                let tail = members.last().and_then(|m| match module.types[m.ty].inner {
                    naga::TypeInner::Array {
                        size: naga::ArraySize::Dynamic,
                        stride,
                        ..
                    } => Some(u64::from(stride)),
                    _ => None,
                });
                (Some(size(gv.ty)), tail)
            }
            naga::TypeInner::Image { .. }
            | naga::TypeInner::Sampler { .. }
            | naga::TypeInner::BindingArray { .. }
            | naga::TypeInner::AccelerationStructure { .. } => (None, None),
            _ => (Some(size(gv.ty)), None),
        };
        bindings.push(BindingInfo {
            group: rb.group,
            binding: rb.binding,
            location: mapper.decl_location(path.as_ref(), &name),
            module: mapper.module_label(path.as_ref()),
            name,
            composed_name,
            kind,
            ty: ty_str(gv.ty),
            size: size_v,
            stride,
        });
    }
    bindings.sort_by_key(|b| (b.group, b.binding));

    let entry_points = module
        .entry_points
        .iter()
        .map(|ep| EntryPointInfo {
            name: ep.name.clone(),
            stage: match ep.stage {
                naga::ShaderStage::Vertex => Stage::Vertex,
                naga::ShaderStage::Fragment => Stage::Fragment,
                naga::ShaderStage::Compute => Stage::Compute,
                naga::ShaderStage::Task => Stage::Task,
                naga::ShaderStage::Mesh => Stage::Mesh,
                _ => Stage::Other,
            },
            workgroup_size: ep.workgroup_size,
            workgroup_size_overrides: std::array::from_fn(|i| {
                let h = ep.workgroup_size_overrides.as_ref()?[i]?;
                Some(match module.global_expressions[h] {
                    naga::Expression::Override(o) => module.overrides[o]
                        .name
                        .as_deref()
                        .map(|n| mapper.origin(n).1)
                        .unwrap_or_else(|| "?".into()),
                    _ => "?".into(),
                })
            }),
        })
        .collect();

    let overrides = module
        .overrides
        .iter()
        .map(|(_, o)| OverrideInfo {
            name: o
                .name
                .as_deref()
                .map(|n| mapper.origin(n).1)
                .unwrap_or_default(),
            id: o.id,
            ty: ty_str(o.ty),
            has_default: o.init.is_some(),
            default: o.init.and_then(|h| const_f64(module, h, 0)),
        })
        .collect();

    let structs = module
        .types
        .iter()
        .filter_map(|(h, t)| {
            let naga::TypeInner::Struct { members, .. } = &t.inner else {
                return None;
            };
            let (path, name) = mapper.origin(t.name.as_deref().unwrap_or("?"));
            Some(StructInfo {
                name,
                module: mapper.module_label(path.as_ref()),
                size: size(h),
                align: align(h),
                members: members
                    .iter()
                    .map(|m| MemberInfo {
                        name: m.name.clone().unwrap_or_default(),
                        ty: ty_str(m.ty),
                        offset: u64::from(m.offset),
                        size: size(m.ty),
                        align: align(m.ty),
                    })
                    .collect(),
            })
        })
        .collect();

    let stripped_bindings = mapper
        .declared_binding_vars()
        .into_iter()
        .filter(|n| !bindings.iter().any(|b: &BindingInfo| &b.name == n))
        .collect();

    ShaderReflection {
        bindings,
        entry_points,
        overrides,
        structs,
        stripped_bindings,
        wgsl,
    }
}

/// Avalia uma expressão global simples (literal, constante, override com padrão) como `f64`.
fn const_f64(module: &naga::Module, h: naga::Handle<naga::Expression>, depth: u32) -> Option<f64> {
    if depth > 8 {
        return None;
    }
    match module.global_expressions[h] {
        naga::Expression::Literal(l) => match l {
            naga::Literal::F64(v) | naga::Literal::AbstractFloat(v) => Some(v),
            naga::Literal::F32(v) => Some(f64::from(v)),
            naga::Literal::U32(v) => Some(f64::from(v)),
            naga::Literal::I32(v) => Some(f64::from(v)),
            naga::Literal::AbstractInt(v) | naga::Literal::I64(v) => Some(v as f64),
            naga::Literal::U64(v) => Some(v as f64),
            _ => None,
        },
        naga::Expression::Constant(c) => const_f64(module, module.constants[c].init, depth + 1),
        naga::Expression::Override(o) => const_f64(module, module.overrides[o].init?, depth + 1),
        _ => None,
    }
}

fn binding_kind(
    space: naga::AddressSpace,
    inner: &naga::TypeInner,
    types: &naga::UniqueArena<naga::Type>,
) -> BindingKind {
    match space {
        naga::AddressSpace::Uniform => return BindingKind::Uniform,
        naga::AddressSpace::Storage { access } => {
            return BindingKind::Storage {
                read_only: !access.contains(naga::StorageAccess::STORE),
            };
        }
        _ => {}
    }
    let inner = match inner {
        naga::TypeInner::BindingArray { base, .. } => &types[*base].inner,
        other => other,
    };
    match inner {
        naga::TypeInner::Image {
            dim,
            arrayed,
            class,
        } => {
            let dim = match (dim, arrayed) {
                (naga::ImageDimension::D1, _) => Dim::D1,
                (naga::ImageDimension::D2, false) => Dim::D2,
                (naga::ImageDimension::D2, true) => Dim::D2Array,
                (naga::ImageDimension::D3, _) => Dim::D3,
                (naga::ImageDimension::Cube, false) => Dim::Cube,
                (naga::ImageDimension::Cube, true) => Dim::CubeArray,
            };
            match class {
                naga::ImageClass::Storage { format, access } => BindingKind::StorageTexture {
                    format: compat::storage_format_to_texture_format(*format),
                    access: if access.contains(naga::StorageAccess::ATOMIC) {
                        StorageAccess::Atomic
                    } else if access
                        .contains(naga::StorageAccess::LOAD | naga::StorageAccess::STORE)
                    {
                        StorageAccess::ReadWrite
                    } else if access.contains(naga::StorageAccess::STORE) {
                        StorageAccess::WriteOnly
                    } else {
                        StorageAccess::ReadOnly
                    },
                    dim,
                },
                naga::ImageClass::Sampled { kind, multi } => BindingKind::Texture {
                    dim,
                    sample: match kind {
                        naga::ScalarKind::Sint => SampleKind::Sint,
                        naga::ScalarKind::Uint => SampleKind::Uint,
                        _ => SampleKind::Float,
                    },
                    multisampled: *multi,
                },
                naga::ImageClass::Depth { multi } => BindingKind::Texture {
                    dim,
                    sample: SampleKind::Depth,
                    multisampled: *multi,
                },
                naga::ImageClass::External => BindingKind::Other,
            }
        }
        naga::TypeInner::Sampler { comparison } => BindingKind::Sampler {
            comparison: *comparison,
        },
        _ => BindingKind::Other,
    }
}

// --------------------------------------------------------------------------------------------
// Mapeamento WGSL composto → `.wesl` original (spike H, `prism_map`).

/// Linha (1-based), coluna (1-based, em caracteres) e texto da linha de `offset` em `src`.
pub(crate) fn line_col(src: &str, offset: usize) -> (u32, u32, String) {
    let offset = offset.min(src.len());
    let start = src[..offset].rfind('\n').map_or(0, |i| i + 1);
    let end = src[offset..].find('\n').map_or(src.len(), |i| offset + i);
    let line = src[..start].matches('\n').count() as u32 + 1;
    let col = src[start..offset].chars().count() as u32 + 1;
    (
        line,
        col,
        src[start..end].trim_end_matches('\r').to_string(),
    )
}

fn decl_name(d: &GlobalDeclaration) -> Option<String> {
    Some(match d {
        GlobalDeclaration::Declaration(x) => x.ident.to_string(),
        GlobalDeclaration::Struct(x) => x.ident.to_string(),
        GlobalDeclaration::Function(x) => x.ident.to_string(),
        GlobalDeclaration::TypeAlias(x) => x.ident.to_string(),
        _ => return None,
    })
}

struct Mapper<'a> {
    comp: &'a Composition,
    sm: Option<&'a BasicSourceMap>,
}

impl<'a> Mapper<'a> {
    fn new(comp: &'a Composition) -> Self {
        Self {
            comp,
            sm: comp.result.as_ref().and_then(|r| r.sourcemap.as_ref()),
        }
    }

    /// `(módulo, nome original)`; módulo `None` = shader raiz (que não é mangled).
    fn origin(&self, composed: &str) -> (Option<ModulePath>, String) {
        match self.sm.and_then(|sm| sm.item(composed)) {
            Some(e) if e.path != self.comp.main_path => (Some(e.path.clone()), e.name.clone()),
            Some(e) => (None, e.name.clone()),
            None => (None, composed.to_string()),
        }
    }

    fn module_label(&self, path: Option<&ModulePath>) -> Option<String> {
        path.map(ToString::to_string)
    }

    fn display(&self, path: Option<&ModulePath>) -> String {
        match path {
            None => self.comp.main_display.clone(),
            Some(p) => self
                .sm
                .and_then(|sm| sm.display_name(p))
                .map_or_else(|| p.to_string(), str::to_string),
        }
    }

    fn source(&self, path: Option<&ModulePath>) -> Option<&'a str> {
        let sm = self.sm?;
        match path {
            None => sm.source(&self.comp.main_path).or(sm.default_source()),
            Some(p) => sm.source(p),
        }
    }

    /// Substitui identificadores mangled pelo nome original.
    fn demangle(&self, text: &str) -> String {
        let Some(sm) = self.sm else {
            return text.to_string();
        };
        let mut out = String::with_capacity(text.len());
        let mut ident = String::new();
        let flush = |ident: &mut String, out: &mut String| {
            if !ident.is_empty() {
                out.push_str(sm.item(ident).map_or(ident.as_str(), |e| e.name.as_str()));
                ident.clear();
            }
        };
        for ch in text.chars() {
            if ch.is_alphanumeric() || ch == '_' {
                ident.push(ch);
            } else {
                flush(&mut ident, &mut out);
                out.push(ch);
            }
        }
        flush(&mut ident, &mut out);
        out
    }

    /// Posição da declaração global `name` do módulo `path` no arquivo original.
    fn decl_location(&self, path: Option<&ModulePath>, name: &str) -> Option<SourceLocation> {
        let src = self.source(path)?;
        let tu: TranslationUnit = src.parse().ok()?;
        let node = tu
            .global_declarations
            .iter()
            .find(|n| decl_name(n).as_deref() == Some(name))?;
        let (line, col, snippet) = line_col(src, node.span().start);
        Some(SourceLocation {
            file: self.display(path),
            line,
            column: Some(col),
            snippet: Some(snippet),
        })
    }

    /// Nomes originais de todas as `var`s com `@binding` nos módulos compostos.
    fn declared_binding_vars(&self) -> Vec<String> {
        let Some(result) = &self.comp.result else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for m in &result.modules {
            let path = (m.path != self.comp.main_path).then_some(&m.path);
            let Some(src) = self.source(path) else {
                continue;
            };
            let Ok(tu) = src.parse::<TranslationUnit>() else {
                continue;
            };
            for n in &tu.global_declarations {
                if let GlobalDeclaration::Declaration(d) = n.node()
                    && matches!(d.kind, DeclarationKind::Var(_))
                    && d.attributes
                        .iter()
                        .any(|a| a.to_string().starts_with("@binding"))
                {
                    out.push(d.ident.to_string());
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    /// Mapeia um span do WGSL composto para o arquivo original: acha a declaração global que o
    /// contém, traduz o nome pelo sourcemap e alinha a linha (tokens desmangled) dentro da
    /// mesma declaração no original. Se a linha não bater, cai no nível de declaração.
    fn map_span(&self, span: Range<usize>) -> Option<SourceLocation> {
        let out = &self.comp.wgsl;
        if self.comp.result.is_none() {
            // WGSL puro: o arquivo é o próprio composto.
            let (line, col, snippet) = line_col(out, span.start);
            return Some(SourceLocation {
                file: self.comp.main_display.clone(),
                line,
                column: Some(col),
                snippet: Some(snippet),
            });
        }
        let tu: TranslationUnit = out.parse().ok()?;
        let node = tu.global_declarations.iter().find(|n| {
            let s = n.span();
            s.start <= span.start && span.end <= s.end
        })?;
        let (path, orig_name) = self.origin(&decl_name(node)?);
        let orig_src = self.source(path.as_ref())?;
        let orig_tu: TranslationUnit = orig_src.parse().ok()?;
        // Pode haver várias declarações com o mesmo nome no original (alternativas `@if`): a
        // linha é procurada em todas, e a primeira só serve de reserva.
        let candidates: Vec<Range<usize>> = orig_tu
            .global_declarations
            .iter()
            .filter(|n| decl_name(n).as_deref() == Some(orig_name.as_str()))
            .map(|n| n.span().range())
            .collect();
        let first = candidates.first()?.clone();
        let file = self.display(path.as_ref());

        let line_start = out[..span.start].rfind('\n').map_or(0, |i| i + 1);
        let line_end = out[span.start..]
            .find('\n')
            .map_or(out.len(), |i| span.start + i);
        let norm = |s: &str| -> String {
            let s = s.split("//").next().unwrap_or("");
            let mut r = String::new();
            for tok in s.split(|ch: char| !(ch.is_alphanumeric() || ch == '_')) {
                if tok.is_empty() {
                    continue;
                }
                r.push_str(
                    self.sm
                        .and_then(|sm| sm.item(tok))
                        .map_or(tok, |e| e.name.as_str()),
                );
                r.push(' ');
            }
            r
        };
        let composed_line = &out[line_start..line_end];
        let needle = norm(composed_line);
        // Coluna: tokens antes do span, desmangled, comparados com o original.
        let prefix_tokens = norm(&composed_line[..span.start - line_start]);
        // Primeiro caractere (desmangled) do span, para escolher a coluna certa.
        let target = match out[span.start..].chars().next() {
            Some(c) if c.is_alphanumeric() || c == '_' => {
                norm(&out[span.start..line_end]).chars().next()
            }
            other => other,
        };
        for os in &candidates {
            let mut off = os.start;
            for line in orig_src[os.start..os.end].split_inclusive('\n') {
                if !needle.trim().is_empty() && norm(line) == needle {
                    let (lineno, _, snippet) = line_col(orig_src, off);
                    let col = column_for_prefix(line, &prefix_tokens, target, &norm)
                        .unwrap_or_else(|| {
                            let indent = line.len() - line.trim_start().len();
                            indent as u32 + 1
                        });
                    return Some(SourceLocation {
                        file,
                        line: lineno,
                        column: Some(col),
                        snippet: Some(snippet),
                    });
                }
                off += line.len();
            }
        }
        let (lineno, col, snippet) = line_col(orig_src, first.start);
        Some(SourceLocation {
            file,
            line: lineno,
            column: Some(col),
            snippet: Some(snippet),
        })
    }

    fn parse_error(&self, e: &naga::front::wgsl::ParseError) -> ShaderDiagnostic {
        let mut d = ShaderDiagnostic::error(self.demangle(e.message()));
        let mut first = true;
        for (span, label) in e.labels() {
            let Some(range) = span.to_range() else {
                continue;
            };
            if first {
                first = false;
                d = d.with_location(self.map_span(range));
                if !label.is_empty() {
                    d = d.with_label(self.demangle(label));
                }
            } else if !label.is_empty() {
                d = d.with_note(self.demangle(label));
            }
        }
        if d.file.is_none() {
            d = d.with_file(self.comp.main_display.clone());
        }
        for n in e.notes() {
            d = d.with_note(self.demangle(n));
        }
        d
    }

    fn validation_error(
        &self,
        e: &naga::WithSpan<naga::valid::ValidationError>,
    ) -> ShaderDiagnostic {
        let mut d = ShaderDiagnostic::error(self.demangle(&e.to_string()));
        let mut src: Option<&dyn std::error::Error> = std::error::Error::source(e);
        while let Some(s) = src {
            d = d.with_note(self.demangle(&s.to_string()));
            src = s.source();
        }
        let mut first = true;
        for (span, label) in e.spans() {
            let Some(range) = span.to_range() else {
                continue;
            };
            if first {
                first = false;
                d = d.with_location(self.map_span(range));
                if !label.is_empty() {
                    d = d.with_label(self.demangle(label));
                }
            }
        }
        if d.file.is_none() {
            d = d.with_file(self.comp.main_display.clone());
        }
        d
    }
}

/// Coluna (1-based) em `line` do primeiro caractere não-branco depois dos tokens `prefix`
/// (já normalizados/desmangled).
fn column_for_prefix(
    line: &str,
    prefix: &str,
    target: Option<char>,
    norm: &dyn Fn(&str) -> String,
) -> Option<u32> {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut prev: Option<char> = None;
    for (i, ch) in line.char_indices() {
        let boundary = !(prev.is_some_and(is_ident) && is_ident(ch));
        if boundary
            && !ch.is_whitespace()
            && target.is_none_or(|t| t == ch)
            && norm(&line[..i]) == prefix
        {
            return Some(line[..i].chars().count() as u32 + 1);
        }
        prev = Some(ch);
    }
    None
}

// --------------------------------------------------------------------------------------------
// Erros de composição (wesl) → diagnóstico.

fn innermost(e: &wesl::Error) -> &wesl::Error {
    match e {
        wesl::Error::Error(d) => innermost(&d.error),
        other => other,
    }
}

/// Todos os caminhos de módulo WESL registrados em `Assets<Shader>`.
fn known_modules(shaders: &Assets<Shader>) -> Vec<String> {
    let mut v: Vec<String> = shaders
        .iter()
        .filter_map(|(_, s)| compat::wesl_module_path(&s.import_path))
        .map(|p| p.to_string())
        .collect();
    v.sort();
    v
}

/// Procura `needle` nas fontes (linhas de `import` primeiro) e devolve a posição.
fn find_in_sources(
    sources: &bevy::platform::collections::HashMap<ModulePath, (String, String)>,
    main_display: &str,
    needle: &str,
) -> Option<SourceLocation> {
    let mut entries: Vec<_> = sources.values().collect();
    // O shader raiz primeiro; depois ordem estável.
    entries.sort_by_key(|(display, _)| (display != main_display, display.clone()));
    for pass in 0..2 {
        for (display, src) in &entries {
            let mut off = 0;
            for line in src.split_inclusive('\n') {
                let is_import = line.trim_start().starts_with("import");
                let is_comment = line.trim_start().starts_with("//");
                if (pass == 1 || is_import)
                    && !is_comment
                    && let Some(i) = line.find(needle)
                {
                    let (l, c, snippet) = line_col(src, off + i);
                    return Some(SourceLocation {
                        file: display.clone(),
                        line: l,
                        column: Some(c),
                        snippet: Some(snippet),
                    });
                }
                off += line.len();
            }
        }
    }
    None
}

/// Converte um [`ComposeError`] em diagnóstico com arquivo/linha originais.
pub(crate) fn compose_diagnostic(err: ComposeError, shaders: &Assets<Shader>) -> ShaderDiagnostic {
    match err {
        ComposeError::NotLoaded(id) => {
            ShaderDiagnostic::error(format!("o shader {id:?} ainda não está carregado"))
        }
        ComposeError::Unsupported(m) | ComposeError::MalformedImportPath(m) => {
            ShaderDiagnostic::error(m)
        }
        ComposeError::Wesl {
            error,
            main_display,
            sources,
        } => {
            if let Some(missing) = compat::missing_module(&error) {
                return missing_import_diagnostic(missing, &main_display, &sources, shaders);
            }
            let inner_msg = innermost(&error).to_string();
            let item_not_found = match innermost(&error) {
                wesl::Error::UsageError(wesl::error::UsageError::NotFound(m, name)) => {
                    Some((m.clone(), name.clone()))
                }
                _ => None,
            };
            let diag = (*error).diagnostic();
            let detail = &diag.detail;
            let mut d = ShaderDiagnostic::error(inner_msg);
            let module_src = detail.module_path.as_ref().and_then(|p| {
                sources
                    .get(p)
                    .map(|(disp, src)| (disp.clone(), src.clone()))
            });
            let file = detail
                .display_name
                .clone()
                .or_else(|| module_src.as_ref().map(|(disp, _)| disp.clone()));
            let src = detail.source.clone().or_else(|| module_src.map(|(_, s)| s));
            match (&file, &src, detail.span) {
                (Some(file), Some(src), Some(span)) if span.start <= src.len() => {
                    let (line, col, snippet) = line_col(src, span.start);
                    d = d.with_location(Some(SourceLocation {
                        file: file.clone(),
                        line,
                        column: Some(col),
                        snippet: Some(snippet),
                    }));
                }
                (Some(file), _, _) => d = d.with_file(file.clone()),
                _ => {}
            }
            if let Some(decl) = &detail.declaration {
                d = d.with_note(format!("na declaração `{decl}`"));
            }
            if let Some((module, name)) = item_not_found {
                if d.line.is_none() {
                    d = d.with_location(find_in_sources(&sources, &main_display, &name));
                }
                if let Some((_, msrc)) = sources.get(&module)
                    && let Ok(tu) = msrc.parse::<TranslationUnit>()
                {
                    let names: Vec<String> = tu
                        .global_declarations
                        .iter()
                        .filter_map(|n| decl_name(n))
                        .collect();
                    if let Some(s) = did_you_mean(&name, names.iter().map(String::as_str)) {
                        d = d.with_help(format!("você quis dizer `{module}::{s}`?"));
                    }
                }
            }
            if d.line.is_none()
                && let Some(name) = first_backticked(&d.message).map(str::to_owned)
            {
                // Sem span (ex.: identificador não encontrado numa alternativa `@if`): aponta
                // a primeira ocorrência fora de comentários.
                d = d.with_location(find_in_sources(&sources, &main_display, &name));
            }
            if d.file.is_none() {
                d = d.with_file(main_display);
            }
            d
        }
    }
}

/// O primeiro trecho entre crases de uma mensagem (`cannot find declaration of `X``).
fn first_backticked(msg: &str) -> Option<&str> {
    let start = msg.find('`')? + 1;
    let len = msg[start..].find('`')?;
    let name = &msg[start..start + len];
    (!name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')).then_some(name)
}

fn missing_import_diagnostic(
    missing: &ModulePath,
    main_display: &str,
    sources: &bevy::platform::collections::HashMap<ModulePath, (String, String)>,
    shaders: &Assets<Shader>,
) -> ShaderDiagnostic {
    let missing_s = missing.to_string();
    let loc = find_in_sources(sources, main_display, &missing_s).or_else(|| {
        missing
            .components
            .last()
            .and_then(|last| find_in_sources(sources, main_display, last))
    });
    let mut d = ShaderDiagnostic::error(format!(
        "import não resolvido: o módulo `{missing_s}` não existe"
    ))
    .with_code(MISSING_IMPORT)
    .with_location(loc)
    .with_label("módulo inexistente")
    .with_note(
        "o Bevy deixaria este shader em `ShaderImportNotYetAvailable` para sempre, sem erro",
    );
    if d.file.is_none() {
        d = d.with_file(main_display.to_string());
    }
    let known = known_modules(shaders);
    if let Some(s) = did_you_mean(&missing_s, known.iter().map(String::as_str)) {
        d = d.with_help(format!("você quis dizer `{s}`?"));
    } else {
        let pkg = missing_s.split("::").next().unwrap_or_default();
        let same: Vec<_> = known
            .iter()
            .filter(|k| k.split("::").next() == Some(pkg))
            .map(|k| format!("`{k}`"))
            .collect();
        if !same.is_empty() {
            d = d.with_note(format!(
                "módulos registrados em `{pkg}`: {}",
                same.join(", ")
            ));
        }
    }
    d.with_help(
        "registre o módulo com `GeneratedModules::register`/`register_wesl_module` \
         ou carregue o arquivo com `AssetServer::load`",
    )
}
