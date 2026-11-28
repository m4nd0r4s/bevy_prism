//! Identifiers that become names in WGSL/WESL (`GpuType` fields, kernel and material bindings,
//! module names) cannot be reserved words (prism-3xc.8).
//!
//! Without this check, an `active` field compiles in Rust and only breaks the shader at runtime
//! (Phase 2: the fluid; Phase 3: `patch` in the grass).

use proc_macro2::Span;

/// WGSL keywords (WGSL spec, "Keyword Summary").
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

/// WGSL reserved words (WGSL spec, "Reserved Words") plus WESL's (`import`, `as`, `package`,
/// `super`, `self`, already included).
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

/// Why `name` cannot be used as a WGSL identifier, if it cannot.
pub fn wgsl_name_problem(name: &str) -> Option<&'static str> {
    let name = name.strip_prefix("r#").unwrap_or(name);
    if KEYWORDS.contains(&name) {
        Some("it is a WGSL keyword")
    } else if RESERVED.contains(&name) {
        Some("it is a WGSL/WESL reserved word")
    } else if name.starts_with("__") {
        Some("it starts with `__`, which WGSL forbids")
    } else if name == "_" {
        Some("`_` is not a WGSL identifier")
    } else {
        None
    }
}

/// Compile error if `name` (a name that goes to the shader) is not a valid WGSL identifier.
/// `what` describes the name in messages (e.g. "the field", "the kernel name").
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
            "{what} `{name}` goes to the shader, but {problem}; rename it (e.g. `{bare}_` or \
             `is_{bare}`)"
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
        let e = check_wgsl_name("active", Span::call_site(), "the field").unwrap_err();
        let msg = e.to_string();
        assert_eq!(
            msg,
            "the field `active` goes to the shader, but it is a WGSL/WESL reserved word; \
             rename it (e.g. `active_` or `is_active`)"
        );
        assert!(msg.contains("`active_`"), "{msg}");
    }
}
