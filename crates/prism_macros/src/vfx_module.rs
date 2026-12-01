//! `#[derive(VfxModule)]` (`docs/phase-5-design.md` §5.2, prism-0cz.10).
//!
//! For `Sparks` (name `sparks`), generates `SparksVfxParams` (`#[gpu_type(auto_pad, uniform)]` with
//! the `#[param]` fields, the `prism_generated::sparks::params` uniform) and the `impl VfxModule`.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Fields, Ident, LitInt, LitStr, spanned::Spanned};

use crate::fields::{Contract, parse_field};
use crate::kernel::snake_case;

fn vfx_path() -> TokenStream {
    use proc_macro_crate::{FoundCrate, crate_name};
    if let Ok(found) = crate_name("bevy_prism") {
        return match found {
            FoundCrate::Itself => quote!(::bevy_prism::__private::vfx),
            FoundCrate::Name(n) => {
                let n = Ident::new(&n, Span::call_site());
                quote!(::#n::__private::vfx)
            }
        };
    }
    let name = match crate_name("prism_vfx") {
        Ok(FoundCrate::Itself) | Err(_) => "prism_vfx".to_string(),
        Ok(FoundCrate::Name(n)) => n,
    };
    let name = Ident::new(&name, Span::call_site());
    quote!(::#name)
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
    let mut collide: Option<Ident> = None;
    for attr in input.attrs.iter().filter(|a| a.path().is_ident("vfx")) {
        attr.parse_nested_meta(|m| {
            if m.path.is_ident("shader") {
                shader = Some(m.value()?.parse()?);
            } else if m.path.is_ident("name") {
                name = Some(m.value()?.parse()?);
            } else if m.path.is_ident("capacity") {
                capacity = Some(m.value()?.parse()?);
            } else if m.path.is_ident("collide") {
                let id: Ident = m.value()?.parse()?;
                if id != "Depth" && id != "None" {
                    return Err(syn::Error::new(
                        id.span(),
                        "VfxModule: `collide` accepts `None` or `Depth`",
                    ));
                }
                collide = Some(id);
            } else {
                return Err(m.error(
                    "VfxModule: unknown argument (expected: shader, name, capacity, collide)",
                ));
            }
            Ok(())
        })?;
    }
    let shader = shader.ok_or_else(|| {
        syn::Error::new(
            ident.span(),
            "VfxModule: missing #[vfx(shader = \"vfx/<effect>.wesl\")]",
        )
    })?;
    let capacity = capacity
        .ok_or_else(|| syn::Error::new(ident.span(), "VfxModule: missing #[vfx(capacity = N)]"))?;
    let capacity_value: u64 = capacity.base10_parse()?;
    if capacity_value == 0 || capacity_value > u64::from(u32::MAX) {
        return Err(syn::Error::new(
            capacity.span(),
            "VfxModule: `capacity` must be between 1 and u32::MAX",
        ));
    }
    let collide = collide.unwrap_or_else(|| Ident::new("None", Span::call_site()));
    let name = name
        .map(|l| l.value())
        .unwrap_or_else(|| snake_case(&ident.to_string()));
    crate::wgsl_names::check_wgsl_name(&name, ident.span(), "the effect name")?;
    let module = format!("prism_generated::{name}");

    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            ident.span(),
            "VfxModule: only structs are supported",
        ));
    };
    let mut fnames = Vec::new();
    let mut ftys = Vec::new();
    if let Fields::Named(named) = &data.fields {
        for f in &named.named {
            if parse_field(Contract::VfxModule, f)?.is_some() {
                let fname = f.ident.clone().expect("named fields");
                crate::wgsl_names::check_wgsl_name(&fname.to_string(), fname.span(), "the field")?;
                fnames.push(fname);
                ftys.push(f.ty.clone());
            }
        }
    } else if !matches!(data.fields, Fields::Unit) {
        return Err(syn::Error::new(
            data.fields.span(),
            "VfxModule: only structs with named fields are supported",
        ));
    }
    let params = format_ident!("{}VfxParams", ident);
    let v = vfx_path();
    let g = quote!(#v::__private::gpu);
    let (fields_decl, fields_init) = if fnames.is_empty() {
        (quote!(pub _prism_unused: u32,), quote!(_prism_unused: 0,))
    } else {
        (
            quote!(#(pub #fnames: #ftys,)*),
            quote!(#(#fnames: ::core::clone::Clone::clone(&self.#fnames),)*),
        )
    };
    let doc = format!("`#[param]` parameters of the `{ident}` effect (`{module}::params`).");
    Ok(quote! {
        #[doc = #doc]
        #[#g::gpu_type(auto_pad, uniform)]
        #[derive(::core::clone::Clone, ::core::marker::Copy, ::core::default::Default, ::core::fmt::Debug)]
        #vis struct #params {
            #fields_decl
        }

        impl #v::VfxModule for #ident {
            type Params = #params;
            const NAME: &'static str = #name;
            const MODULE: &'static str = #module;

            fn info() -> #v::VfxInfo {
                #v::VfxInfo {
                    shader: #shader,
                    capacity: #capacity,
                    collide: #v::VfxCollide::#collide,
                }
            }

            #[allow(clippy::needless_update)]
            fn params(&self) -> Self::Params {
                #params {
                    #fields_init
                    ..::core::default::Default::default()
                }
            }
        }
    })
}
