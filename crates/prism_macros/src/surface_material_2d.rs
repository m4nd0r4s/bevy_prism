//! `#[derive(SurfaceMaterial2d)]` (`docs/phase-5-design.md` §4.2, prism-0cz.5).
//!
//! Para um tipo `Water2d` (nome `water2d`), gera num módulo oculto `__prism_surface2d_water2d`:
//!
//! - `Water2dParams`: `#[gpu_type(auto_pad, uniform)]` com os `#[param]` + `alpha_cutoff: f32` +
//!   `flags: u32` (modo de alfa nos bits 0–1);
//! - `Bindings`: struct-sombra `AsBindGroup` (uniform no binding 0, texturas/samplers/storage na
//!   ordem dos campos, `#[instance]` no 100, globals em 110..) no `@group(2)` do 2D;
//! - `Key`: a chave do pipeline (bits `HAS_*` e os valores dos `#[variant]`).
//!
//! E os impls `AsBindGroup`, `Material2d` (shaders gerados, `alpha_mode`, `depth_bias`,
//! `specialize`), `prism_material::material2d::SurfaceMaterial2d` e `MatFields`. Os campos usam o
//! mesmo parser do `SurfaceMaterial` (3D).

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Expr, Fields, Ident, LitInt, LitStr, Path, spanned::Spanned};

use crate::kernel::snake_case;
use crate::paths;
use crate::surface_material::{
    FieldKind, buffer_elem, is_gpu_texture, is_option, lit, parse_field_kind, path_tail,
};

#[derive(Default)]
struct Args {
    shader: Option<LitStr>,
    name: Option<LitStr>,
    blend: Option<Expr>,
    depth_bias: Option<Expr>,
    globals: Vec<Path>,
    specialize: Option<Path>,
}

/// Modos de `blend` que o 2D do Bevy tem (`AlphaMode2d`).
const BLENDS_2D: &[&str] = &["Opaque", "Masked", "AlphaBlend"];

pub(crate) fn parse_name(lit: &LitStr, who: &str) -> syn::Result<()> {
    let v = lit.value();
    if v.is_empty()
        || v.starts_with(|c: char| c.is_ascii_digit())
        || !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(syn::Error::new(
            lit.span(),
            format!("{who}: `name` deve ser um identificador WESL (snake_case)"),
        ));
    }
    Ok(())
}

fn parse_args(input: &DeriveInput) -> syn::Result<Args> {
    let mut a = Args::default();
    for attr in input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("material2d"))
    {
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
                    parse_name(&lit, "SurfaceMaterial2d")?;
                    a.name = Some(lit);
                }
                "blend" => {
                    let e: Expr = m.value()?.parse()?;
                    let tail = match &e {
                        Expr::Call(c) => path_tail(&c.func),
                        _ => path_tail(&e),
                    };
                    if !tail.as_deref().is_some_and(|t| BLENDS_2D.contains(&t)) {
                        return Err(syn::Error::new(
                            e.span(),
                            "SurfaceMaterial2d: o 2D do Bevy só tem `blend = Opaque | Masked(c) | \
                             AlphaBlend` (AlphaMode2d)",
                        ));
                    }
                    a.blend = Some(e);
                }
                "depth_bias" => a.depth_bias = Some(m.value()?.parse()?),
                "contract" => {
                    let lit: LitInt = m.value()?.parse()?;
                    if lit.base10_parse::<u32>()? != 1 {
                        return Err(syn::Error::new(
                            lit.span(),
                            "SurfaceMaterial2d: só o contrato `surface2d@1` existe (contract = 1)",
                        ));
                    }
                }
                "globals" => m.parse_nested_meta(|g| {
                    a.globals.push(g.path.clone());
                    Ok(())
                })?,
                "specialize" => a.specialize = Some(m.value()?.parse()?),
                "model" | "cull" | "features" | "render_method" | "prepass" | "shadows" | "oit"
                | "reads_scene_color" => {
                    return Err(m.error(format!(
                        "SurfaceMaterial2d: `{id}` não existe no 2D (sem luz, prepass nem \
                         sombras; docs/phase-5-design.md §4.1)"
                    )));
                }
                _ => {
                    return Err(m.error(
                        "SurfaceMaterial2d: argumento desconhecido em #[material2d(..)] \
                         (esperado: shader, name, blend, depth_bias, globals, specialize)",
                    ));
                }
            }
            Ok(())
        })?;
    }
    Ok(a)
}

