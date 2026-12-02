//! `#[derive(ParticleLayout)]` (VFX session V1): the attributes of a particle, with roles.
//!
//! For `Ember` (name `ember`), generates `EmberCold` (the `#[gpu_type(auto_pad)]` cold struct:
//! `color`, `size`, `rotation`, then the custom fields) and the `impl ParticleLayout`, whose
//! `desc()` the `prism_particles` WESL generator turns into the module `prism_generated::ember`.
//! A data derive (decision D8): no hooks.

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::{Data, DeriveInput, Fields, Ident, LitStr, spanned::Spanned};

use crate::kernel::snake_case;
use crate::particle_module::particles_path;

/// The roles, in the order the docs list them.
const ROLES: &[&str] = &[
    "position",
    "velocity",
    "age",
    "lifetime",
    "size",
    "color",
    "rotation",
    "axis",
    "mesh_index",
    "frame",
    "ribbon_id",
    "ribbon_order",
];

/// The roles the renderers read: stored in the cold buffer like a custom field, after the header.
const RENDERER_ROLES: &[&str] = &["axis", "mesh_index", "frame", "ribbon_id", "ribbon_order"];

/// Names of the cold header a custom field cannot take.
const HEADER: &[&str] = &["color", "size", "rotation"];

pub fn derive(input: TokenStream) -> TokenStream {
    match expand(input) {
        Ok(t) => t,
        Err(e) => e.to_compile_error(),
    }
}

struct Field {
    ident: Ident,
    ty: syn::Type,
    /// One of [`ROLES`], or `None` for a custom field.
    role: Option<&'static str>,
    /// `#[particle(forward)]`: a sub-emitter's child receives the field in `in.parent.custom`.
    forward: bool,
}

