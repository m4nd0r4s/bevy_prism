//! Resolves the paths of the Prism crates in generated code (`proc-macro-crate`).
//!
//! If the user's crate depends on `bevy_prism`, the generated code uses
//! `::bevy_prism::__private::<sub>`; otherwise it uses the sub-crate directly (`::prism_gpu`, ...).

use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::Ident;

/// Path of the `prism_gpu` crate (or of its reexport in `bevy_prism`).
pub fn gpu() -> TokenStream {
    resolve("prism_gpu", "gpu")
}

/// Path of the `prism_compute` crate (or of its reexport in `bevy_prism`).
pub fn compute() -> TokenStream {
    resolve("prism_compute", "compute")
}

/// Path of the `prism_material` crate (or of its reexport in `bevy_prism`).
pub fn material() -> TokenStream {
    resolve("prism_material", "material")
}

fn resolve(direct: &str, umbrella_mod: &str) -> TokenStream {
    let sub = Ident::new(umbrella_mod, Span::call_site());
    if let Ok(found) = crate_name("bevy_prism") {
        return match found {
            FoundCrate::Itself => quote!(::bevy_prism::__private::#sub),
            FoundCrate::Name(n) => {
                let n = Ident::new(&n, Span::call_site());
                quote!(::#n::__private::#sub)
            }
        };
    }
    let name = match crate_name(direct) {
        // Inside the crate itself (tests, examples, doctests) we use the absolute name; the
        // crate declares `extern crate self as <name>;`.
        Ok(FoundCrate::Itself) | Err(_) => direct.to_string(),
        Ok(FoundCrate::Name(n)) => n,
    };
    let name = Ident::new(&name, Span::call_site());
    quote!(::#name)
}
