//! `#[derive(ParticleModule)]` (VFX session V1; v1's `#[derive(VfxModule)]`, renamed and
//! extended: `docs/phase-5-design.md` §5.2, prism-0cz.10).
//!
//! For `Sparks` (name `sparks`), generates `SparksParticleParams` (`#[gpu_type(auto_pad, uniform)]`
//! with the `#[param]` fields and the baked tables of the `#[curve]`/`#[gradient]` fields, the
//! `prism_generated::sparks::params` uniform) and the `impl ParticleModule`. `#[vfx(..)]` is
//! accepted as the old spelling of `#[particles(..)]`; the deprecated `VfxModule` derive forwards
//! here.

use proc_macro2::{Span, TokenStream};
use quote::quote_spanned;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Fields, Ident, LitInt, LitStr, spanned::Spanned};

use crate::fields::{Contract, FieldKind, parse_field};
use crate::kernel::snake_case;
use crate::particle_fields::{FieldSpec, field_methods};

/// Path of the `prism_particles` crate (or of its reexport in `bevy_prism`).
pub(crate) fn particles_path() -> TokenStream {
    use proc_macro_crate::{FoundCrate, crate_name};
    if let Ok(found) = crate_name("bevy_prism") {
        return match found {
            FoundCrate::Itself => quote!(::bevy_prism::__private::particles),
            FoundCrate::Name(n) => {
                let n = Ident::new(&n, Span::call_site());
                quote!(::#n::__private::particles)
            }
        };
    }
    // `prism_vfx` re-exports the particles crate as `particles`, so a crate that only depends on it works too.
    for (krate, via) in [("prism_particles", ""), ("prism_vfx", "particles")] {
        if let Ok(found) = crate_name(krate) {
            let name = match found {
                // Inside the crate itself (tests, examples, doctests): the absolute name; the
                // crate declares `extern crate self as <name>;`.
                FoundCrate::Itself => krate.to_string(),
                FoundCrate::Name(n) => n,
            };
            let name = Ident::new(&name, Span::call_site());
            return if via.is_empty() {
                quote!(::#name)
            } else {
                quote!(::#name::particles)
            };
        }
    }
    quote!(::prism_particles)
}

/// Names a curve or gradient function in `prism_generated::<module>` must not shadow.
const RESERVED_BINDINGS: &[&str] = &[
    "particles",
    "looks",
    "dead",
    "surface_tris",
    "counters",
    "events",
    "hits",
    "ring",
    "world",
    "parent_events",
    "parent_counters",
    "flags",
    "params",
    "frame",
    "lut_coord",
    "wind",
    "neighbors",
    "next_neighbor",
    "emit_event",
];

/// A `#[curve]`/`#[gradient]` field becomes a function in the module's generated WESL, next to
/// the simulation's bindings.
fn check_lut_name(name: &Ident) -> syn::Result<()> {
    if RESERVED_BINDINGS.contains(&name.to_string().as_str()) {
        return Err(syn::Error::new(
            name.span(),
            format!(
                "ParticleModule: `{name}` is already a name in the module's generated WESL (the \
                 simulation bindings: {}); rename the field",
                RESERVED_BINDINGS.join(", ")
            ),
        ));
    }
    Ok(())
}

pub fn derive(input: TokenStream) -> TokenStream {
    match expand(input) {
        Ok(t) => t,
        Err(e) => e.to_compile_error(),
    }
}

fn expand(input: TokenStream) -> syn::Result<TokenStream> {
    let input: DeriveInput = syn::parse2(input)?;
    let ident = &input.ident;
    let vis = &input.vis;
    let mut shader: Option<LitStr> = None;
    let mut name: Option<LitStr> = None;
    let mut capacity: Option<LitInt> = None;
    let mut collide_depth = false;
    let mut collide_colliders = false;
    let mut collide_set = false;
    let mut layout: Option<syn::Path> = None;
    let mut integrate: Option<syn::LitBool> = None;
    let mut fields_flag = false;
    let mut on_collide = false;
    let mut on_death = false;
    let mut immortal = false;
    let mut event: Option<(syn::Type, u32)> = None;
    let mut neighbors: Option<(f32, u32, String)> = None;
    for attr in input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("particles") || a.path().is_ident("vfx"))
    {
        attr.parse_nested_meta(|m| {
            if m.path.is_ident("shader") {
                shader = Some(m.value()?.parse()?);
            } else if m.path.is_ident("layout") {
                layout = Some(m.value()?.parse()?);
            } else if m.path.is_ident("integrate") {
                integrate = Some(m.value()?.parse()?);
            } else if m.path.is_ident("name") {
                name = Some(m.value()?.parse()?);
            } else if m.path.is_ident("capacity") {
                capacity = Some(m.value()?.parse()?);
            } else if m.path.is_ident("collide") {
                // `collide = Depth`, `collide = Colliders`, `collide = [Depth, Colliders]`, `None`.
                let e: syn::Expr = m.value()?.parse()?;
                let mut ids: Vec<Ident> = Vec::new();
                match &e {
                    syn::Expr::Path(p) if p.path.get_ident().is_some() => {
                        ids.push(p.path.get_ident().cloned().unwrap());
                    }
                    syn::Expr::Array(a) => {
                        for x in &a.elems {
                            match x {
                                syn::Expr::Path(p) if p.path.get_ident().is_some() => {
                                    ids.push(p.path.get_ident().cloned().unwrap());
                                }
                                _ => {
                                    return Err(syn::Error::new(
                                        x.span(),
                                        "ParticleModule: `collide` takes `None`, `Depth`, \
                                         `Colliders` or a list of them",
                                    ));
                                }
                            }
                        }
                    }
                    _ => {
                        return Err(syn::Error::new(
                            e.span(),
                            "ParticleModule: `collide` takes `None`, `Depth`, `Colliders` or a \
                             list of them",
                        ));
                    }
                }
                collide_set = true;
                for id in ids {
                    if id == "Depth" {
                        collide_depth = true;
                    } else if id == "Colliders" {
                        collide_colliders = true;
                    } else if id != "None" {
                        return Err(syn::Error::new(
                            id.span(),
                            "ParticleModule: `collide` accepts `None`, `Depth` or `Colliders`",
                        ));
                    }
                }
            } else if m.path.is_ident("fields") {
                fields_flag = true;
            } else if m.path.is_ident("on_collide") {
                on_collide = true;
            } else if m.path.is_ident("on_death") {
                on_death = true;
            } else if m.path.is_ident("immortal") {
                immortal = true;
            } else if m.path.is_ident("events") {
                // `events(RaindropHit)` or `events(RaindropHit, capacity = 256)`.
                let content;
                syn::parenthesized!(content in m.input);
                let ty: syn::Type = content.parse()?;
                let mut cap = 256u32;
                while content.parse::<syn::Token![,]>().is_ok() {
                    if content.is_empty() {
                        break;
                    }
                    let k: Ident = content.parse()?;
                    content.parse::<syn::Token![=]>()?;
                    if k == "capacity" {
                        let n: LitInt = content.parse()?;
                        cap = n.base10_parse()?;
                        if cap == 0 {
                            return Err(syn::Error::new(
                                n.span(),
                                "ParticleModule: `events(.., capacity = N)` needs N of at least 1",
                            ));
                        }
                    } else {
                        return Err(syn::Error::new(
                            k.span(),
                            "ParticleModule: `events(..)` takes the event type and `capacity = N`",
                        ));
                    }
                }
                event = Some((ty, cap));
            } else if m.path.is_ident("neighbors") {
                // `neighbors(radius = 1.5)` or `neighbors(radius = 1.5, dim = 64)`.
                let content;
                syn::parenthesized!(content in m.input);
                let mut radius: Option<f32> = None;
                let mut dim = 64u32;
                let mut plane = String::from("Volume");
                while !content.is_empty() {
                    let k: Ident = content.parse()?;
                    content.parse::<syn::Token![=]>()?;
                    if k == "radius" {
                        let f: syn::Lit = content.parse()?;
                        radius = Some(match &f {
                            syn::Lit::Float(f) => f.base10_parse()?,
                            syn::Lit::Int(i) => i.base10_parse::<f32>()?,
                            _ => {
                                return Err(syn::Error::new(
                                    f.span(),
                                    "ParticleModule: `neighbors(radius = ..)` takes a number of meters",
                                ));
                            }
                        });
                    } else if k == "dim" {
                        let n: LitInt = content.parse()?;
                        dim = n.base10_parse()?;
                        if ![16u32, 32, 64, 128].contains(&dim) {
                            return Err(syn::Error::new(
                                n.span(),
                                "ParticleModule: `neighbors(dim = ..)` is 16, 32, 64 or 128 cells per axis",
                            ));
                        }
                    } else if k == "plane" {
                        // A 2D grid: the third axis does not select cells (`xy`, `xz` or `yz`).
                        let v: Ident = content.parse()?;
                        plane = match v.to_string().as_str() {
                            "xy" => "XY".to_string(),
                            "xz" => "XZ".to_string(),
                            "yz" => "YZ".to_string(),
                            _ => {
                                return Err(syn::Error::new(
                                    v.span(),
                                    "ParticleModule: `neighbors(plane = ..)` is `xy`, `xz` or `yz` \
                                     (leave it out for a 3D grid)",
                                ));
                            }
                        };
                    } else {
                        return Err(syn::Error::new(
                            k.span(),
                            "ParticleModule: `neighbors(..)` takes `radius = m`, `dim = N` and \
                             `plane = xy | xz | yz`",
                        ));
                    }
                    if content.parse::<syn::Token![,]>().is_err() {
                        break;
                    }
                }
                let Some(radius) = radius else {
                    return Err(m.error("ParticleModule: `neighbors(..)` needs `radius = meters`"));
                };
                if radius.is_nan() || radius <= 0.0 {
                    return Err(m.error("ParticleModule: the neighbours radius must be positive"));
                }
                neighbors = Some((radius, dim, plane));
            } else {
                return Err(m.error(
                    "ParticleModule: unknown argument (expected: layout, shader, name, capacity, \
                     collide, integrate, fields, on_collide, on_death, immortal, events(..), \
                     neighbors(..))",
                ));
            }
            Ok(())
        })?;
    }
    let shader = shader.ok_or_else(|| {
        syn::Error::new(
            ident.span(),
            "ParticleModule: missing #[particles(shader = \"vfx/<module>.wesl\")]",
        )
    })?;
    let capacity = capacity.ok_or_else(|| {
        syn::Error::new(
            ident.span(),
            "ParticleModule: missing #[particles(capacity = N)]",
        )
    })?;
    let capacity_value: u64 = capacity.base10_parse()?;
    if capacity_value == 0 || capacity_value > u64::from(u32::MAX) {
        return Err(syn::Error::new(
            capacity.span(),
            "ParticleModule: `capacity` must be between 1 and u32::MAX",
        ));
    }
    let _ = collide_set;
    if on_collide && !(collide_colliders || collide_depth) {
        return Err(syn::Error::new(
            ident.span(),
            "ParticleModule: `on_collide` needs `collide = Colliders` or `collide = Depth` (or a \
             list of them): the hook runs for the collisions of those sources",
        ));
    }
    if event.is_some() && !(on_collide || on_death) {
        return Err(syn::Error::new(
            ident.span(),
            "ParticleModule: `events(..)` needs an `on_collide` or `on_death` hook to emit them from",
        ));
    }
    let name = name
        .map(|l| l.value())
        .unwrap_or_else(|| snake_case(&ident.to_string()));
    crate::wgsl_names::check_wgsl_name(&name, ident.span(), "the module name")?;
    let module = format!("prism_generated::{name}");

    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            ident.span(),
            "ParticleModule: only structs are supported",
        ));
    };
    let p = particles_path();
    let g = quote!(#p::__private::gpu);
    // The uniform's fields: `#[param]` values as they are, `#[curve]`/`#[gradient]` as their baked
    // tables; `init` is how `params()` fills each one.
    let mut fdecl = Vec::new();
    let mut finit = Vec::new();
    let mut luts = Vec::new();
    let mut specs = Vec::new();
    // The `#[mesh_sampler]` field (at most one: the simulation kernel's eighth storage buffer).
    let mut sampler: Option<(Ident, syn::Type)> = None;
    if let Fields::Named(named) = &data.fields {
        for f in &named.named {
            let Some(kind) = parse_field(Contract::ParticleModule, f)? else {
                continue;
            };
            let fname = f.ident.clone().expect("named fields");
            let fty = &f.ty;
            crate::wgsl_names::check_wgsl_name(&fname.to_string(), fname.span(), "the field")?;
            match kind {
                FieldKind::Param => {
                    specs.push(FieldSpec::Param(f));
                    fdecl.push(quote!(pub #fname: #fty));
                    finit.push(quote!(__p.#fname = ::core::clone::Clone::clone(&self.#fname);));
                }
                FieldKind::Curve | FieldKind::Gradient => {
                    check_lut_name(&fname)?;
                    specs.push(if matches!(kind, FieldKind::Curve) {
                        FieldSpec::Curve(f)
                    } else {
                        FieldSpec::Gradient(f)
                    });
                    let (lut, table, kind_ident) = if matches!(kind, FieldKind::Curve) {
                        (
                            quote!(#p::curve::CurveLut),
                            quote!(ParticleCurve::<f32>),
                            "Curve",
                        )
                    } else {
                        (
                            quote!(#p::curve::GradientLut),
                            quote!(ParticleGradient),
                            "Gradient",
                        )
                    };
                    let table = quote_spanned!(fty.span()=> #p::curve::#table);
                    fdecl.push(quote!(pub #fname: #lut));
                    finit.push(quote!(__p.#fname = #table::bake(&self.#fname);));
                    let kind_ident = Ident::new(kind_ident, Span::call_site());
                    let name_lit = fname.to_string();
                    luts.push(quote!((#name_lit, #p::LutKind::#kind_ident)));
                }
                FieldKind::MeshSampler => {
                    check_lut_name(&fname)?;
                    if sampler.is_some() {
                        return Err(syn::Error::new(
                            fname.span(),
                            "ParticleModule: one `#[mesh_sampler]` per module (the simulation \
                             kernel binds a single triangle table); sample a second mesh with a \
                             second module",
                        ));
                    }
                    sampler = Some((fname.clone(), fty.clone()));
                }
                _ => {
                    unreachable!("the allow-list only has param, curve, gradient and mesh_sampler")
                }
            }
        }
    } else if !matches!(data.fields, Fields::Unit) {
        return Err(syn::Error::new(
            data.fields.span(),
            "ParticleModule: only structs with named fields are supported",
        ));
    }
    let params = format_ident!("{}ParticleParams", ident);
    let fields_decl = if fdecl.is_empty() {
        quote!(pub _prism_unused: u32,)
    } else {
        quote!(#(#fdecl,)*)
    };
    let layout_ty = match &layout {
        Some(path) => quote!(#path),
        None => quote!(#p::StdParticle),
    };
    let integrate = integrate.is_none_or(|b| b.value);
    let collide = Ident::new(
        if collide_depth { "Depth" } else { "None" },
        Span::call_site(),
    );
    let doc = format!(
        "`#[param]` parameters (and baked `#[curve]`/`#[gradient]` tables) of the `{ident}` module \
         (`{module}::params`)."
    );
    let field_methods = field_methods(&specs, &p);
    let sampler_methods = match &sampler {
        Some((n, ty)) => {
            let name_lit = n.to_string();
            let check = quote_spanned!(ty.span()=> {
                let _: fn(#ty) -> #p::__private::Handle<#p::__private::Mesh> = |x| x;
            });
            quote! {
                fn mesh_sampler(&self) -> ::core::option::Option<#p::__private::Handle<#p::__private::Mesh>> {
                    #check
                    ::core::option::Option::Some(::core::clone::Clone::clone(&self.#n))
                }

                fn mesh_samplers() -> ::std::vec::Vec<&'static str> {
                    ::std::vec![#name_lit]
                }
            }
        }
        None => quote!(),
    };
    let world_name = format!("{name}_world");
    let world_module = format!("prism_generated::{world_name}");
    let has_event = event.is_some();
    let event_capacity = event.as_ref().map_or(0u32, |e| e.1);
    let (event_ty, event_name) = match &event {
        Some((ty, _)) => (quote!(#ty), quote!(::core::stringify!(#ty))),
        None => (quote!(#p::module::NoEvent), quote!("")),
    };
    let neighbors_expr = match neighbors {
        Some((r, d, plane)) => {
            let plane = Ident::new(&plane, proc_macro2::Span::call_site());
            quote!(::core::option::Option::Some(#p::module::NeighborsInfo {
                radius: #r,
                dim: #d,
                plane: #p::module::NeighborPlane::#plane,
            }))
        }
        None => quote!(::core::option::Option::None),
    };
    let velocity_check = (collide_depth || collide_colliders).then(|| {
        let msg = format!("{ident}: `collide` needs a layout with a #[particle(velocity)] field");
        quote! {
            const _: () = ::core::assert!(
                <#layout_ty as #p::ParticleLayout>::HAS_VELOCITY,
                #msg
            );
        }
    });
    Ok(quote! {
        #[doc = #doc]
        #[#g::gpu_type(auto_pad, uniform)]
        #[derive(::core::clone::Clone, ::core::marker::Copy, ::core::fmt::Debug)]
        #vis struct #params {
            #fields_decl
        }

        #velocity_check

        impl #p::ParticleModule for #ident {
            type Layout = #layout_ty;
            type Params = #params;
            type Event = #event_ty;
            const NAME: &'static str = #name;
            const MODULE: &'static str = #module;
            const WORLD_NAME: &'static str = #world_name;
            const WORLD_MODULE: &'static str = #world_module;
            const EVENT_NAME: &'static str = #event_name;

            fn info() -> #p::ParticleInfo {
                #p::ParticleInfo {
                    shader: #shader,
                    capacity: #capacity,
                    collide: #p::ParticleCollide::#collide,
                    integrate: #integrate,
                    colliders: #collide_colliders,
                    fields: #fields_flag,
                    on_collide: #on_collide,
                    on_death: #on_death,
                    immortal: #immortal,
                    has_event: #has_event,
                    event_capacity: #event_capacity,
                    neighbors: #neighbors_expr,
                }
            }

            fn params(&self) -> Self::Params {
                let mut __p: #params = #g::__private::bytemuck::Zeroable::zeroed();
                #(#finit)*
                __p
            }

            fn luts() -> ::std::vec::Vec<(&'static str, #p::LutKind)> {
                ::std::vec![#(#luts),*]
            }

            #sampler_methods

            #field_methods
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: TokenStream) -> String {
        t.to_string()
    }

    #[test]
    fn expands_params_curves_and_gradients() {
        let out = text(derive(quote! {
            #[particles(layout = Ember, shader = "vfx/embers.wesl", capacity = 64, collide = Depth, integrate = false)]
            struct Embers {
                #[param] lift: f32,
                #[curve] size_over_life: ParticleCurve<f32>,
                #[gradient] color_over_life: ParticleGradient,
                cpu_only: u32,
            }
        }));
        assert!(!out.contains("compile_error"), "{out}");
        for needle in [
            "struct EmbersParticleParams",
            "pub lift : f32",
            "pub size_over_life : :: prism_particles :: curve :: CurveLut",
            "pub color_over_life : :: prism_particles :: curve :: GradientLut",
            ":: prism_particles :: curve :: ParticleCurve :: < f32 > :: bake (& self . size_over_life)",
            ":: prism_particles :: curve :: ParticleGradient :: bake (& self . color_over_life)",
            "type Layout = Ember",
            "integrate : false",
            "LutKind :: Curve",
            "LutKind :: Gradient",
            "HAS_VELOCITY",
        ] {
            assert!(out.contains(needle), "missing `{needle}` in {out}");
        }
        // The CPU-only field is not in the uniform.
        assert!(!out.contains("cpu_only"), "{out}");
    }

    #[test]
    fn the_old_spelling_and_the_default_layout() {
        let out = text(derive(quote! {
            #[vfx(shader = "vfx/sparks.wesl", capacity = 8)]
            struct Sparks { #[param] gravity: f32 }
        }));
        assert!(!out.contains("compile_error"), "{out}");
        assert!(
            out.contains("type Layout = :: prism_particles :: StdParticle"),
            "{out}"
        );
        assert!(out.contains("integrate : true"), "{out}");
        // No `collide`: no velocity assertion.
        assert!(!out.contains("HAS_VELOCITY"), "{out}");
    }

    #[test]
    fn errors_name_particle_module() {
        let e = text(derive(quote! {
            #[particles(capacity = 8)]
            struct E { #[param] x: f32 }
        }));
        assert!(
            e.contains("ParticleModule: missing #[particles(shader"),
            "{e}"
        );
        let e = text(derive(quote! {
            #[particles(shader = "x.wesl", capacity = 8, speed = 3)]
            struct E { #[param] x: f32 }
        }));
        assert!(e.contains("ParticleModule: unknown argument"), "{e}");
        let e = text(derive(quote! {
            #[particles(shader = "x.wesl", capacity = 8)]
            struct E { #[curve(samples = 256)] c: ParticleCurve<f32> }
        }));
        assert!(
            e.contains("takes no arguments") && e.contains("64-sample"),
            "{e}"
        );
        let e = text(derive(quote! {
            #[particles(shader = "x.wesl", capacity = 8)]
            struct E { #[curve] params: ParticleCurve<f32> }
        }));
        assert!(
            e.contains("already a name in the module's generated WESL"),
            "{e}"
        );
    }

    #[test]
    fn a_mesh_sampler_becomes_a_method_and_a_generated_function_name() {
        let out = text(derive(quote! {
            #[particles(shader = "vfx/shards.wesl", capacity = 64)]
            struct Shards {
                #[param] speed: f32,
                #[mesh_sampler] surface: Handle<Mesh>,
            }
        }));
        assert!(!out.contains("compile_error"), "{out}");
        for needle in [
            "fn mesh_sampler (& self)",
            "fn mesh_samplers () -> :: std :: vec :: Vec < & 'static str >",
            "vec ! [\"surface\"]",
            "Clone :: clone (& self . surface)",
        ] {
            assert!(out.contains(needle), "missing `{needle}` in {out}");
        }
        // The handle is not a uniform field.
        assert!(!out.contains("pub surface"), "{out}");
        // The simulation kernel binds one triangle table.
        let out = text(derive(quote! {
            #[particles(shader = "vfx/shards.wesl", capacity = 64)]
            struct Two {
                #[mesh_sampler] a: Handle<Mesh>,
                #[mesh_sampler] b: Handle<Mesh>,
            }
        }));
        assert!(out.contains("one `#[mesh_sampler]` per module"), "{out}");
        // A name the module's generated WESL already uses.
        let out = text(derive(quote! {
            #[particles(shader = "vfx/shards.wesl", capacity = 64)]
            struct Clash { #[mesh_sampler] surface_tris: Handle<Mesh> }
        }));
        assert!(out.contains("is already a name"), "{out}");
    }
}
