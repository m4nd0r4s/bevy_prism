//! `#[derive(ParticleLayout)]` (VFX session V1): the attributes of a particle, with roles.
//!
//! For `Ember` (name `ember`), generates `EmberCold` (the `#[gpu_type(auto_pad)]` cold struct:
//! `color`, `size`, `rotation`, then the custom fields) and the `impl ParticleLayout`, whose
//! `desc()` the `prism_particles` WESL generator turns into the module `prism_generated::ember`.
//! A data derive (decision D8): no hooks.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::{Data, DeriveInput, Fields, Ident, LitStr, spanned::Spanned};

use crate::kernel::snake_case;
use crate::particle_module::particles_path;

/// The roles of V1, in the order the docs list them.
const ROLES: &[&str] = &[
    "position", "velocity", "age", "lifetime", "size", "color", "rotation",
];

/// Roles of the proposal that belong to the renderers of a later session.
const LATER_ROLES: &[&str] = &["axis", "mesh_index", "frame", "ribbon_id", "ribbon_order"];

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
                } else if s == "hot" {
                    return Err(m.error(
                        "ParticleLayout: `#[particle(hot)]` is not supported yet: the hot buffer \
                         is the fixed 32-byte core (position, age, velocity, lifetime) that \
                         collision and sorting read; everything else is cold",
                    ));
                } else if LATER_ROLES.contains(&s.as_str()) {
                    return Err(m.error(format!(
                        "ParticleLayout: the role `{s}` belongs to the renderers of a later \
                         release (V3) and is not available yet (roles: {})",
                        ROLES.join(", ")
                    )));
                } else {
                    return Err(m.error(format!(
                        "ParticleLayout: unknown role `{s}` (roles: {}; or `cold` on a custom \
                         field)",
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
        fields.push(Field {
            ident: fident,
            ty: f.ty.clone(),
            role,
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
            "position" | "velocity" => quote!(#p::__private::Vec3),
            "color" => quote!(#p::__private::Vec4),
            _ => quote!(f32),
        };
        let ty = &f.ty;
        type_checks.push(quote_spanned!(ty.span()=> {
            let _: fn(#ty) -> #expected = |x| x;
        }));
    }

    // Cold struct: header (color, size, rotation), then the custom fields in declaration order.
    let customs: Vec<&Field> = fields.iter().filter(|f| f.role.is_none()).collect();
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
            Some(r) => {
                let variant = format_ident!("{}", capitalize(r));
                quote!(#p::LayoutField::role(#n, #p::Role::#variant))
            }
            None => {
                let t = &f.ty;
                quote!(#p::LayoutField::custom::<#t>(#n))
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
        #(#type_checks)*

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
    .map(|t| {
        let _ = Span::call_site();
        t
    })
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}
