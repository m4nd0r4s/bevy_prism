//! Resolução dos caminhos das crates do Prism no código gerado (`proc-macro-crate`).
//!
//! Se a crate do usuário depende de `bevy_prism`, o código gerado usa
//! `::bevy_prism::__private::<sub>`; senão usa a sub-crate direta (`::prism_gpu`, ...).

use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::Ident;

/// Caminho da crate `prism_gpu` (ou do reexport em `bevy_prism`).
pub fn gpu() -> TokenStream {
    resolve("prism_gpu", "gpu")
}

/// Caminho da crate `prism_compute` (ou do reexport em `bevy_prism`).
pub fn compute() -> TokenStream {
    resolve("prism_compute", "compute")
}

/// Caminho da crate `prism_material` (ou do reexport em `bevy_prism`).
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
        // Dentro da própria crate (testes, exemplos, doctests) usamos o nome absoluto; a crate
        // declara `extern crate self as <nome>;`.
        Ok(FoundCrate::Itself) | Err(_) => direct.to_string(),
        Ok(FoundCrate::Name(n)) => n,
    };
    let name = Ident::new(&name, Span::call_site());
    quote!(::#name)
}
