//! Spike G — proc-macros de `GpuType`.
//!
//! * `#[derive(GpuType)]` + `#[gpu(module = "...", uniform)]`: NÃO altera o struct (um derive
//!   não pode); valida em `const` que o layout `#[repr(C)]` == layout WGSL e implementa
//!   `GpuLayout`, `bytemuck::Pod/Zeroable` e o gerador de WESL.
//! * `#[gpu_type(module = "...", auto_pad, uniform)]`: macro de atributo; reescreve o struct
//!   (insere `#[repr(C)]` e campos `_padN: [u32; K]` cujo K é uma expressão `const` sobre o
//!   layout WGSL calculado a partir de `GpuLayout`) e depois aplica `#[derive(GpuType)]`.

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{format_ident, quote};
use syn::{
    Attribute, Data, DeriveInput, Fields, Ident, ItemStruct, LitStr, Token, Type, parse_macro_input,
    punctuated::Punctuated, spanned::Spanned,
};

#[derive(Default)]
struct GpuArgs {
    module: Option<String>,
    auto_pad: bool,
    uniform: bool,
    pad: bool,
}

fn parse_args(tokens: TokenStream2) -> syn::Result<GpuArgs> {
    let mut args = GpuArgs::default();
    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("module") {
            let lit: LitStr = meta.value()?.parse()?;
            args.module = Some(lit.value());
        } else if meta.path.is_ident("auto_pad") {
            args.auto_pad = true;
        } else if meta.path.is_ident("uniform") {
            args.uniform = true;
        } else if meta.path.is_ident("storage") {
            args.uniform = false;
        } else if meta.path.is_ident("pad") {
            args.pad = true;
        } else {
            return Err(meta.error("argumento #[gpu(..)] desconhecido (esperado: module, auto_pad, uniform, storage)"));
        }
        Ok(())
    });
    syn::parse::Parser::parse2(parser, tokens)?;
    Ok(args)
}

fn gpu_attr(attrs: &[Attribute]) -> syn::Result<GpuArgs> {
    let mut out = GpuArgs::default();
    for a in attrs.iter().filter(|a| a.path().is_ident("gpu")) {
        let list = a.meta.require_list()?;
        let p = parse_args(list.tokens.clone())?;
        out.module = p.module.or(out.module);
        out.auto_pad |= p.auto_pad;
        out.uniform |= p.uniform;
        out.pad |= p.pad;
    }
    Ok(out)
}

fn has_repr_c(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("repr")
            && a.parse_args_with(Punctuated::<Ident, Token![,]>::parse_terminated)
                .map(|l| l.iter().any(|i| i == "C"))
                .unwrap_or(false)
    })
}

