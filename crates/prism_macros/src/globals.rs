//! `#[derive(MaterialGlobals)]` (`docs/phase-3-design.md` §5.1).
//!
//! Gera, num módulo oculto, um struct com o **mesmo nome** do tipo do usuário e
//! `#[gpu_type(auto_pad)]` (o nome WGSL do struct é o nome Rust), e o `impl MaterialGlobals`
//! com `to_gpu`. A lógica (módulo WESL, buffer, upload) fica em `prism_gpu::globals`.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Fields, LitStr, spanned::Spanned};

use crate::kernel::snake_case;
use crate::paths;

pub fn derive(input: TokenStream) -> TokenStream {
    let input = match syn::parse2::<DeriveInput>(input) {
        Ok(i) => i,
        Err(e) => return e.to_compile_error(),
    };
    derive_impl(input).unwrap_or_else(|e| e.to_compile_error())
}

fn derive_impl(input: DeriveInput) -> syn::Result<TokenStream> {
    let ident = &input.ident;
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new(
            input.generics.span(),
            "MaterialGlobals: structs genéricos não são suportados",
        ));
    }
    let mut name: Option<String> = None;
    let mut immutable = false;
    for a in input.attrs.iter().filter(|a| a.path().is_ident("globals")) {
        a.parse_nested_meta(|m| {
            if m.path.is_ident("name") {
                let lit: LitStr = m.value()?.parse()?;
                let v = lit.value();
                if v.is_empty()
                    || !v
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                {
                    return Err(syn::Error::new(
                        lit.span(),
                        "MaterialGlobals: `name` deve ser snake_case (vira módulo WESL e variável)",
                    ));
                }
                name = Some(v);
            } else if m.path.is_ident("immutable") {
                immutable = match m.value() {
                    Ok(v) => v.parse::<syn::LitBool>()?.value,
                    Err(_) => true,
                };
            } else {
                return Err(m.error(
                    "MaterialGlobals: argumento desconhecido (esperado: name = \"..\", immutable)",
                ));
            }
            Ok(())
        })?;
    }
    let name = name.unwrap_or_else(|| snake_case(&ident.to_string()));
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            ident.span(),
            "MaterialGlobals: só structs são suportados",
        ));
    };
    let Fields::Named(named) = &data.fields else {
        return Err(syn::Error::new(
            ident.span(),
            "MaterialGlobals: só structs com campos nomeados são suportados",
        ));
    };
    if named.named.is_empty() {
        return Err(syn::Error::new(
            ident.span(),
            "MaterialGlobals: o struct precisa de pelo menos um campo",
        ));
    }
    crate::wgsl_names::check_wgsl_name(&name, ident.span(), "o nome dos globals")?;
    for f in &named.named {
        if let Some(fi) = &f.ident {
            crate::wgsl_names::check_wgsl_name(&fi.to_string(), fi.span(), "o campo")?;
        }
    }
    let fields: Vec<_> = named.named.iter().map(|f| f.ident.clone()).collect();
    let tys: Vec<_> = named.named.iter().map(|f| f.ty.clone()).collect();

    let g = paths::gpu();
    let module = format_ident!("__prism_globals_{}", name, span = Span::call_site());

    Ok(quote! {
        #[doc(hidden)]
        #[allow(non_snake_case, clippy::all)]
        mod #module {
            #[allow(unused_imports)]
            use super::*;

            /// Layout WGSL de um global (gerado por `#[derive(MaterialGlobals)]`).
            #[#g::gpu_type(auto_pad)]
            #[derive(Clone, Copy, Debug)]
            pub struct #ident {
                #(pub #fields: #tys,)*
            }
        }

        impl #g::globals::MaterialGlobals for #ident {
            const NAME: &'static str = #name;
            const IMMUTABLE: bool = #immutable;
            type Gpu = #module::#ident;

            fn to_gpu(&self) -> Self::Gpu {
                #module::#ident::new(#(self.#fields),*)
            }
        }
    })
}
