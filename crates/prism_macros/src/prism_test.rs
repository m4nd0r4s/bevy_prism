//! `#[prism_test]` / `#[prism_test(shuffle_seeds = N)]`: teste de GPU com `GpuTestContext`
//! (crate `prism_test`).
//!
//! ```text
//! #[prism_test]
//! fn soma(gpu: &mut GpuTestContext) { .. }
//! ```
//!
//! vira
//!
//! ```text
//! #[test]
//! fn soma() {
//!     fn __prism_test_body(gpu: &mut ::prism_test::GpuTestContext) { .. }
//!     ::prism_test::__private::run("soma", 0, __prism_test_body);
//! }
//! ```
//!
//! O `run` cria o contexto headless, imprime `SKIP` e retorna se não houver adapter, e com
//! `shuffle_seeds = N` executa o corpo N vezes, cada uma com um contexto novo e uma semente de
//! shuffle dos schedules diferente.

use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Expr, ExprLit, Ident, ItemFn, Lit, Meta, Token};

fn crate_path() -> TokenStream {
    match crate_name("prism_test") {
        Ok(FoundCrate::Name(n)) => {
            let n = Ident::new(&n, Span::call_site());
            quote!(::#n)
        }
        Ok(FoundCrate::Itself) | Err(_) => quote!(::prism_test),
    }
}

pub fn attribute(attr: TokenStream, item: TokenStream) -> TokenStream {
    match expand(attr, item) {
        Ok(t) => t,
        Err(e) => e.to_compile_error(),
    }
}

fn expand(attr: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let mut seeds: u64 = 0;
    let metas = Punctuated::<Meta, Token![,]>::parse_terminated.parse2(attr)?;
    for meta in metas {
        match &meta {
            Meta::NameValue(nv) if nv.path.is_ident("shuffle_seeds") => match &nv.value {
                Expr::Lit(ExprLit {
                    lit: Lit::Int(i), ..
                }) => {
                    seeds = i.base10_parse()?;
                    if seeds == 0 {
                        return Err(syn::Error::new_spanned(i, "shuffle_seeds tem de ser ≥ 1"));
                    }
                }
                other => {
                    return Err(syn::Error::new_spanned(
                        other,
                        "shuffle_seeds espera um inteiro literal",
                    ));
                }
            },
            _ => {
                return Err(syn::Error::new_spanned(
                    meta,
                    "argumento desconhecido; use `#[prism_test]` ou \
                     `#[prism_test(shuffle_seeds = N)]`",
                ));
            }
        }
    }

    let func: ItemFn = syn::parse2(item)?;
    if func.sig.inputs.len() != 1 {
        return Err(syn::Error::new_spanned(
            &func.sig,
            "um #[prism_test] recebe exatamente um argumento: `gpu: &mut GpuTestContext`",
        ));
    }
    if func.sig.asyncness.is_some() {
        return Err(syn::Error::new_spanned(
            func.sig.asyncness,
            "#[prism_test] não suporta funções async",
        ));
    }
    let krate = crate_path();
    let attrs = &func.attrs;
    let vis = &func.vis;
    let name = &func.sig.ident;
    let name_str = name.to_string();
    let inputs = &func.sig.inputs;
    let output = &func.sig.output;
    let body = &func.block;
    Ok(quote! {
        #[test]
        #(#attrs)*
        #vis fn #name() {
            fn __prism_test_body(#inputs) #output #body
            #krate::__private::run(#name_str, #seeds, |gpu| {
                #krate::__private::IntoTestResult::into_test_result(__prism_test_body(gpu))
            });
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_to_test_with_seeds() {
        let out = expand(
            quote!(shuffle_seeds = 4),
            quote!(
                fn f(gpu: &mut GpuTestContext) {
                    gpu.update();
                }
            ),
        )
        .unwrap()
        .to_string();
        assert!(out.contains("# [test]"), "{out}");
        assert!(out.contains("run (\"f\" , 4u64"), "{out}");
    }

    #[test]
    fn rejects_bad_args() {
        let f = quote!(
            fn f(gpu: &mut GpuTestContext) {}
        );
        assert!(expand(quote!(seeds = 4), f.clone()).is_err());
        assert!(expand(quote!(shuffle_seeds = 0), f.clone()).is_err());
        assert!(
            expand(
                quote!(),
                quote!(
                    fn f() {}
                )
            )
            .is_err()
        );
    }
}
