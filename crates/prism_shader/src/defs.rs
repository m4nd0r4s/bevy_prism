//! Valores Rust que viram `shader_defs` (usado pelo `#[variant]` do `#[derive(Kernel)]` e pelos
//! enums `#[derive(GpuType)]`).

use prism_bevy_compat::shader::ShaderDefVal;

/// Tipo que pode ser convertido em `shader_defs` para um nome dado.
///
/// - `bool` → `ShaderDefVal::Bool(NOME, v)`: use `@if(NOME)` no WESL.
/// - `u32`/`i32` → `ShaderDefVal::UInt/Int(NOME, v)`: use `constants::NOME` (e `@if(NOME)`
///   é verdadeiro).
/// - enums `#[derive(GpuType)]` → `UInt(NOME, discriminante)` + um `Bool(NOME_VARIANTE, ..)`
///   por variante (só a atual é `true`): use `@if(NOME_VARIANTE)` ou
///   `constants::NOME == Enum_Variante`.
pub trait ShaderDefSource {
    /// Acrescenta a `out` os defs deste valor com o nome `name` (já em maiúsculas).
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

/// Converte `snake_case`/`CamelCase` em `UPPER_SNAKE_CASE` (nome de shader def).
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
