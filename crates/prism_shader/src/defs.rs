//! Rust values that become `shader_defs` (used by `#[variant]` in `#[derive(Kernel)]` and by
//! `#[derive(GpuType)]` enums).

use prism_bevy_compat::shader::ShaderDefVal;

/// A type that can be converted into `shader_defs` for a given name.
///
/// - `bool` → `ShaderDefVal::Bool(NAME, v)`: use `@if(NAME)` in WESL.
/// - `u32`/`i32` → `ShaderDefVal::UInt/Int(NAME, v)`: use `constants::NAME` (and `@if(NAME)`
///   is true).
/// - `#[derive(GpuType)]` enums → `UInt(NAME, discriminant)` + one `Bool(NAME_VARIANT, ..)`
///   per variant (only the current one is `true`): use `@if(NAME_VARIANT)` or
///   `constants::NAME == Enum_Variant`.
pub trait ShaderDefSource {
    /// Appends this value's defs to `out` under the name `name` (already uppercase).
    fn push_shader_defs(&self, name: &str, out: &mut Vec<ShaderDefVal>);
}

impl ShaderDefSource for bool {
    fn push_shader_defs(&self, name: &str, out: &mut Vec<ShaderDefVal>) {
        out.push(ShaderDefVal::Bool(name.to_string().into(), *self));
    }
}

impl ShaderDefSource for u32 {
    fn push_shader_defs(&self, name: &str, out: &mut Vec<ShaderDefVal>) {
        out.push(ShaderDefVal::UInt(name.to_string().into(), *self));
    }
}

impl ShaderDefSource for i32 {
    fn push_shader_defs(&self, name: &str, out: &mut Vec<ShaderDefVal>) {
        out.push(ShaderDefVal::Int(name.to_string().into(), *self));
    }
}

/// Converts `snake_case`/`CamelCase` to `UPPER_SNAKE_CASE` (a shader def name).
pub fn shader_def_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    let mut prev_lower = false;
    for c in name.chars() {
        if c.is_ascii_uppercase() && prev_lower {
            out.push('_');
        }
        prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        out.push(c.to_ascii_uppercase());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(shader_def_name("use_obstacles"), "USE_OBSTACLES");
        assert_eq!(shader_def_name("FastMode"), "FAST_MODE");
        assert_eq!(shader_def_name("mode2"), "MODE2");
    }

    #[test]
    fn bool_and_ints() {
        let mut v = Vec::new();
        true.push_shader_defs("A", &mut v);
        3u32.push_shader_defs("B", &mut v);
        (-1i32).push_shader_defs("C", &mut v);
        assert_eq!(
            v,
            [
                ShaderDefVal::Bool("A".into(), true),
                ShaderDefVal::UInt("B".into(), 3),
                ShaderDefVal::Int("C".into(), -1)
            ]
        );
    }
}
