//! `impl prism_material::fields::MatFields` gerado por `#[derive(SurfaceMaterial)]`
//! (`docs/phase-4-design.md` §2.2): esquema, leitura e escrita por nome dos `#[param]`,
//! `#[texture]`, `#[variant]` e `#[blend]` cujos tipos o `.mat.ron` sabe escrever.
//!
//! O tipo é reconhecido pelo **último segmento** do caminho (`f32`, `Vec3`, `LinearRgba`,
//! `Handle<Image>`, `Option<Handle<Image>>`...). Um `#[variant]` que não é `bool`/`u32`/`i32` é
//! tratado como enum `GpuType` (`GpuEnum`). Outros tipos ficam fora do esquema (sem erro de
//! compilação): vêm do `Default` do tipo.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Expr, ExprRange, GenericArgument, LitStr, PathArguments, RangeLimits, Type};

/// O que o derive sabe de um campo, para o `MatFields`.
pub enum MatKind {
    Param,
    Texture,
    Variant,
    Blend,
}

/// Um campo candidato.
pub struct MatField<'a> {
    pub field: &'a syn::Field,
    pub kind: MatKind,
}

fn last_ident(ty: &Type) -> Option<(String, &PathArguments)> {
    let Type::Path(p) = ty else { return None };
    let seg = p.path.segments.last()?;
    Some((seg.ident.to_string(), &seg.arguments))
}

fn first_type_arg(args: &PathArguments) -> Option<&Type> {
    let PathArguments::AngleBracketed(a) = args else {
        return None;
    };
    match a.args.first()? {
        GenericArgument::Type(t) => Some(t),
        _ => None,
    }
}

fn is_image_handle(ty: &Type) -> bool {
    matches!(last_ident(ty), Some((n, args)) if n == "Handle"
        && first_type_arg(args).and_then(last_ident).is_some_and(|(i, _)| i == "Image"))
}

