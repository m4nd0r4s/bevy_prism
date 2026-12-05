//! Variable names: from the label when there is one, else from the op, never clashing with a
//! keyword, a builtin or something the generated module itself uses.

use std::collections::HashSet;

/// WGSL keywords and reserved words, builtin functions and types, and the names the contract
/// and the generated module introduce. A variable never takes one of them.
const RESERVED: &[&str] = &[
    // Keywords.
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
    // Reserved words (the WGSL list, and `target`, which WESL reserves).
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
    // Types.
    "bool",
    "f16",
    "f32",
    "i32",
    "u32",
    "vec2",
    "vec3",
    "vec4",
    "mat2x2",
    "mat2x3",
    "mat2x4",
    "mat3x2",
    "mat3x3",
    "mat3x4",
    "mat4x2",
    "mat4x3",
    "mat4x4",
    "array",
    "atomic",
    "ptr",
    "sampler",
    "sampler_comparison",
    "texture_1d",
    "texture_2d",
    "texture_2d_array",
    "texture_3d",
    "texture_cube",
    "texture_cube_array",
    "texture_multisampled_2d",
    "vec2f",
    "vec3f",
    "vec4f",
    "vec2i",
    "vec3i",
    "vec4i",
    "vec2u",
    "vec3u",
    "vec4u",
    "mat2x2f",
    "mat3x3f",
    "mat4x4f",
    // Builtin functions.
    "abs",
    "acos",
    "acosh",
    "all",
    "any",
    "arrayLength",
    "asin",
    "asinh",
    "atan",
    "atan2",
    "atanh",
    "bitcast",
    "ceil",
    "clamp",
    "cos",
    "cosh",
    "countLeadingZeros",
    "countOneBits",
    "countTrailingZeros",
    "cross",
    "degrees",
    "determinant",
    "distance",
    "dot",
    "dpdx",
    "dpdy",
    "exp",
    "exp2",
    "extractBits",
    "faceForward",
    "firstLeadingBit",
    "firstTrailingBit",
    "floor",
    "fma",
    "fract",
    "frexp",
    "fwidth",
    "insertBits",
    "inverseSqrt",
    "ldexp",
    "length",
    "log",
    "log2",
    "max",
    "min",
    "mix",
    "modf",
    "normalize",
    "pow",
    "quantizeToF16",
    "radians",
    "reflect",
    "refract",
    "reverseBits",
    "round",
    "saturate",
    "select",
    "sign",
    "sin",
    "sinh",
    "smoothstep",
    "sqrt",
    "step",
    "tan",
    "tanh",
    "transpose",
    "trunc",
    "textureSample",
    "textureSampleLevel",
    "textureSampleBias",
    "textureSampleGrad",
    "textureLoad",
    "textureDimensions",
    "textureStore",
    // The surface contract and what the generated module uses.
    "in",
    "s",
    "o",
    "v",
    "l",
    "a",
    "LightInput",
    "AmbientInput",
    "Surface",
    "SurfaceInput",
    "VertexInput",
    "VertexOut",
    "Varyings",
    "default_surface",
    "default_vertex",
    "local_to_world",
    "local_to_world_normal",
    "local_to_world_tangent",
    "NORMAL_SPACE_WORLD",
    "NORMAL_SPACE_TANGENT",
    "params",
    "prism_generated",
    "bevy_prism",
    "surface",
    "vertex",
    "light",
    "ambient",
];

/// `true` for a WGSL/WESL identifier a variable may have (no `__` prefix, not a lone `_`).
pub(crate) fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s != "_"
        && !s.starts_with("__")
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `true` for a name a variable or a parameter must not take: a WGSL keyword, reserved word,
/// type or builtin, or something the generated module itself uses.
pub(crate) fn is_reserved(s: &str) -> bool {
    RESERVED.contains(&s)
}

/// A label as a variable name: kept when it is an identifier, else lower-cased with every run of
/// other characters as one `_` (`Wet Grade` is `wet_grade`).
pub(crate) fn sanitize(label: &str) -> Option<String> {
    if is_ident(label) {
        return Some(label.to_string());
    }
    let mut out = String::new();
    for c in label.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let out = out.trim_matches('_').to_string();
    let out = if out.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{out}")
    } else {
        out
    };
    (!out.is_empty() && is_ident(&out)).then_some(out)
}

/// The names taken in one function (and the ones nobody may take).
pub(crate) struct Names {
    used: HashSet<String>,
    extra: HashSet<String>,
}

impl Names {
    /// `extra`: names this module imports or defines (a variable must not shadow them).
    pub(crate) fn new(extra: impl IntoIterator<Item = String>) -> Self {
        Self {
            used: HashSet::new(),
            extra: extra.into_iter().collect(),
        }
    }

    fn taken(&self, n: &str) -> bool {
        self.used.contains(n) || self.extra.contains(n) || RESERVED.contains(&n)
    }

    /// The names handed out so far, sorted.
    pub(crate) fn used_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.used.iter().cloned().collect();
        v.sort();
        v
    }

    /// A free name from `base`: `base`, `base_2`, `base_3`, ..
    pub(crate) fn fresh(&mut self, base: &str) -> String {
        let base = sanitize(base).unwrap_or_else(|| "value".to_string());
        let mut name = base.clone();
        let mut k = 2;
        while self.taken(&name) {
            name = format!("{base}_{k}");
            k += 1;
        }
        self.used.insert(name.clone());
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_become_names() {
        assert_eq!(sanitize("breakup").as_deref(), Some("breakup"));
        assert_eq!(sanitize("Wet Grade").as_deref(), Some("wet_grade"));
        assert_eq!(sanitize("3d noise").as_deref(), Some("_3d_noise"));
        assert_eq!(sanitize("  ").as_deref(), None);
        assert_eq!(sanitize("__x").as_deref(), Some("x"));
    }

    #[test]
    fn clashes_get_a_suffix() {
        let mut n = Names::new(["fbm3".to_string()]);
        assert_eq!(n.fresh("moss"), "moss");
        assert_eq!(n.fresh("moss"), "moss_2");
        assert_eq!(n.fresh("target"), "target_2");
        assert_eq!(n.fresh("mix"), "mix_2");
        assert_eq!(n.fresh("fbm3"), "fbm3_2");
        assert_eq!(n.fresh("in"), "in_2");
    }
}
