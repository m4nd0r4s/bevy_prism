//! The schema and by-name access that `#[derive(ParticleModule)]` generates next to the trait impl
//! (`ParticleModule::fields`, `get_field`, `set_field`; `prism_particles::fields`).
//!
//! The counterpart of `mat_fields` for particle modules, and it shares its type recognition
//! ([`plain`]): a `#[param]` is recognised by the last segment of its type (`f32`, `Vec3`,
//! `LinearRgba`, ..); a `bool` is a `u32` in the uniform and a `bool` in the schema; a custom
//! `#[derive(GpuType)]` struct is a struct of its members; any other type is left out of the schema
//! (no compile error). A field's doc comment goes into [`FieldInfo::doc`].

use proc_macro2::TokenStream;
use quote::quote;

use crate::mat_fields::{group_of, last_ident, param_meta, plain};

/// The value a `#[curve]` interpolates.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CurveElem {
    F32,
    Vec2,
    Vec3,
}

impl CurveElem {
    /// Samples a `vec4` of the table holds.
    pub(crate) fn per_vec4(self) -> u32 {
        match self {
            Self::F32 => 4,
            Self::Vec2 => 2,
            Self::Vec3 => 1,
        }
    }
}

/// A field the schema covers.
pub(crate) enum FieldSpec<'a> {
    /// `#[param]`.
    Param(&'a syn::Field),
    /// `#[curve]`: its table has `samples` samples of `elem`.
    Curve(&'a syn::Field, u32, CurveElem),
    /// `#[gradient]`: its table has `samples` RGBA samples.
    Gradient(&'a syn::Field, u32),
    /// `#[texture]`: a `Handle<Image>`.
    Texture(&'a syn::Field),
}

/// The text of a field's doc comment: its lines joined by a space, a blank line kept as a
/// paragraph break (`\n\n`).
pub(crate) fn doc_text(attrs: &[syn::Attribute]) -> String {
    let mut out = String::new();
    let mut pending_break = false;
    for a in attrs.iter().filter(|a| a.path().is_ident("doc")) {
        let syn::Meta::NameValue(nv) = &a.meta else {
            continue;
        };
        let syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(l),
            ..
        }) = &nv.value
        else {
            continue;
        };
        let line = l.value();
        let line = line.trim();
        if line.is_empty() {
            pending_break = !out.is_empty();
            continue;
        }
        if !out.is_empty() {
            out.push_str(if pending_break { "\n\n" } else { " " });
        }
        pending_break = false;
        out.push_str(line);
    }
    out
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
                let doc = doc_text(&f.attrs);
                let group = group_of(f);
                if let Some((t, conv)) = plain(ty, &m) {
                    let (range, ui) = param_meta(f);
                    schema.push(quote! {
                        __fields.push(#ff::FieldInfo {
                            name: #name,
                            ty: #ff::FieldType::Param(#t),
                            range: #range,
                            ui: #ui,
                            doc: #doc,
                            group: #group,
                            samples: 0,
                        });
                    });
                    gets.push(quote! {
                        #name => ::core::option::Option::Some(#ff::FieldValue::Param(
                            #m::fields::MatValue::from(::core::clone::Clone::clone(&self.#fid))
                        )),
                    });
                    sets.push(quote! {
                        #name => #fp::set_param(&mut self.#fid, #name, #t, value, #conv),
                    });
                } else if last_ident(ty).is_some() {
                    // A custom type: a struct of its members if it is a `#[derive(GpuType)]`
                    // struct (decided where the type is known, with autoref specialization), left
                    // out of the schema otherwise.
                    let (range, ui) = param_meta(f);
                    schema.push(quote! {
                        {
                            use #fp::{NotAStruct as _, StructProbe as _};
                            if let ::core::option::Option::Some(ty) =
                                (&&#fp::Probe::<#ty>::new()).schema()
                            {
                                __fields.push(#ff::FieldInfo {
                                    name: #name,
                                    ty,
                                    range: #range,
                                    ui: #ui,
                                    doc: #doc,
                            group: #group,
                                    samples: 0,
                                });
                            }
                        }
                    });
                    gets.push(quote! {
                        #name => {
                            use #fp::{NotAStruct as _, StructProbe as _};
                            (&&#fp::Probe::<#ty>::new()).get(&self.#fid)
                        }
                    });
                    sets.push(quote! {
                        #name => {
                            use #fp::{NotAStruct as _, StructProbe as _};
                            (&&#fp::Probe::<#ty>::new()).set(&mut self.#fid, #name, value)
                        }
                    });
                }
            }
            FieldSpec::Curve(f, samples, elem) => {
                let fid = f.ident.as_ref().expect("named fields");
                let name = fid.to_string();
                let doc = doc_text(&f.attrs);
                let group = group_of(f);
                let (kind, variant, setter) = match elem {
                    CurveElem::F32 => (quote!(Curve), quote!(Curve), quote!(set_curve)),
                    CurveElem::Vec2 => {
                        (quote!(CurveVec2), quote!(CurveVec2), quote!(set_curve_vec2))
                    }
                    CurveElem::Vec3 => {
                        (quote!(CurveVec3), quote!(CurveVec3), quote!(set_curve_vec3))
                    }
                };
                schema.push(quote! {
                    __fields.push(#ff::FieldInfo {
                        name: #name,
                        ty: #ff::FieldType::#kind,
                        range: ::core::option::Option::None,
                        ui: ::core::option::Option::None,
                        doc: #doc,
                            group: #group,
                        samples: #samples,
                    });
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
            FieldSpec::Texture(f) => {
                let fid = f.ident.as_ref().expect("named fields");
                let name = fid.to_string();
                let doc = doc_text(&f.attrs);
                let group = group_of(f);
                schema.push(quote! {
                    __fields.push(#ff::FieldInfo {
                        name: #name,
                        ty: #ff::FieldType::Param(#m::fields::MatType::Texture { optional: false }),
                        range: ::core::option::Option::None,
                        ui: ::core::option::Option::None,
                        doc: #doc,
                            group: #group,
                        samples: 0,
                    });
                });
                gets.push(quote! {
                    #name => ::core::option::Option::Some(#ff::FieldValue::Param(
                        #m::fields::MatValue::Texture(::core::option::Option::Some(
                            ::core::clone::Clone::clone(&self.#fid)
                        ))
                    )),
                });
                sets.push(quote! {
                    #name => #fp::set_texture(&mut self.#fid, #name, value),
                });
            }
            FieldSpec::Gradient(f, samples) => {
                let fid = f.ident.as_ref().expect("named fields");
                let name = fid.to_string();
                let doc = doc_text(&f.attrs);
                let group = group_of(f);
                schema.push(quote! {
                    __fields.push(#ff::FieldInfo {
                        name: #name,
                        ty: #ff::FieldType::Gradient,
                        range: ::core::option::Option::None,
                        ui: ::core::option::Option::None,
                        doc: #doc,
                            group: #group,
                        samples: #samples,
                    });
                });
                gets.push(quote! {
                    #name => ::core::option::Option::Some(#ff::FieldValue::Gradient(
                        ::core::clone::Clone::clone(&self.#fid)
                    )),
                });
                sets.push(quote! {
                    #name => #fp::set_gradient(&mut self.#fid, #name, value),
                });
            }
        }
    }
    quote! {
        #[allow(unused_mut)]
        fn fields() -> ::std::vec::Vec<#ff::FieldInfo> {
            let mut __fields = ::std::vec::Vec::new();
            #(#schema)*
            __fields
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
            FieldSpec::Curve(&size, 64, CurveElem::F32),
            FieldSpec::Gradient(&color, 16),
        ]);
        for needle in [
            "name : \"speed\"",
            "MatType :: F32",
            "Some (((0.0) as f64 , (2.0) as f64))",
            "MatType :: Color",
            "FieldType :: Curve",
            "FieldType :: Gradient",
            "samples : 64u32",
            "samples : 16u32",
            "set_param (& mut self . speed",
            "set_curve (& mut self . size",
            "set_gradient (& mut self . color",
            "unknown :: < Self >",
        ] {
            assert!(s.contains(needle), "missing `{needle}` in {s}");
        }
    }

    #[test]
    fn vector_curves_have_their_own_types() {
        let a: syn::Field = parse_quote!(#[curve] a: ParticleCurve<Vec2>);
        let b: syn::Field = parse_quote!(#[curve] b: ParticleCurve<Vec3>);
        let s = out(&[
            FieldSpec::Curve(&a, 64, CurveElem::Vec2),
            FieldSpec::Curve(&b, 8, CurveElem::Vec3),
        ]);
        for needle in [
            "FieldType :: CurveVec2",
            "FieldType :: CurveVec3",
            "set_curve_vec2 (& mut self . a",
            "set_curve_vec3 (& mut self . b",
        ] {
            assert!(s.contains(needle), "missing `{needle}` in {s}");
        }
    }

    #[test]
    fn a_bool_is_in_the_schema_and_a_custom_type_is_probed() {
        let flag: syn::Field = parse_quote!(#[param] flag: bool);
        let odd: syn::Field = parse_quote!(#[param] odd: Settings);
        let arr: syn::Field = parse_quote!(#[param] arr: [f32; 3]);
        let s = out(&[
            FieldSpec::Param(&flag),
            FieldSpec::Param(&odd),
            FieldSpec::Param(&arr),
        ]);
        assert!(s.contains("MatType :: Bool"), "{s}");
        assert!(s.contains("Probe :: < Settings >"), "{s}");
        // An array has no name to recognize: left out.
        assert!(!s.contains("\"arr\""), "{s}");
    }

    #[test]
    fn doc_comments_become_the_fields_doc() {
        let f: syn::Field = parse_quote! {
            /// How fast it rises.
            ///   In meters per second.
            ///
            /// Second paragraph.
            #[param] lift: f32
        };
        let d = doc_text(&f.attrs);
        assert_eq!(
            d,
            "How fast it rises. In meters per second.\n\nSecond paragraph."
        );
        let s = out(&[FieldSpec::Param(&f)]);
        assert!(s.contains("doc : \"How fast it rises."), "{s}");
    }

    #[test]
    fn the_group_reaches_the_schema_of_every_kind() {
        let p: syn::Field = parse_quote!(#[param(group = "Motion")] lift: f32);
        let c: syn::Field =
            parse_quote!(#[curve(samples = 8, group = "Over life")] size: ParticleCurve<f32>);
        let g: syn::Field = parse_quote!(#[gradient(group = "Over life")] color: ParticleGradient);
        let plain: syn::Field = parse_quote!(#[param] drag: f32);
        let s = out(&[
            FieldSpec::Param(&p),
            FieldSpec::Curve(&c, 8, CurveElem::F32),
            FieldSpec::Gradient(&g, 64),
            FieldSpec::Param(&plain),
        ]);
        assert_eq!(s.matches("Some (\"Motion\")").count(), 1, "{s}");
        assert_eq!(s.matches("Some (\"Over life\")").count(), 2, "{s}");
        assert_eq!(
            s.matches("group : :: core :: option :: Option :: None")
                .count(),
            1,
            "{s}"
        );
    }
}
