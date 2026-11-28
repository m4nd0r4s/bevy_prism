//! Layout do buffer de debug (palavras de 32 bits), espelho das constantes de
//! `src/wesl/debug.wesl` e dos offsets de `src/wesl/debug_surface.wesl` (um teste confere).

/// Palavras do cabeçalho (12 escritas pela CPU + 4 atômicos).
pub const HEADER_WORDS: usize = 16;
/// Slots de `watch_*` (por thread e por registro de fragmento).
pub const WATCH_SLOTS: usize = 16;
/// Palavras por slot de watch (tipo + 4 valores).
pub const WATCH_WORDS: usize = 5;
/// Registros de fragmento do pixel escolhido.
pub const RECORDS: usize = 16;
/// Palavras por registro de fragmento.
pub const RECORD_WORDS: usize = 172;
/// Início dos slots de watch da thread em `data`.
pub const THREAD_WATCH_BASE: usize = 0;
/// Início dos registros em `data`.
pub const RECORDS_BASE: usize = 80;
/// Início dos slots de watch dentro de um registro.
pub const RECORD_WATCH: usize = 92;
/// Tamanho total do buffer, em palavras.
pub const BUFFER_WORDS: usize = HEADER_WORDS + RECORDS_BASE + RECORDS * RECORD_WORDS;

/// `header[2]`: inspetor de pixel ligado.
pub const FLAG_PIXEL: u32 = 1;
/// `header[2]`: inspetor de thread ligado.
pub const FLAG_THREAD: u32 = 2;
/// `header[2]`: detector de NaN/Inf ligado.
pub const FLAG_NAN: u32 = 4;

/// Palavras do cabeçalho (índices no buffer inteiro).
pub mod header {
    /// Pixel escolhido (x, y).
    pub const SELECTED: usize = 0;
    /// `FLAG_*`.
    pub const FLAGS: usize = 2;
    /// `FrameCount` do main world que escreveu o cabeçalho.
    pub const FRAME: usize = 3;
    /// Viewport da câmera escolhida (bits de `f32`: x, y, w, h).
    pub const VIEWPORT: usize = 4;
    /// Thread escolhida (x, y, z).
    pub const THREAD: usize = 8;
    /// Contador de fragmentos/pixels com NaN/Inf (atômico).
    pub const NAN_COUNT: usize = 12;
    /// Primeiro pixel com NaN/Inf, `(y << 16) | x` (atômico, `0xffff_ffff` = nenhum).
    pub const NAN_FIRST: usize = 13;
    /// Fragmentos que caíram no pixel escolhido (atômico; pode passar de `RECORDS`).
    pub const COUNT: usize = 14;
    /// Invocações que se reconheceram como a thread escolhida (atômico).
    pub const THREAD_HITS: usize = 15;
}

/// Offsets dentro de um registro de fragmento (`debug_surface::record_pixel`).
pub mod record {
    /// 0 vazio, 1 começado (`begin_fragment`), 2 completo (`record_pixel`).
    pub const STATE: usize = 0;
    /// Id do material (`prism_debug::name_id` do nome).
    pub const MATERIAL: usize = 1;
    /// 0 forward, 1 deferred (G-buffer).
    pub const PASS: usize = 2;
    /// Bit 0: frente; bit 1: `lit` válido.
    pub const FLAGS: usize = 3;
    /// Id da variante (hash da chave do pipeline).
    pub const VARIANT: usize = 4;
    /// `@builtin(position)`.
    pub const FRAG_COORD: usize = 8;
    /// Início do `SurfaceInput`.
    pub const INPUT: usize = 12;
    /// Início do `Surface`.
    pub const SURFACE: usize = 44;
    /// `N` (normal final).
    pub const N: usize = 72;
    /// `V`.
    pub const V: usize = 75;
    /// `diffuse_occlusion`.
    pub const DIFFUSE_OCCLUSION: usize = 78;
    /// Cor iluminada antes do pós-processamento do main pass.
    pub const LIT: usize = 81;
    /// Cor final do fragmento.
    pub const OUT: usize = 85;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wesl_const(src: &str, name: &str) -> usize {
        let line = src
            .lines()
            .find(|l| l.starts_with(&format!("const {name}: u32 = ")))
            .unwrap_or_else(|| panic!("falta `const {name}` no debug.wesl"));
        let v = line
            .split('=')
            .nth(1)
            .unwrap()
            .trim()
            .trim_end_matches(';')
            .trim_end_matches('u');
        v.parse().unwrap()
    }

    #[test]
    fn wesl_matches_rust() {
        let src = crate::DEBUG_WESL;
        assert_eq!(wesl_const(src, "WATCH_SLOTS"), WATCH_SLOTS);
        assert_eq!(wesl_const(src, "WATCH_WORDS"), WATCH_WORDS);
        assert_eq!(wesl_const(src, "RECORDS"), RECORDS);
        assert_eq!(wesl_const(src, "RECORD_WORDS"), RECORD_WORDS);
        assert_eq!(wesl_const(src, "THREAD_WATCH_BASE"), THREAD_WATCH_BASE);
        assert_eq!(wesl_const(src, "RECORDS_BASE"), RECORDS_BASE);
        assert_eq!(wesl_const(src, "FLAG_PIXEL") as u32, FLAG_PIXEL);
        assert_eq!(wesl_const(src, "FLAG_THREAD") as u32, FLAG_THREAD);
        assert_eq!(wesl_const(src, "FLAG_NAN") as u32, FLAG_NAN);
        assert!(src.contains(&format!("record_base() + {RECORD_WATCH}u + slot")));
        const { assert!(RECORD_WATCH + WATCH_SLOTS * WATCH_WORDS <= RECORD_WORDS) };
        const { assert!(record::OUT + 4 <= RECORD_WATCH) };
        let s = crate::DEBUG_SURFACE_WESL;
        for (off, what) in [
            (record::INPUT, "sin.world_position"),
            (record::INPUT + 30, "sin.time"),
            (record::SURFACE, "s.base_color"),
            (record::SURFACE + 24, "s.custom"),
            (record::N, "n);"),
            (record::LIT, "lit);"),
            (record::OUT, "out);"),
        ] {
            assert!(
                s.contains(&format!("(b + {off}u, {what}")),
                "offset {off} de `{what}` não bate com o debug_surface.wesl"
            );
        }
    }
}
