//! `#[derive(Kernel)]` (phase-1-design §5, proposta §7.2).
//!
//! O derive só traduz as anotações em dados: a lista de bindings (`KernelBinding`), os recursos
//! de cada instância (`KernelResource`), os `shader_defs` dos `#[variant]` e as constantes
//! `override`. O texto do módulo `prism_generated::<nome>`, o layout do bind group, a validação e
//! a execução ficam no `prism_compute`, em código normal (testável sem proc-macro).

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::{
    Attribute, Data, DeriveInput, Expr, Fields, GenericArgument, Lit, LitStr, PathArguments, Type,
    spanned::Spanned,
};

use crate::paths;

/// Formatos de storage texture aceitos (nomes do WGSL).
const STORAGE_FORMATS: &[&str] = &[
    "rgba8unorm",
    "rgba8snorm",
    "rgba8uint",
    "rgba8sint",
    "rgba16uint",
    "rgba16sint",
    "rgba16float",
    "r32uint",
    "r32sint",
    "r32float",
    "rg32uint",
    "rg32sint",
    "rg32float",
    "rgba32uint",
    "rgba32sint",
    "rgba32float",
    "bgra8unorm",
    "r8unorm",
    "r8snorm",
    "r8uint",
    "r8sint",
    "rg8unorm",
    "rg8snorm",
    "rg8uint",
    "rg8sint",
    "r16uint",
    "r16sint",
    "r16float",
    "rg16uint",
    "rg16sint",
    "rg16float",
    "rgb10a2unorm",
    "rgb10a2uint",
    "rg11b10ufloat",
];

#[derive(Default)]
struct KernelArgs {
    shader: Option<LitStr>,
    entry: Option<LitStr>,
    name: Option<LitStr>,
    constants: Vec<(String, f64)>,
    /// `globals(Weather, ..)`: tipos `MaterialGlobals`.
    globals: Vec<syn::Path>,
}

fn parse_kernel_args(attrs: &[Attribute]) -> syn::Result<KernelArgs> {
    let mut args = KernelArgs::default();
    for a in attrs.iter().filter(|a| a.path().is_ident("kernel")) {
        a.parse_nested_meta(|meta| {
            if meta.path.is_ident("shader") {
                args.shader = Some(meta.value()?.parse()?);
            } else if meta.path.is_ident("entry") {
                args.entry = Some(meta.value()?.parse()?);
            } else if meta.path.is_ident("name") {
                let lit: LitStr = meta.value()?.parse()?;
                if !lit
                    .value()
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    return Err(meta.error("Kernel: `name` deve ser um identificador WESL"));
                }
                args.name = Some(lit);
            } else if meta.path.is_ident("globals") {
                meta.parse_nested_meta(|g| {
                    args.globals.push(g.path.clone());
                    Ok(())
                })?;
            } else if meta.path.is_ident("constants") {
                meta.parse_nested_meta(|c| {
                    let name = c
                        .path
                        .get_ident()
                        .ok_or_else(|| c.error("Kernel: nome de constante inválido"))?
                        .to_string();
                    let expr: Expr = c.value()?.parse()?;
                    let v = const_value(&expr).ok_or_else(|| {
                        syn::Error::new(
                            expr.span(),
                            "Kernel: o valor da constante deve ser um literal numérico ou bool",
                        )
                    })?;
                    args.constants.push((name, v));
                    Ok(())
                })?;
            } else {
                return Err(meta.error(
                    "Kernel: argumento desconhecido (esperado: shader = \"..\", entry = \"..\", \
                     constants(NOME = valor, ..), globals(Tipo, ..), name = \"..\")",
                ));
            }
            Ok(())
        })?;
    }
    Ok(args)
}

