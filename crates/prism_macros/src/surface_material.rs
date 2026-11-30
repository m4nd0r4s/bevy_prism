//! `#[derive(SurfaceMaterial)]` (`docs/phase-3-design.md` §4).
//!
//! For a type `Rock` (name `rock`), generates in a hidden module `__prism_surface_rock`
//! (`use super::*`):
//!
//! - `RockParams`: `#[gpu_type(auto_pad, uniform)]` with the `#[param]` fields +
//!   `alpha_cutoff: f32` + `flags: u32` (the WGSL name is the Rust name);
//! - `Bindings`: a shadow struct with Bevy's `#[derive(AsBindGroup)]` (uniform at binding 0,
//!   textures/samplers/storage in field order, globals at 110..); the material's `AsBindGroup`
//!   delegates to it (spike P3);
//! - `Key`: the pipeline key (`AsBindGroup::Data`): render state, the `HAS_*` bits and the
//!   `#[variant]` values.
//!
//! Plus the `AsBindGroup`, `bevy::pbr::Material` (generated shaders, `alpha_mode`,
//! `opaque_render_method`, `depth_bias`, `enable_*`, `specialize`) and
//! `prism_material::SurfaceMaterial` impls. The WESL module text, the templates and the shared
//! `specialize` live in `prism_material`, as ordinary code.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{
    Data, DeriveInput, Expr, Fields, GenericArgument, Ident, LitBool, LitInt, LitStr, Path,
    PathArguments, Type, spanned::Spanned,
};

use crate::kernel::snake_case;
use crate::paths;

#[derive(Default)]
struct MaterialArgs {
    shader: Option<LitStr>,
    name: Option<LitStr>,
    model: Option<Expr>,
    blend: Option<Expr>,
    cull: Option<Expr>,
    render_method: Option<Expr>,
    bools: Vec<(Ident, bool)>,
    depth_bias: Option<Expr>,
    sort_bias: Option<Expr>,
    features: Vec<Ident>,
    globals: Vec<Path>,
    specialize: Option<Path>,
}

const BOOL_ARGS: &[&str] = &[
    "double_sided",
    "fog",
    "depth_write",
    "depth_test",
    "prepass",
    "shadows",
    "oit",
    "reads_scene_color",
];
const FEATURES: &[&str] = &["clearcoat", "anisotropy", "transmission", "subsurface"];

/// Models with the `light@1` lighting loop (`ShadingModel::custom_light`).
const LIGHT_MODELS: &[&str] = &["Custom", "Toon", "Foliage", "Cloth"];

/// Last identifier of a path expression (`Custom`, `ShadingModel::Toon`).
pub(crate) fn path_tail(e: &Expr) -> Option<String> {
    match e {
        Expr::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        Expr::Paren(p) => path_tail(&p.expr),
        Expr::Group(g) => path_tail(&g.expr),
        _ => None,
    }
}

/// v0.5 restrictions for `model = Custom | Toon | Foliage | Cloth` (`docs/phase-5-design.md`
/// §2.3): no `features(..)` (the lighting loop has no clearcoat, anisotropy, transmission or
/// subsurface) and no `render_method = Deferred` (the deferred lighting pass belongs to Bevy).
fn check_light_model(args: &MaterialArgs) -> syn::Result<()> {
    let Some(model) = args.model.as_ref().and_then(path_tail) else {
        return Ok(());
    };
    if !LIGHT_MODELS.contains(&model.as_str()) {
        return Ok(());
    }
    if let Some(f) = args.features.first() {
        return Err(syn::Error::new(
            f.span(),
            format!(
                "SurfaceMaterial: model = {model} does not support `features({f})` in v0.5: the \
                 light@1 lighting loop has no clearcoat, anisotropy, transmission or subsurface \
                 (docs/phase-5-design.md §2.3); use model = Lit for these features"
            ),
        ));
    }
    if let Some(rm) = &args.render_method
        && path_tail(rm).as_deref() == Some("Deferred")
    {
        return Err(syn::Error::new(
            rm.span(),
            format!(
                "SurfaceMaterial: model = {model} is always forward (the deferred lighting pass \
                 belongs to Bevy); remove `render_method = Deferred`"
            ),
        ));
    }
    Ok(())
}

