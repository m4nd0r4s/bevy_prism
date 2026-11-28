//! `#[prism_test]` / `#[prism_test(shuffle_seeds = N)]`: a GPU test with `GpuTestContext`
//! (crate `prism_test`).
//!
//! ```text
//! #[prism_test]
//! fn sum(gpu: &mut GpuTestContext) { .. }
//! ```
//!
//! becomes
//!
//! ```text
//! #[test]
//! fn sum() {
//!     fn __prism_test_body(gpu: &mut ::prism_test::GpuTestContext) { .. }
//!     ::prism_test::__private::run("sum", 0, __prism_test_body);
//! }
//! ```
//!
//! `run` creates the headless context, prints `SKIP` and returns if there is no adapter, and with
//! `shuffle_seeds = N` runs the body N times, each with a fresh context and a different
//! schedule-shuffle seed.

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
                        return Err(syn::Error::new_spanned(i, "shuffle_seeds must be ≥ 1"));
                    }
                }
                other => {
                    return Err(syn::Error::new_spanned(
                        other,
                        "shuffle_seeds expects an integer literal",
                    ));
                }
            },
            _ => {
                return Err(syn::Error::new_spanned(
                    meta,
                    "unknown argument; use `#[prism_test]` or \
                     `#[prism_test(shuffle_seeds = N)]`",
                ));
            }
        }
    }

    let func: ItemFn = syn::parse2(item)?;
    if func.sig.inputs.len() != 1 {
        return Err(syn::Error::new_spanned(
            &func.sig,
            "a #[prism_test] takes exactly one argument: `gpu: &mut GpuTestContext`",
        ));
    }
    if func.sig.asyncness.is_some() {
        return Err(syn::Error::new_spanned(
            func.sig.asyncness,
            "#[prism_test] does not support async functions",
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