/// `(MatType, conversor)` para um tipo simples.
fn plain(ty: &Type, m: &TokenStream) -> Option<(TokenStream, TokenStream)> {
    let (n, _) = last_ident(ty)?;
    let f = quote!(#m::__private::fields);
    let t = quote!(#m::fields::MatType);
    Some(match n.as_str() {
        "f32" => (quote!(#t::F32), quote!(#f::as_f32)),
        "u32" => (quote!(#t::U32), quote!(#f::as_u32)),
        "i32" => (quote!(#t::I32), quote!(#f::as_i32)),
        "Vec2" => (quote!(#t::Vec2), quote!(#f::as_vec2)),
        "Vec3" => (quote!(#t::Vec3), quote!(#f::as_vec3)),
        "Vec4" => (quote!(#t::Vec4), quote!(#f::as_vec4)),
        "LinearRgba" => (quote!(#t::Color), quote!(#f::as_color)),
        "Mat4" => (quote!(#t::Mat4), quote!(#f::as_mat4)),
        "bool" => (quote!(#t::Bool), quote!(#f::as_bool)),
        _ => return None,
    })
}

fn param_meta(field: &syn::Field) -> (TokenStream, TokenStream) {
    let mut range = quote!(::core::option::Option::None);
    let mut ui = quote!(::core::option::Option::None);
    for attr in field.attrs.iter().filter(|a| a.path().is_ident("param")) {
        if !matches!(attr.meta, syn::Meta::List(_)) {
            continue;
        }
        let _ = attr.parse_nested_meta(|m| {
            if m.path.is_ident("range") {
                let e: Expr = m.value()?.parse()?;
                if let Expr::Range(ExprRange {
                    start: Some(a),
                    end: Some(b),
                    limits,
                    ..
                }) = e
                {
                    let _ = matches!(limits, RangeLimits::Closed(_));
                    range = quote!(::core::option::Option::Some(((#a) as f64, (#b) as f64)));
                }
            } else if m.path.is_ident("ui") {
                let s: LitStr = m.value()?.parse()?;
                ui = quote!(::core::option::Option::Some(#s));
            }
            Ok(())
        });
    }
    (range, ui)
}

/// O `impl MatFields` de `ident` (`name` = `#[material(name)]`).
pub fn generate(
    ident: &syn::Ident,
    name: &str,
    fields: &[MatField<'_>],
    m: &TokenStream,
) -> TokenStream {
    let f = quote!(#m::__private::fields);
    let mf = quote!(#m::fields);
    let mut schema = Vec::new();
    let mut gets = Vec::new();
    let mut sets = Vec::new();
    for mfield in fields {
        let fid = mfield.field.ident.as_ref().expect("campos nomeados");
        let fstr = fid.to_string();
        let ty = &mfield.field.ty;
        let (section, ty_expr, get, set) = match mfield.kind {
            MatKind::Param => {
                let Some((t, conv)) = plain(ty, m) else {
                    continue;
                };
                if matches!(last_ident(ty), Some((n, _)) if n == "bool") {
                    continue;
                }
                (
                    quote!(#mf::Section::Params),
                    t.clone(),
                    quote!(#mf::MatValue::from(::core::clone::Clone::clone(&self.#fid))),
                    quote!(#f::set_plain(&mut self.#fid, #fstr, #t, value, #conv)),
                )
            }
            MatKind::Texture => {
                let optional = match last_ident(ty) {
                    Some((n, args)) if n == "Option" => {
                        if !first_type_arg(args).is_some_and(is_image_handle) {
                            continue;
                        }
                        true
                    }
                    _ if is_image_handle(ty) => false,
                    _ => continue,
                };
                let conv = if optional {
                    quote!(#f::as_opt_image)
                } else {
                    quote!(#f::as_image)
                };
                let t = quote!(#mf::MatType::Texture { optional: #optional });
                (
                    quote!(#mf::Section::Textures),
                    t.clone(),
                    quote!(#mf::MatValue::from(::core::clone::Clone::clone(&self.#fid))),
                    quote!(#f::set_plain(&mut self.#fid, #fstr, #t, value, #conv)),
                )
            }
            MatKind::Variant => match plain(ty, m) {
                Some((t, conv)) if matches!(last_ident(ty), Some((n, _)) if n == "bool" || n == "u32" || n == "i32") => {
                    (
                        quote!(#mf::Section::Variants),
                        t.clone(),
                        quote!(#mf::MatValue::from(::core::clone::Clone::clone(&self.#fid))),
                        quote!(#f::set_plain(&mut self.#fid, #fstr, #t, value, #conv)),
                    )
                }
                _ => {
                    let t = quote!(#f::enum_type::<#ty>());
                    (
                        quote!(#mf::Section::Variants),
                        t.clone(),
                        quote!(#f::enum_get::<#ty>(::core::clone::Clone::clone(&self.#fid))),
                        quote!(#f::set_plain(&mut self.#fid, #fstr, #t, value, #f::as_enum::<#ty>)),
                    )
                }
            },
            MatKind::Blend => {
                let t = quote!(#mf::MatType::Blend);
                (
                    quote!(#mf::Section::Root),
                    t.clone(),
                    quote!(#mf::MatValue::Blend(self.#fid)),
                    quote!(#f::set_plain(&mut self.#fid, #fstr, #t, value, #f::as_blend)),
                )
            }
        };
        let (range, ui) = match mfield.kind {
            MatKind::Param => param_meta(mfield.field),
            _ => (
                quote!(::core::option::Option::None),
                quote!(::core::option::Option::None),
            ),
        };
        let key = if matches!(mfield.kind, MatKind::Blend) {
            "blend".to_string()
        } else {
            fstr.clone()
        };
        schema.push(quote! {
            #mf::FieldSchema { name: #key, section: #section, ty: #ty_expr, range: #range, ui: #ui }
        });
        gets.push(quote!(#key => ::core::option::Option::Some(#get),));
        sets.push(quote!(#key => #set,));
    }
    quote! {
        #[automatically_derived]
        impl #mf::MatFields for #ident {
            fn mat_schema() -> #mf::MatSchema {
                #mf::MatSchema {
                    name: #name,
                    type_path: ::core::any::type_name::<#ident>(),
                    fields: ::std::vec![#(#schema),*],
                }
            }
            #[allow(unreachable_patterns)]
            fn mat_get(&self, name: &str) -> ::core::option::Option<#mf::MatValue> {
                match name {
                    #(#gets)*
                    _ => ::core::option::Option::None,
                }
            }
            #[allow(unreachable_patterns, unused_variables)]
            fn mat_set(
                &mut self,
                name: &str,
                value: &#mf::MatValue,
            ) -> ::core::result::Result<#mf::Changed, #mf::MatSetError> {
                match name {
                    #(#sets)*
                    _ => ::core::result::Result::Err(#f::unknown::<Self>(name)),
                }
            }
        }
    }
}
