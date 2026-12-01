//! The schema and by-name access that `#[derive(ParticleModule)]` generates next to the trait impl
//! (`ParticleModule::fields`, `get_field`, `set_field`; `prism_particles::fields`).
//!
//! The counterpart of `mat_fields` for particle modules, and it shares its type recognition
//! ([`plain`]): a `#[param]` is recognised by the last segment of its type (`f32`, `Vec3`,
//! `LinearRgba`, ..); a type that `.mat.ron` could not write either is left out of the schema (no
//! compile error), and so is a `bool` (it cannot be a field of the params uniform).

use proc_macro2::TokenStream;
use quote::quote;

use crate::mat_fields::{last_ident, param_meta, plain};

/// A field the schema covers.
pub(crate) enum FieldSpec<'a> {
    /// `#[param]`.
    Param(&'a syn::Field),
    /// `#[curve]`.
    Curve(&'a syn::Field),
    /// `#[gradient]`.
    Gradient(&'a syn::Field),
}

/// The three methods (`fields`, `get_field`, `set_field`), to splice into the `impl
/// ParticleModule`. `p` is the path of the `prism_particles` crate.
pub(crate) fn field_methods(specs: &[FieldSpec<'_>], p: &TokenStream) -> TokenStream {
    let m = quote!(#p::__private::material);
    let ff = quote!(#p::fields);
    let fp = quote!(#p::fields::__private);
    let mut schema = Vec::new();
    let mut gets = Vec::new();
    let mut sets = Vec::new();
    for spec in specs {
        match spec {
            FieldSpec::Param(f) => {
                let fid = f.ident.as_ref().expect("named fields");
                let name = fid.to_string();
                let ty = &f.ty;
                let Some((t, conv)) = plain(ty, &m) else {
                    continue;
                };
                if matches!(last_ident(ty), Some((n, _)) if n == "bool") {
                    continue;
                }
                let (range, ui) = param_meta(f);
                schema.push(quote! {
                    #ff::FieldInfo {
                        name: #name,
                        ty: #ff::FieldType::Param(#t),
                        range: #range,
                        ui: #ui,
                    }
                });
                gets.push(quote! {
                    #name => ::core::option::Option::Some(#ff::FieldValue::Param(
                        #m::fields::MatValue::from(::core::clone::Clone::clone(&self.#fid))
                    )),
                });
                sets.push(quote! {
                    #name => #fp::set_param(&mut self.#fid, #name, #t, value, #conv),
                });
            }
            FieldSpec::Curve(f) | FieldSpec::Gradient(f) => {
                let is_curve = matches!(spec, FieldSpec::Curve(_));
                let fid = f.ident.as_ref().expect("named fields");
                let name = fid.to_string();
                let (kind, variant, setter) = if is_curve {
                    (quote!(Curve), quote!(Curve), quote!(set_curve))
                } else {
                    (quote!(Gradient), quote!(Gradient), quote!(set_gradient))
                };
                schema.push(quote! {
                    #ff::FieldInfo {
                        name: #name,
                        ty: #ff::FieldType::#kind,
                        range: ::core::option::Option::None,
                        ui: ::core::option::Option::None,
                    }
                });
                gets.push(quote! {
                    #name => ::core::option::Option::Some(#ff::FieldValue::#variant(
                        ::core::clone::Clone::clone(&self.#fid)
                    )),
                });
                sets.push(quote! {
                    #name => #fp::#setter(&mut self.#fid, #name, value),
                });
            }
        }
    }
    quote! {
        fn fields() -> ::std::vec::Vec<#ff::FieldInfo> {
            ::std::vec![#(#schema),*]
        }

        #[allow(unreachable_patterns)]
        fn get_field(&self, name: &str) -> ::core::option::Option<#ff::FieldValue> {
            match name {
                #(#gets)*
                _ => ::core::option::Option::None,
            }
        }

        #[allow(unreachable_patterns)]
        fn set_field(
            &mut self,
            name: &str,
            value: &#ff::FieldValue,
        ) -> ::core::result::Result<#m::fields::Changed, #m::fields::MatSetError> {
            match name {
                #(#sets)*
                _ => ::core::result::Result::Err(#fp::unknown::<Self>(name)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use syn::parse_quote;

    fn out(specs: &[FieldSpec<'_>]) -> String {
        field_methods(specs, &quote!(::prism_particles)).to_string()
    }

    #[test]
    fn covers_params_curves_and_gradients() {
        let speed: syn::Field = parse_quote!(#[param(range = 0.0..=2.0)] speed: f32);
        let tint: syn::Field = parse_quote!(#[param] tint: LinearRgba);
        let size: syn::Field = parse_quote!(#[curve] size: ParticleCurve<f32>);
        let color: syn::Field = parse_quote!(#[gradient] color: ParticleGradient);
        let s = out(&[
            FieldSpec::Param(&speed),
            FieldSpec::Param(&tint),
            FieldSpec::Curve(&size),
            FieldSpec::Gradient(&color),
        ]);
        for needle in [
            "name : \"speed\"",
            "MatType :: F32",
            "Some (((0.0) as f64 , (2.0) as f64))",
            "MatType :: Color",
            "FieldType :: Curve",
            "FieldType :: Gradient",
            "set_param (& mut self . speed",
            "set_curve (& mut self . size",
            "set_gradient (& mut self . color",
            "unknown :: < Self >",
        ] {
            assert!(s.contains(needle), "missing `{needle}` in {s}");
        }
    }

    #[test]
    fn leaves_out_bool_and_unknown_types() {
        let flag: syn::Field = parse_quote!(#[param] flag: bool);
        let odd: syn::Field = parse_quote!(#[param] odd: [f32; 3]);
        let s = out(&[FieldSpec::Param(&flag), FieldSpec::Param(&odd)]);
        assert!(!s.contains("flag") && !s.contains("odd"), "{s}");
    }
}