/// Rejeita tipos conhecidamente incompatíveis com mensagem dirigida (o resto cai no
/// `on_unimplemented` do trait).
fn reject_known_bad(ty: &Type) -> syn::Result<()> {
    let check = |t: &Type| -> syn::Result<()> {
        if let Type::Path(p) = t
            && let Some(seg) = p.path.segments.last()
        {
            match seg.ident.to_string().as_str() {
                "Mat3" => {
                    return Err(syn::Error::new(
                        t.span(),
                        "GpuType: glam::Mat3 tem 36 bytes (3×vec3 compactos), mas mat3x3<f32> em WGSL tem 48 \
                         (cada coluna é vec3 com stride 16). Use Mat3A.",
                    ));
                }
                "bool" => {
                    return Err(syn::Error::new(
                        t.span(),
                        "GpuType: bool não é host-shareable em WGSL. Use u32 (0/1) ou bitflags.",
                    ));
                }
                "Mat2" => {
                    return Err(syn::Error::new(
                        t.span(),
                        "GpuType: glam::Mat2 tem align 16 em Rust (SIMD) e 8 em WGSL; não suportado neste spike.",
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    };
    match ty {
        Type::Array(a) => reject_known_bad(&a.elem),
        t => check(t),
    }
}

// ---------------------------------------------------------------------------
// derive(GpuType)
// ---------------------------------------------------------------------------

#[proc_macro_derive(GpuType, attributes(gpu))]
pub fn derive_gpu_type(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match derive_impl(input) {
        Ok(t) => t.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn derive_impl(input: DeriveInput) -> syn::Result<TokenStream2> {
    let args = gpu_attr(&input.attrs)?;
    if args.auto_pad {
        return Err(syn::Error::new(
            input.ident.span(),
            "GpuType: auto_pad precisa reescrever o struct, o que um derive não pode fazer. \
             Use o atributo #[gpu_type(auto_pad, ..)] no lugar de #[derive(GpuType)].",
        ));
    }
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new(input.generics.span(), "GpuType: structs genéricos não suportados (spike)"));
    }
    if !has_repr_c(&input.attrs) {
        return Err(syn::Error::new(
            input.ident.span(),
            "GpuType: o struct precisa de #[repr(C)] (ou use #[gpu_type(..)], que o adiciona)",
        ));
    }
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(input.ident.span(), "GpuType: só structs (enums → consts u32: fora do spike)"));
    };
    let Fields::Named(named) = &data.fields else {
        return Err(syn::Error::new(input.ident.span(), "GpuType: só structs com campos nomeados"));
    };

    let ident = &input.ident;
    let name_str = ident.to_string();
    let module = args.module.clone().unwrap_or_default();
    let uniform = args.uniform;

    let mut real_names = Vec::new();
    let mut real_tys = Vec::new();
    let mut all_tys = Vec::new();
    for f in &named.named {
        let fa = gpu_attr(&f.attrs)?;
        all_tys.push(f.ty.clone());
        if fa.pad {
            continue;
        }
        reject_known_bad(&f.ty)?;
        real_names.push(f.ident.clone().unwrap());
        real_tys.push(f.ty.clone());
    }
    let n = real_names.len();
    let name_lits: Vec<String> = real_names.iter().map(|i| i.to_string()).collect();

    let g = quote!(::spike_g_gputype);
    Ok(quote! {
        const _: () = {
            use ::core::mem::{size_of, offset_of};
            const FIELDS: [#g::FieldInfo; #n] = [#(#g::FieldInfo::of::<#real_tys>()),*];
            const LAYOUT: #g::StructLayout<#n> = #g::struct_layout(FIELDS, #uniform);
            const MSG: #g::ConstMsg = #g::check_layout::<#n>(
                #name_str,
                [#(#name_lits),*],
                FIELDS,
                &LAYOUT,
                [#(offset_of!(#ident, #real_names)),*],
                size_of::<#ident>(),
                0 #(+ size_of::<#all_tys>())*,
                #uniform,
            );
            if !MSG.is_empty() {
                ::core::panic!("{}", MSG.as_str());
            }

            // Sound: repr(C), todos os campos Pod (GpuLayout: Pod / pads [u32; K]) e
            // MSG verificou que não há padding implícito.
            unsafe impl #g::__private::bytemuck::Zeroable for #ident {}
            unsafe impl #g::__private::bytemuck::Pod for #ident {}

            unsafe impl #g::GpuLayout for #ident {
                const SIZE: usize = LAYOUT.size;
                const WGSL_SIZE: usize = LAYOUT.size;
                const ALIGN: usize = LAYOUT.align;
                const KIND: #g::GpuKind = #g::GpuKind::Struct;
                const UNIFORM_OK: bool = #uniform;
                fn wgsl_type() -> ::std::string::String { #name_str.into() }
                fn collect_structs(out: &mut ::std::vec::Vec<(::std::string::String, ::std::string::String)>) {
                    #(<#real_tys as #g::GpuLayout>::collect_structs(out);)*
                    if !out.iter().any(|(n, _)| n == #name_str) {
                        out.push((#name_str.into(), <#ident>::wgsl_struct()));
                    }
                }
            }

            impl #ident {
                /// Caminho do módulo WESL onde o struct é publicado (ex.: `game::boids`).
                pub const WESL_MODULE: &'static str = #module;
                /// Layout WGSL calculado em `const` (offsets dos campos reais).
                pub const GPU_LAYOUT: #g::StructLayout<#n> = LAYOUT;
                pub const GPU_FIELD_NAMES: [&'static str; #n] = [#(#name_lits),*];

                /// Declaração WGSL/WESL `struct` (com @size/@align só quando necessário).
                pub fn wgsl_struct() -> ::std::string::String {
                    let fields = [#(#g::WgslField {
                        name: #name_lits,
                        ty: <#real_tys as #g::GpuLayout>::wgsl_type(),
                        info: #g::FieldInfo::of::<#real_tys>(),
                    }),*];
                    #g::struct_decl(#name_str, &fields, &LAYOUT.offsets, LAYOUT.size, #uniform)
                }

                /// Módulo WESL com este struct e as dependências.
                pub fn wesl_module() -> ::std::string::String {
                    #g::wesl_module_of::<Self>()
                }
            }
        };
    })
}

// ---------------------------------------------------------------------------
// #[gpu_type(..)]
// ---------------------------------------------------------------------------

#[proc_macro_attribute]
pub fn gpu_type(attr: TokenStream, item: TokenStream) -> TokenStream {
    let args = match parse_args(attr.into()) {
        Ok(a) => a,
        Err(e) => return e.to_compile_error().into(),
    };
    let item = parse_macro_input!(item as ItemStruct);
    match gpu_type_impl(args, item) {
        Ok(t) => t.into(),
        Err(e) => e.to_compile_error().into(),
    }
}

fn gpu_type_impl(args: GpuArgs, mut item: ItemStruct) -> syn::Result<TokenStream2> {
    let g = quote!(::spike_g_gputype);
    let ident = item.ident.clone();
    let module = args.module.clone().unwrap_or_default();
    let uniform_flag = if args.uniform { quote!(, uniform) } else { quote!() };
    let gpu_helper: Attribute = syn::parse_quote!(#[gpu(module = #module #uniform_flag)]);
    let repr: Attribute = syn::parse_quote!(#[repr(C)]);
    let derive: Attribute = syn::parse_quote!(#[derive(#g::GpuType)]);

    let mut prefix = Vec::new();
    if !has_repr_c(&item.attrs) {
        prefix.push(repr);
    }
    prefix.push(derive);
    prefix.push(gpu_helper);
    prefix.append(&mut item.attrs);
    item.attrs = prefix;

    if !args.auto_pad {
        return Ok(quote!(#item));
    }

    let Fields::Named(named) = &mut item.fields else {
        return Err(syn::Error::new(ident.span(), "gpu_type: só structs com campos nomeados"));
    };
    let fields: Vec<syn::Field> = named.named.iter().cloned().collect();
    for f in &fields {
        reject_known_bad(&f.ty)?;
    }
    let n = fields.len();
    let tys: Vec<Type> = fields.iter().map(|f| f.ty.clone()).collect();
    let uniform = args.uniform;
    let layout_ident = format_ident!("__PRISM_LAYOUT_{}", ident);

    let mut new_fields: Punctuated<syn::Field, Token![,]> = Punctuated::new();
    let mut ctor_params = Vec::new();
    let mut ctor_inits = Vec::new();
    for (i, f) in fields.into_iter().enumerate() {
        if i > 0 {
            let pad = format_ident!("_pad{}", i);
            let len = quote!(#layout_ident.pad_before[#i] / 4);
            new_fields.push(syn::parse_quote!(#[gpu(pad)] #pad: [u32; #len]));
            ctor_inits.push(quote!(#pad: [0u32; #len]));
        }
        let fname = f.ident.clone().unwrap();
        let fty = f.ty.clone();
        ctor_params.push(quote!(#fname: #fty));
        ctor_inits.push(quote!(#fname));
        new_fields.push(f);
    }
    let tail_len = quote!(#layout_ident.tail_pad / 4);
    new_fields.push(syn::parse_quote!(#[gpu(pad)] _pad_tail: [u32; #tail_len]));
    ctor_inits.push(quote!(_pad_tail: [0u32; #tail_len]));
    named.named = new_fields;

    let vis = &item.vis;
    let _ = Span::call_site();
    Ok(quote! {
        #[doc(hidden)]
        #[allow(non_upper_case_globals)]
        const #layout_ident: #g::StructLayout<#n> = {
            let l = #g::struct_layout([#(#g::FieldInfo::of::<#tys>()),*], #uniform);
            let mut i = 0;
            while i < #n {
                assert!(l.pad_before[i] % 4 == 0, "gpu_type: padding não múltiplo de 4");
                i += 1;
            }
            l
        };

        #item

        impl #ident {
            /// Construtor gerado (os campos `_padN` são privados e zerados).
            #[allow(clippy::too_many_arguments)]
            #vis const fn new(#(#ctor_params),*) -> Self {
                Self { #(#ctor_inits),* }
            }
        }
    })
}
