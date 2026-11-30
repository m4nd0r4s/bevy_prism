//! Layout of the debug buffer (32-bit words), mirroring the constants of `src/wesl/debug.wesl`
//! and the offsets of `src/wesl/debug_surface.wesl` (a test checks them).

/// Header words (12 written by the CPU + 4 atomics).
pub const HEADER_WORDS: usize = 16;
/// `watch_*` slots (per thread and per fragment record).
pub const WATCH_SLOTS: usize = 16;
/// Words per watch slot (kind + 4 values).
pub const WATCH_WORDS: usize = 5;
/// Fragment records of the selected pixel.
pub const RECORDS: usize = 16;
/// Words per fragment record.
pub const RECORD_WORDS: usize = 172;
/// Start of the thread's watch slots in `data`.
pub const THREAD_WATCH_BASE: usize = 0;
/// Start of the records in `data`.
pub const RECORDS_BASE: usize = 80;
/// Start of the watch slots inside a record.
pub const RECORD_WATCH: usize = 92;
/// Total buffer size, in words.
pub const BUFFER_WORDS: usize = HEADER_WORDS + RECORDS_BASE + RECORDS * RECORD_WORDS;

/// `header[2]`: pixel inspector on.
pub const FLAG_PIXEL: u32 = 1;
/// `header[2]`: thread inspector on.
pub const FLAG_THREAD: u32 = 2;
/// `header[2]`: NaN/Inf detector on.
pub const FLAG_NAN: u32 = 4;

/// Header words (indices into the whole buffer).
pub mod header {
    /// Selected pixel (x, y).
    pub const SELECTED: usize = 0;
    /// `FLAG_*`.
    pub const FLAGS: usize = 2;
    /// Main-world `FrameCount` that wrote the header.
    pub const FRAME: usize = 3;
    /// Viewport of the selected camera (`f32` bits: x, y, w, h).
    pub const VIEWPORT: usize = 4;
    /// Selected thread (x, y, z).
    pub const THREAD: usize = 8;
    /// Counter of fragments/pixels with NaN/Inf (atomic).
    pub const NAN_COUNT: usize = 12;
    /// First pixel with NaN/Inf, `(y << 16) | x` (atomic, `0xffff_ffff` = none).
    pub const NAN_FIRST: usize = 13;
    /// Fragments that landed on the selected pixel (atomic; may exceed `RECORDS`).
    pub const COUNT: usize = 14;
    /// Invocations that recognized themselves as the selected thread (atomic).
    pub const THREAD_HITS: usize = 15;
}

/// Offsets inside a fragment record (`debug_surface::record_pixel`).
pub mod record {
    /// 0 empty, 1 started (`begin_fragment`), 2 complete (`record_pixel`).
    pub const STATE: usize = 0;
    /// Material id (`prism_debug::name_id` of the name).
    pub const MATERIAL: usize = 1;
    /// 0 forward, 1 deferred (G-buffer), 2 `SurfaceMaterial2d`, 3 `SpriteSurface`.
    pub const PASS: usize = 2;
    /// Bit 0: front-facing; bit 1: `lit` valid.
    pub const FLAGS: usize = 3;
    /// Variant id (hash of the pipeline key).
    pub const VARIANT: usize = 4;
    /// `@builtin(position)`.
    pub const FRAG_COORD: usize = 8;
    /// Start of the `SurfaceInput`.
    pub const INPUT: usize = 12;
    /// Start of the `Surface`.
    pub const SURFACE: usize = 44;
    /// `N` (final normal).
    pub const N: usize = 72;
    /// `V`.
    pub const V: usize = 75;
    /// `diffuse_occlusion`.
    pub const DIFFUSE_OCCLUSION: usize = 78;
    /// Lit color before the main pass's post-processing.
    pub const LIT: usize = 81;
    /// Final fragment color.
    pub const OUT: usize = 85;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wesl_const(src: &str, name: &str) -> usize {
        let line = src
            .lines()
            .find(|l| l.starts_with(&format!("const {name}: u32 = ")))
            .unwrap_or_else(|| panic!("missing `const {name}` in debug.wesl"));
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
        // The 2D fragments write the same record (`debug_surface2d.wesl`).
        let s2 = crate::DEBUG_SURFACE2D_WESL;
        for (off, what) in [
            (record::INPUT, "vec3<f32>(world_position"),
            (record::INPUT + 30, "time);"),
            (record::SURFACE, "color);"),
            (record::SURFACE + 3, "alpha);"),
            (record::SURFACE + 11, "emissive);"),
            (record::SURFACE + 24, "custom);"),
            (record::LIT, "lit);"),
            (record::OUT, "out);"),
        ] {
            assert!(
                s2.contains(&format!("(b + {off}u, {what}")),
                "offset {off} of `{what}` does not match debug_surface2d.wesl"
            );
        }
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
                "offset {off} of `{what}` does not match debug_surface.wesl"
            );
        }
    }
}