pub fn derive(input: TokenStream) -> TokenStream {
    let input = match syn::parse2::<DeriveInput>(input) {
        Ok(i) => i,
        Err(e) => return e.to_compile_error(),
    };
    derive_impl(input).unwrap_or_else(|e| e.to_compile_error())
}

/// Campos nomeados de um struct (ou vazio para um struct unitário).
pub(crate) fn named_fields<'a>(
    input: &'a DeriveInput,
    who: &str,
) -> syn::Result<Vec<&'a syn::Field>> {
    let ident = &input.ident;
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new(
            input.generics.span(),
            format!("{who}: structs genéricos não são suportados"),
        ));
    }
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            ident.span(),
            format!("{who}: só structs são suportados"),
        ));
    };
    match &data.fields {
        Fields::Named(n) => Ok(n.named.iter().collect()),
        Fields::Unit => Ok(Vec::new()),
        Fields::Unnamed(_) => Err(syn::Error::new(
            ident.span(),
            format!("{who}: só structs com campos nomeados são suportados"),
        )),
    }
}

fn derive_impl(input: DeriveInput) -> syn::Result<TokenStream> {
    let ident = &input.ident;
    let fields = named_fields(&input, "SurfaceMaterial2d")?;
    let args = parse_args(&input)?;
    let shader = args.shader.clone().ok_or_else(|| {
        syn::Error::new(
            ident.span(),
            "SurfaceMaterial2d: falta #[material2d(shader = \"materials/x.wesl\")]",
        )
    })?;
    let name = args
        .name
        .as_ref()
        .map(LitStr::value)
        .unwrap_or_else(|| snake_case(&ident.to_string()));
    crate::wgsl_names::check_wgsl_name(&name, ident.span(), "o nome do material")?;

    let m = paths::material();
    let p = quote!(#m::__private);
    let g = quote!(#p::gpu);
    let mm = quote!(#m::material);
    let m2 = quote!(#m::material2d);
    let module = format_ident!("__prism_surface2d_{}", name, span = Span::call_site());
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
    let mut blend_field: Option<Ident> = None;
    let mut gpu_reads = Vec::new();
    let mut inst_names = Vec::new();
    let mut inst_tys = Vec::new();
    let mut mat_list = Vec::new();
    let mut slot: u32 = 1;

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
            FieldKind::Param => {
                param_names.push(fname.clone());
                param_tys.push(ty.clone());
                registers.push(quote!(#g::GpuTypeAppExt::register_gpu_type::<#ty>(app);));
            }
            FieldKind::Instance => {
                inst_names.push(fname.clone());
                inst_tys.push(ty.clone());
                registers.push(quote!(#g::GpuTypeAppExt::register_gpu_type::<#ty>(app);));
            }
            FieldKind::Texture { dim } => {
                let (tex, smp) = (lit(slot), lit(slot + 1));
                let slot_v = slot;
                let dim_attr = (dim != "2d").then(|| quote!(, dimension = #dim));
                if is_gpu_texture(ty) {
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
                    out.extend(#mm::MaterialBinding::texture(#fstr, #slot_v, #dim));
                });
                if is_option(ty) {
                    let bit = 1u32 << has_bits.len();
                    has_bits.push((
                        fname.clone(),
                        bit,
                        format!("HAS_{}", fstr.to_ascii_uppercase()),
                    ));
                }
                slot += 2;
            }
            FieldKind::Storage => {
                let elem = buffer_elem(ty).ok_or_else(|| {
                    syn::Error::new(
                        ty.span(),
                        "SurfaceMaterial2d: #[storage(read)] espera um campo `GpuBuffer<T>`",
                    )
                })?;
                let slot_l = lit(slot);
                shadow_fields.push(quote! {
                    #[storage(#slot_l, read_only)]
                    pub #fname: #p::Handle<#p::ShaderBuffer>
                });
                shadow_values
                    .push(quote!(#fname: ::core::clone::Clone::clone(self.#fname.handle())));
                binding_descs.push(quote! {
                    out.push(#mm::MaterialBinding::storage::<#elem>(#fstr, #slot));
                });
                registers.push(quote!(#g::GpuTypeAppExt::register_gpu_type::<#elem>(app);));
                gpu_reads.push(quote!(#p::graph::GpuResource::Buffer(self.#fname.id())));
                slot += 1;
            }
            FieldKind::StorageTexture { .. } => {
                return Err(syn::Error::new(
                    f.span(),
                    "SurfaceMaterial2d: #[storage_texture] fica fora do 2D na v0.5 (use \
                     #[texture] sobre um GpuTexture)",
                ));
            }
            FieldKind::Variant => {
                let def = fstr.to_ascii_uppercase();
                variant_fields.push(quote!(pub #fname: #ty));
                variant_values.push(quote!(#fname: ::core::clone::Clone::clone(&self.#fname)));
                variant_defs.push(quote! {
                    #p::shader::ShaderDefSource::push_shader_defs(&k.#fname, #def, &mut defs);
                });
            }
            FieldKind::Blend => {
                if blend_field.replace(fname.clone()).is_some() {
                    return Err(syn::Error::new(
                        f.span(),
                        "SurfaceMaterial2d: só um campo #[blend]",
                    ));
                }
            }
        }
    }
    if slot > 100 {
        return Err(syn::Error::new(
            ident.span(),
            "SurfaceMaterial2d: bindings do usuário passam de 99 (faixa 0–99)",
        ));
    }

    // `#[instance]`: componente `<Tipo>Instance` + buffer no binding 100 (pelo `MeshTag`).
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
        binding_descs.push(quote! {
            out.push(#mm::MaterialBinding::storage::<#module::#inst_ident>(
                "instances",
                #m::instance::INSTANCE_BINDING,
            ));
        });
        registers.push(quote!(#g::GpuTypeAppExt::register_gpu_type::<#module::#inst_ident>(app);));
        registers.push(quote!(#m::instance::add_instance_buffer::<#inst_ident>(app, #name);));
        let doc = format!(
            "Parâmetros por entidade de [`{ident}`] (`#[instance]`): ponha este componente na \
             entidade do `Mesh2d`; no shader, `{name}::instance_at(in.tag)`. Gerado por \
             `#[derive(SurfaceMaterial2d)]`."
        );
        let label = format!("{name} instances");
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

            impl #ident {
                #[doc = "O componente `#[instance]` com os valores deste material."]
                pub fn default_instance(&self) -> #inst_ident {
                    #inst_ident {
                        #(#inst_names: ::core::clone::Clone::clone(&self.#inst_names),)*
                    }
                }
            }
        })
    };
    let inst_gpu = (!inst_names.is_empty()).then(|| {
        quote! {
            #[#g::gpu_type(auto_pad)]
            #[derive(Clone, Copy, Debug)]
            pub struct #inst_ident {
                #(pub #inst_names: #inst_tys,)*
            }
        }
    });

    // Globals: bindings 110.. no `@group(2)`.
    let mut global_defs = Vec::new();
    let mut global_names = Vec::new();
    for (i, gty) in args.globals.iter().enumerate() {
        let b = 110 + i as u32;
        if b > 125 {
            return Err(syn::Error::new(
                gty.span(),
                "SurfaceMaterial2d: no máximo 16 globals",
            ));
        }
        let field = format_ident!("__global_{}", i);
        let b_l = lit(b);
        shadow_fields.push(quote! {
            #[storage(#b_l, read_only)]
            pub #field: #p::Handle<#p::ShaderBuffer>
        });
        shadow_values.push(quote!(#field: #g::globals::globals_handle::<#gty>()));
        global_defs.push(quote! {
            defs.extend(#g::globals::globals_shader_defs::<#gty>(
                #p::MATERIAL_2D_BIND_GROUP, #b,
            ));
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

    let mut info_sets = Vec::new();
    if let Some(e) = &args.blend {
        info_sets.push(quote!(i.blend = { #[allow(unused_imports)] use #mm::Blend::*; #e };));
    }
    if let Some(e) = &args.depth_bias {
        info_sets.push(quote!(i.depth_bias = (#e) as f32;));
    }
    let blend_expr = match &blend_field {
        Some(f) => quote!(self.#f),
        None => quote!(<Self as #m2::SurfaceMaterial2d>::info().blend),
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
    let label = format!("{name}_material2d");
    let mat_fields = crate::mat_fields::generate(ident, &name, &mat_list, &m);

    Ok(quote! {
        #instance_items

        #mat_fields

        #[doc(hidden)]
        #[allow(non_snake_case, clippy::all, missing_docs)]
        mod #module {
            #[allow(unused_imports)]
            use super::*;

            /// Uniform de um material 2D (gerado por `#[derive(SurfaceMaterial2d)]`).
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

            #inst_gpu

            #[derive(Clone, PartialEq, Eq, Hash)]
            pub struct Key {
                pub has: u32,
                #(#variant_fields,)*
            }
        }

        impl #ident {
            fn __prism_bindings(&self) -> #module::Bindings {
                #( let _ = &self.#inst_names; )*
                let (flags, alpha_cutoff) =
                    <Self as #m2::SurfaceMaterial2d>::info().flags(#blend_expr);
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
        impl #m2::SurfaceMaterial2d for #ident {
            const NAME: &'static str = #name_lit;

            fn info() -> #m2::SurfaceMaterial2dInfo {
                #[allow(unused_mut)]
                let mut i = #m2::SurfaceMaterial2dInfo::new(#name_lit, #shader);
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
        impl #p::AsBindGroup for #ident {
            type Data = #module::Key;
            type Param = <#module::Bindings as #p::AsBindGroup>::Param;

            fn label() -> &'static str {
                #label
            }

            fn bind_group_data(&self) -> Self::Data {
                #[allow(unused_mut)]
                let mut has = 0u32;
                #(#has_values)*
                #module::Key {
                    has,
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
                <#module::Bindings as #p::AsBindGroup>::build_bind_group(
                    &self.__prism_bindings(),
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
                <#module::Bindings as #p::AsBindGroup>::bind_group_layout_entries(
                    render_device,
                    force_no_bindless,
                )
            }
        }

        #[automatically_derived]
        impl #p::Material2d for #ident {
            fn vertex_shader() -> #p::ShaderRef {
                #m2::template_2d_handle(#name_lit, #m2::Template2dPass::Vertex).into()
            }
            fn fragment_shader() -> #p::ShaderRef {
                #m2::template_2d_handle(#name_lit, #m2::Template2dPass::Fragment).into()
            }
            fn depth_bias(&self) -> f32 {
                <Self as #m2::SurfaceMaterial2d>::info().depth_bias
            }
            fn alpha_mode(&self) -> #p::AlphaMode2d {
                #m2::SurfaceMaterial2d::blend(self).alpha_mode_2d()
            }
            #[allow(unused_variables, unused_mut)]
            fn specialize(
                pipeline: &#p::Material2dPipeline,
                descriptor: &mut #p::RenderPipelineDescriptor,
                layout: &#p::MeshVertexBufferLayoutRef,
                key: #p::Material2dKey<Self>,
            ) -> ::core::result::Result<(), #p::SpecializedMeshPipelineError> {
                let k = &key.bind_group_data;
                let mut defs: ::std::vec::Vec<#p::ShaderDefVal> = ::std::vec::Vec::new();
                #(#variant_defs)*
                #(#has_defs)*
                #(#global_defs)*
                #m2::specialize_material_2d(
                    descriptor,
                    layout,
                    <Self as #m2::SurfaceMaterial2d>::NAME,
                    &defs,
                )?;
                #hook
                ::core::result::Result::Ok(())
            }
        }
    })
}
