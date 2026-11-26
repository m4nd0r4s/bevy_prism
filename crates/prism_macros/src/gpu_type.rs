//! `#[derive(GpuType)]` e `#[gpu_type(..)]` (portado do spike G).
//!
//! - `#[derive(GpuType)]` + helper `#[gpu(module = "...", uniform)]`: **não** altera o struct
//!   (um derive não pode). Valida em `const` que o layout `#[repr(C)]` é igual ao layout WGSL e
//!   implementa `GpuLayout`, `GpuType`, `bytemuck::{Pod, Zeroable}` e os traits do encase
//!   (`ShaderType`, `ShaderSize`, `WriteInto`, `ReadFrom`, `CreateFrom`) por cópia de bytes.
//! - `#[gpu_type(module = "...", auto_pad, uniform)]`: atributo que reescreve o struct (adiciona
//!   `#[repr(C)]` e, com `auto_pad`, campos `_padN: [u32; K]`, com `K` calculado em `const` a
//!   partir do layout WGSL) e depois aplica `#[derive(GpuType)]`.
//!
//! O macro não sabe o tamanho de `Vec3` etc.: toda a aritmética de layout é feita em `const`
//! pelas funções de `prism_gpu::layout`, alimentadas pelos consts de `GpuLayout`.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Attribute, Data, DeriveInput, Fields, Ident, ItemStruct, LitStr, Token, Type,
    punctuated::Punctuated, spanned::Spanned,
};

use crate::paths;

#[derive(Default)]
struct GpuArgs {
    module: Option<String>,
    auto_pad: bool,
    uniform: bool,
    pad: bool,
}

fn parse_args(tokens: TokenStream, allow_pad: bool) -> syn::Result<GpuArgs> {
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
        } else if allow_pad && meta.path.is_ident("pad") {
            args.pad = true;
        } else {
            return Err(meta.error(
                "argumento desconhecido (esperado: module = \"pkg::mod\", auto_pad, uniform, storage)",
            ));
        }
        Ok(())
    });
    syn::parse::Parser::parse2(parser, tokens)?;
    if let Some(m) = &args.module {
        let ok = m.split("::").count() >= 2
            && m.split("::")
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        if !ok {
            return Err(syn::Error::new(
                proc_macro2::Span::call_site(),
                format!("GpuType: módulo WESL inválido `{m}` (esperado algo como \"game::boids\")"),
            ));
        }
    }
    Ok(args)
}

