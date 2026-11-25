//! Identificadores que viram nomes no WGSL/WESL (campos de `GpuType`, bindings de kernels e
//! materiais, nomes de módulos) não podem ser palavras reservadas (prism-3xc.8).
//!
//! Sem esta verificação, um campo `active` compila no Rust e só quebra o shader em runtime
//! (Fase 2: o fluido; Fase 3: `patch` na grama).

use proc_macro2::Span;

/// Palavras-chave do WGSL (spec WGSL, "Keyword Summary").
const KEYWORDS: &[&str] = &[
    "alias",
    "break",
    "case",
    "const",
    "const_assert",
    "continue",
    "continuing",
    "default",
    "diagnostic",
    "discard",
    "else",
    "enable",
    "false",
    "fn",
    "for",
    "if",
    "let",
    "loop",
    "override",
    "requires",
    "return",
    "struct",
    "switch",
    "true",
    "var",
    "while",
];

/// Palavras reservadas do WGSL (spec WGSL, "Reserved Words") e as do WESL (`import`, `as`,
/// `package`, `super`, `self`, já incluídas).
const RESERVED: &[&str] = &[
    "NULL",
    "Self",
    "abstract",
    "active",
    "alignas",
    "alignof",
    "as",
    "asm",
    "asm_fragment",
    "async",
    "attribute",
    "auto",
    "await",
    "become",
    "binding_array",
    "cast",
    "catch",
    "class",
    "co_await",
    "co_return",
    "co_yield",
    "coherent",
    "column_major",
    "common",
    "compile",
    "compile_fragment",
    "concept",
    "const_cast",
    "consteval",
    "constexpr",
    "constinit",
    "crate",
    "debugger",
    "decltype",
    "delete",
    "demote",
    "demote_to_helper",
    "do",
    "dynamic_cast",
    "enum",
    "explicit",
    "export",
    "extends",
    "extern",
    "external",
    "fallthrough",
    "filter",
    "final",
    "finally",
    "friend",
    "from",
    "fxgroup",
    "get",
    "goto",
    "groupshared",
    "highp",
    "impl",
    "implements",
    "import",
    "inline",
    "instanceof",
    "interface",
    "layout",
    "lowp",
    "macro",
    "macro_rules",
    "match",
    "mediump",
    "meta",
    "mod",
    "module",
    "move",
    "mut",
    "mutable",
    "namespace",
    "new",
    "nil",
    "noexcept",
    "noinline",
    "nointerpolation",
    "noperspective",
    "null",
    "nullptr",
    "of",
    "operator",
    "package",
    "packoffset",
    "partition",
    "pass",
    "patch",
    "pixelfragment",
    "precise",
    "precision",
    "premerge",
    "priv",
    "protected",
    "pub",
    "public",
    "readonly",
    "ref",
    "regardless",
    "register",
    "reinterpret_cast",
    "require",
    "resource",
    "restrict",
    "self",
    "set",
    "shared",
    "sizeof",
    "smooth",
    "snorm",
    "static",
    "static_assert",
    "static_cast",
    "std",
    "subroutine",
    "super",
    "target",
    "template",
    "this",
    "thread_local",
    "throw",
    "trait",
    "try",
    "type",
    "typedef",
    "typeid",
    "typename",
    "typeof",
    "union",
    "unless",
    "unorm",
    "unsafe",
    "unsized",
    "use",
    "using",
    "varying",
    "virtual",
    "volatile",
    "wgsl",
    "where",
    "with",
    "writeonly",
    "yield",
];

/// Por que `name` não serve como identificador WGSL, se não serve.
pub fn wgsl_name_problem(name: &str) -> Option<&'static str> {
    let name = name.strip_prefix("r#").unwrap_or(name);
    if KEYWORDS.contains(&name) {
        Some("é uma palavra-chave do WGSL")
    } else if RESERVED.contains(&name) {
        Some("é uma palavra reservada do WGSL/WESL")
    } else if name.starts_with("__") {
        Some("começa com `__`, o que o WGSL proíbe")
    } else if name == "_" {
        Some("`_` não é um identificador WGSL")
    } else {
        None
    }
}

/// Erro de compilação se `name` (um nome que vai para o shader) não for um identificador WGSL
/// válido. `what` descreve o nome nas mensagens (ex.: "o campo", "o nome do kernel").
pub fn check_wgsl_name(name: &str, span: Span, what: &str) -> syn::Result<()> {
    let Some(problem) = wgsl_name_problem(name) else {
        return Ok(());
    };
    let bare = name
        .strip_prefix("r#")
        .unwrap_or(name)
        .trim_start_matches('_');
    Err(syn::Error::new(
        span,
        format!(
            "{what} `{name}` vai para o shader, mas {problem}; renomeie (por exemplo, \
             `{bare}_` ou `is_{bare}`)"
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_words_are_rejected_with_a_rename_hint() {
        for w in ["active", "patch", "filter", "loop", "import", "self", "__x"] {
            assert!(wgsl_name_problem(w).is_some(), "{w}");
        }
        for ok in [
            "position",
            "velocity",
            "sample",
            "is_active",
            "active_",
            "_pad0",
        ] {
            assert!(wgsl_name_problem(ok).is_none(), "{ok}");
        }
        let e = check_wgsl_name("active", Span::call_site(), "o campo").unwrap_err();
        let msg = e.to_string();
        assert!(msg.contains("palavra reservada"), "{msg}");
        assert!(msg.contains("renomeie"), "{msg}");
        assert!(msg.contains("`active_`"), "{msg}");
    }
}
