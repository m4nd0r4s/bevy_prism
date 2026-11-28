// bevy_prism::debug — valores do shader no inspector (docs/phase-4-design.md §4.2).
//
// Registrado pelo Prism como `embedded://bevy_prism/debug.wesl`. Sempre importável: sem o def
// `PRISM_DEBUG` (feature `debug` desligada, ou variante de debug desligada) não há binding e
// todas as funções são no-op, então o código do usuário não muda entre debug e release.
//
//     import bevy_prism::debug;
//
//     // fragment (dentro de surface()): o template já chamou debug::begin_fragment(..)
//     if debug::is_selected() { debug::watch_vec3(0u, n); }
//
//     // compute
//     if debug::select_thread(gid) { debug::watch_vec4(0u, b.velocity); }
//     debug::watch_f32(1u, d);   // fora do if: só grava na thread escolhida
//
// Layout do buffer (palavras de 32 bits; espelhado em `prism_debug::layout`, que confere este
// arquivo num teste): cabeçalho de 16 palavras (a CPU o reescreve a cada frame), depois `data`:
// 16 slots de watch da thread (5 palavras: tipo + 4 valores) e 16 registros de fragmento.

const WATCH_SLOTS: u32 = 16u;
const WATCH_WORDS: u32 = 5u;
const RECORDS: u32 = 16u;
const RECORD_WORDS: u32 = 172u;
const THREAD_WATCH_BASE: u32 = 0u;
const RECORDS_BASE: u32 = 80u;
const NO_RECORD: u32 = 0xffffffffu;

// Bits de `header[2]` (o que a CPU pediu neste frame).
const FLAG_PIXEL: u32 = 1u;
const FLAG_THREAD: u32 = 2u;
const FLAG_NAN: u32 = 4u;

// Tipos dos slots de watch.
const KIND_F32: u32 = 1u;
const KIND_VEC2: u32 = 2u;
const KIND_VEC3: u32 = 3u;
const KIND_VEC4: u32 = 4u;
const KIND_U32: u32 = 5u;
const KIND_I32: u32 = 6u;

struct DebugBuffer {
    // 0,1: pixel escolhido; 2: FLAG_*; 3: frame; 4..8: viewport (bits de f32);
    // 8..11: thread escolhida; 11: reservado.
    header: array<u32, 12>,
    nan_count: atomic<u32>,
    nan_first: atomic<u32>,      // (y << 16) | x do primeiro pixel com NaN/Inf (atomicMin)
    count: atomic<u32>,          // fragmentos do pixel escolhido (pode passar de RECORDS)
    thread_hits: atomic<u32>,    // invocações que se reconheceram como a thread escolhida
    data: array<u32>,
}

@if(PRISM_DEBUG)
@group(constants::PRISM_DEBUG_GROUP) @binding(constants::PRISM_DEBUG_BINDING) var<storage, read_write> prism_debug_buffer: DebugBuffer;

// Registro do fragmento atual (NO_RECORD = não selecionado) e "esta é a thread escolhida".
@if(PRISM_DEBUG)
var<private> prism_debug_record: u32 = 0xffffffffu;
@if(PRISM_DEBUG)
var<private> prism_debug_thread: bool = false;

// ---- NaN/Inf: pelos bits do expoente (não depende de x != x, que o compilador pode dobrar) ----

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

// ---- escrita crua ----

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

// ---- seleção ----

// Chamado pelo template de fragment antes de surface(): marca o fragmento se ele está no pixel
// escolhido (e na mesma view) e reserva um registro para ele.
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

// O fragmento atual é o do pixel escolhido no inspetor?
fn is_selected() -> bool {
    @if(PRISM_DEBUG) {
        return prism_debug_record != NO_RECORD;
    }
    return false;
}

// Compara `gid` com a thread escolhida (só no job em debug) e guarda o resultado para os
// `watch_*` seguintes. Devolve `true` na thread escolhida.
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

// Resultado do último `select_thread` desta invocação.
fn is_selected_thread() -> bool {
    @if(PRISM_DEBUG) {
        return prism_debug_thread;
    }
    return false;
}

// ---- watch: uma função por tipo (WGSL não tem sobrecarga) ----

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

// ---- NaN/Inf: contagem e primeiro pixel ----

// Detector ligado neste frame (F6)?
fn nan_detector_on() -> bool {
    @if(PRISM_DEBUG) {
        return (flags() & FLAG_NAN) != 0u;
    }
    return false;
}

// Conta um pixel com NaN/Inf e guarda o primeiro (menor y, depois menor x).
fn report_nan(frag_coord: vec4<f32>) {
    @if(PRISM_DEBUG) {
        let p = vec2<u32>(frag_coord.xy);
        atomicAdd(&prism_debug_buffer.nan_count, 1u);
        atomicMin(&prism_debug_buffer.nan_first, (min(p.y, 0xffffu) << 16u) | min(p.x, 0xffffu));
    }
}
