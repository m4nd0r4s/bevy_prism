// bevy_prism::debug — shader values in the inspector (docs/phase-4-design.md §4.2).
//
// Registered by Prism as `embedded://bevy_prism/debug.wesl`. Always importable: without the
// `PRISM_DEBUG` def (`debug` feature off, or debug variant off) there is no binding and every
// function is a no-op, so user code does not change between debug and release.
//
//     import bevy_prism::debug;
//
//     // fragment (inside surface()): the template already called debug::begin_fragment(..)
//     if debug::is_selected() { debug::watch_vec3(0u, n); }
//
//     // compute
//     if debug::select_thread(gid) { debug::watch_vec4(0u, b.velocity); }
//     debug::watch_f32(1u, d);   // outside the if: only writes on the selected thread
//
// Buffer layout (32-bit words; mirrored in `prism_debug::layout`, which checks this file in a
// test): a 16-word header (the CPU rewrites it every frame), then `data`: 16 thread watch slots
// (5 words: kind + 4 values) and 16 fragment records.

const WATCH_SLOTS: u32 = 16u;
const WATCH_WORDS: u32 = 5u;
const RECORDS: u32 = 16u;
const RECORD_WORDS: u32 = 172u;
const THREAD_WATCH_BASE: u32 = 0u;
const RECORDS_BASE: u32 = 80u;
const NO_RECORD: u32 = 0xffffffffu;

// Bits of `header[2]` (what the CPU requested this frame).
const FLAG_PIXEL: u32 = 1u;
const FLAG_THREAD: u32 = 2u;
const FLAG_NAN: u32 = 4u;

// Watch slot kinds.
const KIND_F32: u32 = 1u;
const KIND_VEC2: u32 = 2u;
const KIND_VEC3: u32 = 3u;
const KIND_VEC4: u32 = 4u;
const KIND_U32: u32 = 5u;
const KIND_I32: u32 = 6u;

struct DebugBuffer {
    // 0,1: selected pixel; 2: FLAG_*; 3: frame; 4..8: viewport (f32 bits);
    // 8..11: selected thread; 11: reserved.
    header: array<u32, 12>,
    nan_count: atomic<u32>,
    nan_first: atomic<u32>,      // (y << 16) | x of the first pixel with NaN/Inf (atomicMin)
    count: atomic<u32>,          // fragments of the selected pixel (may exceed RECORDS)
    thread_hits: atomic<u32>,    // invocations that recognized themselves as the selected thread
    data: array<u32>,
}

@if(PRISM_DEBUG)
@group(constants::PRISM_DEBUG_GROUP) @binding(constants::PRISM_DEBUG_BINDING) var<storage, read_write> prism_debug_buffer: DebugBuffer;

// Record of the current fragment (NO_RECORD = not selected) and "this is the selected thread".
@if(PRISM_DEBUG)
var<private> prism_debug_record: u32 = 0xffffffffu;
@if(PRISM_DEBUG)
var<private> prism_debug_thread: bool = false;

// ---- NaN/Inf: by the exponent bits (does not rely on x != x, which the compiler may fold) ----

fn is_bad_f32(x: f32) -> bool {
    return (bitcast<u32>(x) & 0x7f800000u) == 0x7f800000u;
}

fn is_bad_vec2(v: vec2<f32>) -> bool {
    return is_bad_f32(v.x) || is_bad_f32(v.y);
}

fn is_bad_vec3(v: vec3<f32>) -> bool {
    return is_bad_f32(v.x) || is_bad_f32(v.y) || is_bad_f32(v.z);
}

fn is_bad_vec4(v: vec4<f32>) -> bool {
    return is_bad_vec3(v.xyz) || is_bad_f32(v.w);
}

// ---- raw writes ----

@if(PRISM_DEBUG)
fn put_u32(i: u32, v: u32) {
    prism_debug_buffer.data[i] = v;
}

@if(PRISM_DEBUG)
fn put_f32(i: u32, v: f32) {
    prism_debug_buffer.data[i] = bitcast<u32>(v);
}

@if(PRISM_DEBUG)
fn put_vec2(i: u32, v: vec2<f32>) {
    put_f32(i, v.x);
    put_f32(i + 1u, v.y);
}

@if(PRISM_DEBUG)
fn put_vec3(i: u32, v: vec3<f32>) {
    put_f32(i, v.x);
    put_f32(i + 1u, v.y);
    put_f32(i + 2u, v.z);
}

@if(PRISM_DEBUG)
fn put_vec4(i: u32, v: vec4<f32>) {
    put_vec3(i, v.xyz);
    put_f32(i + 3u, v.w);
}

@if(PRISM_DEBUG)
fn flags() -> u32 {
    return prism_debug_buffer.header[2];
}

@if(PRISM_DEBUG)
fn record_base() -> u32 {
    return RECORDS_BASE + prism_debug_record * RECORD_WORDS;
}

// ---- selection ----