fn parse_material_args(input: &DeriveInput) -> syn::Result<MaterialArgs> {
    let mut a = MaterialArgs::default();
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("material")) {
        attr.parse_nested_meta(|m| {
            let id = m
                .path
                .get_ident()
                .map(|i| i.to_string())
                .unwrap_or_default();
            match id.as_str() {
                "shader" => a.shader = Some(m.value()?.parse()?),
                "name" => {
                    let lit: LitStr = m.value()?.parse()?;
                    let v = lit.value();
                    if v.is_empty()
                        || v.starts_with(|c: char| c.is_ascii_digit())
                        || !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    {
                        return Err(syn::Error::new(
                            lit.span(),
                            "SurfaceMaterial: `name` must be a WESL identifier (snake_case)",
                        ));
                    }
                    a.name = Some(lit);
                }
                "model" => a.model = Some(m.value()?.parse()?),
                "blend" => a.blend = Some(m.value()?.parse()?),
                "cull" => a.cull = Some(m.value()?.parse()?),
                "render_method" => a.render_method = Some(m.value()?.parse()?),
                "depth_bias" => a.depth_bias = Some(m.value()?.parse()?),
                "sort_bias" => a.sort_bias = Some(m.value()?.parse()?),
                "contract" => {
                    let lit: LitInt = m.value()?.parse()?;
                    if lit.base10_parse::<u32>()? != 1 {
                        return Err(syn::Error::new(
                            lit.span(),
                            "SurfaceMaterial: only the `surface@1` contract exists (contract = 1)",
                        ));
                    }
                }
                "features" => m.parse_nested_meta(|f| {
                    let name = f
                        .path
                        .get_ident()
                        .map(|i| i.to_string())
                        .unwrap_or_default();
                    if !FEATURES.contains(&name.as_str()) {
                        return Err(f.error(format!(
                            "SurfaceMaterial: unknown feature (expected: {})",
                            FEATURES.join(", ")
                        )));
                    }
                    a.features.push(Ident::new(&name, f.path.span()));
                    Ok(())
                })?,
                "globals" => m.parse_nested_meta(|g| {
                    a.globals.push(g.path.clone());
                    Ok(())
                })?,
                "specialize" => a.specialize = Some(m.value()?.parse()?),
                b if BOOL_ARGS.contains(&b) => {
                    let v = match m.value() {
                        Ok(v) => v.parse::<LitBool>()?.value,
                        Err(_) => true,
                    };
                    a.bools.push((Ident::new(b, m.path.span()), v));
                }
                _ => {
                    return Err(m.error(
                        "SurfaceMaterial: unknown argument in #[material(..)] (see the \
                         documentation of prism_material::material)",
                    ));
                }
            }
            Ok(())
        })?;
    }
    Ok(a)
}

pub(crate) enum FieldKind {
    Param,
    Instance,
    Texture {
        dim: String,
    },
    Storage,
    /// `#[storage_texture(read, format = "..")]` (prism-aov.29).
    StorageTexture {
        format: String,
        dim: String,
    },
    Variant,
    Blend,
}