fn gpu_attr(attrs: &[Attribute]) -> syn::Result<GpuArgs> {
    let mut out = GpuArgs::default();
    for a in attrs.iter().filter(|a| a.path().is_ident("gpu")) {
        let list = a.meta.require_list()?;
        let p = parse_args(list.tokens.clone(), true)?;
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

/// Rejeita tipos sabidamente incompatíveis com uma mensagem dirigida (o resto cai no
/// `#[diagnostic::on_unimplemented]` de `GpuLayout`).
fn reject_known_bad(ty: &Type) -> syn::Result<()> {
    match ty {
        Type::Array(a) => reject_known_bad(&a.elem),
        Type::Path(p) => {
            let Some(seg) = p.path.segments.last() else {
                return Ok(());
            };
            let msg = match seg.ident.to_string().as_str() {
                "Mat3" => {
                    "GpuType: glam::Mat3 tem 36 bytes (3×vec3 compactos), mas mat3x3<f32> em WGSL \
                     tem 48 (cada coluna é vec3 com stride 16). Use Mat3A."
                }
                "bool" => "GpuType: bool não é host-shareable em WGSL. Use u32 (0/1) ou bitflags.",
                "f64" | "u64" | "i64" | "DVec2" | "DVec3" | "DVec4" => {
                    "GpuType: tipos de 64 bits não são host-shareable em WGSL. Use f32/u32/i32."
                }
                _ => return Ok(()),
            };
            Err(syn::Error::new(ty.span(), msg))
        }
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// derive(GpuType)
// ---------------------------------------------------------------------------

pub fn derive(input: TokenStream) -> TokenStream {
    let input = match syn::parse2::<DeriveInput>(input) {
        Ok(i) => i,
        Err(e) => return e.to_compile_error(),
    };
    derive_impl(input).unwrap_or_else(|e| e.to_compile_error())
}

fn derive_impl(input: DeriveInput) -> syn::Result<TokenStream> {
    let args = gpu_attr(&input.attrs)?;
    if args.auto_pad {
        return Err(syn::Error::new(
            input.ident.span(),
            "GpuType: auto_pad precisa reescrever o struct, o que um derive não pode fazer. \
             Use o atributo #[gpu_type(auto_pad, ..)] no lugar de #[derive(GpuType)].",
        ));
    }
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new(
            input.generics.span(),
            "GpuType: structs genéricos não são suportados",
        ));
    }
    if let Data::Enum(data) = &input.data {
        return derive_enum(&input, data, &args);
    }
    if !has_repr_c(&input.attrs) {
        return Err(syn::Error::new(
            input.ident.span(),
            "GpuType: o struct precisa de #[repr(C)] (ou use #[gpu_type(..)], que o adiciona)",
        ));
    }
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            input.ident.span(),
            "GpuType: só structs são suportados",
        ));
    };
    let Fields::Named(named) = &data.fields else {
        return Err(syn::Error::new(
            input.ident.span(),
            "GpuType: só structs com campos nomeados são suportados",
        ));
    };
    if named.named.is_empty() {
        return Err(syn::Error::new(
            input.ident.span(),
            "GpuType: structs vazios não existem em WGSL",
        ));
    }

    let ident = &input.ident;
    let name_str = ident.to_string();
    let module = match &args.module {
        Some(m) => quote!(::core::option::Option::Some(#m)),
        None => quote!(::core::option::Option::None),
    };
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
        let fi = f.ident.clone().expect("campos nomeados");
        crate::wgsl_names::check_wgsl_name(&fi.to_string(), fi.span(), "o campo")?;
        real_names.push(fi);
        real_tys.push(f.ty.clone());
    }
    let n = real_names.len();
    let name_lits: Vec<String> = real_names.iter().map(|i| i.to_string()).collect();

    let g = paths::gpu();
    let l = quote!(#g::layout);
    let enc = quote!(#g::__private::encase);
    let bm = quote!(#g::__private::bytemuck);
    let not_uniform_msg = format!(
        "GpuType `{name_str}` não é válido no address space uniform (layout uniform difere do \
         layout storage ou há arrays com stride ≠ múltiplo de 16). Use #[gpu_type(auto_pad, uniform)]."
    );

    Ok(quote! {
        const _: () = {
            const FIELDS: [#l::FieldInfo; #n] = [#(#l::FieldInfo::of::<#real_tys>()),*];
            const LAYOUT: #l::StructLayout<#n> = #l::struct_layout(FIELDS, #uniform);
            const MSG: #l::ConstMsg = #l::check_layout::<#n>(
                #name_str,
                [#(#name_lits),*],
                FIELDS,
                &LAYOUT,
                [#(::core::mem::offset_of!(#ident, #real_names) as u64),*],
                [#(::core::mem::size_of::<#real_tys>() as u64),*],
                ::core::mem::size_of::<#ident>() as u64,
                0u64 #(+ ::core::mem::size_of::<#all_tys>() as u64)*,
                #uniform,
            );
            if !MSG.is_empty() {
                ::core::panic!("{}", MSG.as_str());
            }
            const UNIFORM_OK: bool = #uniform || #l::uniform_compatible(FIELDS, &LAYOUT);

            // SAFETY: `#[repr(C)]`, todos os campos são `Pod` (supertrait de `GpuLayout`; os
            // pads são `[u32; K]`) e `check_layout` verificou que não há padding implícito.
            unsafe impl #bm::Zeroable for #ident {}
            unsafe impl #bm::Pod for #ident {}

            impl #g::GpuLayout for #ident {
                const SIZE: u64 = LAYOUT.size;
                const ALIGN: u64 = LAYOUT.align;
                const UNIFORM_ALIGN: u64 = #l::round_up(16, LAYOUT.align);
                const KIND: #l::GpuKind = #l::GpuKind::Struct;
                const UNIFORM_OK: bool = UNIFORM_OK;
                fn wgsl_type() -> ::std::borrow::Cow<'static, str> {
                    ::std::borrow::Cow::Borrowed(#name_str)
                }
                fn collect_structs(out: &mut ::std::vec::Vec<#l::StructDef>) {
                    #(<#real_tys as #g::GpuLayout>::collect_structs(out);)*
                    if !out.iter().any(|d| d.name == #name_str && d.module == <Self as #g::GpuType>::MODULE) {
                        let fields = [#(#l::WgslField {
                            name: #name_lits,
                            ty: <#real_tys as #g::GpuLayout>::wgsl_type(),
                            info: #l::FieldInfo::of::<#real_tys>(),
                        }),*];
                        out.push(#l::StructDef {
                            name: #name_str,
                            module: <Self as #g::GpuType>::MODULE,
                            source: #l::struct_decl(#name_str, &fields, &LAYOUT.offsets, LAYOUT.size, #uniform),
                        });
                    }
                }
            }

            // SAFETY: o layout Rust foi verificado em `const` contra o layout WGSL acima.
            unsafe impl #g::GpuType for #ident {
                const MODULE: ::core::option::Option<&'static str> = #module;
            }

            // Bead GTENC: encase por cópia de bytes (para `#[uniform]` do `AsBindGroup`).
            impl #enc::ShaderType for #ident {
                type ExtraMetadata = ();
                const METADATA: #enc::private::Metadata<()> = {
                    let mut m = #enc::private::Metadata::from_alignment_and_size(LAYOUT.align, LAYOUT.size);
                    m.has_uniform_min_alignment = true;
                    m
                };
                const UNIFORM_COMPAT_ASSERT: fn() = || {
                    if !UNIFORM_OK {
                        ::core::panic!(#not_uniform_msg);
                    }
                };
            }
            impl #enc::ShaderSize for #ident {}
            impl #enc::private::WriteInto for #ident {
                fn write_into<B: #enc::private::BufferMut>(&self, writer: &mut #enc::private::Writer<B>) {
                    writer.write_slice(#bm::bytes_of(self));
                }
            }
            impl #enc::private::ReadFrom for #ident {
                fn read_from<B: #enc::private::BufferRef>(&mut self, reader: &mut #enc::private::Reader<B>) {
                    reader.read_slice(#bm::bytes_of_mut(self));
                }
            }
            impl #enc::private::CreateFrom for #ident {
                fn create_from<B: #enc::private::BufferRef>(reader: &mut #enc::private::Reader<B>) -> Self {
                    let mut v = <Self as #bm::Zeroable>::zeroed();
                    reader.read_slice(#bm::bytes_of_mut(&mut v));
                    v
                }
            }
        };

        impl #ident {
            /// Layout WGSL calculado em `const` (offsets dos campos reais, sem os pads).
            #[allow(dead_code)]
            pub const GPU_LAYOUT: #l::StructLayout<#n> = #l::struct_layout(
                [#(#l::FieldInfo::of::<#real_tys>()),*],
                #uniform,
            );
            /// Nomes dos campos reais, na ordem de [`Self::GPU_LAYOUT`].
            #[allow(dead_code)]
            pub const GPU_FIELD_NAMES: [&'static str; #n] = [#(#name_lits),*];
        }
    })
}

