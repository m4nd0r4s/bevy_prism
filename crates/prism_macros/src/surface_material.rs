//! `#[derive(SurfaceMaterial)]` (`docs/phase-3-design.md` §4).
//!
//! Para um tipo `Rock` (nome `rock`), gera num módulo oculto `__prism_surface_rock`
//! (`use super::*`):
//!
//! - `RockParams`: `#[gpu_type(auto_pad, uniform)]` com os `#[param]` + `alpha_cutoff: f32` +
//!   `flags: u32` (o nome WGSL é o nome Rust);
//! - `Bindings`: struct-sombra com `#[derive(AsBindGroup)]` do Bevy (uniform no binding 0,
//!   texturas/samplers/storage na ordem dos campos, globals em 110..) — o `AsBindGroup` do
//!   material delega para ele (spike P3);
//! - `Key`: a chave do pipeline (`AsBindGroup::Data`): estado de render, bits `HAS_*` e os
//!   valores dos `#[variant]`.
//!
//! E os impls `AsBindGroup`, `bevy::pbr::Material` (shaders gerados, `alpha_mode`,
//! `opaque_render_method`, `depth_bias`, `enable_*`, `specialize`) e
//! `prism_material::SurfaceMaterial`. O texto do módulo WESL, os templates e o `specialize`
//! comum ficam no `prism_material`, em código normal.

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

/// Modelos com o loop de luz do `light@1` (`ShadingModel::custom_light`).
const LIGHT_MODELS: &[&str] = &["Custom", "Toon", "Foliage", "Cloth"];

/// Último identificador de uma expressão de caminho (`Custom`, `ShadingModel::Toon`).
pub(crate) fn path_tail(e: &Expr) -> Option<String> {
    match e {
        Expr::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()),
        Expr::Paren(p) => path_tail(&p.expr),
        Expr::Group(g) => path_tail(&g.expr),
        _ => None,
    }
}