pub(crate) fn parse_field_kind(f: &syn::Field) -> syn::Result<Option<FieldKind>> {
    let mut out: Option<FieldKind> = None;
    for attr in &f.attrs {
        let p = attr.path();
        let kind = if p.is_ident("param") {
            // `range`/`ui`: inspector metadata (Phase 4), accepted and ignored here.
            if matches!(attr.meta, syn::Meta::List(_)) {
                attr.parse_nested_meta(|m| {
                    if m.path.is_ident("range") || m.path.is_ident("ui") {
                        let _: Expr = m.value()?.parse()?;
                        Ok(())
                    } else {
                        Err(m.error(
                            "SurfaceMaterial: expected #[param(range = a..=b, ui = \"..\")]",
                        ))
                    }
                })?;
            }
            FieldKind::Param
        } else if p.is_ident("texture") {
            let mut dim = "2d".to_string();
            if matches!(attr.meta, syn::Meta::List(_)) {
                attr.parse_nested_meta(|m| {
                    if m.path.is_ident("dim") {
                        let lit: LitStr = m.value()?.parse()?;
                        let v = lit.value();
                        if !["2d", "cube", "3d", "2d_array"].contains(&v.as_str()) {
                            return Err(syn::Error::new(
                                lit.span(),
                                "SurfaceMaterial: `dim` must be \"2d\", \"cube\", \"3d\" or \"2d_array\"",
                            ));
                        }
                        dim = v;
                    } else if m.path.is_ident("srgb") || m.path.is_ident("normal_map") {
                        // Only format validation (a warning) in the design; accepted and ignored.
                    } else if m.path.is_ident("sampler") {
                        let _: LitStr = m.value()?.parse()?;
                    } else {
                        return Err(m.error(
                            "SurfaceMaterial: expected #[texture(dim = \"..\", srgb, normal_map)]",
                        ));
                    }
                    Ok(())
                })?;
            }
            FieldKind::Texture { dim }
        } else if p.is_ident("storage") {
            let mut ok = false;
            attr.parse_nested_meta(|m| {
                if m.path.is_ident("read") {
                    ok = true;
                    Ok(())
                } else if m.path.is_ident("read_write") || m.path.is_ident("write") {
                    Err(m.error(
                        "SurfaceMaterial: materials only read storage in v0.3 (writing from \
                         vertex/fragment requires features and breaks batching); use \
                         #[storage(read)] and write the buffer in a kernel",
                    ))
                } else {
                    Err(m.error("SurfaceMaterial: expected #[storage(read)]"))
                }
            })?;
            if !ok {
                return Err(syn::Error::new(
                    attr.span(),
                    "SurfaceMaterial: expected #[storage(read)]",
                ));
            }
            FieldKind::Storage
        } else if p.is_ident("storage_texture") {
            let mut read = false;
            let mut format: Option<LitStr> = None;
            let mut dim = "2d".to_string();
            attr.parse_nested_meta(|m| {
                if m.path.is_ident("read") {
                    read = true;
                } else if m.path.is_ident("write") || m.path.is_ident("read_write") {
                    return Err(m.error(
                        "SurfaceMaterial: materials only read storage textures (writing from \
                         vertex/fragment is not supported); use #[storage_texture(read, format = \
                         \"..\")] and write the texture in a kernel",
                    ));
                } else if m.path.is_ident("format") {
                    format = Some(m.value()?.parse()?);
                } else if m.path.is_ident("dim") {
                    let lit: LitStr = m.value()?.parse()?;
                    if !["2d", "3d"].contains(&lit.value().as_str()) {
                        return Err(syn::Error::new(
                            lit.span(),
                            "SurfaceMaterial: a storage texture's `dim` must be \"2d\" or \"3d\"",
                        ));
                    }
                    dim = lit.value();
                } else {
                    return Err(m.error(
                        "SurfaceMaterial: expected #[storage_texture(read, format = \"rgba8unorm\")]",
                    ));
                }
                Ok(())
            })?;
            if !read {
                return Err(syn::Error::new(
                    attr.span(),
                    "SurfaceMaterial: specify the access mode: #[storage_texture(read, format = \"..\")]",
                ));
            }
            let Some(format) = format else {
                return Err(syn::Error::new(
                    attr.span(),
                    "SurfaceMaterial: missing format: #[storage_texture(read, format = \"rgba8unorm\")]",
                ));
            };
            if storage_format_variant(&format.value()).is_none() {
                return Err(syn::Error::new(
                    format.span(),
                    format!(
                        "SurfaceMaterial: unknown storage texture format (expected: {})",
                        STORAGE_FORMATS
                            .iter()
                            .map(|(n, _)| *n)
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ));
            }
            FieldKind::StorageTexture {
                format: format.value(),
                dim,
            }
        } else if p.is_ident("variant") {
            FieldKind::Variant
        } else if p.is_ident("blend") {
            FieldKind::Blend
        } else if p.is_ident("instance") {
            FieldKind::Instance
        } else {
            continue;
        };
        if out.is_some() {
            return Err(syn::Error::new(
                f.span(),
                "SurfaceMaterial: a field can only have one annotation (param, texture, storage, \
                 variant, instance or blend)",
            ));
        }
        out = Some(kind);
    }
    Ok(out)
}

/// Storage texture formats (WGSL name → `TextureFormat` variant).
const STORAGE_FORMATS: &[(&str, &str)] = &[
    ("rgba8unorm", "Rgba8Unorm"),
    ("rgba8snorm", "Rgba8Snorm"),
    ("rgba8uint", "Rgba8Uint"),
    ("rgba8sint", "Rgba8Sint"),
    ("rgba16uint", "Rgba16Uint"),
    ("rgba16sint", "Rgba16Sint"),
    ("rgba16float", "Rgba16Float"),
    ("r32uint", "R32Uint"),
    ("r32sint", "R32Sint"),
    ("r32float", "R32Float"),
    ("rg32uint", "Rg32Uint"),
    ("rg32sint", "Rg32Sint"),
    ("rg32float", "Rg32Float"),
    ("rgba32uint", "Rgba32Uint"),
    ("rgba32sint", "Rgba32Sint"),
    ("rgba32float", "Rgba32Float"),
    ("bgra8unorm", "Bgra8Unorm"),
];

fn storage_format_variant(name: &str) -> Option<&'static str> {
    STORAGE_FORMATS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| *v)
}

/// `Option<..>`?
pub(crate) fn is_option(ty: &Type) -> bool {
    matches!(ty, Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "Option"))
}

/// `GpuTexture` (a texture written by a kernel)?
pub(crate) fn is_gpu_texture(ty: &Type) -> bool {
    matches!(ty, Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "GpuTexture"))
}

/// `GpuBuffer<T>` → `T`.
pub(crate) fn buffer_elem(ty: &Type) -> Option<&Type> {
    let Type::Path(p) = ty else { return None };
    let seg = p.path.segments.last()?;
    if seg.ident != "GpuBuffer" {
        return None;
    }
    let PathArguments::AngleBracketed(args) = &seg.arguments else {
        return None;
    };
    match args.args.first()? {
        GenericArgument::Type(t) => Some(t),
        _ => None,
    }
}

/// Unsuffixed integer literal (Bevy's `AsBindGroup` attributes expect `1`, not `1u32`).
pub(crate) fn lit(v: u32) -> proc_macro2::Literal {
    proc_macro2::Literal::u32_unsuffixed(v)
}

fn shader_def(name: &str) -> String {
    name.to_ascii_uppercase()
}

