//! `#[derive(GpuType)]` and `#[gpu_type(..)]` (ported from spike G).
//!
//! - `#[derive(GpuType)]` + helper `#[gpu(module = "...", uniform)]`: does **not** change the
//!   struct (a derive cannot). Checks in `const` that the `#[repr(C)]` layout equals the WGSL
//!   layout and implements `GpuLayout`, `GpuType`, `bytemuck::{Pod, Zeroable}` and the encase
//!   traits (`ShaderType`, `ShaderSize`, `WriteInto`, `ReadFrom`, `CreateFrom`) by byte copy.
//! - `#[gpu_type(module = "...", auto_pad, uniform)]`: an attribute that rewrites the struct
//!   (adds `#[repr(C)]` and, with `auto_pad`, `_padN: [u32; K]` fields, with `K` computed in
//!   `const` from the WGSL layout) and then applies `#[derive(GpuType)]`.
//!
//! The macro does not know the size of `Vec3` etc.: all layout arithmetic is done in `const` by
//! the functions in `prism_gpu::layout`, fed by the `GpuLayout` consts.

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
                "unknown argument (expected: module = \"pkg::mod\", auto_pad, uniform, storage)",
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
                format!(
                    "GpuType: invalid WESL module `{m}` (expected something like \"game::boids\")"
                ),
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

/// Rejects known-incompatible types with a targeted message (the rest falls through to
/// `GpuLayout`'s `#[diagnostic::on_unimplemented]`).
fn reject_known_bad(ty: &Type) -> syn::Result<()> {
    match ty {
        Type::Array(a) => reject_known_bad(&a.elem),
        Type::Path(p) => {
            let Some(seg) = p.path.segments.last() else {
                return Ok(());
            };
            let msg = match seg.ident.to_string().as_str() {
                "Mat3" => {
                    "GpuType: glam::Mat3 is 36 bytes (3×packed vec3), but mat3x3<f32> in WGSL is \
                     48 (each column is a vec3 with stride 16). Use Mat3A."
                }
                "bool" => "GpuType: bool is not host-shareable in WGSL. Use u32 (0/1) or bitflags.",
                "f64" | "u64" | "i64" | "DVec2" | "DVec3" | "DVec4" => {
                    "GpuType: 64-bit types are not host-shareable in WGSL. Use f32/u32/i32."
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
            "GpuType: auto_pad needs to rewrite the struct, which a derive cannot do. \
             Use the #[gpu_type(auto_pad, ..)] attribute instead of #[derive(GpuType)].",
        ));
    }
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new(
            input.generics.span(),
            "GpuType: generic structs are not supported",
        ));
    }
    if let Data::Enum(data) = &input.data {
        return derive_enum(&input, data, &args);
    }
    if !has_repr_c(&input.attrs) {
        return Err(syn::Error::new(
            input.ident.span(),
            "GpuType: the struct needs #[repr(C)] (or use #[gpu_type(..)], which adds it)",
        ));
    }
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            input.ident.span(),
            "GpuType: only structs are supported",
        ));
    };
    let Fields::Named(named) = &data.fields else {
        return Err(syn::Error::new(
            input.ident.span(),
            "GpuType: only structs with named fields are supported",
        ));
    };
    if named.named.is_empty() {
        return Err(syn::Error::new(
            input.ident.span(),
            "GpuType: empty structs do not exist in WGSL",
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
        let fi = f.ident.clone().expect("named fields");
        crate::wgsl_names::check_wgsl_name(&fi.to_string(), fi.span(), "the field")?;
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
        "GpuType `{name_str}` is not valid in the uniform address space (the uniform layout \
         differs from the storage layout, or there are arrays whose stride is not a multiple of \
         16). Use #[gpu_type(auto_pad, uniform)]."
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

            // SAFETY: `#[repr(C)]`, every field is `Pod` (a supertrait of `GpuLayout`; the
            // pads are `[u32; K]`) and `check_layout` verified there is no implicit padding.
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

            // SAFETY: the Rust layout was checked in `const` against the WGSL layout above.
            unsafe impl #g::GpuType for #ident {
                const MODULE: ::core::option::Option<&'static str> = #module;
            }

            impl #g::GpuStruct for #ident {
                fn members() -> ::std::vec::Vec<#g::GpuMember> {
                    ::std::vec![#(#g::GpuMember {
                        name: #name_lits,
                        wgsl: <#real_tys as #g::GpuLayout>::wgsl_type().into_owned(),
                        offset: ::core::mem::offset_of!(#ident, #real_names),
                        size: ::core::mem::size_of::<#real_tys>(),
                    }),*]
                }
            }

            // Bead GTENC: encase by byte copy (for `AsBindGroup`'s `#[uniform]`).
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
            /// WGSL layout computed in `const` (offsets of the real fields, without the pads).
            #[allow(dead_code)]
            pub const GPU_LAYOUT: #l::StructLayout<#n> = #l::struct_layout(
                [#(#l::FieldInfo::of::<#real_tys>()),*],
                #uniform,
            );
            /// Names of the real fields, in [`Self::GPU_LAYOUT`] order.
            #[allow(dead_code)]
            pub const GPU_FIELD_NAMES: [&'static str; #n] = [#(#name_lits),*];
        }
    })
}

// ---------------------------------------------------------------------------
// derive(GpuType) on fieldless enums → u32 constants (proposal §5.1)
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
            "GpuType: enums need #[repr(u32)] (they become u32 constants in WESL)",
        ));
    }
    if args.uniform {
        return Err(syn::Error::new(
            ident.span(),
            "GpuType: `uniform` does not apply to enums",
        ));
    }
    if data.variants.is_empty() {
        return Err(syn::Error::new(
            ident.span(),
            "GpuType: enum without variants",
        ));
    }
    let mut next: u64 = 0;
    let mut names = Vec::new();
    let mut values = Vec::new();
    let mut idents = Vec::new();
    for v in &data.variants {
        if !matches!(v.fields, Fields::Unit) {
            return Err(syn::Error::new(
                v.span(),
                "GpuType: only fieldless enums are supported",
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
                    "GpuType: use a literal discriminant (e.g. `= 4`)",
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
                // One flag per variant (only the current one is `true`), so `@if(!NAME_VARIANT)`
                // does not depend on how the composer treats undefined flags.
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
            "gpu_type: generic structs are not supported",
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
            "gpu_type: only structs with named fields are supported",
        ));
    };
    let fields: Vec<syn::Field> = named.named.iter().cloned().collect();
    for f in &fields {
        reject_known_bad(&f.ty)?;
        if let Some(fi) = &f.ident {
            crate::wgsl_names::check_wgsl_name(&fi.to_string(), fi.span(), "the field")?;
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
        let fname = f.ident.clone().expect("named fields");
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
                ::core::assert!(l.pad_before[i] % 4 == 0, "gpu_type: padding is not a multiple of 4");
                i += 1;
            }
            l
        };

        #item

        impl #ident {
            /// Constructor generated by `#[gpu_type(auto_pad)]` (the `_padN` fields are private
            /// and zeroed).
            #[allow(clippy::too_many_arguments, dead_code)]
            #vis const fn new(#(#ctor_params),*) -> Self {
                Self { #(#ctor_inits),* }
            }
        }
    })
}
