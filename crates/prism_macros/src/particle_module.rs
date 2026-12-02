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
use crate::mat_fields::last_ident;
use crate::particle_fields::{CurveElem, FieldSpec, field_methods};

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

/// Most `#[texture]` fields a module can have.
const MAX_TEXTURES: usize = 4;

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
    "lut_coord_n",
    "wind",
    "neighbors",
    "next_neighbor",
    "emit_event",
    "instance_param",
];

/// The value a `#[curve]` field interpolates: `ParticleCurve<f32>` (also `ParticleCurve` alone),
/// `ParticleCurve<Vec2>` or `ParticleCurve<Vec3>`.
fn curve_elem(ty: &syn::Type) -> syn::Result<CurveElem> {
    let err = || {
        syn::Error::new(
            ty.span(),
            "ParticleModule: a `#[curve]` field is a `ParticleCurve<f32>`, `ParticleCurve<Vec2>` or \
             `ParticleCurve<Vec3>`",
        )
    };
    let syn::Type::Path(p) = ty else {
        return Err(err());
    };
    let seg = p.path.segments.last().ok_or_else(err)?;
    match &seg.arguments {
        syn::PathArguments::None => Ok(CurveElem::F32),
        syn::PathArguments::AngleBracketed(a) if a.args.len() == 1 => {
            match last_ident_of_arg(&a.args[0]).as_deref() {
                Some("f32") => Ok(CurveElem::F32),
                Some("Vec2") => Ok(CurveElem::Vec2),
                Some("Vec3") => Ok(CurveElem::Vec3),
                _ => Err(err()),
            }
        }
        _ => Err(err()),
    }
}