pub fn derive(input: TokenStream) -> TokenStream {
    let input = match syn::parse2::<DeriveInput>(input) {
        Ok(i) => i,
        Err(e) => return e.to_compile_error(),
    };
    derive_impl(input).unwrap_or_else(|e| e.to_compile_error())
}

fn derive_impl(input: DeriveInput) -> syn::Result<TokenStream> {
    let ident = &input.ident;
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new(
            input.generics.span(),
            "SurfaceMaterial: generic structs are not supported",
        ));
    }
    let args = parse_material_args(&input)?;
    check_light_model(&args)?;
    let shader = args.shader.clone().ok_or_else(|| {
        syn::Error::new(
            ident.span(),
            "SurfaceMaterial: missing #[material(shader = \"materials/x.wesl\")]",
        )
    })?;
    let name = args
        .name
        .as_ref()
        .map(LitStr::value)
        .unwrap_or_else(|| snake_case(&ident.to_string()));
    crate::wgsl_names::check_wgsl_name(&name, ident.span(), "the material name")?;
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            ident.span(),
            "SurfaceMaterial: only structs are supported",
        ));
    };
    let fields: Vec<&syn::Field> = match &data.fields {
        Fields::Named(n) => n.named.iter().collect(),
        Fields::Unit => Vec::new(),
        Fields::Unnamed(_) => {
            return Err(syn::Error::new(
                ident.span(),
                "SurfaceMaterial: only structs with named fields are supported",
            ));
        }
    };

    let m = paths::material();
    let p = quote!(#m::__private);
    let g = quote!(#p::gpu);
    let module = format_ident!("__prism_surface_{}", name, span = Span::call_site());
    let params_ident = format_ident!("{}Params", ident, span = Span::call_site());

    let mut param_names = Vec::new();
    let mut param_tys = Vec::new();
    // Shadow struct (`AsBindGroup`): declarations, values and the description for the WESL module.
    let mut shadow_fields = Vec::new();
    let mut shadow_values = Vec::new();
    // Field names of the shadow struct (for the twin with the debug binding).
    let mut shadow_names: Vec<Ident> = Vec::new();
    let mut binding_descs = Vec::new();
    let mut registers = Vec::new();
    let mut has_bits = Vec::new();
    let mut variant_fields = Vec::new();
    let mut variant_values = Vec::new();
    let mut variant_defs = Vec::new();
    let mut blend_field: Option<Ident> = None;
    let mut gpu_reads = Vec::new();
    let mut inst_names = Vec::new();
    let mut inst_tys = Vec::new();
    let mut slot: u32 = 1;
    let mut mat_list = Vec::new();

    for f in &fields {
        let fname = f.ident.clone().expect("named fields");
        let fstr = fname.to_string();
        let ty = &f.ty;
        let Some(kind) = parse_field_kind(f)? else {
            continue;
        };
        if !matches!(kind, FieldKind::Variant | FieldKind::Blend) {
            crate::wgsl_names::check_wgsl_name(&fstr, fname.span(), "the field")?;
        }
        if let Some(k) = match kind {
            FieldKind::Param => Some(crate::mat_fields::MatKind::Param),
            FieldKind::Texture { .. } => Some(crate::mat_fields::MatKind::Texture),
            FieldKind::Variant => Some(crate::mat_fields::MatKind::Variant),
            FieldKind::Blend => Some(crate::mat_fields::MatKind::Blend),
            _ => None,
        } {
            mat_list.push(crate::mat_fields::MatField { field: f, kind: k });
        }
        match kind {
            FieldKind::Instance => {
                inst_names.push(fname.clone());
                inst_tys.push(ty.clone());
                registers.push(quote!(#g::GpuTypeAppExt::register_gpu_type::<#ty>(app);));
            }
            FieldKind::Param => {
                param_names.push(fname.clone());
                param_tys.push(ty.clone());
                registers.push(quote!(#g::GpuTypeAppExt::register_gpu_type::<#ty>(app);));
            }
            FieldKind::Texture { dim } => {
                let (tex, smp) = (lit(slot), lit(slot + 1));
                let slot_v = slot;
                let dim_attr = (dim != "2d").then(|| quote!(, dimension = #dim));
                if is_gpu_texture(ty) {
                    // Texture written by a kernel: sampled here, a consumer in the graph.
                    shadow_fields.push(quote! {
                        #[texture(#tex #dim_attr)]
                        #[sampler(#smp)]
                        pub #fname: #p::Handle<#p::Image>
                    });
                    shadow_values.push(quote!(#fname: ::core::clone::Clone::clone(&self.#fname.0)));
                    gpu_reads.push(quote!(#p::graph::GpuResource::Image(self.#fname.0.id())));
                } else {
                    shadow_fields.push(quote! {
                        #[texture(#tex #dim_attr)]
                        #[sampler(#smp)]
                        pub #fname: #ty
                    });
                    shadow_values.push(quote!(#fname: ::core::clone::Clone::clone(&self.#fname)));
                }
                binding_descs.push(quote! {
                    out.extend(#m::material::MaterialBinding::texture(#fstr, #slot_v, #dim));
                });
                shadow_names.push(fname.clone());
                if is_option(ty) {
                    let bit = 1u32 << has_bits.len();
                    let def = format!("HAS_{}", shader_def(&fstr));
                    has_bits.push((fname.clone(), bit, def));
                }
                slot += 2;
            }
            FieldKind::Storage => {
                let elem = buffer_elem(ty).ok_or_else(|| {
                    syn::Error::new(
                        ty.span(),
                        "SurfaceMaterial: #[storage(read)] expects a `GpuBuffer<T>` field",
                    )
                })?;
                let slot_l = lit(slot);
                shadow_fields.push(quote! {
                    #[storage(#slot_l, read_only)]
                    pub #fname: #p::Handle<#p::ShaderBuffer>
                });
                shadow_values
                    .push(quote!(#fname: ::core::clone::Clone::clone(self.#fname.handle())));
                shadow_names.push(fname.clone());
                binding_descs.push(quote! {
                    out.push(#m::material::MaterialBinding::storage::<#elem>(#fstr, #slot));
                });
                registers.push(quote!(#g::GpuTypeAppExt::register_gpu_type::<#elem>(app);));
                gpu_reads.push(quote!(#p::graph::GpuResource::Buffer(self.#fname.id())));
                slot += 1;
            }
            FieldKind::StorageTexture { format, dim } => {
                let slot_l = lit(slot);
                let slot_v = slot;
                let variant = Ident::new(
                    storage_format_variant(&format).expect("validated during parsing"),
                    Span::call_site(),
                );
                let fmt = format.to_ascii_lowercase();
                let dim_attr = dim.clone();
                let st_attr = quote! {
                    #[storage_texture(
                        #slot_l,
                        image_format = #variant,
                        access = ReadOnly,
                        dimension = #dim_attr,
                        visibility(vertex, fragment)
                    )]
                };
                if is_gpu_texture(ty) {
                    shadow_fields.push(quote! {
                        #st_attr
                        pub #fname: #p::Handle<#p::Image>
                    });
                    shadow_values.push(quote!(#fname: ::core::clone::Clone::clone(&self.#fname.0)));
                    gpu_reads.push(quote!(#p::graph::GpuResource::Image(self.#fname.0.id())));
                } else {
                    shadow_fields.push(quote! {
                        #st_attr
                        pub #fname: #ty
                    });
                    shadow_values.push(quote!(#fname: ::core::clone::Clone::clone(&self.#fname)));
                }
                binding_descs.push(quote! {
                    out.push(#m::material::MaterialBinding::storage_texture(#fstr, #slot_v, #fmt, #dim));
                });
                shadow_names.push(fname.clone());
                slot += 1;
            }
            FieldKind::Variant => {
                let def = shader_def(&fstr);
                variant_fields.push(quote!(pub #fname: #ty));
                variant_values.push(quote!(#fname: ::core::clone::Clone::clone(&self.#fname)));
                variant_defs.push(quote! {
                    #p::shader::ShaderDefSource::push_shader_defs(&k.#fname, #def, &mut defs);
                });
            }
            FieldKind::Blend => {
                if blend_field.is_some() {
                    return Err(syn::Error::new(
                        f.span(),
                        "SurfaceMaterial: only one #[blend] field is allowed",
                    ));
                }
                blend_field = Some(fname.clone());
            }
        }
    }
    if slot > 100 {
        return Err(syn::Error::new(
            ident.span(),
            "SurfaceMaterial: user bindings go past 99 (range 0–99)",
        ));
    }

    // `#[instance]`: a `<Type>Instance` component + a `GpuComponentArrayBuffer` at binding 100.
    let vis = &input.vis;
    let inst_ident = format_ident!("{}Instance", ident, span = Span::call_site());
    let instance_items = if inst_names.is_empty() {
        None
    } else {
        let b_l = lit(100);
        shadow_fields.push(quote! {
            #[storage(#b_l, read_only)]
            pub __instances: #p::Handle<#p::ShaderBuffer>
        });
        shadow_values.push(quote!(__instances: #m::instance::instances_handle(#name)));
        shadow_names.push(format_ident!("__instances"));
        binding_descs.push(quote! {
            out.push(#m::material::MaterialBinding::storage::<#module::#inst_ident>(
                "instances",
                #m::instance::INSTANCE_BINDING,
            ));
        });
        registers.push(quote!(#g::GpuTypeAppExt::register_gpu_type::<#module::#inst_ident>(app);));
        registers.push(quote!(#m::instance::add_instance_buffer::<#inst_ident>(app, #name);));
        let doc = format!(
            "Per-entity parameters of [`{ident}`] (`#[instance]`): put this component on the \
             mesh entity; in the shader, `{name}::instance_at(in.tag)`. Generated by \
             `#[derive(SurfaceMaterial)]`."
        );
        let label = format!("{name} instances");
        // The user's component has no padding (literal constructor); `Out` is the `auto_pad`
        // twin (same WGSL name) in the hidden module.
        Some(quote! {
            #[doc = #doc]
            #[derive(#p::Component, Clone, Copy, Debug)]
            #vis struct #inst_ident {
                #(pub #inst_names: #inst_tys,)*
            }

            #[automatically_derived]
            impl #p::GpuComponentArrayBuffer for #inst_ident {
                type QueryData = &'static Self;
                type QueryFilter = #p::Changed<Self>;
                type Out = #module::#inst_ident;

                fn extract_component(
                    item: #p::QueryItem<'_, '_, Self::QueryData>,
                ) -> ::core::option::Option<Self::Out> {
                    ::core::option::Option::Some(#module::#inst_ident::new(
                        #(item.#inst_names,)*
                    ))
                }

                fn label() -> #p::Cow<'static, str> {
                    #p::Cow::Borrowed(#label)
                }
            }
        })
    };

    let inst_gpu = (!inst_names.is_empty()).then(|| {
        quote! {
            /// GPU layout (storage, `auto_pad`) of the `#[instance]` component.
            #[#g::gpu_type(auto_pad)]
            #[derive(Clone, Copy, Debug)]
            pub struct #inst_ident {
                #(pub #inst_names: #inst_tys,)*
            }
        }
    });

    // Globals: bindings 110.. (in `globals(..)` order).
    let mut global_defs = Vec::new();
    let mut global_names = Vec::new();
    for (i, gty) in args.globals.iter().enumerate() {
        let b = 110 + i as u32;
        if b > 125 {
            return Err(syn::Error::new(
                gty.span(),
                "SurfaceMaterial: at most 16 globals",
            ));
        }
        let field = format_ident!("__global_{}", i);
        let b_l = lit(b);
        shadow_fields.push(quote! {
            #[storage(#b_l, read_only)]
            pub #field: #p::Handle<#p::ShaderBuffer>
        });
        shadow_values.push(quote!(#field: #g::globals::globals_handle::<#gty>()));
        shadow_names.push(field.clone());
        global_defs.push(quote! {
            defs.extend(#g::globals::globals_shader_defs::<#gty>(#m::MATERIAL_BIND_GROUP, #b));
        });
        registers
            .push(quote!(#g::globals::MaterialGlobalsAppExt::add_material_globals::<#gty>(app);));
        global_names.push(quote!(<#gty as #g::globals::MaterialGlobals>::NAME));
    }
    let globals_method = (!global_names.is_empty()).then(|| {
        quote! {
            fn globals() -> ::std::vec::Vec<&'static str> {
                ::std::vec![#(#global_names),*]
            }
        }
    });

    // Per-type configuration.
    let mut info_sets = Vec::new();
    let mm = quote!(#m::material);
    if let Some(e) = &args.model {
        info_sets
            .push(quote!(i.model = { #[allow(unused_imports)] use #mm::ShadingModel::*; #e };));
    }
    if let Some(e) = &args.blend {
        info_sets.push(quote!(i.blend = { #[allow(unused_imports)] use #mm::Blend::*; #e };));
    }
    if let Some(e) = &args.cull {
        info_sets.push(quote!(i.cull = { #[allow(unused_imports)] use #mm::Cull::*; #e };));
    }
    if let Some(e) = &args.render_method {
        info_sets.push(
            quote!(i.render_method = { #[allow(unused_imports)] use #mm::RenderMethod::*; #e };),
        );
    }
    if let Some(e) = &args.depth_bias {
        info_sets.push(quote!(i.depth_bias = (#e) as f32;));
    }
    if let Some(e) = &args.sort_bias {
        info_sets.push(quote!(i.sort_bias = (#e) as f32;));
    }
    for (b, v) in &args.bools {
        info_sets.push(quote!(i.#b = #v;));
    }
    for f in &args.features {
        info_sets.push(quote!(i.features.#f = true;));
    }

    let blend_expr = match &blend_field {
        Some(f) => quote!(self.#f),
        None => quote!(<Self as #mm::SurfaceMaterial>::info().blend),
    };
    let blend_method = blend_field.as_ref().map(|f| {
        quote! {
            fn blend(&self) -> #mm::Blend {
                self.#f
            }
        }
    });
    let has_values: Vec<TokenStream> = has_bits
        .iter()
        .map(|(f, bit, _)| quote!(if self.#f.is_some() { has |= #bit; }))
        .collect();
    let has_defs: Vec<TokenStream> = has_bits
        .iter()
        .map(|(_, bit, def)| {
            quote!(defs.push(#p::ShaderDefVal::Bool(#def.into(), k.has & #bit != 0));)
        })
        .collect();
    let gpu_reads_method = (!gpu_reads.is_empty()).then(|| {
        quote! {
            fn gpu_reads(&self) -> ::std::vec::Vec<#p::graph::GpuResource> {
                ::std::vec![#(#gpu_reads),*]
            }
        }
    });
    let hook = args
        .specialize
        .as_ref()
        .map(|h| quote!(#h(pipeline, descriptor, layout, key)?;));
    let name_lit = &name;
    let label = format!("{name}_material");
    let default_instance = (!inst_names.is_empty()).then(|| {
        let doc = format!(
            "The [`{inst_ident}`] component with this material's `#[instance]` values (the \
             default to put on entities)."
        );
        quote! {
            #[doc = #doc]
            pub fn default_instance(&self) -> #inst_ident {
                #inst_ident {
                    #(#inst_names: ::core::clone::Clone::clone(&self.#inst_names),)*
                }
            }
        }
    });

    // Phase 4: fields by name (`.mat.ron`, inspector, save-back).
    let mat_fields = crate::mat_fields::generate(ident, &name, &mat_list, &m);

    Ok(quote! {
        #instance_items

        #mat_fields

        #[doc(hidden)]
        #[allow(non_snake_case, clippy::all, missing_docs)]
        mod #module {
            #[allow(unused_imports)]
            use super::*;

            /// A surface material's uniform (generated by `#[derive(SurfaceMaterial)]`).
            #[#g::gpu_type(auto_pad, uniform)]
            #[derive(Clone, Copy, Debug)]
            pub struct #params_ident {
                #(pub #param_names: #param_tys,)*
                pub alpha_cutoff: f32,
                pub flags: u32,
            }

            #[derive(#p::AsBindGroup)]
            pub struct Bindings {
                #[uniform(0)]
                pub params: #params_ident,
                #(#shadow_fields,)*
            }

            /// `Bindings` + the debug buffer (`@binding(127)`, fragment only; Phase 4 §4.1).
            #[derive(#p::AsBindGroup)]
            pub struct BindingsDebug {
                #[uniform(0)]
                pub params: #params_ident,
                #(#shadow_fields,)*
                #[storage(127, visibility(fragment))]
                pub __prism_debug: #p::Handle<#p::ShaderBuffer>,
            }

            impl ::core::convert::From<Bindings> for BindingsDebug {
                fn from(b: Bindings) -> Self {
                    Self {
                        params: b.params,
                        #(#shadow_names: b.#shadow_names,)*
                        __prism_debug: #p::debug::debug_buffer_handle(),
                    }
                }
            }

            /// The bind group struct in use: with the debug binding only under the `debug` feature.
            pub type Active = #p::debug::Pick<Bindings, BindingsDebug>;

            #inst_gpu

            #[derive(Clone, PartialEq, Eq, Hash)]
            pub struct Key {
                pub state: #m::specialize::SurfaceRenderState,
                pub has: u32,
                pub debug: #p::debug::DebugKey,
                #(#variant_fields,)*
            }
        }

        impl #ident {
            #default_instance

            fn __prism_bindings(&self) -> #module::Bindings {
                // The `#[instance]` fields do not go into the bind group (they go into the
                // `<Type>Instance` component); they are read here so rustc does not report
                // `field never read` in a binary that never calls `default_instance()` (prism-aov.31).
                #( let _ = &self.#inst_names; )*
                let (flags, alpha_cutoff) =
                    <Self as #mm::SurfaceMaterial>::info().flags(#blend_expr);
                #module::Bindings {
                    params: #module::#params_ident::new(
                        #(self.#param_names,)*
                        alpha_cutoff,
                        flags,
                    ),
                    #(#shadow_values,)*
                }
            }
        }

        #[automatically_derived]
        #[allow(clippy::misnamed_getters)]
        impl #mm::SurfaceMaterial for #ident {
            const NAME: &'static str = #name_lit;

            fn info() -> #mm::SurfaceMaterialInfo {
                #[allow(unused_mut)]
                let mut i = #mm::SurfaceMaterialInfo::new(#name_lit, #shader);
                #(#info_sets)*
                i
            }

            fn bindings() -> ::std::vec::Vec<#mm::MaterialBinding> {
                let mut out = ::std::vec![
                    #mm::MaterialBinding::uniform::<#module::#params_ident>("params", 0),
                ];
                #(#binding_descs)*
                out
            }

            #blend_method

            #globals_method

            #gpu_reads_method

            #[allow(unused_variables)]
            fn register_types(app: &mut #p::App) {
                #(#registers)*
            }
        }

        #[automatically_derived]
        #[allow(clippy::misnamed_getters)]
        impl #p::AsBindGroup for #ident {
            type Data = #module::Key;
            type Param = <#module::Active as #p::AsBindGroup>::Param;

            fn label() -> &'static str {
                #label
            }

            fn bind_group_data(&self) -> Self::Data {
                #[allow(unused_mut)]
                let mut has = 0u32;
                #(#has_values)*
                #module::Key {
                    state: <Self as #mm::SurfaceMaterial>::info().render_state(),
                    has,
                    debug: #p::debug::DebugKey::current(),
                    #(#variant_values,)*
                }
            }

            fn build_bind_group(
                &self,
                layout: &#p::BindGroupLayout,
                render_device: &#p::RenderDevice,
                param: &mut #p::SystemParamItem<'_, '_, Self::Param>,
                force_no_bindless: bool,
                output: &mut #p::BindGroupBuilder,
            ) -> ::core::result::Result<(), #p::AsBindGroupError> {
                <#module::Active as #p::AsBindGroup>::build_bind_group(
                    &<#module::Active as ::core::convert::From<#module::Bindings>>::from(
                        self.__prism_bindings(),
                    ),
                    layout,
                    render_device,
                    param,
                    force_no_bindless,
                    output,
                )
            }

            fn bind_group_layout_entries(
                render_device: &#p::RenderDevice,
                force_no_bindless: bool,
            ) -> ::std::vec::Vec<#p::BindGroupLayoutEntry> {
                <#module::Active as #p::AsBindGroup>::bind_group_layout_entries(
                    render_device,
                    force_no_bindless,
                )
            }
        }

        #[automatically_derived]
        #[allow(clippy::misnamed_getters)]
        impl #p::Material for #ident {
            fn vertex_shader() -> #p::ShaderRef {
                #m::codegen::SurfaceShaders::of(#name_lit).vertex.into()
            }
            fn fragment_shader() -> #p::ShaderRef {
                #m::codegen::SurfaceShaders::of(#name_lit).fragment.into()
            }
            fn prepass_vertex_shader() -> #p::ShaderRef {
                #m::codegen::SurfaceShaders::of(#name_lit).vertex.into()
            }
            fn prepass_fragment_shader() -> #p::ShaderRef {
                #m::codegen::SurfaceShaders::of(#name_lit).prepass.into()
            }
            fn deferred_vertex_shader() -> #p::ShaderRef {
                #m::codegen::SurfaceShaders::of(#name_lit).vertex.into()
            }
            fn deferred_fragment_shader() -> #p::ShaderRef {
                #m::codegen::SurfaceShaders::of(#name_lit).fragment.into()
            }
            fn alpha_mode(&self) -> #p::AlphaMode {
                #mm::SurfaceMaterial::blend(self).alpha_mode()
            }
            fn opaque_render_method(&self) -> #p::OpaqueRendererMethod {
                <Self as #mm::SurfaceMaterial>::info().opaque_render_method()
            }
            fn depth_bias(&self) -> f32 {
                <Self as #mm::SurfaceMaterial>::info().sort_bias
            }
            fn reads_view_transmission_texture(&self) -> bool {
                <Self as #mm::SurfaceMaterial>::info().reads_view_transmission_texture()
            }
            fn enable_prepass() -> bool {
                <Self as #mm::SurfaceMaterial>::info().prepass
            }
            fn enable_shadows() -> bool {
                <Self as #mm::SurfaceMaterial>::info().shadows
            }
            fn enable_oit() -> bool {
                <Self as #mm::SurfaceMaterial>::info().oit
            }
            #[allow(unused_variables, unused_mut)]
            fn specialize(
                pipeline: &#p::MaterialPipeline,
                descriptor: &mut #p::RenderPipelineDescriptor,
                layout: &#p::MeshVertexBufferLayoutRef,
                key: #p::MaterialPipelineKey<Self>,
            ) -> ::core::result::Result<(), #p::SpecializedMeshPipelineError> {
                let k = &key.bind_group_data;
                let mut defs: ::std::vec::Vec<#p::ShaderDefVal> = ::std::vec::Vec::new();
                #(#variant_defs)*
                #(#has_defs)*
                #(#global_defs)*
                #m::specialize::specialize_surface_material(
                    descriptor,
                    layout,
                    key.mesh_key,
                    k.state,
                    &<Self as #mm::SurfaceMaterial>::info(),
                    &defs,
                )?;
                // Pre-warm (Phase 4 §3.4): records the specialization if recording is on.
                #m::record::record_pipeline(
                    <Self as #p::TypePath>::type_path(),
                    <Self as #mm::SurfaceMaterial>::NAME,
                    descriptor,
                    layout,
                    key.mesh_key,
                    k,
                );
                // R5: per-stage storage buffer limit (prism-aov.28).
                #m::specialize::check_stage_limits::<Self>(descriptor);
                // The hook takes `key` by value.
                let debug_key = k.debug;
                let debug_variant = #m::specialize::variant_id(k);
                #hook
                // Debug variant (Phase 4 §4.1): defs only in the main pass/deferred fragment.
                // After the user hook (prism-0cz.30): the `Complexity` table is keyed by the
                // fragment's defs, so it has to see the ones the hook adds.
                #m::specialize::specialize_debug(
                    descriptor,
                    &debug_key,
                    <Self as #mm::SurfaceMaterial>::NAME,
                    debug_variant,
                );
                ::core::result::Result::Ok(())
            }
        }
    })
}