// ---------------------------------------------------------------------------
// derive(GpuType) em enums sem campos → constantes u32 (proposta §5.1)
// ---------------------------------------------------------------------------

fn has_repr_u32(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.path().is_ident("repr")
            && a.parse_args_with(Punctuated::<Ident, Token![,]>::parse_terminated)
                .map(|l| l.iter().any(|i| i == "u32"))
                .unwrap_or(false)
    })
}

fn derive_enum(
    input: &DeriveInput,
    data: &syn::DataEnum,
    args: &GpuArgs,
) -> syn::Result<TokenStream> {
    let ident = &input.ident;
    if !has_repr_u32(&input.attrs) {
        return Err(syn::Error::new(
            ident.span(),
            "GpuType: enums precisam de #[repr(u32)] (viram constantes u32 no WESL)",
        ));
    }
    if args.uniform {
        return Err(syn::Error::new(
            ident.span(),
            "GpuType: `uniform` não se aplica a enums",
        ));
    }
    if data.variants.is_empty() {
        return Err(syn::Error::new(ident.span(), "GpuType: enum sem variantes"));
    }
    let mut next: u64 = 0;
    let mut names = Vec::new();
    let mut values = Vec::new();
    let mut idents = Vec::new();
    for v in &data.variants {
        if !matches!(v.fields, Fields::Unit) {
            return Err(syn::Error::new(
                v.span(),
                "GpuType: só enums sem campos são suportados",
            ));
        }
        if let Some((_, expr)) = &v.discriminant {
            let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Int(lit),
                ..
            }) = expr
            else {
                return Err(syn::Error::new(
                    expr.span(),
                    "GpuType: use um discriminante literal (ex.: `= 4`)",
                ));
            };
            next = lit.base10_parse::<u64>()?;
        }
        if next > u64::from(u32::MAX) {
            return Err(syn::Error::new(
                v.span(),
                "GpuType: discriminante > u32::MAX",
            ));
        }
        names.push(v.ident.to_string());
        values.push(next as u32);
        idents.push(v.ident.clone());
        next += 1;
    }
    let name_str = ident.to_string();
    let module = match &args.module {
        Some(m) => quote!(::core::option::Option::Some(#m)),
        None => quote!(::core::option::Option::None),
    };
    let g = paths::gpu();
    let sh = quote!(#g::__private::shader);
    Ok(quote! {
        impl #g::GpuEnum for #ident {
            const MODULE: ::core::option::Option<&'static str> = #module;
            const NAME: &'static str = #name_str;
            const VARIANTS: &'static [(&'static str, u32)] = &[#((#names, #values)),*];
            fn to_gpu(self) -> u32 {
                match self { #(Self::#idents => #values,)* }
            }
            fn variant_name(self) -> &'static str {
                match self { #(Self::#idents => #names,)* }
            }
            fn from_gpu(v: u32) -> ::core::option::Option<Self> {
                #(if v == #values { return ::core::option::Option::Some(Self::#idents); })*
                ::core::option::Option::None
            }
        }
        impl ::core::convert::From<#ident> for u32 {
            fn from(v: #ident) -> u32 {
                <#ident as #g::GpuEnum>::to_gpu(v)
            }
        }
        impl #sh::ShaderDefSource for #ident {
            fn push_shader_defs(&self, name: &str, out: &mut ::std::vec::Vec<#sh::ShaderDefVal>) {
                let v = <#ident as #g::GpuEnum>::to_gpu(*self);
                out.push(#sh::ShaderDefVal::UInt(name.to_string().into(), v));
                // Uma flag por variante (só a atual é `true`), para `@if(!NOME_VARIANTE)` não
                // depender de como o compositor trata flags indefinidas.
                for (variant, value) in <#ident as #g::GpuEnum>::VARIANTS {
                    out.push(#sh::ShaderDefVal::Bool(
                        ::std::format!("{}_{}", name, #sh::shader_def_name(variant)).into(),
                        *value == v,
                    ));
                }
            }
        }
    })
}