// Called by the fragment template before surface(): marks the fragment if it is on the selected
// pixel (and in the same view) and reserves a record for it.
fn begin_fragment(frag_coord: vec4<f32>, viewport: vec4<f32>, material: u32, variant: u32, pass_id: u32) {
    @if(PRISM_DEBUG) {
        prism_debug_record = NO_RECORD;
        if (flags() & FLAG_PIXEL) == 0u {
            return;
        }
        let h = prism_debug_buffer.header;
        if any(vec2<u32>(frag_coord.xy) != vec2<u32>(h[0], h[1])) {
            return;
        }
        let vp = vec4<f32>(bitcast<f32>(h[4]), bitcast<f32>(h[5]), bitcast<f32>(h[6]), bitcast<f32>(h[7]));
        if any(vp != viewport) {
            return;
        }
        let i = atomicAdd(&prism_debug_buffer.count, 1u);
        if i >= RECORDS {
            return;
        }
        prism_debug_record = i;
        let b = record_base();
        put_u32(b, 1u);
        put_u32(b + 1u, material);
        put_u32(b + 2u, pass_id);
        put_u32(b + 4u, variant);
        put_vec4(b + 8u, frag_coord);
    }
}

// Is the current fragment the one on the pixel selected in the inspector?
fn is_selected() -> bool {
    @if(PRISM_DEBUG) {
        return prism_debug_record != NO_RECORD;
    }
    return false;
}

// Compares `gid` with the selected thread (only in the job being debugged) and stores the result
// for the following `watch_*` calls. Returns `true` on the selected thread.
fn select_thread(gid: vec3<u32>) -> bool {
    @if(PRISM_DEBUG) {
        let h = prism_debug_buffer.header;
        prism_debug_thread = (h[2] & FLAG_THREAD) != 0u && all(gid == vec3<u32>(h[8], h[9], h[10]));
        if prism_debug_thread {
            atomicAdd(&prism_debug_buffer.thread_hits, 1u);
        }
        return prism_debug_thread;
    }
    return false;
}

// Result of this invocation's last `select_thread`.
fn is_selected_thread() -> bool {
    @if(PRISM_DEBUG) {
        return prism_debug_thread;
    }
    return false;
}

// ---- watch: one function per type (WGSL has no overloading) ----

@if(PRISM_DEBUG)
fn watch_raw(slot: u32, kind: u32, v: vec4<u32>) {
    if slot >= WATCH_SLOTS {
        return;
    }
    var b: u32;
    if prism_debug_record != NO_RECORD {
        b = record_base() + 92u + slot * WATCH_WORDS;
    } else if prism_debug_thread {
        b = THREAD_WATCH_BASE + slot * WATCH_WORDS;
    } else {
        return;
    }
    put_u32(b, kind);
    put_u32(b + 1u, v.x);
    put_u32(b + 2u, v.y);
    put_u32(b + 3u, v.z);
    put_u32(b + 4u, v.w);
}

fn watch_f32(slot: u32, v: f32) {
    @if(PRISM_DEBUG)
    watch_raw(slot, KIND_F32, vec4<u32>(bitcast<u32>(v), 0u, 0u, 0u));
}

fn watch_vec2(slot: u32, v: vec2<f32>) {
    @if(PRISM_DEBUG)
    watch_raw(slot, KIND_VEC2, vec4<u32>(bitcast<vec2<u32>>(v), 0u, 0u));
}

fn watch_vec3(slot: u32, v: vec3<f32>) {
    @if(PRISM_DEBUG)
    watch_raw(slot, KIND_VEC3, vec4<u32>(bitcast<vec3<u32>>(v), 0u));
}

fn watch_vec4(slot: u32, v: vec4<f32>) {
    @if(PRISM_DEBUG)
    watch_raw(slot, KIND_VEC4, bitcast<vec4<u32>>(v));
}

fn watch_u32(slot: u32, v: u32) {
    @if(PRISM_DEBUG)
    watch_raw(slot, KIND_U32, vec4<u32>(v, 0u, 0u, 0u));
}

fn watch_i32(slot: u32, v: i32) {
    @if(PRISM_DEBUG)
    watch_raw(slot, KIND_I32, vec4<u32>(bitcast<u32>(v), 0u, 0u, 0u));
}

// ---- NaN/Inf: count and first pixel ----

// Is the detector on this frame (F6)?
fn nan_detector_on() -> bool {
    @if(PRISM_DEBUG) {
        return (flags() & FLAG_NAN) != 0u;
    }
    return false;
}

// Counts a pixel with NaN/Inf and keeps the first one (lowest y, then lowest x).
fn report_nan(frag_coord: vec4<f32>) {
    @if(PRISM_DEBUG) {
        let p = vec2<u32>(frag_coord.xy);
        atomicAdd(&prism_debug_buffer.nan_count, 1u);
        atomicMin(&prism_debug_buffer.nan_first, (min(p.y, 0xffffu) << 16u) | min(p.x, 0xffffu));
    }
}
