# Spike G — `GpuType`: Rust layout == WGSL layout over `ShaderBuffer` (bytemuck)

Bevy 0.20.1 · macOS / Metal (Apple M4 Pro) · 2026-11-24

## Questions

1. Can a proc-macro guarantee that a struct's `#[repr(C)]` layout is the same as the WGSL layout, even without knowing the size of external types like `Vec3`? Can it produce a compile error when it isn't, and insert padding when `auto_pad` is enabled?
2. Does the result survive a real round-trip through the GPU? The path is `ShaderBuffer::from(Vec<T>)` → compute → `Readback`, with a byte-by-byte comparison.
3. How does this coexist with `ShaderType`/encase, which Bevy 0.20 still uses in some places?

## What was done

| File | Contents |
|---|---|
| `spikes/spike_g_gputype_derive/src/lib.rs` | proc-macros `#[derive(GpuType)]` (helper `#[gpu(module, uniform)]`) and `#[gpu_type(module, auto_pad, uniform)]` |
| `spikes/spike_g_gputype/src/lib.rs` | runtime: `GpuLayout` trait, `struct_layout` (`const fn`, WGSL storage and uniform rules), `check_layout` (messages formatted in `const`), and the `struct_decl` WESL generator |
| `spikes/spike_g_gputype/src/main.rs` | GPU demo: 7 cases, a negative control, and a comparison with encase |
| `spikes/spike_g_gputype/examples/compile_fail.rs` | deliberately wrong cases, each behind a `compile_fail_*` feature |

Commands (from `spikes/`):

```sh
cargo run -p spike_g_gputype                                   # GPU round-trip → PASS/FAIL, exit code 0/1
cargo build -p spike_g_gputype --example compile_fail --features compile_fail_vec3
cargo build -p spike_g_gputype --example compile_fail --features compile_fail_mat3
cargo build -p spike_g_gputype --example compile_fail --features compile_fail_array_vec3
cargo build -p spike_g_gputype --example compile_fail --features compile_fail_uniform_array
cargo build -p spike_g_gputype --example compile_fail --features compile_fail_f64
```

### Design

The macro doesn't know that `Vec3` is 12 bytes with align 16. So **all the layout arithmetic is done in `const`**, from associated consts:

```rust
pub unsafe trait GpuLayout: bytemuck::Pod {
    const SIZE: usize;        // = size_of::<Self>() (const assert in each impl)
    const WGSL_SIZE: usize;   // natural size of the WGSL type (≠ SIZE only for Vec3A: 16 vs 12)
    const ALIGN: usize;       // WGSL AlignOf (>= Rust align_of, checked)
    const KIND: GpuKind;      // Scalar/Vector/Matrix/Array/Struct
    const UNIFORM_OK: bool;   // may go into var<uniform>
    const ARRAY_STRIDE: usize = 0;
    fn wgsl_type() -> String; // "vec3<f32>", "array<Boid, 4>", "Boid"
    fn collect_structs(out: &mut Vec<(String, String)>) {}   // WESL module dependencies
}
```

- The trait is implemented by hand for `f32/u32/i32`, `Vec2/3/4`, `Vec3A`, `UVec*/IVec*`, `Mat3A`, `Mat4`, and `LinearRgba` (as `vec4<f32>`).
- The generic impl for `[T; N]` does a post-monomorphization assert: `size_of::<T>() == roundUp(AlignOf(T), SizeOf(T))`.
- The derive generates the impl for structs.
- `#[diagnostic::on_unimplemented]` explains which types are supported.
- **A `derive` can't rewrite the struct**, so `auto_pad` is an **attribute**: `#[gpu_type(auto_pad)]`.
  - That attribute adds `#[repr(C)]` and `#[gpu(pad)] _padN: [u32; __PRISM_LAYOUT_X.pad_before[N] / 4]` fields. The padding size is a `const` expression over the WGSL layout, computed with the trait's consts.
  - It then applies `#[derive(GpuType)]` to the already-rewritten struct.
  - The pads are private, so the attribute also generates `const fn new(fields…)`.
- The derive generates a `const _: () = { … }` with:
  - `struct_layout([FieldInfo::of::<T>()…], uniform)`, which follows the WGSL spec rules. In `uniform`, struct and array members align to 16, and the member after a struct sits at `roundUp(16, SizeOf)`.
  - `check_layout(...)`, which compares against the real `offset_of!`/`size_of` and against the sum of the fields' `size_of`, so there's no implicit padding, which would make `Pod` unsound. If it fails, it does `panic!("{}", msg)`. **The message is built in `const`, with numbers**, using a `[u8; 1024]` buffer and `str::from_utf8`.
  - `unsafe impl Pod/Zeroable`, which is sound because the checks above passed.
  - `impl GpuLayout`, `WESL_MODULE`, `GPU_LAYOUT`, `wgsl_struct()`, and `wesl_module()`.
