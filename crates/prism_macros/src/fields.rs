//! The shared field model of Prism's derives (prism-3xc.14).
//!
//! Every derive that reads field attributes (`Kernel`, `SurfaceMaterial`, `SurfaceMaterial2d`,
//! `SpriteSurface`, `PostProcessMaterial` and `ParticleModule`) goes through [`parse_field`]. The
//! vocabulary is one set of attribute names (`param`, `texture`, `storage`, `storage_texture`,
//! `variant`, `blend`, `instance`, `view`, `weight`, `order`, `curve` and `gradient`); each derive
//! passes a [`Contract`], which carries its allow-list. `curve` and `gradient` are enabled on
//! `ParticleModule` only (VFX session V1); the other derives keep rejecting them with "not
//! supported yet".
//!
//! That gives every derive the same error wording:
//!
//! - an attribute outside the allow-list: ``#[instance]` is not supported on PostProcessMaterial
//!   (supported: #[param], #[texture], ..)`;
//! - a reserved name: ``#[curve]` is not supported yet on SurfaceMaterial (..)`;
//! - a bad argument: `<Contract>: unknown argument in #[texture(..)] (supported: ..)`.
//!
//! The parser only reads the annotations; what a kind means (bindings, slots, shadow structs) stays
//! in each derive.

use syn::spanned::Spanned;
use syn::{Attribute, LitStr, Meta};

/// The derives that use the field model; the name goes into every error message.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Contract {
    Kernel,
    SurfaceMaterial,
    SurfaceMaterial2d,
    SpriteSurface,
    PostProcessMaterial,
    ParticleModule,
}

/// A field attribute of the shared vocabulary.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Attr {
    Param,
    Texture,
    Storage,
    StorageTexture,
    Variant,
    Blend,
    Instance,
    View,
    Weight,
    Order,
    /// A `Curve<f32>` baked to a lookup table. Enabled on `ParticleModule` only.
    Curve,
    /// A `Gradient` baked to a lookup table. Enabled on `ParticleModule` only.
    Gradient,
    /// A `Handle<Mesh>` whose surface the module samples (`ParticleModule` only).
    MeshSampler,
}

impl Attr {
    fn name(self) -> &'static str {
        match self {
            Attr::Param => "param",
            Attr::Texture => "texture",
            Attr::Storage => "storage",
            Attr::StorageTexture => "storage_texture",
            Attr::Variant => "variant",
            Attr::Blend => "blend",
            Attr::Instance => "instance",
            Attr::View => "view",
            Attr::Weight => "weight",
            Attr::Order => "order",
            Attr::Curve => "curve",
            Attr::Gradient => "gradient",
            Attr::MeshSampler => "mesh_sampler",
        }
    }

    /// The attribute named by `attr`, if it is part of the vocabulary. `#[uniform]` is the
    /// `Kernel` spelling of `#[param]`.
    fn of(contract: Contract, attr: &Attribute) -> Option<Attr> {
        let p = attr.path();
        let all = [
            Attr::Param,
            Attr::Texture,
            Attr::Storage,
            Attr::StorageTexture,
            Attr::Variant,
            Attr::Blend,
            Attr::Instance,
            Attr::View,
            Attr::Weight,
            Attr::Order,
            Attr::Curve,
            Attr::Gradient,
            Attr::MeshSampler,
        ];
        if let Some(a) = all.into_iter().find(|a| p.is_ident(a.name())) {
            return Some(a);
        }
        (contract == Contract::Kernel && p.is_ident("uniform")).then_some(Attr::Param)
    }
}

