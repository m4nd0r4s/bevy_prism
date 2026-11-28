//! `#[derive(PostProcessMaterial)]` (`docs/phase-5-design.md` §3.2, prism-0cz.4).
//!
//! Para um tipo `Outline` (nome `outline`), gera num módulo oculto `__prism_post_outline`
//! (`use super::*`):
//!
//! - `OutlineParams`: `#[gpu_type(auto_pad, uniform)]` com os `#[param]` + `post_weight: f32`;
//! - `Bindings`: struct-sombra com `#[derive(AsBindGroup)]` do Bevy (uniform no binding 0,
//!   texturas/samplers na ordem dos campos): o `@group(1)` do pipeline de pós;
//! - `Key`: a chave do pipeline (bits `HAS_*` e os valores dos `#[variant]`).
//!
//! E os impls `prism_bevy_compat::post::PostEffect` (o executor) e
//! `prism_material::post::PostProcessMaterial` (o registro e o módulo WESL gerado).

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Expr, Fields, Ident, Lit, LitStr, Type, spanned::Spanned};

use crate::kernel::snake_case;
use crate::paths;

#[derive(Default)]
struct PostArgs {
    shader: Option<LitStr>,
    name: Option<LitStr>,
    stage: Option<Expr>,
    core: Option<(String, Span)>,
    reads: Vec<Ident>,
    order: Option<Expr>,
}

const READS: &[&str] = &["depth", "normal", "motion"];

fn parse_post_args(input: &DeriveInput) -> syn::Result<PostArgs> {
    let mut a = PostArgs::default();
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("post")) {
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
                            "PostProcessMaterial: `name` deve ser um identificador WESL (snake_case)",
                        ));
                    }
                    a.name = Some(lit);
                }
                "stage" => a.stage = Some(m.value()?.parse()?),
                "order" => a.order = Some(m.value()?.parse()?),
                "core" => {
                    // `core = "3d"` (ou `3d`, que o Rust lê como o inteiro 3 com sufixo `d`).
                    let lit: Lit = m.value()?.parse()?;
                    let v = match &lit {
                        Lit::Str(s) => s.value(),
                        Lit::Int(i) => format!("{}{}", i.base10_digits(), i.suffix()),
                        _ => String::new(),
                    };
                    if !["2d", "3d", "both"].contains(&v.as_str()) {
                        return Err(syn::Error::new(
                            lit.span(),
                            "PostProcessMaterial: `core` deve ser \"3d\", \"2d\" ou \"both\"",
                        ));
                    }
                    a.core = Some((v, lit.span()));
                }
                "reads" => m.parse_nested_meta(|r| {
                    let name = r
                        .path
                        .get_ident()
                        .map(|i| i.to_string())
                        .unwrap_or_default();
                    if !READS.contains(&name.as_str()) {
                        return Err(r.error(format!(
                            "PostProcessMaterial: reads(..) desconhecido (esperado: {})",
                            READS.join(", ")
                        )));
                    }
                    a.reads.push(Ident::new(&name, r.path.span()));
                    Ok(())
                })?,
                _ => {
                    return Err(m.error(
                        "PostProcessMaterial: argumento desconhecido em #[post(..)] (esperado: \
                         shader, name, stage, core, reads, order)",
                    ));
                }
            }
            Ok(())
        })?;
    }
    Ok(a)
}

enum FieldKind {
    Param,
    Texture { dim: String },
    Variant,
    Weight,
    Order,
}

fn parse_field_kind(f: &syn::Field) -> syn::Result<Option<FieldKind>> {
    let mut out: Option<FieldKind> = None;
    for attr in &f.attrs {
        let p = attr.path();
        let kind = if p.is_ident("param") {
            if matches!(attr.meta, syn::Meta::List(_)) {
                attr.parse_nested_meta(|m| {
                    if m.path.is_ident("range") || m.path.is_ident("ui") {
                        let _: Expr = m.value()?.parse()?;
                        Ok(())
                    } else {
                        Err(m.error(
                            "PostProcessMaterial: esperado #[param(range = a..=b, ui = \"..\")]",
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
                                "PostProcessMaterial: `dim` deve ser \"2d\", \"cube\", \"3d\" ou \"2d_array\"",
                            ));
                        }
                        dim = v;
                        Ok(())
                    } else {
                        Err(m.error("PostProcessMaterial: esperado #[texture(dim = \"..\")]"))
                    }
                })?;
            }
            FieldKind::Texture { dim }
        } else if p.is_ident("variant") {
            FieldKind::Variant
        } else if p.is_ident("weight") {
            FieldKind::Weight
        } else if p.is_ident("order") {
            FieldKind::Order
        } else if p.is_ident("storage")
            || p.is_ident("storage_texture")
            || p.is_ident("instance")
            || p.is_ident("blend")
        {
            return Err(syn::Error::new(
                attr.span(),
                "PostProcessMaterial: na v0.5 só #[param], #[texture], #[variant], #[weight] e \
                 #[order] (storage e storage textures num pós ficam para depois; \
                 docs/phase-5-design.md, Desvios da leva 3)",
            ));
        } else {
            continue;
        };
        if out.is_some() {
            return Err(syn::Error::new(
                f.span(),
                "PostProcessMaterial: um campo só pode ter uma anotação",
            ));
        }
        out = Some(kind);
    }
    Ok(out)
}