- **WESL generator.** It first computes the natural WGSL layout of the real fields; the pads don't appear, because they become implicit padding.
  - It only emits `@size(n)` on the previous member when the target offset is larger than the natural one.
  - It emits `@size` on the last member when the struct size differs.
  - It emits `@align(16)` on struct/array members of `uniform` structs.

## Result

### 1. Compile-time validation and generation: ✅

The compile error points at the field, shows the numbers, and suggests fixes. Without `auto_pad`: `Vec3, Vec3, u32` with `#[derive(GpuType)] #[repr(C)]`:

```
error[E0080]: evaluation panicked: GpuType `Boid`: field `velocity` is at Rust offset 12, but the WGSL (storage) layout
requires offset 16 (AlignOf = 16, SizeOf = 12). Suggestions: use Vec3A instead of Vec3, reorder the fields (vec3 followed
by a scalar), or replace #[derive(GpuType)] with #[gpu_type(auto_pad)] to insert padding.
  --> spike_g_gputype/examples/compile_fail.rs:12:10
12 | #[derive(GpuType, Clone, Copy)]
   |          ^^^^^^^ evaluation of `_` failed here
```

`Mat3` gives a syntactic error from the macro, with a span on the type:

```
error: GpuType: glam::Mat3 is 36 bytes (3×packed vec3), but mat3x3<f32> in WGSL is 48 (each column is a vec3 with stride 16). Use Mat3A.
25 |     pub basis: Mat3,
   |                ^^^^
```

`[Vec3; 4]` fails the generic impl's assert. The message is clear, but it comes with 3 "erroneous constant encountered" notes:

```
error[E0080]: evaluation panicked: GpuType: [T; N] with a Rust stride (size_of::<T>()) different from the WGSL stride
roundUp(AlignOf(T), SizeOf(T)). E.g.: [Vec3; N] has stride 12 in Rust and 16 in WGSL. Use [Vec3A; N] or [Vec4; N].
    = note: evaluation of `<[bevy::bevy_math::Vec3; 4] as spike_g_gputype::GpuLayout>::SIZE` failed here
```

`#[gpu_type(auto_pad, uniform)]` with `[f32; 4]`:

```
error[E0080]: evaluation panicked: GpuType `Cfg`: field `weights` is not valid in the uniform address space (array with
element stride 4 B; uniform requires a multiple of 16). Suggestions: use [UVec4; N]/[Vec4; N], mark the inner struct
as uniform, or use storage.
```

An unsupported type (`f64`) falls into `#[diagnostic::on_unimplemented]`:

```
error[E0277]: `f64` does not implement GpuLayout (it has no known WGSL layout)
49 |     pub x: f64,
   |            ^^^ the trait `GpuLayout` is not implemented for `f64`
   = note: supported: f32/u32/i32, Vec2/Vec3/Vec4, Vec3A, UVec*/IVec*, Mat3A, Mat4, LinearRgba, [T; N] and structs with #[derive(GpuType)]
   = note: glam::Mat3 is 36 bytes (3×packed Vec3) but mat3x3<f32> in WGSL is 48 (columns with stride 16): use Mat3A
```

`auto_pad` rewrote `Boid` and the layout became `StructLayout { offsets: [0, 16, 28], pad_before: [0, 4, 0], tail_pad: 0, size: 32, align: 16 }`. Examples of generated WESL:

```wesl
struct Boid {                       // module = game::boids
    position: vec3<f32>,  // offset 0
    velocity: vec3<f32>,  // offset 16
    flags: u32,  // offset 28
}  // size 32

struct Mixed {
    a: f32,  // offset 0
    b: vec2<f32>,  // offset 8
    @size(16) c: vec3<f32>,  // offset 16     ← Vec3A followed by f32
    d: f32,  // offset 32
    e: mat4x4<f32>,  // offset 48
    f: vec3<i32>,  // offset 112
    g: i32,  // offset 124
}  // size 128

struct UniCfg {                     // #[gpu_type(auto_pad, uniform)]
    a: f32,  // offset 0
    @align(16) @size(16) inner: Small,  // offset 16
    b: f32,  // offset 32
    arr: array<vec4<f32>, 2>,  // offset 48
}  // size 80
```