fn last_ident_of_arg(arg: &syn::GenericArgument) -> Option<String> {
    let syn::GenericArgument::Type(syn::Type::Path(p)) = arg else {
        return None;
    };
    p.path.segments.last().map(|s| s.ident.to_string())
}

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
    // The `#[mesh_sampler]` fields: their triangle tables share the simulation kernel's eighth
    // storage buffer (a header says where each one starts).
    let mut samplers: Vec<(Ident, syn::Type)> = Vec::new();
    // The `#[param]`s a Vfx can bind per instance: `(name, components)`.
    let mut bindable: Vec<(String, u32)> = Vec::new();
    // The `#[texture]` fields: `(field, type, 3d, sampler)`.
    let mut textures: Vec<(Ident, syn::Type, bool, bool)> = Vec::new();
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
                    let comps = match last_ident(fty).map(|(n, _)| n) {
                        Some(n) if n == "f32" => Some(1u32),
                        Some(n) if n == "Vec2" => Some(2),
                        Some(n) if n == "Vec3" => Some(3),
                        Some(n) if n == "Vec4" || n == "LinearRgba" => Some(4),
                        _ => None,
                    };
                    if let Some(c) = comps
                        && bindable.len() < 8
                    {
                        bindable.push((fname.to_string(), c));
                    }
                    if matches!(last_ident(fty), Some((n, _)) if n == "bool") {
                        // A `bool` is not a GPU type: the uniform holds it as a `u32` (0 or 1).
                        fdecl.push(quote!(pub #fname: u32));
                        finit.push(quote!(__p.#fname = ::core::primitive::u32::from(self.#fname);));
                    } else {
                        fdecl.push(quote!(pub #fname: #fty));
                        finit.push(quote!(__p.#fname = ::core::clone::Clone::clone(&self.#fname);));
                    }
                }
                FieldKind::Curve { samples } => {
                    check_lut_name(&fname)?;
                    let elem = curve_elem(fty)?;
                    specs.push(FieldSpec::Curve(f, samples, elem));
                    let count = samples.div_ceil(elem.per_vec4()) as usize;
                    let vec4 = quote!(#p::__private::Vec4);
                    let elem_ty = match elem {
                        CurveElem::F32 => quote!(f32),
                        CurveElem::Vec2 => quote!(#p::__private::Vec2),
                        CurveElem::Vec3 => quote!(#p::__private::Vec3),
                    };
                    let table = quote_spanned!(fty.span()=> #p::curve::ParticleCurve::<#elem_ty>);
                    fdecl.push(quote!(pub #fname: [#vec4; #count]));
                    finit.push(quote!(#table::bake_into(&self.#fname, &mut __p.#fname);));
                    let name_lit = fname.to_string();
                    let value = Ident::new(
                        match elem {
                            CurveElem::F32 => "F32",
                            CurveElem::Vec2 => "Vec2",
                            CurveElem::Vec3 => "Vec3",
                        },
                        Span::call_site(),
                    );
                    luts.push(quote!((
                        #name_lit,
                        #p::LutKind::Curve { samples: #samples, value: #p::LutValue::#value }
                    )));
                }
                FieldKind::Gradient { samples } => {
                    check_lut_name(&fname)?;
                    specs.push(FieldSpec::Gradient(f, samples));
                    let count = samples as usize;
                    let vec4 = quote!(#p::__private::Vec4);
                    let table = quote_spanned!(fty.span()=> #p::curve::ParticleGradient);
                    fdecl.push(quote!(pub #fname: [#vec4; #count]));
                    finit.push(quote!(#table::bake_into(&self.#fname, &mut __p.#fname);));
                    let name_lit = fname.to_string();
                    luts.push(quote!((#name_lit, #p::LutKind::Gradient { samples: #samples })));
                }
                FieldKind::MeshSampler => {
                    check_lut_name(&fname)?;
                    samplers.push((fname.clone(), fty.clone()));
                }
                FieldKind::Texture { dim, sampler } => {
                    check_lut_name(&fname)?;
                    check_lut_name(&format_ident!("{}_sampler", fname))?;
                    if textures.len() == MAX_TEXTURES {
                        return Err(syn::Error::new(
                            fname.span(),
                            format!(
                                "ParticleModule: at most {MAX_TEXTURES} `#[texture]` fields per \
                                 module (the simulation kernel's bind group shares WebGPU's \
                                 per-stage limit of 16 sampled textures and 16 samplers with the \
                                 world pass)"
                            ),
                        ));
                    }
                    specs.push(FieldSpec::Texture(f));
                    textures.push((fname.clone(), fty.clone(), dim == "3d", sampler));
                }
                _ => {
                    unreachable!(
                        "the allow-list only has param, texture, curve, gradient and mesh_sampler"
                    )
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
    let sampler_methods = if samplers.is_empty() {
        quote!()
    } else {
        let names: Vec<String> = samplers.iter().map(|(n, _)| n.to_string()).collect();
        let handles = samplers.iter().map(|(n, ty)| {
            let check = quote_spanned!(ty.span()=> {
                let _: fn(#ty) -> #p::__private::Handle<#p::__private::Mesh> = |x| x;
            });
            quote!({
                #check
                ::core::clone::Clone::clone(&self.#n)
            })
        });
        quote! {
            fn mesh_sampler_handles(&self) -> ::std::vec::Vec<#p::__private::Handle<#p::__private::Mesh>> {
                ::std::vec![#(#handles),*]
            }

            fn mesh_samplers() -> ::std::vec::Vec<&'static str> {
                ::std::vec![#(#names),*]
            }
        }
    };
    let texture_methods = if textures.is_empty() {
        quote!()
    } else {
        let specs = textures.iter().map(|(n, _, d3, sampler)| {
            let name_lit = n.to_string();
            let sampler_lit = format!("{n}_sampler");
            quote!(#p::TextureBinding {
                name: #name_lit,
                sampler_name: #sampler_lit,
                d3: #d3,
                sampler: #sampler,
            })
        });
        let handles = textures.iter().map(|(n, ty, _, _)| {
            let check = quote_spanned!(ty.span()=> {
                let _: fn(#ty) -> #p::__private::Handle<#p::__private::Image> = |x| x;
            });
            quote!({
                #check
                ::core::clone::Clone::clone(&self.#n)
            })
        });
        quote! {
            fn textures() -> ::std::vec::Vec<#p::TextureBinding> {
                ::std::vec![#(#specs),*]
            }

            fn texture_handles(&self) -> ::std::vec::Vec<#p::__private::Handle<#p::__private::Image>> {
                ::std::vec![#(#handles),*]
            }
        }
    };
    let bindable_method = if bindable.is_empty() {
        quote!()
    } else {
        let items = bindable.iter().map(|(n, c)| quote!((#n, #c)));
        quote! {
            fn bindable_params() -> ::std::vec::Vec<(&'static str, u32)> {
                ::std::vec![#(#items),*]
            }
        }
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

            #texture_methods

            #bindable_method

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
            "pub size_over_life : [:: prism_particles :: __private :: Vec4 ; 16usize]",
            "pub color_over_life : [:: prism_particles :: __private :: Vec4 ; 64usize]",
            "bake_into (& self . size_over_life , & mut __p . size_over_life)",
            "bake_into (& self . color_over_life , & mut __p . color_over_life)",
            "type Layout = Ember",
            "integrate : false",
            "LutKind :: Curve { samples : 64u32",
            "LutKind :: Gradient { samples : 64u32 }",
            "HAS_VELOCITY",
        ] {
            assert!(out.contains(needle), "missing `{needle}` in {out}");
        }
        // The CPU-only field is not in the uniform.
        assert!(!out.contains("cpu_only"), "{out}");
    }

    #[test]
    fn tables_follow_the_sample_count_and_the_value_type() {
        let out = text(derive(quote! {
            #[particles(shader = "x.wesl", capacity = 8)]
            struct E {
                #[curve(samples = 256)] a: ParticleCurve<f32>,
                #[curve] b: ParticleCurve<Vec2>,
                #[curve(samples = 8)] c: ParticleCurve<Vec3>,
                #[gradient(samples = 16)] g: ParticleGradient,
                #[param] flag: bool,
            }
        }));
        assert!(!out.contains("compile_error"), "{out}");
        for needle in [
            "pub a : [:: prism_particles :: __private :: Vec4 ; 64usize]",
            "pub b : [:: prism_particles :: __private :: Vec4 ; 32usize]",
            "pub c : [:: prism_particles :: __private :: Vec4 ; 8usize]",
            "pub g : [:: prism_particles :: __private :: Vec4 ; 16usize]",
            "pub flag : u32",
            "u32 :: from (self . flag)",
            "LutKind :: Curve { samples : 256u32 , value : :: prism_particles :: LutValue :: F32 }",
            "LutKind :: Gradient { samples : 16u32 }",
        ] {
            assert!(out.contains(needle), "missing `{needle}` in {out}");
        }
    }

    #[test]
    fn plain_params_are_bindable_per_instance() {
        let out = text(derive(quote! {
            #[particles(shader = "x.wesl", capacity = 8)]
            struct B { #[param] a: f32, #[param] n: u32, #[param] c: LinearRgba, #[param] v: Vec3 }
        }));
        assert!(!out.contains("compile_error"), "{out}");
        assert!(
            out.contains("vec ! [(\"a\" , 1u32) , (\"c\" , 4u32) , (\"v\" , 3u32)]"),
            "{out}"
        );
    }

    #[test]
    fn textures_become_bindings_and_handles() {
        let out = text(derive(quote! {
            #[particles(shader = "vfx/n.wesl", capacity = 8)]
            struct N {
                #[param] speed: f32,
                #[texture(sampler)] noise: Handle<Image>,
                #[texture(dim = "3d")] volume: Handle<Image>,
            }
        }));
        assert!(!out.contains("compile_error"), "{out}");
        for needle in [
            "fn textures () -> :: std :: vec :: Vec < :: prism_particles :: TextureBinding >",
            "name : \"noise\"",
            "sampler_name : \"noise_sampler\"",
            "d3 : false , sampler : true",
            "d3 : true , sampler : false",
            "fn texture_handles (& self)",
            "Clone :: clone (& self . noise)",
        ] {
            assert!(out.contains(needle), "missing `{needle}` in {out}");
        }
        // Handles are not uniform fields.
        assert!(!out.contains("pub noise"), "{out}");
        // Not more than four, and a name the generated WESL already uses.
        let e = text(derive(quote! {
            #[particles(shader = "x.wesl", capacity = 8)]
            struct E {
                #[texture] a: Handle<Image>, #[texture] b: Handle<Image>, #[texture] c: Handle<Image>,
                #[texture] d: Handle<Image>, #[texture] e: Handle<Image>,
            }
        }));
        assert!(e.contains("at most 4 `#[texture]`"), "{e}");
        let e = text(derive(quote! {
            #[particles(shader = "x.wesl", capacity = 8)]
            struct E { #[texture] params: Handle<Image> }
        }));
        assert!(e.contains("already a name"), "{e}");
        let e = text(derive(quote! {
            #[particles(shader = "x.wesl", capacity = 8)]
            struct E { #[texture(dim = "cube")] t: Handle<Image> }
        }));
        assert!(e.contains("`dim` must be one of"), "{e}");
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
            struct E { #[curve(samples = 7)] c: ParticleCurve<f32> }
        }));
        assert!(e.contains("takes a multiple of 4"), "{e}");
        let e = text(derive(quote! {
            #[particles(shader = "x.wesl", capacity = 8)]
            struct E { #[curve] c: ParticleCurve<Vec4> }
        }));
        assert!(e.contains("`ParticleCurve<Vec3>`"), "{e}");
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
            "fn mesh_sampler_handles (& self)",
            "fn mesh_samplers () -> :: std :: vec :: Vec < & 'static str >",
            "vec ! [\"surface\"]",
            "Clone :: clone (& self . surface)",
        ] {
            assert!(out.contains(needle), "missing `{needle}` in {out}");
        }
        // The handle is not a uniform field.
        assert!(!out.contains("pub surface"), "{out}");
        // Several samplers share the table: every name is listed, every handle returned.
        let out = text(derive(quote! {
            #[particles(shader = "vfx/shards.wesl", capacity = 64)]
            struct Two {
                #[mesh_sampler] a: Handle<Mesh>,
                #[mesh_sampler] b: Handle<Mesh>,
            }
        }));
        assert!(!out.contains("compile_error"), "{out}");
        assert!(out.contains("vec ! [\"a\" , \"b\"]"), "{out}");
        assert!(
            out.contains("self . a") && out.contains("self . b"),
            "{out}"
        );
        // A name the module's generated WESL already uses.
        let out = text(derive(quote! {
            #[particles(shader = "vfx/shards.wesl", capacity = 64)]
            struct Clash { #[mesh_sampler] surface_tris: Handle<Mesh> }
        }));
        assert!(out.contains("is already a name"), "{out}");
    }
}