// ---------------------------------------------------------------------------
// #[gpu_type(..)]
// ---------------------------------------------------------------------------

pub fn attribute(attr: TokenStream, item: TokenStream) -> TokenStream {
    let args = match parse_args(attr, false) {
        Ok(a) => a,
        Err(e) => return e.to_compile_error(),
    };
    let item = match syn::parse2::<ItemStruct>(item) {
        Ok(i) => i,
        Err(e) => return e.to_compile_error(),
    };
    attribute_impl(args, item).unwrap_or_else(|e| e.to_compile_error())
}

fn attribute_impl(args: GpuArgs, mut item: ItemStruct) -> syn::Result<TokenStream> {
    let g = paths::gpu();
    let l = quote!(#g::layout);
    let ident = item.ident.clone();
    if !item.generics.params.is_empty() {
        return Err(syn::Error::new(
            item.generics.span(),
            "gpu_type: structs genéricos não são suportados",
        ));
    }
    let module_arg = args.module.as_ref().map(|m| quote!(module = #m,));
    let uniform_arg = args.uniform.then(|| quote!(uniform));
    let gpu_helper: Attribute = syn::parse_quote!(#[gpu(#module_arg #uniform_arg)]);
    let derive: Attribute = syn::parse_quote!(#[derive(#g::GpuType)]);

    let mut prefix = Vec::new();
    if !has_repr_c(&item.attrs) {
        prefix.push(syn::parse_quote!(#[repr(C)]));
    }
    prefix.push(derive);
    prefix.push(gpu_helper);
    prefix.append(&mut item.attrs);
    item.attrs = prefix;

    if !args.auto_pad {
        return Ok(quote!(#item));
    }

    let Fields::Named(named) = &mut item.fields else {
        return Err(syn::Error::new(
            ident.span(),
            "gpu_type: só structs com campos nomeados são suportados",
        ));
    };
    let fields: Vec<syn::Field> = named.named.iter().cloned().collect();
    for f in &fields {
        reject_known_bad(&f.ty)?;
        if let Some(fi) = &f.ident {
            crate::wgsl_names::check_wgsl_name(&fi.to_string(), fi.span(), "o campo")?;
        }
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
            let len = quote!((#layout_ident.pad_before[#i] / 4) as usize);
            new_fields.push(syn::parse_quote!(#[gpu(pad)] #pad: [u32; #len]));
            ctor_inits.push(quote!(#pad: [0u32; #len]));
        }
        let fname = f.ident.clone().expect("campos nomeados");
        let fty = f.ty.clone();
        ctor_params.push(quote!(#fname: #fty));
        ctor_inits.push(quote!(#fname));
        new_fields.push(f);
    }
    let tail_len = quote!((#layout_ident.tail_pad / 4) as usize);
    new_fields.push(syn::parse_quote!(#[gpu(pad)] _pad_tail: [u32; #tail_len]));
    ctor_inits.push(quote!(_pad_tail: [0u32; #tail_len]));
    named.named = new_fields;

    let vis = &item.vis;
    Ok(quote! {
        #[doc(hidden)]
        #[allow(non_upper_case_globals)]
        const #layout_ident: #l::StructLayout<#n> = {
            let l = #l::struct_layout([#(#l::FieldInfo::of::<#tys>()),*], #uniform);
            let mut i = 0;
            while i < #n {
                ::core::assert!(l.pad_before[i] % 4 == 0, "gpu_type: padding não múltiplo de 4");
                i += 1;
            }
            l
        };

        #item

        impl #ident {
            /// Construtor gerado por `#[gpu_type(auto_pad)]` (os campos `_padN` são privados e
            /// zerados).
            #[allow(clippy::too_many_arguments, dead_code)]
            #vis const fn new(#(#ctor_params),*) -> Self {
                Self { #(#ctor_inits),* }
            }
        }
    })
}
