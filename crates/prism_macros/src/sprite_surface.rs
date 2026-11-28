//! `#[derive(SpriteSurface)]` (`docs/phase-5-design.md` §4.3, prism-0cz.6).
//!
//! Para um tipo `Dissolve` (nome `dissolve`), gera num módulo oculto `__prism_sprite_dissolve`:
//!
//! - `DissolveParams`: `#[gpu_type(auto_pad, uniform)]` com os `#[param]` (ou um `_pad: u32` sem
//!   nenhum);
//! - `Bindings`: struct-sombra `AsBindGroup` com **todas** as bindings a partir de 100 (uniform
//!   no 100, texturas/samplers depois): o `SpriteMeshMaterial` usa 0–2 e 10 (achado C8);
//! - `Key`: bits `HAS_*` e os valores dos `#[variant]` (o `bind_group_data` da extensão).
//!
//! E os impls `AsBindGroup`, `MaterialExtension2d` (fragment gerado, `specialize`) e
//! `prism_material::sprite::SpriteSurface`.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{DeriveInput, Ident, LitStr, Path, spanned::Spanned};

use crate::kernel::snake_case;
use crate::paths;
use crate::surface_material::{FieldKind, is_option, lit, parse_field_kind};
use crate::surface_material_2d::{named_fields, parse_name};

#[derive(Default)]
struct Args {
    shader: Option<LitStr>,
    name: Option<LitStr>,
    specialize: Option<Path>,
}

fn parse_args(input: &DeriveInput) -> syn::Result<Args> {
    let mut a = Args::default();
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("sprite")) {
        attr.parse_nested_meta(|m| {
            if m.path.is_ident("shader") {
                a.shader = Some(m.value()?.parse()?);
            } else if m.path.is_ident("name") {
                let lit: LitStr = m.value()?.parse()?;
                parse_name(&lit, "SpriteSurface")?;
                a.name = Some(lit);
            } else if m.path.is_ident("specialize") {
                a.specialize = Some(m.value()?.parse()?);
            } else {
                return Err(m.error(
                    "SpriteSurface: argumento desconhecido em #[sprite(..)] (esperado: shader, \
                     name, specialize)",
                ));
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

fn derive_impl(input: DeriveInput) -> syn::Result<TokenStream> {
    let ident = &input.ident;
    let fields = named_fields(&input, "SpriteSurface")?;
    let args = parse_args(&input)?;
    let shader = args.shader.clone().ok_or_else(|| {
        syn::Error::new(
            ident.span(),
            "SpriteSurface: falta #[sprite(shader = \"sprites/x.wesl\")]",
        )
    })?;
    let name = args
        .name
        .as_ref()
        .map(LitStr::value)
        .unwrap_or_else(|| snake_case(&ident.to_string()));
    crate::wgsl_names::check_wgsl_name(&name, ident.span(), "o nome do sprite")?;

    let m = paths::material();
    let p = quote!(#m::__private);
    let g = quote!(#p::gpu);
    let mm = quote!(#m::material);
    let ms = quote!(#m::sprite);
    let module = format_ident!("__prism_sprite_{}", name, span = Span::call_site());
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
    // Uniform no 100; o resto a partir do 101.
    let mut slot: u32 = 101;

    for f in &fields {
        let fname = f.ident.clone().expect("campos nomeados");
        let fstr = fname.to_string();
        let ty = &f.ty;
        let Some(kind) = parse_field_kind(f)? else {
            continue;
        };
        if !matches!(kind, FieldKind::Variant) {
            crate::wgsl_names::check_wgsl_name(&fstr, fname.span(), "o campo")?;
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
            FieldKind::Variant => {
                let def = fstr.to_ascii_uppercase();
                variant_fields.push(quote!(pub #fname: #ty));
                variant_values.push(quote!(#fname: ::core::clone::Clone::clone(&self.#fname)));
                variant_defs.push(quote! {
                    #p::shader::ShaderDefSource::push_shader_defs(&k.#fname, #def, &mut defs);
                });
            }
            FieldKind::Instance
            | FieldKind::Storage
            | FieldKind::StorageTexture { .. }
            | FieldKind::Blend => {
                return Err(syn::Error::new(
                    f.span(),
                    "SpriteSurface: na v0.5 só #[param], #[texture] e #[variant] (o alfa é o do \
                     Sprite; #[instance]/#[storage] num sprite ficam para depois)",
                ));
            }
        }
    }
    if slot > 127 {
        return Err(syn::Error::new(
            ident.span(),
            "SpriteSurface: bindings passam de 127",
        ));
    }

    // Um uniform vazio não existe no WGSL: sem `#[param]`, um campo de enchimento.
    let pad = param_names.is_empty().then(|| quote!(pub _prism_pad: u32,));
    let pad_value = param_names.is_empty().then(|| quote!(0u32,));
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
    let hook = args
        .specialize
        .as_ref()
        .map(|h| quote!(#h(pipeline, descriptor, layout, key)?;));
    let name_lit = &name;
    let label = format!("{name}_sprite");
    let uniform_slot = lit(100);

    Ok(quote! {
        #[doc(hidden)]
        #[allow(non_snake_case, clippy::all, missing_docs)]
        mod #module {
            #[allow(unused_imports)]
            use super::*;

            /// Uniform de um sprite (gerado por `#[derive(SpriteSurface)]`).
            #[#g::gpu_type(auto_pad, uniform)]
            #[derive(Clone, Copy, Debug)]
            pub struct #params_ident {
                #(pub #param_names: #param_tys,)*
                #pad
            }

            #[derive(#p::AsBindGroup)]
            pub struct Bindings {
                #[uniform(#uniform_slot)]
                pub params: #params_ident,
                #(#shadow_fields,)*
            }

            /// `Copy` (o `CombinedBindGroupData` do Bevy é `repr(packed)`) e `Reflect` opaco (o
            /// `SpriteMaterialExtension<M>` reflete o `M::Data`): os `#[variant]` têm de ser `Copy`.
            #[derive(Clone, Copy, PartialEq, Eq, Hash, #p::Reflect)]
            #[reflect(opaque, Clone)]
            pub struct Key {
                pub has: u32,
                #(#variant_fields,)*
            }
        }

        impl #ident {
            fn __prism_bindings(&self) -> #module::Bindings {
                #module::Bindings {
                    params: #module::#params_ident::new(
                        #(self.#param_names,)*
                        #pad_value
                    ),
                    #(#shadow_values,)*
                }
            }
        }

        #[automatically_derived]
        impl #ms::SpriteSurface for #ident {
            const NAME: &'static str = #name_lit;

            fn info() -> #ms::SpriteSurfaceInfo {
                #ms::SpriteSurfaceInfo::new(#name_lit, #shader)
            }

            fn bindings() -> ::std::vec::Vec<#mm::MaterialBinding> {
                let mut out = ::std::vec![
                    #mm::MaterialBinding::uniform::<#module::#params_ident>("params", 100),
                ];
                #(#binding_descs)*
                out
            }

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
        impl #p::MaterialExtension2d for #ident {
            fn fragment_shader() -> ::core::option::Option<#p::ShaderRef> {
                ::core::option::Option::Some(#ms::sprite_shader_handle(#name_lit).into())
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
                #ms::specialize_sprite(
                    descriptor,
                    layout,
                    <Self as #ms::SpriteSurface>::NAME,
                    &defs,
                )?;
                #hook
                ::core::result::Result::Ok(())
            }
        }
    })
}