/// Restrições da v0.5 para `model = Custom | Toon | Foliage | Cloth` (`docs/phase-5-design.md`
/// §2.3): sem `features(..)` (o loop de luz não tem clearcoat, anisotropia, transmissão nem
/// subsurface) e sem `render_method = Deferred` (o pass de luz do deferred é do Bevy).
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
                "SurfaceMaterial: model = {model} não suporta `features({f})` na v0.5: o loop de \
                 luz do light@1 não tem clearcoat, anisotropia, transmissão nem subsurface \
                 (docs/phase-5-design.md §2.3); use model = Lit para essas features"
            ),
        ));
    }
    if let Some(rm) = &args.render_method
        && path_tail(rm).as_deref() == Some("Deferred")
    {
        return Err(syn::Error::new(
            rm.span(),
            format!(
                "SurfaceMaterial: model = {model} é sempre forward (o pass de luz do deferred é \
                 do Bevy); tire `render_method = Deferred`"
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
                            "SurfaceMaterial: `name` deve ser um identificador WESL (snake_case)",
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
                            "SurfaceMaterial: só o contrato `surface@1` existe (contract = 1)",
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
                            "SurfaceMaterial: feature desconhecida (esperado: {})",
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
                        "SurfaceMaterial: argumento desconhecido em #[material(..)] (veja a \
                         documentação de prism_material::material)",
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
            // `range`/`ui`: metadados do inspetor (Fase 4), aceitos e ignorados aqui.
            if matches!(attr.meta, syn::Meta::List(_)) {
                attr.parse_nested_meta(|m| {
                    if m.path.is_ident("range") || m.path.is_ident("ui") {
                        let _: Expr = m.value()?.parse()?;
                        Ok(())
                    } else {
                        Err(m.error(
                            "SurfaceMaterial: esperado #[param(range = a..=b, ui = \"..\")]",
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
                                "SurfaceMaterial: `dim` deve ser \"2d\", \"cube\", \"3d\" ou \"2d_array\"",
                            ));
                        }
                        dim = v;
                    } else if m.path.is_ident("srgb") || m.path.is_ident("normal_map") {
                        // Só validação de formato (aviso) no desenho; aceito e ignorado.
                    } else if m.path.is_ident("sampler") {
                        let _: LitStr = m.value()?.parse()?;
                    } else {
                        return Err(m.error(
                            "SurfaceMaterial: esperado #[texture(dim = \"..\", srgb, normal_map)]",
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
                        "SurfaceMaterial: materiais só leem storage na v0.3 (escrita no \
                         vertex/fragment exige features e quebra o batching); use \
                         #[storage(read)] e escreva o buffer num kernel",
                    ))
                } else {
                    Err(m.error("SurfaceMaterial: esperado #[storage(read)]"))
                }
            })?;
            if !ok {
                return Err(syn::Error::new(
                    attr.span(),
                    "SurfaceMaterial: esperado #[storage(read)]",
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
                        "SurfaceMaterial: materiais só leem storage textures (escrita no \
                         vertex/fragment não é suportada); use #[storage_texture(read, format = \
                         \"..\")] e escreva a textura num kernel",
                    ));
                } else if m.path.is_ident("format") {
                    format = Some(m.value()?.parse()?);
                } else if m.path.is_ident("dim") {
                    let lit: LitStr = m.value()?.parse()?;
                    if !["2d", "3d"].contains(&lit.value().as_str()) {
                        return Err(syn::Error::new(
                            lit.span(),
                            "SurfaceMaterial: `dim` de storage texture deve ser \"2d\" ou \"3d\"",
                        ));
                    }
                    dim = lit.value();
                } else {
                    return Err(m.error(
                        "SurfaceMaterial: esperado #[storage_texture(read, format = \"rgba8unorm\")]",
                    ));
                }
                Ok(())
            })?;
            if !read {
                return Err(syn::Error::new(
                    attr.span(),
                    "SurfaceMaterial: diga o acesso: #[storage_texture(read, format = \"..\")]",
                ));
            }
            let Some(format) = format else {
                return Err(syn::Error::new(
                    attr.span(),
                    "SurfaceMaterial: falta o formato: #[storage_texture(read, format = \"rgba8unorm\")]",
                ));
            };
            if storage_format_variant(&format.value()).is_none() {
                return Err(syn::Error::new(
                    format.span(),
                    format!(
                        "SurfaceMaterial: formato de storage texture desconhecido (esperado: {})",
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
                "SurfaceMaterial: um campo só pode ter uma anotação (param, texture, storage, \
                 variant, instance ou blend)",
            ));
        }
        out = Some(kind);
    }
    Ok(out)
}

/// Formatos de storage texture (nome WGSL → variante de `TextureFormat`).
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

/// `GpuTexture` (textura escrita por um kernel)?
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

/// Literal inteiro sem sufixo (os atributos do `AsBindGroup` do Bevy esperam `1`, não `1u32`).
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
            "SurfaceMaterial: structs genéricos não são suportados",
        ));
    }
    let args = parse_material_args(&input)?;
    check_light_model(&args)?;
    let shader = args.shader.clone().ok_or_else(|| {
        syn::Error::new(
            ident.span(),
            "SurfaceMaterial: falta #[material(shader = \"materials/x.wesl\")]",
        )
    })?;
    let name = args
        .name
        .as_ref()
        .map(LitStr::value)
        .unwrap_or_else(|| snake_case(&ident.to_string()));
    crate::wgsl_names::check_wgsl_name(&name, ident.span(), "o nome do material")?;
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            ident.span(),
            "SurfaceMaterial: só structs são suportados",
        ));
    };
    let fields: Vec<&syn::Field> = match &data.fields {
        Fields::Named(n) => n.named.iter().collect(),
        Fields::Unit => Vec::new(),
        Fields::Unnamed(_) => {
            return Err(syn::Error::new(
                ident.span(),
                "SurfaceMaterial: só structs com campos nomeados são suportados",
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
    // Struct-sombra (`AsBindGroup`): declarações, valores e descrição para o módulo WESL.
    let mut shadow_fields = Vec::new();
    let mut shadow_values = Vec::new();
    // Nomes dos campos do struct-sombra (para o gêmeo com o binding de debug).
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
        let fname = f.ident.clone().expect("campos nomeados");
        let fstr = fname.to_string();
        let ty = &f.ty;
        let Some(kind) = parse_field_kind(f)? else {
            continue;
        };
        if !matches!(kind, FieldKind::Variant | FieldKind::Blend) {
            crate::wgsl_names::check_wgsl_name(&fstr, fname.span(), "o campo")?;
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
                    // Textura escrita por um kernel: amostrada aqui, consumidor no grafo.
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
                        "SurfaceMaterial: #[storage(read)] espera um campo `GpuBuffer<T>`",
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
                    storage_format_variant(&format).expect("validado no parse"),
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
                        "SurfaceMaterial: só um campo #[blend]",
                    ));
                }
                blend_field = Some(fname.clone());
            }
        }
    }
    if slot > 100 {
        return Err(syn::Error::new(
            ident.span(),
            "SurfaceMaterial: bindings do usuário passam de 99 (faixa 0–99)",
        ));
    }

    // `#[instance]`: componente `<Tipo>Instance` + `GpuComponentArrayBuffer` no binding 100.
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
            "Parâmetros por entidade de [`{ident}`] (`#[instance]`): ponha este componente na \
             entidade do mesh; no shader, `{name}::instance_at(in.tag)`. Gerado por \
             `#[derive(SurfaceMaterial)]`."
        );
        let label = format!("{name} instances");
        // O componente do usuário não tem padding (construtor literal); o `Out` é o gêmeo com
        // `auto_pad` (mesmo nome no WGSL) no módulo oculto.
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
            /// Layout de GPU (storage, `auto_pad`) do componente `#[instance]`.
            #[#g::gpu_type(auto_pad)]
            #[derive(Clone, Copy, Debug)]
            pub struct #inst_ident {
                #(pub #inst_names: #inst_tys,)*
            }
        }
    });

    // Globals: bindings 110.. (na ordem de `globals(..)`).
    let mut global_defs = Vec::new();
    let mut global_names = Vec::new();
    for (i, gty) in args.globals.iter().enumerate() {
        let b = 110 + i as u32;
        if b > 125 {
            return Err(syn::Error::new(
                gty.span(),
                "SurfaceMaterial: no máximo 16 globals",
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

    // Configuração por tipo.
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
            "O componente [`{inst_ident}`] com os valores `#[instance]` deste material (o padrão \
             para pôr nas entidades)."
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

    // Fase 4: campos por nome (`.mat.ron`, inspector, save-back).
    let mat_fields = crate::mat_fields::generate(ident, &name, &mat_list, &m);

    Ok(quote! {
        #instance_items

        #mat_fields

        #[doc(hidden)]
        #[allow(non_snake_case, clippy::all, missing_docs)]
        mod #module {
            #[allow(unused_imports)]
            use super::*;

            /// Uniform de um surface material (gerado por `#[derive(SurfaceMaterial)]`).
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

            /// `Bindings` + o buffer de debug (`@binding(127)`, só fragment; Fase 4 §4.1).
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

            /// O struct de bind group em uso: com o binding de debug só com a feature `debug`.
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
                // Os campos `#[instance]` não vão para o bind group (vão para o componente
                // `<Tipo>Instance`); lidos aqui para o rustc não acusar `field never read` num
                // binário que não chama `default_instance()` (prism-aov.31).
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
                // Variante de debug (Fase 4 §4.1): defs só no fragment do main pass/deferred.
                #m::specialize::specialize_debug(
                    descriptor,
                    &k.debug,
                    <Self as #mm::SurfaceMaterial>::NAME,
                    #m::specialize::variant_id(k),
                );
                // Pre-warm (Fase 4 §3.4): grava a especialização se a gravação estiver ligada.
                #m::record::record_pipeline(
                    <Self as #p::TypePath>::type_path(),
                    <Self as #mm::SurfaceMaterial>::NAME,
                    descriptor,
                    layout,
                    key.mesh_key,
                    k,
                );
                // R5: limite de storage buffers por estágio (prism-aov.28).
                #m::specialize::check_stage_limits::<Self>(descriptor);
                #hook
                ::core::result::Result::Ok(())
            }
        }
    })
}