`Flock::wesl_module()` includes `struct Boid` before `struct Flock`, because dependencies are added deduplicated.

### 2. GPU round-trip: ✅ PASS

Each case has n = 8 elements. The shader is `<generated WESL> + kernel` (`Shader::from_wesl`) and does `dst[i] = src[i]`. It also writes computed fields (`bitcast<u32>(v.position.y)`, `v.flags`, `v.basis[1][2]`, `v.leader.velocity.z`, `v.e[3][0]`…) into `extra`. Real output:

```
case                                             rust   wgsl   n  dst bytes      extra      res
PosFlags {Vec3,u32} (derive)                       16     16   8      equal      equal       OK
Boid {Vec3,Vec3,u32} (auto_pad)                    32     32   8      equal      equal       OK
Xform {Mat3A,f32,LinearRgba}                       80     80   8      equal      equal       OK
Flock {u32,Boid,f32,Vec2} (nested)                 64     64   8      equal      equal       OK
Arrays {[u32;3],[Vec3A;2],[IVec2;2],UVec3}         80     80   8      equal      equal       OK
Mixed {f32,Vec2,Vec3A,f32,Mat4,IVec3,i32}         128    128   8      equal      equal       OK
UniCfg {f32,Small,f32,[Vec4;2]} (uniform)          80     80   1      equal      equal       OK
CONTROL: NaiveBoid repr(C) 28B without GpuType     28     32   7      ≠ @15          ≠    OK(≠)
    control elem 1: GPU read velocity.x=0.25 position.y=3 flags=0x40400000  | expected -1 2 0xb1
    control elem 2: GPU read velocity.x=0.00000000000000000000000000000000000000000025 position.y=-2 flags=0x40a00000  | expected -2 3 0xb2
...
Boid   storage: encase 32 B, GpuType 32 B, bytes equal: true
UniCfg uniform: encase 80 B (min_size 80), GpuType 80 B, bytes equal: true

PASS        (exit=0)
```

- The negative control is the "naive" `Boid` (`#[repr(C)] + Pod`, 28 B), read by the same shader. It shows the bug `GpuType` prevents: bytemuck accepts the struct without complaint, and the GPU reads garbage.
- The pads are zero on the CPU, and the `dst[i] = v` copy also produces zeros in those bytes. That's why the `dst` comparison is done over **all** bytes, including the pads.

### 3. Interaction with `ShaderType` / encase: ⚠️ (they coexist, but Bevy 0.20 still depends on encase in 3 places)

Checked in the 0.20.1 source code:

- **`AsBindGroup #[uniform]` still uses encase**: `bevy_render_macros/src/as_bind_group.rs` does `encase::UniformBuffer::new(..)`, uses `ShaderType::min_size()` for `min_binding_size`, and a multi-field uniform derives `ShaderType` on an intermediate struct. `#[storage]` uses `Handle<ShaderBuffer>`, i.e. bytes, without encase.
- **`binding_types::storage_buffer::<T: ShaderType>()`** uses `T::min_size()`. For `GpuType` you use `storage_buffer_sized(false, NonZero::new(T::SIZE))`, which the spike already does.
- **`ReadbackComplete::to_shader_type::<T: ShaderType + ReadFrom>()`** reads via encase. For `GpuType` you use `bytemuck::cast_slice(&ev.data)`, also already done in the spike.
- **Equivalence:** for the same fields, encase (`StorageBuffer`) produces **exactly the same bytes** as `bytemuck::bytes_of(&Boid)`. In `UniformBuffer`, the bytes are also equal, **as long as** the encase mirror has `#[shader(align(16))] #[shader(size(16))]` on the nested struct.
  - Without those attributes, encase only fails **at runtime**, with `panicked at … offset of field 'inner' must be a multiple of 16 (current offset: 4)`.
  - `GpuType` catches the same case at compile time, or fixes it with `auto_pad`.
- **Conclusion:** `GpuType` doesn't need `ShaderType` for storage/`ShaderBuffer`/compute. To be accepted in `AsBindGroup #[uniform]`, it needs to implement encase's `ShaderType`. The way to do that is a generated impl with `min_size = SIZE` and `WriteInto`/`ReadFrom`/`CreateFrom` as a memcpy of the Pod bytes. The spike showed that the bytes match, but **did not implement** that impl. You also can't use `#[derive(ShaderType)]` on the struct with pads: encase would treat the `[u32; K]`s as real arrays, which are invalid in uniform and zero-sized when K = 0.