impl Contract {
    /// The derive's name, as written in error messages.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Contract::Kernel => "Kernel",
            Contract::SurfaceMaterial => "SurfaceMaterial",
            Contract::SurfaceMaterial2d => "SurfaceMaterial2d",
            Contract::SpriteSurface => "SpriteSurface",
            Contract::PostProcessMaterial => "PostProcessMaterial",
            Contract::ParticleModule => "ParticleModule",
        }
    }

    /// The allow-list: the attributes this derive understands on a field.
    pub(crate) fn allowed(self) -> &'static [Attr] {
        use Attr::*;
        match self {
            Contract::Kernel => &[Param, Storage, StorageTexture, Texture, Variant, View],
            Contract::SurfaceMaterial => &[
                Param,
                Texture,
                Storage,
                StorageTexture,
                Variant,
                Blend,
                Instance,
            ],
            Contract::SurfaceMaterial2d => &[Param, Texture, Storage, Variant, Blend, Instance],
            Contract::SpriteSurface => &[Param, Texture, Variant],
            Contract::PostProcessMaterial => &[Param, Texture, Variant, Weight, Order],
            Contract::ParticleModule => &[Param, Texture, Curve, Gradient, MeshSampler],
        }
    }

    /// An extra hint for an attribute this derive does not support (why, and what to do).
    fn hint(self, attr: Attr) -> Option<&'static str> {
        match (self, attr) {
            (Contract::SurfaceMaterial2d, Attr::StorageTexture) => Some(
                "storage textures are not available in 2D in v0.5; use #[texture] on a GpuTexture",
            ),
            (Contract::SpriteSurface, Attr::Blend) => {
                Some("alpha comes from the Sprite (its color and alpha mode)")
            }
            (Contract::SpriteSurface, Attr::Instance | Attr::Storage | Attr::StorageTexture) => {
                Some(
                    "#[instance], #[storage] and #[storage_texture] on a sprite are left for later",
                )
            }
            (Contract::PostProcessMaterial, Attr::Storage | Attr::StorageTexture) => Some(
                "storage and storage textures in a post-processing effect are left for later \
                 (docs/phase-5-design.md, Deviations (Wave 3))",
            ),
            (Contract::PostProcessMaterial, Attr::Instance | Attr::Blend) => Some(
                "per-instance data and blend modes belong to the surface contracts, not to a \
                 full-screen effect",
            ),
            (Contract::Kernel, Attr::Instance | Attr::Blend) => Some(
                "a Kernel writes its own @compute entry point and bindings; #[instance] and \
                 #[blend] belong to the surface contracts",
            ),
            _ => None,
        }
    }

    /// `#[param], #[texture], ..` for the "supported" list of an error message.
    fn supported(self) -> String {
        self.allowed()
            .iter()
            .map(|a| match (self, a) {
                (Contract::Kernel, Attr::Param) => "#[param] (alias: #[uniform])".to_string(),
                _ => format!("#[{}]", a.name()),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Kernels read their own binding vocabulary (access modes, ping-pong, `dim = "3d"`); the
    /// other derives are materials (read-only storage, the material texture dimensions).
    fn is_compute(self) -> bool {
        self == Contract::Kernel
    }
}

/// Access mode of a `storage` buffer or `storage_texture`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Access {
    Read,
    Write,
    ReadWrite,
}

/// What a field's annotation means.
#[derive(Debug)]
pub(crate) enum FieldKind {
    /// `#[param]` (and `#[uniform]` on a `Kernel`): a small CPU value in the uniform.
    Param,
    Instance,
    /// `dim` is one of `"2d"`, `"cube"`, `"3d"`, `"2d_array"` (a `Kernel`: `"2d"` or `"3d"`).
    /// `sampler`: `#[texture(sampler)]` on a `Kernel` (a sampler binding after the texture).
    Texture {
        dim: String,
        sampler: bool,
    },
    Storage {
        access: Access,
        atomic: bool,
        ping_pong: bool,
    },
    /// `#[storage_texture(read, format = "..")]` (prism-aov.29).
    StorageTexture {
        access: Access,
        format: String,
        dim: String,
        ping_pong: bool,
    },
    Variant,
    Blend,
    /// `#[view]`/`#[view(uniform|depth|normal|info)]`: a camera resource (`Kernel`).
    View(&'static str),
    Weight,
    Order,
    /// `#[curve]`: a `ParticleCurve<f32 | Vec2 | Vec3>` field, a table of `samples` samples (64
    /// unless `#[curve(samples = N)]`) in the uniform (`ParticleModule`).
    Curve {
        samples: u32,
    },
    /// `#[gradient]`: a `ParticleGradient` field, an RGBA table of `samples` samples in the
    /// uniform (`ParticleModule`).
    Gradient {
        samples: u32,
    },
    /// `#[mesh_sampler]`: a `Handle<Mesh>` field, uploaded as a triangle table with cumulative
    /// areas (`ParticleModule`).
    MeshSampler,
}

impl FieldKind {
    /// Does the field's name reach the shader (so it must be a valid, non-reserved WGSL name)?
    /// `#[variant]` becomes an uppercase def; `#[blend]`, `#[weight]` and `#[order]` are CPU-side.
    pub(crate) fn goes_to_shader(&self) -> bool {
        !matches!(
            self,
            FieldKind::Variant | FieldKind::Blend | FieldKind::Weight | FieldKind::Order
        )
    }
}

/// Storage texture formats: WGSL name, and the `wgpu::TextureFormat` variant for the ones a
/// material can bind (`None`: only a `Kernel` accepts it).
const STORAGE_FORMATS: &[(&str, Option<&str>)] = &[
    ("rgba8unorm", Some("Rgba8Unorm")),
    ("rgba8snorm", Some("Rgba8Snorm")),
    ("rgba8uint", Some("Rgba8Uint")),
    ("rgba8sint", Some("Rgba8Sint")),
    ("rgba16uint", Some("Rgba16Uint")),
    ("rgba16sint", Some("Rgba16Sint")),
    ("rgba16float", Some("Rgba16Float")),
    ("r32uint", Some("R32Uint")),
    ("r32sint", Some("R32Sint")),
    ("r32float", Some("R32Float")),
    ("rg32uint", Some("Rg32Uint")),
    ("rg32sint", Some("Rg32Sint")),
    ("rg32float", Some("Rg32Float")),
    ("rgba32uint", Some("Rgba32Uint")),
    ("rgba32sint", Some("Rgba32Sint")),
    ("rgba32float", Some("Rgba32Float")),
    ("bgra8unorm", Some("Bgra8Unorm")),
    ("r8unorm", None),
    ("r8snorm", None),
    ("r8uint", None),
    ("r8sint", None),
    ("rg8unorm", None),
    ("rg8snorm", None),
    ("rg8uint", None),
    ("rg8sint", None),
    ("r16uint", None),
    ("r16sint", None),
    ("r16float", None),
    ("rg16uint", None),
    ("rg16sint", None),
    ("rg16float", None),
    ("rgb10a2unorm", None),
    ("rgb10a2uint", None),
    ("rg11b10ufloat", None),
];

/// The `TextureFormat` variant of a material storage texture format.
pub(crate) fn storage_format_variant(name: &str) -> Option<&'static str> {
    STORAGE_FORMATS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .and_then(|(_, v)| *v)
}

fn format_accepted(contract: Contract, name: &str) -> bool {
    STORAGE_FORMATS
        .iter()
        .any(|(n, v)| n.eq_ignore_ascii_case(name) && (contract.is_compute() || v.is_some()))
}

fn format_list(contract: Contract) -> String {
    STORAGE_FORMATS
        .iter()
        .filter(|(_, v)| contract.is_compute() || v.is_some())
        .map(|(n, _)| *n)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Reads the field's Prism annotation: `Ok(None)` for a field with none (a plain field, or only
/// foreign attributes), an error for an attribute outside `contract`'s allow-list, a reserved
/// name, a bad argument, or more than one annotation.
pub(crate) fn parse_field(contract: Contract, f: &syn::Field) -> syn::Result<Option<FieldKind>> {
    let mut out: Option<FieldKind> = None;
    for attr in &f.attrs {
        let Some(which) = Attr::of(contract, attr) else {
            continue;
        };
        let kind = parse_attr(contract, which, attr)?;
        if out.is_some() {
            return Err(syn::Error::new(
                f.span(),
                format!(
                    "{}: a field can only have one annotation (supported: {})",
                    contract.name(),
                    contract.supported()
                ),
            ));
        }
        out = Some(kind);
    }
    Ok(out)
}

/// Checks the allow-list, then reads the attribute's arguments.
fn parse_attr(contract: Contract, which: Attr, attr: &Attribute) -> syn::Result<FieldKind> {
    let c = contract.name();
    let n = which.name();
    if matches!(which, Attr::Curve | Attr::Gradient | Attr::MeshSampler)
        && !contract.allowed().contains(&which)
    {
        return Err(syn::Error::new(
            attr.path().span(),
            format!(
                "`#[{n}]` is not supported yet on {c} (the name is reserved: it only works on \
                 ParticleModule so far)"
            ),
        ));
    }
    if !contract.allowed().contains(&which) {
        let hint = contract
            .hint(which)
            .map(|h| format!(": {h}"))
            .unwrap_or_default();
        return Err(syn::Error::new(
            attr.path().span(),
            format!(
                "`#[{n}]` is not supported on {c} (supported: {}){hint}",
                contract.supported()
            ),
        ));
    }
    match which {
        Attr::Param => parse_param(contract, attr),
        Attr::Texture => parse_texture(contract, attr),
        Attr::Storage => parse_storage(contract, attr),
        Attr::StorageTexture => parse_storage_texture(contract, attr),
        Attr::View => parse_view(contract, attr),
        Attr::Variant | Attr::Blend | Attr::Instance | Attr::Weight | Attr::Order => {
            no_args(contract, which, attr)?;
            Ok(match which {
                Attr::Variant => FieldKind::Variant,
                Attr::Blend => FieldKind::Blend,
                Attr::Instance => FieldKind::Instance,
                Attr::Weight => FieldKind::Weight,
                _ => FieldKind::Order,
            })
        }
        Attr::MeshSampler => {
            no_args(contract, which, attr)?;
            Ok(FieldKind::MeshSampler)
        }
        Attr::Curve | Attr::Gradient => {
            let samples = parse_samples(contract, which, attr)?;
            Ok(if which == Attr::Curve {
                FieldKind::Curve { samples }
            } else {
                FieldKind::Gradient { samples }
            })
        }
    }
}

/// Samples of a baked curve or gradient unless the field says otherwise.
pub(crate) const DEFAULT_SAMPLES: u32 = 64;

/// `#[curve]` or `#[curve(samples = N)]` (the same for `#[gradient]`): `N` is a multiple of 4 from
/// 4 to 1024.
fn parse_samples(contract: Contract, which: Attr, attr: &Attribute) -> syn::Result<u32> {
    let c = contract.name();
    let n = which.name();
    let mut samples = DEFAULT_SAMPLES;
    match &attr.meta {
        Meta::Path(_) => {}
        Meta::List(_) => {
            attr.parse_nested_meta(|m| {
                if m.path.is_ident("group") {
                    return group_value(contract, &m);
                }
                if !m.path.is_ident("samples") {
                    return Err(unknown_arg(
                        contract,
                        which,
                        &m,
                        "samples = N, group = \"..\"",
                    ));
                }
                let lit: syn::LitInt = m.value()?.parse()?;
                let v: u32 = lit.base10_parse()?;
                if !(4..=1024).contains(&v) || !v.is_multiple_of(4) {
                    return Err(syn::Error::new(
                        lit.span(),
                        format!(
                            "{c}: #[{n}(samples = N)] takes a multiple of 4 from 4 to 1024 (the \
                             default is {DEFAULT_SAMPLES})"
                        ),
                    ));
                }
                samples = v;
                Ok(())
            })?;
        }
        Meta::NameValue(_) => {
            return Err(syn::Error::new(
                attr.path().span(),
                format!("{c}: write #[{n}] or #[{n}(samples = N)]"),
            ));
        }
    }
    Ok(samples)
}

/// `group = "Wind"`: the category the Details panel puts the field in (a non-empty string; a
/// `Kernel` has no inspector fields, so `group` is for the derives with a schema).
fn group_value(contract: Contract, m: &syn::meta::ParseNestedMeta) -> syn::Result<()> {
    let lit: LitStr = m.value()?.parse()?;
    if lit.value().trim().is_empty() {
        return Err(syn::Error::new(
            lit.span(),
            format!(
                "{}: `group` is the name of a category (group = \"Wind\"), not an empty string",
                contract.name()
            ),
        ));
    }
    Ok(())
}

fn is_list(attr: &Attribute) -> bool {
    matches!(attr.meta, Meta::List(_))
}

/// `#[variant]`-style attributes: a bare path.
fn no_args(contract: Contract, which: Attr, attr: &Attribute) -> syn::Result<()> {
    if matches!(attr.meta, Meta::Path(_)) {
        Ok(())
    } else {
        Err(syn::Error::new(
            attr.path().span(),
            format!(
                "{}: #[{}] takes no arguments",
                contract.name(),
                which.name()
            ),
        ))
    }
}

fn unknown_arg(
    contract: Contract,
    which: Attr,
    m: &syn::meta::ParseNestedMeta,
    supported: &str,
) -> syn::Error {
    m.error(format!(
        "{}: unknown argument in #[{}(..)] (supported: {supported})",
        contract.name(),
        which.name()
    ))
}

fn parse_param(contract: Contract, attr: &Attribute) -> syn::Result<FieldKind> {
    match &attr.meta {
        Meta::Path(_) => {}
        Meta::List(_) if !contract.is_compute() => {
            // `range`/`ui`: inspector metadata (Phase 4), read by `mat_fields`; accepted here.
            attr.parse_nested_meta(|m| {
                if m.path.is_ident("range") || m.path.is_ident("ui") {
                    let _: syn::Expr = m.value()?.parse()?;
                    Ok(())
                } else if m.path.is_ident("group") {
                    group_value(contract, &m)
                } else {
                    Err(unknown_arg(
                        contract,
                        Attr::Param,
                        &m,
                        "range = a..=b, ui = \"..\", group = \"..\"",
                    ))
                }
            })?;
        }
        _ => {
            return Err(syn::Error::new(
                attr.path().span(),
                format!(
                    "{}: #[{}] takes no arguments",
                    contract.name(),
                    attr.path()
                        .get_ident()
                        .map(|i| i.to_string())
                        .unwrap_or_default()
                ),
            ));
        }
    }
    Ok(FieldKind::Param)
}

/// The accepted `dim = ".."` values of a texture.
fn texture_dims(contract: Contract) -> &'static [&'static str] {
    if contract.is_compute() || contract == Contract::ParticleModule {
        &["2d", "3d"]
    } else {
        &["2d", "cube", "3d", "2d_array"]
    }
}

fn dim_error(contract: Contract, lit: &LitStr, dims: &[&str]) -> syn::Error {
    let list = dims
        .iter()
        .map(|d| format!("\"{d}\""))
        .collect::<Vec<_>>()
        .join(", ");
    syn::Error::new(
        lit.span(),
        format!("{}: `dim` must be one of {list}", contract.name()),
    )
}

fn parse_texture(contract: Contract, attr: &Attribute) -> syn::Result<FieldKind> {
    let mut dim = "2d".to_string();
    let mut sampler = false;
    // A kernel's textures and a particle module's (also read from a compute shader): `dim` and
    // `sampler`; the materials' vocabulary otherwise.
    let kernel_like = contract.is_compute() || contract == Contract::ParticleModule;
    if is_list(attr) {
        attr.parse_nested_meta(|m| {
            if m.path.is_ident("dim") {
                let lit: LitStr = m.value()?.parse()?;
                let v = lit.value();
                if !texture_dims(contract).contains(&v.as_str()) {
                    return Err(dim_error(contract, &lit, texture_dims(contract)));
                }
                dim = v;
            } else if !contract.is_compute() && m.path.is_ident("group") {
                group_value(contract, &m)?;
            } else if kernel_like && m.path.is_ident("sampler") {
                sampler = true;
            } else if !kernel_like && (m.path.is_ident("srgb") || m.path.is_ident("normal_map")) {
                // Only format validation (a warning) in the design; accepted and ignored.
            } else if !kernel_like && m.path.is_ident("sampler") {
                let _: LitStr = m.value()?.parse()?;
            } else {
                let supported = if contract.is_compute() {
                    "dim = \"2d\"|\"3d\", sampler"
                } else if kernel_like {
                    "dim = \"2d\"|\"3d\", sampler, group = \"..\""
                } else {
                    "dim = \"..\", srgb, normal_map, sampler = \"..\", group = \"..\""
                };
                return Err(unknown_arg(contract, Attr::Texture, &m, supported));
            }
            Ok(())
        })?;
    } else if !matches!(attr.meta, Meta::Path(_)) {
        return Err(syn::Error::new(
            attr.path().span(),
            format!("{}: expected #[texture] or #[texture(..)]", contract.name()),
        ));
    }
    Ok(FieldKind::Texture { dim, sampler })
}

fn parse_storage(contract: Contract, attr: &Attribute) -> syn::Result<FieldKind> {
    let c = contract.name();
    let mut access = None;
    let mut atomic = false;
    let mut ping_pong = false;
    if is_list(attr) {
        attr.parse_nested_meta(|m| {
            if m.path.is_ident("read") {
                access = Some(Access::Read);
            } else if !contract.is_compute()
                && (m.path.is_ident("read_write") || m.path.is_ident("write"))
            {
                return Err(m.error(format!(
                    "{c}: materials only read storage in v0.3 (writing from vertex/fragment \
                     requires features and breaks batching); use #[storage(read)] and write the \
                     buffer in a kernel"
                )));
            } else if contract.is_compute() && m.path.is_ident("write") {
                access = Some(Access::Write);
            } else if contract.is_compute() && m.path.is_ident("read_write") {
                access = Some(Access::ReadWrite);
            } else if contract.is_compute() && m.path.is_ident("atomic") {
                atomic = true;
            } else if contract.is_compute() && m.path.is_ident("ping_pong") {
                ping_pong = true;
            } else {
                let supported = if contract.is_compute() {
                    "read, write, read_write, atomic, ping_pong"
                } else {
                    "read"
                };
                return Err(unknown_arg(contract, Attr::Storage, &m, supported));
            }
            Ok(())
        })?;
    }
    if !contract.is_compute() {
        let Some(access) = access else {
            return Err(syn::Error::new(
                attr.path().span(),
                format!("{c}: expected #[storage(read)]"),
            ));
        };
        return Ok(FieldKind::Storage {
            access,
            atomic: false,
            ping_pong: false,
        });
    }
    if ping_pong {
        if access.is_some() || atomic {
            return Err(syn::Error::new(
                attr.path().span(),
                "Kernel: #[storage(ping_pong)] accepts neither an access mode nor `atomic` \
                 (it generates `<field>_in` read and `<field>_out` read_write)",
            ));
        }
        return Ok(FieldKind::Storage {
            access: Access::ReadWrite,
            atomic: false,
            ping_pong: true,
        });
    }
    Ok(FieldKind::Storage {
        access: access.ok_or_else(|| {
            syn::Error::new(
                attr.path().span(),
                "Kernel: specify the access mode: #[storage(read)], #[storage(write)], \
                 #[storage(read_write)] or #[storage(ping_pong)]",
            )
        })?,
        atomic,
        ping_pong: false,
    })
}

fn parse_storage_texture(contract: Contract, attr: &Attribute) -> syn::Result<FieldKind> {
    let c = contract.name();
    let mut access = None;
    let mut format: Option<LitStr> = None;
    let mut dim = "2d".to_string();
    let mut ping_pong = false;
    if is_list(attr) {
        attr.parse_nested_meta(|m| {
            if m.path.is_ident("read") {
                access = Some(Access::Read);
            } else if m.path.is_ident("write") || m.path.is_ident("read_write") {
                if !contract.is_compute() {
                    return Err(m.error(format!(
                        "{c}: materials only read storage textures (writing from vertex/fragment \
                         is not supported); use #[storage_texture(read, format = \"..\")] and \
                         write the texture in a kernel"
                    )));
                }
                access = Some(if m.path.is_ident("write") {
                    Access::Write
                } else {
                    Access::ReadWrite
                });
            } else if contract.is_compute() && m.path.is_ident("ping_pong") {
                ping_pong = true;
            } else if m.path.is_ident("format") {
                let lit: LitStr = m.value()?.parse()?;
                if !format_accepted(contract, &lit.value()) {
                    return Err(syn::Error::new(
                        lit.span(),
                        format!(
                            "{c}: unknown storage texture format `{}` (expected: {})",
                            lit.value(),
                            format_list(contract)
                        ),
                    ));
                }
                format = Some(lit);
            } else if m.path.is_ident("dim") {
                let lit: LitStr = m.value()?.parse()?;
                if !["2d", "3d"].contains(&lit.value().as_str()) {
                    return Err(syn::Error::new(
                        lit.span(),
                        format!("{c}: a storage texture's `dim` must be \"2d\" or \"3d\""),
                    ));
                }
                dim = lit.value();
            } else {
                let supported = if contract.is_compute() {
                    "read, write, read_write, ping_pong, format = \"..\", dim = \"2d\"|\"3d\""
                } else {
                    "read, format = \"..\", dim = \"2d\"|\"3d\""
                };
                return Err(unknown_arg(contract, Attr::StorageTexture, &m, supported));
            }
            Ok(())
        })?;
    }
    let example = if contract.is_compute() {
        "#[storage_texture(write, format = \"rgba32float\")]"
    } else {
        "#[storage_texture(read, format = \"rgba8unorm\")]"
    };
    if ping_pong {
        if access.is_some() {
            return Err(syn::Error::new(
                attr.path().span(),
                "Kernel: #[storage_texture(ping_pong, format = \"..\")] accepts no access mode \
                 (it generates `<field>_in` texture_2d<f32> and `<field>_out` storage texture \
                 write)",
            ));
        }
        access = Some(Access::Write);
    }
    let Some(access) = access else {
        return Err(syn::Error::new(
            attr.path().span(),
            format!("{c}: specify the access mode: {example}"),
        ));
    };
    let Some(format) = format else {
        return Err(syn::Error::new(
            attr.path().span(),
            format!("{c}: missing format: {example}"),
        ));
    };
    // A kernel names formats in lowercase WGSL; a material keeps the spelling and maps it to a
    // `TextureFormat` variant later.
    let format = if contract.is_compute() {
        format.value().to_ascii_lowercase()
    } else {
        format.value()
    };
    Ok(FieldKind::StorageTexture {
        access,
        format,
        dim,
        ping_pong,
    })
}

fn parse_view(contract: Contract, attr: &Attribute) -> syn::Result<FieldKind> {
    let mut view = "Uniform";
    if is_list(attr) {
        attr.parse_nested_meta(|m| {
            if m.path.is_ident("uniform") {
                view = "Uniform";
            } else if m.path.is_ident("depth") {
                view = "Depth";
            } else if m.path.is_ident("normal") {
                view = "Normal";
            } else if m.path.is_ident("info") {
                view = "Info";
            } else {
                return Err(unknown_arg(
                    contract,
                    Attr::View,
                    &m,
                    "uniform, depth, normal, info",
                ));
            }
            Ok(())
        })?;
    }
    Ok(FieldKind::View(view))
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    fn parse(contract: Contract, f: syn::Field) -> Result<Option<FieldKind>, String> {
        parse_field(contract, &f).map_err(|e| e.to_string())
    }

    fn named(attrs: Vec<syn::Attribute>) -> syn::Field {
        let mut f: syn::Field =
            syn::parse::Parser::parse2(syn::Field::parse_named, quote::quote!(x: f32)).unwrap();
        f.attrs = attrs;
        f
    }

    fn err(contract: Contract, attr: syn::Attribute) -> String {
        parse(contract, named(vec![attr])).expect_err("should be rejected")
    }

    #[test]
    fn unsupported_attribute_lists_the_allow_list() {
        let e = err(Contract::PostProcessMaterial, parse_quote!(#[instance]));
        assert!(
            e.starts_with(
                "`#[instance]` is not supported on PostProcessMaterial (supported: #[param], \
                 #[texture], #[variant], #[weight], #[order])"
            ),
            "{e}"
        );
        let e = err(Contract::SpriteSurface, parse_quote!(#[blend]));
        assert!(e.contains("`#[blend]` is not supported on SpriteSurface (supported: #[param], #[texture], #[variant])"), "{e}");
        let e = err(Contract::ParticleModule, parse_quote!(#[storage(read)]));
        assert!(
            e.contains(
                "`#[storage]` is not supported on ParticleModule (supported: #[param], \
                 #[texture], #[curve], #[gradient], #[mesh_sampler])"
            ),
            "{e}"
        );
        let e = err(
            Contract::SurfaceMaterial2d,
            parse_quote!(#[storage_texture(read, format = "r32float")]),
        );
        assert!(
            e.contains("not supported on SurfaceMaterial2d")
                && e.contains("#[texture] on a GpuTexture"),
            "{e}"
        );
        let e = err(Contract::Kernel, parse_quote!(#[instance]));
        assert!(
            e.contains("not supported on Kernel") && e.contains("#[param] (alias: #[uniform])"),
            "{e}"
        );
        let e = err(Contract::SurfaceMaterial, parse_quote!(#[weight]));
        assert!(
            e.contains("`#[weight]` is not supported on SurfaceMaterial"),
            "{e}"
        );
    }

    #[test]
    fn curve_and_gradient_are_not_supported_yet_outside_particle_modules() {
        for contract in [
            Contract::Kernel,
            Contract::SurfaceMaterial,
            Contract::SurfaceMaterial2d,
            Contract::SpriteSurface,
            Contract::PostProcessMaterial,
        ] {
            for (attr, name) in [
                (parse_quote!(#[curve]), "curve"),
                (parse_quote!(#[gradient]), "gradient"),
                (parse_quote!(#[mesh_sampler]), "mesh_sampler"),
            ] {
                let e = err(contract, attr);
                assert!(
                    e.starts_with(&format!(
                        "`#[{name}]` is not supported yet on {}",
                        contract.name()
                    )),
                    "{e}"
                );
            }
        }
    }

    #[test]
    fn particle_modules_take_curves_and_gradients_with_an_optional_sample_count() {
        for (attr, want) in [
            (parse_quote!(#[curve]), FieldKind::Curve { samples: 64 }),
            (
                parse_quote!(#[gradient]),
                FieldKind::Gradient { samples: 64 },
            ),
            (
                parse_quote!(#[curve(samples = 256)]),
                FieldKind::Curve { samples: 256 },
            ),
            (
                parse_quote!(#[gradient(samples = 16)]),
                FieldKind::Gradient { samples: 16 },
            ),
            (parse_quote!(#[mesh_sampler]), FieldKind::MeshSampler),
        ] {
            let k = parse(Contract::ParticleModule, named(vec![attr])).unwrap();
            assert_eq!(format!("{k:?}"), format!("{:?}", Some(want)));
        }
        for bad in [
            parse_quote!(#[curve(samples = 6)]),
            parse_quote!(#[curve(samples = 2048)]),
            parse_quote!(#[curve(samples = 0)]),
        ] {
            let e = err(Contract::ParticleModule, bad);
            assert!(e.contains("takes a multiple of 4 from 4 to 1024"), "{e}");
        }
        let e = err(Contract::ParticleModule, parse_quote!(#[curve(points = 8)]));
        assert!(
            e.contains("unknown argument") && e.contains("samples = N"),
            "{e}"
        );
    }

    #[test]
    fn two_annotations_are_rejected() {
        let f = named(vec![parse_quote!(#[param]), parse_quote!(#[texture])]);
        let e = parse(Contract::SurfaceMaterial, f).unwrap_err();
        assert!(
            e.contains("SurfaceMaterial: a field can only have one annotation"),
            "{e}"
        );
    }

    #[test]
    fn foreign_attributes_and_plain_fields_are_ignored() {
        let f = named(vec![
            parse_quote!(#[doc = "x"]),
            parse_quote!(#[serde(skip)]),
        ]);
        assert!(parse(Contract::PostProcessMaterial, f).unwrap().is_none());
    }

    #[test]
    fn uniform_is_the_kernel_spelling_of_param() {
        let u = parse(Contract::Kernel, named(vec![parse_quote!(#[uniform])]));
        let p = parse(Contract::Kernel, named(vec![parse_quote!(#[param])]));
        assert!(matches!(u, Ok(Some(FieldKind::Param))));
        assert!(matches!(p, Ok(Some(FieldKind::Param))));
        // `uniform` is not part of the other derives' vocabulary: rustc rejects it first, the
        // parser leaves it alone.
        let f = named(vec![parse_quote!(#[uniform])]);
        assert!(parse(Contract::SurfaceMaterial, f).unwrap().is_none());
    }

    #[test]
    fn kernel_params_take_no_arguments_materials_take_metadata() {
        let e = err(Contract::Kernel, parse_quote!(#[param(range = 0.0..=1.0)]));
        assert!(e.contains("Kernel: #[param] takes no arguments"), "{e}");
        let e = err(Contract::Kernel, parse_quote!(#[uniform(0)]));
        assert!(e.contains("Kernel: #[uniform] takes no arguments"), "{e}");
        let ok = parse(
            Contract::ParticleModule,
            named(vec![
                parse_quote!(#[param(range = 0.0..=1.0, ui = "slider")]),
            ]),
        );
        assert!(matches!(ok, Ok(Some(FieldKind::Param))));
        let e = err(
            Contract::PostProcessMaterial,
            parse_quote!(#[param(speed = 1)]),
        );
        assert!(
            e.contains("PostProcessMaterial: unknown argument in #[param(..)]"),
            "{e}"
        );
    }

    /// `#[param(group = "..")]` (prism-az1.6, decision D8's allow-list): the category of the
    /// Details panel. Materials, particle modules and the other schema derives take it (also next
    /// to `range` and `ui`, on `#[texture]`, `#[curve]` and `#[gradient]`); a `Kernel` has no
    /// inspector fields and still refuses every argument; an empty name is an error.
    #[test]
    fn param_group_is_accepted_where_the_schema_is() {
        for contract in [
            Contract::SurfaceMaterial,
            Contract::SurfaceMaterial2d,
            Contract::SpriteSurface,
            Contract::PostProcessMaterial,
            Contract::ParticleModule,
        ] {
            for attr in [
                parse_quote!(#[param(group = "Wind")]),
                parse_quote!(#[param(range = 0.0..=2.0, ui = "slider", group = "Wind")]),
                parse_quote!(#[texture(group = "Maps")]),
            ] {
                let ok = parse(contract, named(vec![attr]));
                assert!(ok.is_ok(), "{contract:?}: {ok:?}");
            }
        }
        for attr in [
            parse_quote!(#[curve(samples = 16, group = "Over life")]),
            parse_quote!(#[curve(group = "Over life")]),
            parse_quote!(#[gradient(group = "Over life")]),
        ] {
            let ok = parse(Contract::ParticleModule, named(vec![attr]));
            assert!(ok.is_ok(), "{ok:?}");
        }
        let e = err(Contract::Kernel, parse_quote!(#[param(group = "Wind")]));
        assert!(e.contains("Kernel: #[param] takes no arguments"), "{e}");
        let e = err(
            Contract::SurfaceMaterial,
            parse_quote!(#[param(group = "")]),
        );
        assert!(e.contains("not an empty string"), "{e}");
        let e = err(Contract::SurfaceMaterial, parse_quote!(#[param(group = 3)]));
        assert!(!e.is_empty(), "{e}");
    }

    #[test]
    fn argument_errors_name_the_actual_derive() {
        let e = err(
            Contract::SpriteSurface,
            parse_quote!(#[texture(dim = "4d")]),
        );
        assert!(e.contains("SpriteSurface: `dim` must be one of"), "{e}");
        let e = err(Contract::SurfaceMaterial2d, parse_quote!(#[storage(write)]));
        assert!(
            e.contains("SurfaceMaterial2d: materials only read storage"),
            "{e}"
        );
        let e = err(Contract::Kernel, parse_quote!(#[texture(dim = "cube")]));
        assert!(
            e.contains("Kernel: `dim` must be one of \"2d\", \"3d\""),
            "{e}"
        );
        let e = err(
            Contract::PostProcessMaterial,
            parse_quote!(#[variant(default)]),
        );
        assert!(
            e.contains("PostProcessMaterial: #[variant] takes no arguments"),
            "{e}"
        );
    }

    #[test]
    fn kernel_bindings_parse() {
        let k = parse(
            Contract::Kernel,
            named(vec![parse_quote!(#[storage(read_write, atomic)])]),
        );
        assert!(matches!(
            k,
            Ok(Some(FieldKind::Storage {
                access: Access::ReadWrite,
                atomic: true,
                ping_pong: false
            }))
        ));
        let k = parse(
            Contract::Kernel,
            named(vec![
                parse_quote!(#[storage_texture(write, format = "R32Float", dim = "3d")]),
            ]),
        );
        let Ok(Some(FieldKind::StorageTexture { format, dim, .. })) = k else {
            panic!("expected a storage texture");
        };
        assert_eq!((format.as_str(), dim.as_str()), ("r32float", "3d"));
        let e = err(Contract::Kernel, parse_quote!(#[storage]));
        assert!(e.contains("Kernel: specify the access mode"), "{e}");
    }

    #[test]
    fn material_formats_are_a_subset_of_kernel_formats() {
        // `r8unorm` is a valid kernel format and not a material one.
        let attr: syn::Attribute = parse_quote!(#[storage_texture(read, format = "r8unorm")]);
        assert!(parse(Contract::Kernel, named(vec![attr.clone()])).is_ok());
        let e = parse(Contract::SurfaceMaterial, named(vec![attr])).unwrap_err();
        assert!(
            e.contains("SurfaceMaterial: unknown storage texture format `r8unorm`"),
            "{e}"
        );
    }
    /// The derive itself reports the uniform error (through `to_compile_error`), with the field
    /// attribute as the span.
    #[test]
    fn derives_report_the_uniform_error() {
        use quote::quote;
        let cases: [(&str, proc_macro2::TokenStream); 6] = [
            (
                "`#[instance]` is not supported on PostProcessMaterial (supported: #[param], \
                 #[texture], #[variant], #[weight], #[order])",
                crate::post_material::derive(quote! {
                    #[post(shader = "post/x.wesl")]
                    struct E { #[instance] x: f32 }
                }),
            ),
            (
                "`#[instance]` is not supported on SpriteSurface",
                crate::sprite_surface::derive(quote! {
                    #[sprite(shader = "x.wesl")]
                    struct E { #[instance] x: f32 }
                }),
            ),
            (
                "`#[view]` is not supported on SurfaceMaterial2d",
                crate::surface_material_2d::derive(quote! {
                    #[material2d(shader = "x.wesl")]
                    struct E { #[view] x: f32 }
                }),
            ),
            (
                "`#[curve]` is not supported yet on SurfaceMaterial",
                crate::surface_material::derive(quote! {
                    #[material(shader = "x.wesl")]
                    struct E { #[curve] x: f32 }
                }),
            ),
            (
                "`#[blend]` is not supported on Kernel",
                crate::kernel::derive(quote! {
                    #[kernel(shader = "x.wesl")]
                    struct E { #[blend] x: f32 }
                }),
            ),
            (
                "`#[storage]` is not supported on ParticleModule",
                crate::particle_module::derive(quote! {
                    #[particles(shader = "vfx/x.wesl", capacity = 8)]
                    struct E { #[storage(read)] x: f32 }
                }),
            ),
        ];
        for (expected, out) in cases {
            let text = out.to_string();
            assert!(text.contains("compile_error"), "no error for {expected}");
            assert!(text.contains(expected), "expected `{expected}` in: {text}");
        }
    }

    /// `#[param]` and `#[uniform]` expand to the same `Kernel` (the alias has no other effect).
    #[test]
    fn kernel_param_and_uniform_expand_identically() {
        use quote::quote;
        let with = |attr: proc_macro2::TokenStream| {
            crate::kernel::derive(quote! {
                #[kernel(shader = "k.wesl")]
                struct K {
                    #[storage(read)] input: GpuBuffer<f32>,
                    #attr scale: Params,
                }
            })
            .to_string()
        };
        let p = with(quote!(#[param]));
        let u = with(quote!(#[uniform]));
        assert!(!p.contains("compile_error"), "{p}");
        assert_eq!(p, u);
    }
}