fn expand(input: TokenStream) -> syn::Result<TokenStream> {
    let input: DeriveInput = syn::parse2(input)?;
    let ident = &input.ident;
    let vis = &input.vis;
    let mut name: Option<LitStr> = None;
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("layout")) {
        attr.parse_nested_meta(|m| {
            if m.path.is_ident("name") {
                name = Some(m.value()?.parse()?);
                Ok(())
            } else {
                Err(m.error("ParticleLayout: unknown argument (expected: name)"))
            }
        })?;
    }
    let name = name
        .map(|l| l.value())
        .unwrap_or_else(|| snake_case(&ident.to_string()));
    crate::wgsl_names::check_wgsl_name(&name, ident.span(), "the layout name")?;
    crate::wgsl_names::check_wgsl_name(&ident.to_string(), ident.span(), "the layout struct")?;
    let module = format!("prism_generated::{name}");
    let cold_module = format!("prism_generated::{name}_cold");
    let cold_ident = format_ident!("{}Cold", ident);

    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            ident.span(),
            "ParticleLayout: only structs are supported",
        ));
    };
    let Fields::Named(named) = &data.fields else {
        return Err(syn::Error::new(
            data.fields.span(),
            "ParticleLayout: only structs with named fields are supported",
        ));
    };

    let mut fields: Vec<Field> = Vec::new();
    for f in &named.named {
        let fident = f.ident.clone().expect("named fields");
        crate::wgsl_names::check_wgsl_name(&fident.to_string(), fident.span(), "the field")?;
        let mut role: Option<&'static str> = None;
        let mut cold = false;
        let mut forward = false;
        for attr in f.attrs.iter().filter(|a| a.path().is_ident("particle")) {
            attr.parse_nested_meta(|m| {
                let Some(id) = m.path.get_ident() else {
                    return Err(m.error("ParticleLayout: expected a role name"));
                };
                let s = id.to_string();
                if let Some(r) = ROLES.iter().find(|r| **r == s) {
                    if role.is_some() {
                        return Err(m.error(
                            "ParticleLayout: a field has one role (it is already a role field)",
                        ));
                    }
                    role = Some(r);
                } else if s == "cold" {
                    cold = true;
                } else if s == "forward" {
                    forward = true;
                } else if s == "hot" {
                    return Err(m.error(
                        "ParticleLayout: `#[particle(hot)]` is not supported yet: the hot buffer \
                         is the fixed 32-byte core (position, age, velocity, lifetime) that \
                         collision and sorting read; everything else is cold",
                    ));
                } else {
                    return Err(m.error(format!(
                        "ParticleLayout: unknown role `{s}` (roles: {}; or `cold` or `forward` on a \
                         custom field)",
                        ROLES.join(", ")
                    )));
                }
                Ok(())
            })?;
        }
        if cold && role.is_some_and(|r| matches!(r, "position" | "velocity" | "age" | "lifetime")) {
            return Err(syn::Error::new(
                f.span(),
                "ParticleLayout: position, velocity, age and lifetime are always hot (the \
                 built-in stages read them every frame)",
            ));
        }
        if role.is_none() && HEADER.contains(&fident.to_string().as_str()) {
            return Err(syn::Error::new(
                fident.span(),
                format!(
                    "ParticleLayout: `{fident}` is the name of a cold-buffer header field; give \
                     the role to this field (`#[particle({fident})]`) or rename it"
                ),
            ));
        }
        if role.is_none() && fident.to_string().starts_with("_pad") {
            return Err(syn::Error::new(
                fident.span(),
                "ParticleLayout: names starting with `_pad` are the cold struct's padding",
            ));
        }
        if forward && role.is_some() {
            return Err(syn::Error::new(
                f.span(),
                "ParticleLayout: `forward` is for custom attributes (a role field already \
                 reaches a child in the standard particle)",
            ));
        }
        fields.push(Field {
            ident: fident,
            ty: f.ty.clone(),
            role,
            forward,
        });
    }
    for (role, label) in [
        ("position", "position"),
        ("age", "age"),
        ("lifetime", "lifetime"),
    ] {
        if !fields.iter().any(|f| f.role == Some(role)) {
            return Err(syn::Error::new(
                ident.span(),
                format!(
                    "ParticleLayout: no field has #[particle({label})] (position, age and lifetime are required)"
                ),
            ));
        }
    }
    for role in ROLES {
        if fields.iter().filter(|f| f.role == Some(*role)).count() > 1 {
            return Err(syn::Error::new(
                ident.span(),
                format!("ParticleLayout: more than one field has #[particle({role})]"),
            ));
        }
    }

    let p = particles_path();
    let g = quote!(#p::__private::gpu);
    let by = |role: &str| fields.iter().find(|f| f.role == Some(role));

    // The role types are fixed: a mismatch is reported on the field's type.
    let mut type_checks = Vec::new();
    for f in &fields {
        let Some(role) = f.role else { continue };
        let expected = match role {
            "position" | "velocity" | "axis" => quote!(#p::__private::Vec3),
            "color" => quote!(#p::__private::Vec4),
            "mesh_index" | "ribbon_id" | "ribbon_order" => quote!(u32),
            _ => quote!(f32),
        };
        let ty = &f.ty;
        type_checks.push(quote_spanned!(ty.span()=> {
            let _: fn(#ty) -> #expected = |x| x;
        }));
    }

    // Cold struct: header (color, size, rotation), then the custom fields and the renderer roles in
    // declaration order.
    let customs: Vec<&Field> = fields
        .iter()
        .filter(|f| f.role.is_none_or(|r| RENDERER_ROLES.contains(&r)))
        .collect();
    let cold_fields_custom = customs.iter().map(|f| {
        let (n, t) = (&f.ident, &f.ty);
        quote!(pub #n: #t)
    });
    let cold_doc = format!(
        "Cold buffer element of the `{ident}` layout: `color`, `size`, `rotation` (defaults when \
         the layout has no such role) and the custom fields (`{cold_module}`)."
    );

    // `LayoutDesc` fields, in declaration order.
    let desc_fields = fields.iter().map(|f| {
        let n = f.ident.to_string();
        match f.role {
            Some(r) if RENDERER_ROLES.contains(&r) => {
                let variant = format_ident!("{}", camel(r));
                let fid = &f.ident;
                // Where the draw finds it in the cold element.
                quote!(#p::LayoutField::role_at(
                    #n,
                    #p::Role::#variant,
                    (::core::mem::offset_of!(#cold_ident, #fid) / 4) as u32
                ))
            }
            Some(r) => {
                let variant = format_ident!("{}", capitalize(r));
                quote!(#p::LayoutField::role(#n, #p::Role::#variant))
            }
            None => {
                let t = &f.ty;
                if f.forward {
                    quote!(#p::LayoutField::custom::<#t>(#n).forwarded())
                } else {
                    quote!(#p::LayoutField::custom::<#t>(#n))
                }
            }
        }
    });

    // from_gpu: the particle from its two elements.
    let from_gpu = fields.iter().map(|f| {
        let n = &f.ident;
        let src = match f.role {
            Some("position") => quote!(core.pos),
            Some("velocity") => quote!(core.vel),
            Some("age") => quote!(core.age),
            Some("lifetime") => quote!(core.life),
            Some("size") => quote!(cold.size),
            Some("color") => quote!(cold.color),
            Some("rotation") => quote!(cold.rotation),
            _ => quote!(cold.#n),
        };
        quote!(#n: #src)
    });

    // to_gpu: the two elements of the particle.
    let pos = &by("position").expect("checked").ident;
    let age = &by("age").expect("checked").ident;
    let life = &by("lifetime").expect("checked").ident;
    let vel = by("velocity").map_or(quote!(#p::__private::Vec3::ZERO), |f| {
        let n = &f.ident;
        quote!(self.#n)
    });
    let color = by("color").map_or(quote!(#p::__private::Vec4::ONE), |f| {
        let n = &f.ident;
        quote!(self.#n)
    });
    let size = by("size").map_or(quote!(0.05), |f| {
        let n = &f.ident;
        quote!(self.#n)
    });
    let rotation = by("rotation").map_or(quote!(0.0), |f| {
        let n = &f.ident;
        quote!(self.#n)
    });
    let custom_assign = customs.iter().map(|f| {
        let n = &f.ident;
        quote!(cold.#n = self.#n;)
    });
    let has_velocity = by("velocity").is_some();
    let struct_name = ident.to_string();
    let cold_name = cold_ident.to_string();

    Ok(quote! {
        const _: () = {
            #[allow(dead_code)]
            fn __prism_particle_layout_role_types() {
                #(#type_checks)*
            }
        };

        #[doc = #cold_doc]
        #[#g::gpu_type(module = #cold_module, auto_pad)]
        #[derive(::core::clone::Clone, ::core::marker::Copy, ::core::fmt::Debug)]
        #vis struct #cold_ident {
            /// Linear RGBA color (the draw reads it).
            pub color: #p::__private::Vec4,
            /// Billboard size (the draw reads it).
            pub size: f32,
            /// Billboard rotation (the draw reads it).
            pub rotation: f32,
            #(#cold_fields_custom,)*
        }

        impl #p::ParticleLayout for #ident {
            type Cold = #cold_ident;
            const NAME: &'static str = #name;
            const MODULE: &'static str = #module;
            const HAS_VELOCITY: bool = #has_velocity;

            fn desc() -> #p::LayoutDesc {
                #p::LayoutDesc {
                    struct_name: #struct_name.into(),
                    module: #module.into(),
                    cold_type: #cold_name.into(),
                    cold_import: ::std::format!("import {}::{};", #cold_module, #cold_name),
                    standard: false,
                    fields: ::std::vec![#(#desc_fields),*],
                }
            }

            fn from_gpu(core: &#p::types::ParticleCore, cold: &#cold_ident) -> Self {
                Self { #(#from_gpu),* }
            }

            fn to_gpu(&self) -> (#p::types::ParticleCore, #cold_ident) {
                let core = #p::types::ParticleCore::new(self.#pos, self.#age, #vel, self.#life);
                let mut cold: #cold_ident = #g::__private::bytemuck::Zeroable::zeroed();
                cold.color = #color;
                cold.size = #size;
                cold.rotation = #rotation;
                #(#custom_assign)*
                (core, cold)
            }
        }
    })
}

/// `mesh_index` → `MeshIndex`.
fn camel(s: &str) -> String {
    s.split('_').map(capitalize).collect()
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: TokenStream) -> String {
        t.to_string()
    }

    fn err(fields: TokenStream) -> String {
        let out = text(derive(quote! { struct E { #fields } }));
        assert!(out.contains("compile_error"), "no error in: {out}");
        out
    }

    const BASE: &str = "#[particle(position)] pos: Vec3, #[particle(age)] age: f32, #[particle(lifetime)] life: f32,";

    fn with(extra: &str) -> TokenStream {
        format!("{BASE} {extra}").parse().unwrap()
    }

    #[test]
    fn expands_a_layout_with_a_cold_struct_and_the_conversions() {
        let out = text(derive(quote! {
            #[layout(name = "ash")]
            struct Ember {
                #[particle(position)] pos: Vec3,
                #[particle(velocity)] vel: Vec3,
                #[particle(age)] age: f32,
                #[particle(lifetime)] life: f32,
                #[particle(color)] tint: Vec4,
                heat: f32,
            }
        }));
        assert!(!out.contains("compile_error"), "{out}");
        for needle in [
            "struct EmberCold",
            "prism_generated::ash_cold",
            "const MODULE : & 'static str = \"prism_generated::ash\"",
            "const HAS_VELOCITY : bool = true",
            "pub heat : f32",
            "cold . color = self . tint",
            "tint : cold . color",
        ] {
            assert!(out.contains(needle), "missing `{needle}` in {out}");
        }
    }

    #[test]
    fn required_roles_are_checked() {
        let e = err(quote! { #[particle(position)] pos: Vec3, #[particle(lifetime)] life: f32 });
        assert!(e.contains("no field has #[particle(age)]"), "{e}");
        let e = err(with("#[particle(size)] a: f32, #[particle(size)] b: f32"));
        assert!(
            e.contains("more than one field has #[particle(size)]"),
            "{e}"
        );
    }

    #[test]
    fn unsupported_and_unknown_roles_say_so() {
        let e = err(with("#[particle(hot)] h: f32"));
        assert!(e.contains("`#[particle(hot)]` is not supported yet"), "{e}");
        let e = err(with("#[particle(banana)] b: f32"));
        assert!(e.contains("unknown role `banana`"), "{e}");
        // The renderer roles are known, so the list says so.
        assert!(e.contains("ribbon_order"), "{e}");
    }

    #[test]
    fn renderer_roles_are_cold_fields_with_offsets_and_types_checked() {
        let fields = with(
            "#[particle(axis)] a: Vec3, #[particle(mesh_index)] m: u32, #[particle(frame)] f: f32, \
             #[particle(ribbon_id)] r: u32, #[particle(ribbon_order)] o: u32",
        );
        let out = text(derive(quote! { struct E { #fields } }));
        assert!(!out.contains("compile_error"), "{out}");
        for needle in [
            "pub a : Vec3",
            "pub m : u32",
            "LayoutField :: role_at (\"a\" , :: prism_particles :: Role :: Axis",
            "Role :: MeshIndex",
            "Role :: Frame",
            "Role :: RibbonId",
            "Role :: RibbonOrder",
            "offset_of ! (ECold , a) / 4",
            "cold . a = self . a",
        ] {
            assert!(out.contains(needle), "missing `{needle}` in {out}");
        }
        // A renderer role has a fixed type.
        let ty = text(derive(quote! {
            struct E { #[particle(position)] pos: Vec3, #[particle(age)] age: f32,
                       #[particle(lifetime)] life: f32, #[particle(ribbon_id)] r: f32 }
        }));
        assert!(ty.contains("fn (f32) -> u32"), "{ty}");
        let e = err(with("#[particle(frame)] a: f32, #[particle(frame)] b: f32"));
        assert!(
            e.contains("more than one field has #[particle(frame)]"),
            "{e}"
        );
    }

    #[test]
    fn names_the_cold_header_owns_are_reserved() {
        let e = err(with("color: Vec4"));
        assert!(
            e.contains("is the name of a cold-buffer header field"),
            "{e}"
        );
        let e = err(with("_pad3: u32"));
        assert!(e.contains("`_pad`"), "{e}");
    }

    #[test]
    fn core_roles_cannot_be_cold() {
        let e = err(quote! {
            #[particle(position, cold)] pos: Vec3,
            #[particle(age)] age: f32,
            #[particle(lifetime)] life: f32,
        });
        assert!(e.contains("always hot"), "{e}");
    }

    #[test]
    fn cold_is_accepted_on_custom_fields() {
        let fields = with("#[particle(cold)] tag: u32");
        let out = text(derive(quote! { struct E { #fields } }));
        assert!(!out.contains("compile_error"), "{out}");
    }
}