## Implications for the proposal

**§5.1**
- **Fix the syntax.** `#[derive(GpuType)] #[gpu(auto_pad)]` is impossible, because a derive can't add fields. Propose two forms:
  - `#[derive(GpuType)]` only validates (requires `#[repr(C)]`).
  - `#[gpu_type(module = "...", auto_pad)]` (attribute) rewrites the struct and applies the derive.
- **Consequence of `auto_pad`.** The `_padN` fields make the literal `Boid { position, velocity, flags }` impossible outside the module. The API becomes `Boid::new(..)`, generated, or a builder. Document this or offer `#[gpu_type(auto_pad, pub_pads)]`.
- **`Mat3` cannot be supported** (36 vs 48 B). The proposal should say `Mat3A` (= `mat3x3<f32>`). Likewise `[Vec3; N]` → `[Vec3A; N]` or `[Vec4; N]`, and `bool` → `u32`.
- **"Compile-time asserts" confirmed, and better than expected.** Messages with the field, real/expected offsets, and suggestions, on stable Rust, with no build script.
- **The generated WESL can do without `@size`/`@align` in most cases**, because the Rust pads become implicit padding in WGSL. The attributes only appear with `Vec3A` followed by a scalar and in `uniform`. The generator is runtime (`String`), because nested type names aren't `const`. That's enough for `embedded://` and for `target/prism/wesl/`, and it can be called from a `build.rs`/test or in `Plugin::build`.
- **Storage vs uniform.** There is a single layout computation with a `uniform` flag.
  - `#[gpu_type(uniform)]` applies the uniform rules: 16-byte alignment for struct/array members, a `roundUp(16, size)` gap after a struct, and an array stride that's a multiple of 16 (an error, because padding can't fix it).
  - A uniform type is always valid in storage, with the same layout and the explicit `@align/@size`. The reverse isn't true.
  - `UNIFORM_OK` propagates to nested structs.
  - Suggestion: the typed binding (§7.2) rejects `GpuBuffer<T>` in `var<uniform>` if `!T::UNIFORM_OK`.
- Generics aren't supported in the spike. It's possible for the derive, but not for `auto_pad`, whose pads depend on consts of generic types (unstable `generic_const_exprs`).

**§6.1**
- `GpuBuffer<T: GpuType>` over `ShaderBuffer::from(Vec<T>)` and `cast_slice` works just as described. `min_binding_size` should come from `T::SIZE`, not from `ShaderType`.
- Typed readback should use `bytemuck::cast_slice`, not `to_shader_type`, which requires encase.
- For uniform buffers, either `GpuType` generates the `ShaderType` impl (memcpy), or Prism bypasses `AsBindGroup #[uniform]` with its own typed binding.

## API notes (Bevy 0.20.1)

- `ShaderBuffer::from(Vec<T: NoUninit>)` stores an `AlignedVec` with `align_of::<T>()`. `ShaderBuffer::with_size(bytes, usage)` creates an uninitialized buffer, which wgpu zeroes.
  - The default usage is `STORAGE | COPY_SRC | COPY_DST`. For `var<uniform>`, you need to add `BufferUsages::UNIFORM`.
- `Readback::buffer(handle)` reads every frame. `ReadbackComplete` is `Deref<Target = Vec<u8>>` and has `data: Vec<u8>`.
  - To know when the compute has already run, the spike writes a marker (`0xC0FFEE`) at the end of `extra` and waits 3 frames.
- The compute render system is `add_systems(RenderGraph, fn(RenderContext, …))`, and the bind group is created in `RenderSystems::PrepareBindGroups` with `BindGroupLayoutDescriptor` + `pipeline_cache.get_bind_group_layout`.
- To run headless: `DefaultPlugins.set(WindowPlugin { primary_window: None, exit_condition: DontExit, .. }).disable::<WinitPlugin>()` + `ScheduleRunnerPlugin::run_loop`.
- encase's attributes are `#[shader(align(N))]` and `#[shader(size(N))]`, not `#[align]`/`#[size]`.
- In Bevy 0.20's glam on aarch64, `Vec4`/`Mat4` have align 16 (SIMD) and `Vec3A`/`Mat3A` have align 16. All of them are ≤ the WGSL align, which is checked in `const`.
- `panic!("{}", s)` with `s: &str` built in a `const` buffer works on stable Rust and gives dynamic error messages in `E0080`.