fn const_value(e: &Expr) -> Option<f64> {
    match e {
        Expr::Lit(l) => match &l.lit {
            Lit::Int(i) => i.base10_parse::<f64>().ok(),
            Lit::Float(f) => f.base10_parse::<f64>().ok(),
            Lit::Bool(b) => Some(if b.value { 1.0 } else { 0.0 }),
            _ => None,
        },
        Expr::Unary(u) if matches!(u.op, syn::UnOp::Neg(_)) => const_value(&u.expr).map(|v| -v),
        Expr::Group(g) => const_value(&g.expr),
        Expr::Paren(p) => const_value(&p.expr),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Read,
    Write,
    ReadWrite,
}

impl Access {
    fn tokens(self, c: &TokenStream) -> TokenStream {
        match self {
            Access::Read => quote!(#c::Access::Read),
            Access::Write => quote!(#c::Access::Write),
            Access::ReadWrite => quote!(#c::Access::ReadWrite),
        }
    }
}

enum FieldKind {
    Storage {
        access: Access,
        atomic: bool,
        ping_pong: bool,
    },
    Uniform,
    StorageTexture {
        access: Access,
        format: String,
        d3: bool,
        ping_pong: bool,
    },
    Texture {
        sampler: bool,
        d3: bool,
    },
    Variant,
    /// `#[view]`/`#[view(uniform|depth|normal)]`: recurso da câmera em `@group(1)`.
    View(&'static str),
}

/// Lê `read`/`write`/`read_write` e flags de um atributo de campo.
fn parse_field(attr: &Attribute) -> syn::Result<Option<FieldKind>> {
    let p = attr.path();
    let name = if p.is_ident("storage") {
        "storage"
    } else if p.is_ident("uniform") {
        "uniform"
    } else if p.is_ident("storage_texture") {
        "storage_texture"
    } else if p.is_ident("texture") {
        "texture"
    } else if p.is_ident("variant") {
        "variant"
    } else if p.is_ident("view") {
        "view"
    } else {
        return Ok(None);
    };
    let mut access = None;
    let mut atomic = false;
    let mut format: Option<String> = None;
    let mut d3 = false;
    let mut sampler = false;
    let mut ping_pong = false;
    let mut view = "Uniform";
    if matches!(attr.meta, syn::Meta::List(_)) {
        attr.parse_nested_meta(|m| {
            let id = m
                .path
                .get_ident()
                .map(|i| i.to_string())
                .unwrap_or_default();
            match (name, id.as_str()) {
                ("storage" | "storage_texture", "read") => access = Some(Access::Read),
                ("storage" | "storage_texture", "write") => access = Some(Access::Write),
                ("storage" | "storage_texture", "read_write") => access = Some(Access::ReadWrite),
                ("storage", "atomic") => atomic = true,
                ("storage" | "storage_texture", "ping_pong") => ping_pong = true,
                ("storage_texture", "format") => {
                    let lit: LitStr = m.value()?.parse()?;
                    let v = lit.value().to_ascii_lowercase();
                    if !STORAGE_FORMATS.contains(&v.as_str()) {
                        return Err(syn::Error::new(
                            lit.span(),
                            format!(
                                "Kernel: formato de storage texture desconhecido `{}` (ex.: \
                                 \"rgba32float\", \"rgba8unorm\", \"r32uint\")",
                                lit.value()
                            ),
                        ));
                    }
                    format = Some(v);
                }
                ("storage_texture" | "texture", "dim") => {
                    let lit: LitStr = m.value()?.parse()?;
                    match lit.value().as_str() {
                        "2d" => d3 = false,
                        "3d" => d3 = true,
                        _ => {
                            return Err(syn::Error::new(
                                lit.span(),
                                "Kernel: `dim` deve ser \"2d\" ou \"3d\"",
                            ));
                        }
                    }
                }
                ("texture", "sampler") => sampler = true,
                ("view", "uniform") => view = "Uniform",
                ("view", "depth") => view = "Depth",
                ("view", "normal") => view = "Normal",
                ("view", "info") => view = "Info",
                _ => {
                    return Err(m.error(format!(
                        "Kernel: argumento desconhecido em #[{name}(..)] (veja a documentação de \
                         prism_compute::Kernel)"
                    )));
                }
            }
            Ok(())
        })?;
    }
    Ok(Some(match name {
        "storage" if ping_pong => {
            if access.is_some() || atomic {
                return Err(syn::Error::new(
                    attr.span(),
                    "Kernel: #[storage(ping_pong)] não aceita acesso nem `atomic` (gera `<campo>_in` \
                     read e `<campo>_out` read_write)",
                ));
            }
            FieldKind::Storage {
                access: Access::ReadWrite,
                atomic: false,
                ping_pong: true,
            }
        }
        "storage" => FieldKind::Storage {
            access: access.ok_or_else(|| {
                syn::Error::new(
                    attr.span(),
                    "Kernel: diga o acesso: #[storage(read)], #[storage(write)], \
                     #[storage(read_write)] ou #[storage(ping_pong)]",
                )
            })?,
            atomic,
            ping_pong: false,
        },
        "uniform" => FieldKind::Uniform,
        "storage_texture" if ping_pong => {
            if access.is_some() {
                return Err(syn::Error::new(
                    attr.span(),
                    "Kernel: #[storage_texture(ping_pong, format = \"..\")] não aceita acesso \
                     (gera `<campo>_in` texture_2d<f32> e `<campo>_out` storage texture write)",
                ));
            }
            FieldKind::StorageTexture {
                access: Access::Write,
                format: format.ok_or_else(|| {
                    syn::Error::new(
                        attr.span(),
                        "Kernel: falta o formato: #[storage_texture(ping_pong, format = \"rgba8unorm\")]",
                    )
                })?,
                d3,
                ping_pong: true,
            }
        }
        "storage_texture" => FieldKind::StorageTexture {
            access: access.ok_or_else(|| {
                syn::Error::new(
                    attr.span(),
                    "Kernel: diga o acesso: #[storage_texture(write, format = \"rgba32float\")]",
                )
            })?,
            format: format.ok_or_else(|| {
                syn::Error::new(
                    attr.span(),
                    "Kernel: falta o formato: #[storage_texture(write, format = \"rgba32float\")]",
                )
            })?,
            d3,
            ping_pong: false,
        },
        "texture" => FieldKind::Texture { sampler, d3 },
        "view" => FieldKind::View(view),
        _ => FieldKind::Variant,
    }))
}

/// `GpuBuffer<T>`/`DoubleBuffer<T>` → `T`.
fn buffer_elem<'a>(ty: &'a Type, wrapper: &str) -> Option<&'a Type> {
    let Type::Path(p) = ty else { return None };
    let seg = p.path.segments.last()?;
    if seg.ident != wrapper {
        return None;
    }
    let PathArguments::AngleBracketed(args) = &seg.arguments else {
        return None;
    };
    match args.args.first()? {
        GenericArgument::Type(t) => Some(t),
        _ => None,
    }
}

/// `SimulateBoids` → `simulate_boids`.
pub fn snake_case(s: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_ascii_uppercase() {
            let prev_lower =
                i > 0 && (chars[i - 1].is_ascii_lowercase() || chars[i - 1].is_ascii_digit());
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
            let prev_upper = i > 0 && chars[i - 1].is_ascii_uppercase();
            if i > 0 && (prev_lower || (prev_upper && next_lower)) {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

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
            "Kernel: structs genéricos não são suportados",
        ));
    }
    let args = parse_kernel_args(&input.attrs)?;
    let shader = args.shader.ok_or_else(|| {
        syn::Error::new(
            ident.span(),
            "Kernel: falta #[kernel(shader = \"shaders/x.wesl\", entry = \"main\")]",
        )
    })?;
    let entry = args
        .entry
        .unwrap_or_else(|| LitStr::new("main", Span::call_site()));
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            ident.span(),
            "Kernel: só structs são suportados",
        ));
    };
    let fields: Vec<_> = match &data.fields {
        Fields::Named(n) => n.named.iter().collect(),
        Fields::Unit => Vec::new(),
        Fields::Unnamed(_) => {
            return Err(syn::Error::new(
                ident.span(),
                "Kernel: só structs com campos nomeados são suportados",
            ));
        }
    };

    let name = args
        .name
        .map(|l| l.value())
        .unwrap_or_else(|| snake_case(&ident.to_string()));
    crate::wgsl_names::check_wgsl_name(&name, ident.span(), "o nome do kernel")?;
    let module = format!("prism_generated::{name}");

    let c = paths::compute();
    let g = quote!(#c::__private::gpu);
    let sh = quote!(#c::__private::shader);
    let bevy = quote!(#c::__private::bevy);

    let mut bindings = Vec::new();
    let mut resources = Vec::new();
    let mut variants = Vec::new();
    let mut registers = Vec::new();
    let mut asserts = Vec::new();
    let mut slot: u32 = 0;
    let mut view_slot: u32 = 0;
    let mut view_fields = Vec::new();

    for f in fields {
        let fname = f.ident.as_ref().expect("campos nomeados");
        let fname_str = fname.to_string();
        let mut kinds = Vec::new();
        for a in &f.attrs {
            if let Some(k) = parse_field(a)? {
                kinds.push(k);
            }
        }
        if kinds.len() > 1 {
            return Err(syn::Error::new(
                f.span(),
                "Kernel: um campo só pode ter uma anotação (storage, uniform, storage_texture, \
                 texture, view ou variant)",
            ));
        }
        let Some(kind) = kinds.pop() else { continue };
        if !matches!(kind, FieldKind::Variant) {
            // `#[variant]` vira um def em maiúsculas, não um identificador.
            crate::wgsl_names::check_wgsl_name(&fname_str, fname.span(), "o campo")?;
        }
        let ty = &f.ty;
        let rust_ty = quote!(#ty).to_string().replace(' ', "");
        let loc = quote_spanned!(f.span()=> ::core::concat!(::core::file!(), ":", ::core::line!()));
        match kind {
            FieldKind::Storage {
                ping_pong: true, ..
            } => {
                let elem = buffer_elem(ty, "DoubleBuffer").ok_or_else(|| {
                    syn::Error::new(
                        ty.span(),
                        "Kernel: #[storage(ping_pong)] espera um campo `DoubleBuffer<T>` (T: GpuType)",
                    )
                })?;
                let read = Access::Read.tokens(&c);
                let write = Access::Write.tokens(&c);
                let (n_in, n_out) = (format!("{fname_str}_in"), format!("{fname_str}_out"));
                let slot_out = slot + 1;
                bindings.push(quote! {
                    #c::KernelBinding::storage::<#elem>(#n_in, #slot, #read, false, #rust_ty, #loc)
                });
                bindings.push(quote! {
                    #c::KernelBinding::storage::<#elem>(#n_out, #slot_out, #write, false, #rust_ty, #loc)
                });
                resources.push(quote!(self.#fname.kernel_resource(#c::PingPongSide::In)));
                resources.push(quote!(self.#fname.kernel_resource(#c::PingPongSide::Out)));
                registers.push(quote!(#c::__private::register_gpu_type::<#elem>(app);));
                slot += 2;
            }
            FieldKind::Storage { access, atomic, .. } => {
                let elem = buffer_elem(ty, "GpuBuffer").ok_or_else(|| {
                    syn::Error::new(
                        ty.span(),
                        "Kernel: #[storage] espera um campo `GpuBuffer<T>` (T: GpuType)",
                    )
                })?;
                let acc = access.tokens(&c);
                bindings.push(quote! {
                    #c::KernelBinding::storage::<#elem>(#fname_str, #slot, #acc, #atomic, #rust_ty, #loc)
                });
                resources.push(quote!(#c::KernelResource::Buffer(self.#fname.id())));
                registers.push(quote!(#c::__private::register_gpu_type::<#elem>(app);));
                slot += 1;
            }
            FieldKind::Uniform => {
                let msg = format!(
                    "Kernel: o tipo de `{fname_str}` não é válido em var<uniform> (use \
                     #[gpu_type(auto_pad, uniform)])"
                );
                asserts.push(quote_spanned! {ty.span()=>
                    ::core::assert!(<#ty as #g::GpuLayout>::UNIFORM_OK, #msg);
                });
                bindings.push(quote! {
                    #c::KernelBinding::uniform::<#ty>(#fname_str, #slot, #rust_ty, #loc)
                });
                resources.push(quote!(#c::KernelResource::uniform(&self.#fname)));
                registers.push(quote!(#c::__private::register_gpu_type::<#ty>(app);));
                slot += 1;
            }
            FieldKind::StorageTexture {
                format,
                d3,
                ping_pong: true,
                ..
            } => {
                let write = Access::Write.tokens(&c);
                let (n_in, n_out) = (format!("{fname_str}_in"), format!("{fname_str}_out"));
                let slot_out = slot + 1;
                bindings.push(quote! {
                    #c::KernelBinding::texture(#n_in, #slot, #d3, #rust_ty, #loc)
                });
                bindings.push(quote! {
                    #c::KernelBinding::storage_texture(#n_out, #slot_out, #write, #format, #d3, #rust_ty, #loc)
                });
                resources.push(quote!(self.#fname.kernel_resource(#c::PingPongSide::In)));
                resources.push(quote!(self.#fname.kernel_resource(#c::PingPongSide::Out)));
                slot += 2;
            }
            FieldKind::StorageTexture {
                access, format, d3, ..
            } => {
                let acc = access.tokens(&c);
                bindings.push(quote! {
                    #c::KernelBinding::storage_texture(#fname_str, #slot, #acc, #format, #d3, #rust_ty, #loc)
                });
                resources.push(
                    quote!(#c::KernelResource::Image(#c::KernelImage::image_id(&self.#fname))),
                );
                slot += 1;
            }
            FieldKind::Texture { sampler, d3 } => {
                bindings.push(quote! {
                    #c::KernelBinding::texture(#fname_str, #slot, #d3, #rust_ty, #loc)
                });
                resources.push(
                    quote!(#c::KernelResource::Image(#c::KernelImage::image_id(&self.#fname))),
                );
                slot += 1;
                if sampler {
                    let sname = format!("{fname_str}_sampler");
                    bindings.push(quote! {
                        #c::KernelBinding::sampler(#sname, #slot, #rust_ty, #loc)
                    });
                    resources.push(quote!(#c::KernelResource::Sampler(#c::KernelImage::image_id(&self.#fname))));
                    slot += 1;
                }
            }
            FieldKind::View(res) => {
                let res = syn::Ident::new(res, Span::call_site());
                bindings.push(quote! {
                    #c::KernelBinding::view(#fname_str, #view_slot, #c::ViewResource::#res, #rust_ty, #loc)
                });
                view_slot += 1;
                view_fields.push(fname.clone());
            }
            FieldKind::Variant => {
                let def = fname_str.to_ascii_uppercase();
                variants.push(quote! {
                    #sh::ShaderDefSource::push_shader_defs(&self.#fname, #def, &mut out);
                });
            }
        }
    }

    // `globals(G, ..)`: storage só leitura no `@group(0)`, depois dos campos; o módulo
    // `bevy_prism::globals::<nome>` declara a variável com os defs `PRISM_GLOBALS_GROUP` e
    // `PRISM_GLOBAL_<NOME>` (docs/phase-3-design.md §5.1).
    for gty in &args.globals {
        let rust_ty = quote!(#gty).to_string().replace(' ', "");
        let loc =
            quote_spanned!(gty.span()=> ::core::concat!(::core::file!(), ":", ::core::line!()));
        bindings.push(quote! {
            #c::KernelBinding::global::<#gty>(#slot, #rust_ty, #loc)
        });
        resources.push(quote! {
            #c::KernelResource::Buffer(#g::globals::globals_handle::<#gty>().id())
        });
        variants.push(quote! {
            out.extend(#g::globals::globals_shader_defs::<#gty>(#c::KERNEL_BIND_GROUP, #slot));
        });
        registers.push(quote! {
            #g::globals::MaterialGlobalsAppExt::add_material_globals::<#gty>(app);
        });
        slot += 1;
    }

    let const_names: Vec<&String> = args.constants.iter().map(|(n, _)| n).collect();
    let const_vals: Vec<f64> = args.constants.iter().map(|(_, v)| *v).collect();
    let name_lit = &name;
    let module_lit = &module;

    Ok(quote! {
        impl #bevy::ecs::component::Component for #ident {
            const STORAGE_TYPE: #bevy::ecs::component::StorageType =
                #bevy::ecs::component::StorageType::Table;
            type Mutability = #bevy::ecs::component::Mutable;
        }

        const _: () = {
            #(#asserts)*
        };

        impl #c::Kernel for #ident {
            const NAME: &'static str = #name_lit;
            const MODULE: &'static str = #module_lit;

            fn shader() -> #c::__private::ShaderRef {
                #c::__private::ShaderRef::from(#shader)
            }

            fn entry_point() -> &'static str {
                #entry
            }

            fn bindings() -> ::std::vec::Vec<#c::KernelBinding> {
                ::std::vec![#(#bindings),*]
            }

            fn resources(&self) -> ::std::vec::Vec<#c::KernelResource> {
                // Campos `#[view]` são marcadores (o recurso vem da câmera).
                #(let _ = &self.#view_fields;)*
                ::std::vec![#(#resources),*]
            }

            fn constants(&self) -> ::std::vec::Vec<(::std::string::String, f64)> {
                ::std::vec![#((::std::string::String::from(#const_names), #const_vals)),*]
            }

            #[allow(unused_mut)]
            fn shader_defs(&self) -> ::std::vec::Vec<#sh::ShaderDefVal> {
                let mut out = ::std::vec::Vec::new();
                #(#variants)*
                out
            }

            #[allow(unused_variables)]
            fn register_types(app: &mut #bevy::app::App) {
                #(#registers)*
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::snake_case;

    #[test]
    fn snake() {
        assert_eq!(snake_case("SimulateBoids"), "simulate_boids");
        assert_eq!(snake_case("GPUCull"), "gpu_cull");
        assert_eq!(snake_case("Add2Buffers"), "add2_buffers");
        assert_eq!(snake_case("a"), "a");
    }
}