fn is_option(ty: &Type) -> bool {
    matches!(ty, Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "Option"))
}

fn lit(v: u32) -> proc_macro2::Literal {
    proc_macro2::Literal::u32_unsuffixed(v)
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
            "PostProcessMaterial: structs genéricos não são suportados",
        ));
    }
    let args = parse_post_args(&input)?;
    let shader = args.shader.clone().ok_or_else(|| {
        syn::Error::new(
            ident.span(),
            "PostProcessMaterial: falta #[post(shader = \"post/x.wesl\")]",
        )
    })?;
    let name = args
        .name
        .as_ref()
        .map(LitStr::value)
        .unwrap_or_else(|| snake_case(&ident.to_string()));
    crate::wgsl_names::check_wgsl_name(&name, ident.span(), "o nome do pós")?;
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            ident.span(),
            "PostProcessMaterial: só structs são suportados",
        ));
    };
    let fields: Vec<&syn::Field> = match &data.fields {
        Fields::Named(n) => n.named.iter().collect(),
        Fields::Unit => Vec::new(),
        Fields::Unnamed(_) => {
            return Err(syn::Error::new(
                ident.span(),
                "PostProcessMaterial: só structs com campos nomeados são suportados",
            ));
        }
    };

    let m = paths::material();
    let p = quote!(#m::__private);
    let g = quote!(#p::gpu);
    let pm = quote!(#m::post);
    let module = format_ident!("__prism_post_{}", name, span = Span::call_site());
    let params_ident = format_ident!("{}Params", ident, span = Span::call_site());

    let mut param_names = Vec::new();
    let mut param_tys = Vec::new();
    let mut shadow_fields = Vec::new();
    let mut shadow_values = Vec::new();
    let mut binding_descs = Vec::new();
    let mut registers = Vec::new();
    let mut has_bits: Vec<(Ident, u32, String)> = Vec::new();
    let mut variant_fields = Vec::new();
    let mut variant_values = Vec::new();
    let mut variant_defs = Vec::new();
    let mut weight_field: Option<Ident> = None;
    let mut order_field: Option<Ident> = None;
    let mut textures = 0u32;
    let mut slot: u32 = 1;

    for f in &fields {
        let fname = f.ident.clone().expect("campos nomeados");
        let fstr = fname.to_string();
        let ty = &f.ty;
        let Some(kind) = parse_field_kind(f)? else {
            continue;
        };
        if matches!(kind, FieldKind::Param | FieldKind::Texture { .. }) {
            crate::wgsl_names::check_wgsl_name(&fstr, fname.span(), "o campo")?;
            if fstr == "post_weight" {
                return Err(syn::Error::new(
                    fname.span(),
                    "PostProcessMaterial: `post_weight` é reservado (o peso no uniform `params`)",
                ));
            }
        }
        match kind {
            FieldKind::Param => {
                param_names.push(fname.clone());
                param_tys.push(ty.clone());
                registers.push(quote!(#g::GpuTypeAppExt::register_gpu_type::<#ty>(app);));
            }
            FieldKind::Texture { dim } => {
                let (tex, smp) = (lit(slot), lit(slot + 1));
                let slot_v = slot;
                let dim_attr = (dim != "2d").then(|| quote!(, dimension = #dim));
                shadow_fields.push(quote! {
                    #[texture(#tex #dim_attr)]
                    #[sampler(#smp)]
                    pub #fname: #ty
                });
                shadow_values.push(quote!(#fname: ::core::clone::Clone::clone(&self.#fname)));
                binding_descs.push(quote! {
                    out.extend(#m::material::MaterialBinding::texture(#fstr, #slot_v, #dim));
                });
                if is_option(ty) {
                    let bit = 1u32 << has_bits.len();
                    has_bits.push((
                        fname.clone(),
                        bit,
                        format!("HAS_{}", fstr.to_ascii_uppercase()),
                    ));
                }
                textures += 1;
                slot += 2;
            }
            FieldKind::Variant => {
                let def = fstr.to_ascii_uppercase();
                variant_fields.push(quote!(pub #fname: #ty));
                variant_values.push(quote!(#fname: ::core::clone::Clone::clone(&self.#fname)));
                variant_defs.push(quote! {
                    #p::shader::ShaderDefSource::push_shader_defs(&k.#fname, #def, &mut defs);
                });
            }
            FieldKind::Weight => {
                if weight_field.replace(fname.clone()).is_some() {
                    return Err(syn::Error::new(
                        f.span(),
                        "PostProcessMaterial: só um campo #[weight]",
                    ));
                }
            }
            FieldKind::Order => {
                if order_field.replace(fname.clone()).is_some() {
                    return Err(syn::Error::new(
                        f.span(),
                        "PostProcessMaterial: só um campo #[order]",
                    ));
                }
            }
        }
    }
    if slot > 100 {
        return Err(syn::Error::new(
            ident.span(),
            "PostProcessMaterial: bindings do usuário passam de 99",
        ));
    }

    let mut info_sets = Vec::new();
    if let Some(e) = &args.stage {
        info_sets.push(quote!(i.stage = { #[allow(unused_imports)] use #pm::PostStage::*; #e };));
    }
    if let Some((core, _)) = &args.core {
        let v = match core.as_str() {
            "2d" => quote!(#pm::PostCore::D2),
            "both" => quote!(#pm::PostCore::Both),
            _ => quote!(#pm::PostCore::D3),
        };
        info_sets.push(quote!(i.core = #v;));
    }
    for r in &args.reads {
        info_sets.push(quote!(i.reads.#r = true;));
    }

    let weight_method = weight_field.as_ref().map(|f| {
        quote! {
            fn weight(&self) -> f32 {
                self.#f
            }
        }
    });
    let order_method = match (&order_field, &args.order) {
        (Some(f), _) => Some(quote! {
            fn order(&self) -> i32 {
                self.#f
            }
        }),
        (None, Some(e)) => Some(quote! {
            fn order(&self) -> i32 {
                (#e) as i32
            }
        }),
        (None, None) => None,
    };
    let has_textures = (textures > 0).then(|| {
        quote! {
            fn has_textures() -> bool {
                true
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
    let name_lit = &name;
    // Os campos `#[weight]`/`#[order]` só são lidos pelos métodos; sem `#[param]` o uniform
    // tem só o peso.
    Ok(quote! {
        #[doc(hidden)]
        #[allow(non_snake_case, clippy::all, missing_docs)]
        mod #module {
            #[allow(unused_imports)]
            use super::*;

            /// Uniform de um pós (gerado por `#[derive(PostProcessMaterial)]`).
            #[#g::gpu_type(auto_pad, uniform)]
            #[derive(Clone, Copy, Debug)]
            pub struct #params_ident {
                #(pub #param_names: #param_tys,)*
                pub post_weight: f32,
            }

            #[derive(#p::AsBindGroup)]
            pub struct Bindings {
                #[uniform(0)]
                pub params: #params_ident,
                #(#shadow_fields,)*
            }

            #[derive(Clone, PartialEq, Eq, Hash)]
            pub struct Key {
                pub has: u32,
                #(#variant_fields,)*
            }
        }

        #[automatically_derived]
        impl #pm::PostEffect for #ident {
            type Bindings = #module::Bindings;
            type Key = #module::Key;

            fn descriptor() -> #pm::PostDescriptor {
                <Self as #pm::PostProcessMaterial>::info().descriptor()
            }

            fn key(&self) -> Self::Key {
                #[allow(unused_mut)]
                let mut has = 0u32;
                #(#has_values)*
                #module::Key {
                    has,
                    #(#variant_values,)*
                }
            }

            #[allow(unused_variables, unused_mut)]
            fn shader_defs(k: &Self::Key) -> ::std::vec::Vec<#p::ShaderDefVal> {
                let mut defs: ::std::vec::Vec<#p::ShaderDefVal> = ::std::vec::Vec::new();
                #(#variant_defs)*
                #(#has_defs)*
                defs
            }

            fn as_bindings(&self, weight: f32) -> Self::Bindings {
                #module::Bindings {
                    params: #module::#params_ident::new(
                        #(self.#param_names,)*
                        weight,
                    ),
                    #(#shadow_values,)*
                }
            }

            #weight_method

            #order_method

            #has_textures
        }

        #[automatically_derived]
        impl #pm::PostProcessMaterial for #ident {
            const NAME: &'static str = #name_lit;

            fn info() -> #pm::PostProcessMaterialInfo {
                #[allow(unused_mut)]
                let mut i = #pm::PostProcessMaterialInfo::new(#name_lit, #shader);
                #(#info_sets)*
                i
            }

            fn bindings() -> ::std::vec::Vec<#m::material::MaterialBinding> {
                let mut out = ::std::vec![
                    #m::material::MaterialBinding::uniform::<#module::#params_ident>("params", 0),
                ];
                #(#binding_descs)*
                out
            }

            #[allow(unused_variables)]
            fn register_types(app: &mut #p::App) {
                #(#registers)*
            }
        }
    })
}
