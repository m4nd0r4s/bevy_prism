# Spike G — `GpuType`: layout Rust == layout WGSL sobre `ShaderBuffer` (bytemuck)

Bevy 0.20.1 · macOS / Metal (Apple M4 Pro) · 2026-11-24

## Perguntas

1. Um proc-macro consegue garantir que o layout `#[repr(C)]` de um struct é igual ao layout WGSL, mesmo sem saber o tamanho de tipos externos como `Vec3`? Pode dar erro de compilação quando não é, e inserir padding quando `auto_pad` está ligado?
2. O resultado sobrevive a um round-trip real na GPU? O caminho é `ShaderBuffer::from(Vec<T>)` → compute → `Readback`, com comparação byte a byte.
3. Como isso convive com o `ShaderType`/encase, que o Bevy 0.20 ainda usa em alguns sítios?

## O que foi feito

| Ficheiro | Conteúdo |
|---|---|
| `spikes/spike_g_gputype_derive/src/lib.rs` | proc-macros `#[derive(GpuType)]` (helper `#[gpu(module, uniform)]`) e `#[gpu_type(module, auto_pad, uniform)]` |
| `spikes/spike_g_gputype/src/lib.rs` | runtime: trait `GpuLayout`, `struct_layout` (`const fn`, regras WGSL storage e uniform), `check_layout` (mensagens formatadas em `const`) e gerador de WESL `struct_decl` |
| `spikes/spike_g_gputype/src/main.rs` | demo na GPU: 7 casos, um controle negativo e uma comparação com encase |
| `spikes/spike_g_gputype/examples/compile_fail.rs` | casos errados de propósito, cada um atrás de uma feature `compile_fail_*` |

Comandos (a partir de `spikes/`):

```sh
cargo run -p spike_g_gputype                                   # round-trip GPU → PASS/FAIL, exit code 0/1
cargo build -p spike_g_gputype --example compile_fail --features compile_fail_vec3
cargo build -p spike_g_gputype --example compile_fail --features compile_fail_mat3
cargo build -p spike_g_gputype --example compile_fail --features compile_fail_array_vec3
cargo build -p spike_g_gputype --example compile_fail --features compile_fail_uniform_array
cargo build -p spike_g_gputype --example compile_fail --features compile_fail_f64
```

### Desenho

O macro não sabe que `Vec3` tem 12 bytes e align 16. Por isso **toda a aritmética de layout é feita em `const`**, a partir de consts associados:

```rust
pub unsafe trait GpuLayout: bytemuck::Pod {
    const SIZE: usize;        // = size_of::<Self>() (assert em const em cada impl)
    const WGSL_SIZE: usize;   // tamanho natural do tipo WGSL (≠ SIZE só p/ Vec3A: 16 vs 12)
    const ALIGN: usize;       // AlignOf WGSL (>= align_of Rust, verificado)
    const KIND: GpuKind;      // Scalar/Vector/Matrix/Array/Struct
    const UNIFORM_OK: bool;   // pode ir para var<uniform>
    const ARRAY_STRIDE: usize = 0;
    fn wgsl_type() -> String; // "vec3<f32>", "array<Boid, 4>", "Boid"
    fn collect_structs(out: &mut Vec<(String, String)>) {}   // dependências do módulo WESL
}
```

- O trait é implementado à mão para `f32/u32/i32`, `Vec2/3/4`, `Vec3A`, `UVec*/IVec*`, `Mat3A`, `Mat4` e `LinearRgba` (como `vec4<f32>`).
- O impl genérico para `[T; N]` faz um assert pós-monomorfização: `size_of::<T>() == roundUp(AlignOf(T), SizeOf(T))`.
- O derive gera o impl para structs.
- `#[diagnostic::on_unimplemented]` explica que tipos são suportados.
- **`derive` não pode reescrever o struct**, por isso o `auto_pad` é um **atributo**: `#[gpu_type(auto_pad)]`.
  - Esse atributo adiciona `#[repr(C)]` e campos `#[gpu(pad)] _padN: [u32; __PRISM_LAYOUT_X.pad_before[N] / 4]`. O tamanho do padding é uma expressão `const` sobre o layout WGSL, calculado com os consts do trait.
  - Depois aplica `#[derive(GpuType)]` ao struct já reescrito.
  - Os pads são privados, por isso o atributo também gera `const fn new(campos…)`.
- O derive gera um `const _: () = { … }` com:
  - `struct_layout([FieldInfo::of::<T>()…], uniform)`, que segue as regras da spec WGSL. Em `uniform`, struct e array membros alinham a 16 e o membro a seguir a um struct fica a `roundUp(16, SizeOf)`.
  - `check_layout(...)`, que compara com `offset_of!`/`size_of` reais e com a soma dos `size_of` dos campos, para não haver padding implícito, o que tornaria `Pod` unsound. Se falhar, faz `panic!("{}", msg)`. **A mensagem é montada em `const`, com números**, usando um buffer `[u8; 1024]` e `str::from_utf8`.
  - `unsafe impl Pod/Zeroable`, que fica sound porque os checks acima passaram.
  - `impl GpuLayout`, `WESL_MODULE`, `GPU_LAYOUT`, `wgsl_struct()` e `wesl_module()`.
- **Gerador de WESL.** Primeiro calcula o layout natural WGSL dos campos reais; os pads não aparecem, porque viram padding implícito.
  - Só emite `@size(n)` no membro anterior quando o offset alvo é maior que o natural.
  - Emite `@size` no último membro quando o tamanho do struct difere.
  - Emite `@align(16)` em struct/array membros de structs `uniform`.

## Resultado

### 1. Validação e geração em tempo de compilação: ✅

O erro de compilação aponta o campo, mostra os números e sugere correções. Sem `auto_pad`: `Vec3, Vec3, u32` com `#[derive(GpuType)] #[repr(C)]`:

```
error[E0080]: evaluation panicked: GpuType `Boid`: campo `velocity` está no offset Rust 12, mas o layout WGSL (storage)
exige offset 16 (AlignOf = 16, SizeOf = 12). Sugestões: use Vec3A no lugar de Vec3, reordene os campos (vec3 seguido
de escalar), ou troque #[derive(GpuType)] por #[gpu_type(auto_pad)] para inserir padding.
  --> spike_g_gputype/examples/compile_fail.rs:12:10
12 | #[derive(GpuType, Clone, Copy)]
   |          ^^^^^^^ evaluation of `_` failed here
```

`Mat3` dá um erro sintático do macro, com span no tipo:

```
error: GpuType: glam::Mat3 tem 36 bytes (3×vec3 compactos), mas mat3x3<f32> em WGSL tem 48 (cada coluna é vec3 com stride 16). Use Mat3A.
25 |     pub basis: Mat3,
   |                ^^^^
```

`[Vec3; 4]` falha no assert do impl genérico. A mensagem é clara, mas vem com 3 notas "erroneous constant encountered":

```
error[E0080]: evaluation panicked: GpuType: [T; N] com stride Rust (size_of::<T>()) diferente do stride WGSL
roundUp(AlignOf(T), SizeOf(T)). Ex.: [Vec3; N] tem stride 12 em Rust e 16 em WGSL. Use [Vec3A; N] ou [Vec4; N].
    = note: evaluation of `<[bevy::bevy_math::Vec3; 4] as spike_g_gputype::GpuLayout>::SIZE` failed here
```

`#[gpu_type(auto_pad, uniform)]` com `[f32; 4]`:

```
error[E0080]: evaluation panicked: GpuType `Cfg`: campo `weights` não é válido no address space uniform (array com
stride de elemento 4 B; uniform exige múltiplo de 16). Sugestões: use [UVec4; N]/[Vec4; N], marque o struct interno
com uniform, ou use storage.
```

Um tipo não suportado (`f64`) cai no `#[diagnostic::on_unimplemented]`:

```
error[E0277]: `f64` não implementa GpuLayout (não tem layout WGSL conhecido)
49 |     pub x: f64,
   |            ^^^ the trait `GpuLayout` is not implemented for `f64`
   = note: suportados: f32/u32/i32, Vec2/Vec3/Vec4, Vec3A, UVec*/IVec*, Mat3A, Mat4, LinearRgba, [T; N] e structs com #[derive(GpuType)]
   = note: glam::Mat3 tem 36 bytes (3×Vec3 compactos) mas mat3x3<f32> em WGSL tem 48 (colunas com stride 16): use Mat3A
```

`auto_pad` reescreveu `Boid` e o layout ficou `StructLayout { offsets: [0, 16, 28], pad_before: [0, 4, 0], tail_pad: 0, size: 32, align: 16 }`. Exemplos de WESL gerado:

```wesl
struct Boid {                       // module = game::boids
    position: vec3<f32>,  // offset 0
    velocity: vec3<f32>,  // offset 16
    flags: u32,  // offset 28
}  // size 32

struct Mixed {
    a: f32,  // offset 0
    b: vec2<f32>,  // offset 8
    @size(16) c: vec3<f32>,  // offset 16     ← Vec3A seguido de f32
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

O `Flock::wesl_module()` inclui `struct Boid` antes de `struct Flock`, porque as dependências entram deduplicadas.

### 2. Round-trip na GPU: ✅ PASS

Cada caso tem n = 8 elementos. O shader é `<WESL gerado> + kernel` (`Shader::from_wesl`) e faz `dst[i] = src[i]`. Também escreve campos calculados (`bitcast<u32>(v.position.y)`, `v.flags`, `v.basis[1][2]`, `v.leader.velocity.z`, `v.e[3][0]`…) em `extra`. Saída real:

```
caso                                             rust   wgsl   n  dst bytes      extra      res
PosFlags {Vec3,u32} (derive)                       16     16   8      igual      igual       OK
Boid {Vec3,Vec3,u32} (auto_pad)                    32     32   8      igual      igual       OK
Xform {Mat3A,f32,LinearRgba}                       80     80   8      igual      igual       OK
Flock {u32,Boid,f32,Vec2} (aninhado)               64     64   8      igual      igual       OK
Arrays {[u32;3],[Vec3A;2],[IVec2;2],UVec3}         80     80   8      igual      igual       OK
Mixed {f32,Vec2,Vec3A,f32,Mat4,IVec3,i32}         128    128   8      igual      igual       OK
UniCfg {f32,Small,f32,[Vec4;2]} (uniform)          80     80   1      igual      igual       OK
CONTROLE: NaiveBoid repr(C) 28B sem GpuType        28     32   7      ≠ @15          ≠    OK(≠)
    controle elem 1: GPU leu velocity.x=0.25 position.y=3 flags=0x40400000  | esperado -1 2 0xb1
    controle elem 2: GPU leu velocity.x=0.00000000000000000000000000000000000000000025 position.y=-2 flags=0x40a00000  | esperado -2 3 0xb2
...
Boid   storage: encase 32 B, GpuType 32 B, bytes iguais: true
UniCfg uniform: encase 80 B (min_size 80), GpuType 80 B, bytes iguais: true

PASS        (exit=0)
```

- O controle negativo é o `Boid` "ingénuo" (`#[repr(C)] + Pod`, 28 B), lido pelo mesmo shader. Mostra o bug que o `GpuType` evita: o bytemuck aceita o struct sem queixa, e a GPU lê lixo.
- Os pads são zero na CPU, e a cópia `dst[i] = v` também resulta em zeros nesses bytes. Por isso a comparação de `dst` é feita sobre **todos** os bytes, incluindo os pads.

### 3. Interação com `ShaderType` / encase: ⚠️ (convive, mas o Bevy 0.20 ainda depende de encase em 3 sítios)

Verificado no código-fonte do 0.20.1:

- **`AsBindGroup #[uniform]` continua a usar encase**: `bevy_render_macros/src/as_bind_group.rs` faz `encase::UniformBuffer::new(..)`, usa o `ShaderType::min_size()` para o `min_binding_size`, e um uniform multi-campo deriva `ShaderType` num struct intermédio. `#[storage]` usa `Handle<ShaderBuffer>`, ou seja, bytes, sem encase.
- **`binding_types::storage_buffer::<T: ShaderType>()`** usa `T::min_size()`. Para `GpuType` usa-se `storage_buffer_sized(false, NonZero::new(T::SIZE))`, o que já é feito no spike.
- **`ReadbackComplete::to_shader_type::<T: ShaderType + ReadFrom>()`** lê via encase. Para `GpuType` usa-se `bytemuck::cast_slice(&ev.data)`, também já feito no spike.
- **Equivalência:** para os mesmos campos, o encase (`StorageBuffer`) produz **exatamente os mesmos bytes** que `bytemuck::bytes_of(&Boid)`. Em `UniformBuffer`, os bytes também são iguais, **desde que** o espelho encase tenha `#[shader(align(16))] #[shader(size(16))]` no struct aninhado.
  - Sem esses atributos, o encase só falha **em runtime**, com `panicked at … offset of field 'inner' must be a multiple of 16 (current offset: 4)`.
  - O `GpuType` apanha o mesmo caso em compilação, ou corrige-o com `auto_pad`.
- **Conclusão:** `GpuType` não precisa de `ShaderType` para storage/`ShaderBuffer`/compute. Para ser aceite em `AsBindGroup #[uniform]`, precisa de implementar o `ShaderType` do encase. A forma é um impl gerado com `min_size = SIZE` e `WriteInto`/`ReadFrom`/`CreateFrom` como memcpy dos bytes Pod. O spike demonstrou que os bytes coincidem, mas **não implementou** esse impl. Também não se pode usar `#[derive(ShaderType)]` no struct com pads: o encase trataria os `[u32; K]` como arrays reais, que são inválidos em uniform e de tamanho 0 quando K = 0.

## Implicações para a proposta

**§5.1**
- **Corrigir a sintaxe.** `#[derive(GpuType)] #[gpu(auto_pad)]` é impossível, porque um derive não acrescenta campos. Propor duas formas:
  - `#[derive(GpuType)]` só valida (exige `#[repr(C)]`).
  - `#[gpu_type(module = "...", auto_pad)]` (atributo) reescreve o struct e aplica o derive.
- **Consequência de `auto_pad`.** Os campos `_padN` tornam o literal `Boid { position, velocity, flags }` impossível fora do módulo. A API passa a ser `Boid::new(..)`, gerado, ou um builder. Documentar isto ou oferecer `#[gpu_type(auto_pad, pub_pads)]`.
- **`Mat3` não é suportável** (36 vs 48 B). A proposta deve dizer `Mat3A` (= `mat3x3<f32>`). Também `[Vec3; N]` → `[Vec3A; N]` ou `[Vec4; N]`, e `bool` → `u32`.
- **"Asserts em tempo de compilação" confirmado, e melhor do que o previsto.** Mensagens com campo, offsets reais/esperados e sugestões, em Rust estável, sem build script.
- **O WESL gerado pode ficar sem `@size`/`@align` na maioria dos casos**, porque os pads do Rust viram padding implícito em WGSL. Os atributos só aparecem com `Vec3A` seguido de escalar e em `uniform`. O gerador é runtime (`String`), porque os nomes de tipos aninhados não são `const`. Basta para `embedded://` e para `target/prism/wesl/`, e pode ser chamado de um `build.rs`/teste ou no `Plugin::build`.
- **Storage vs uniform.** Há um só cálculo de layout com um flag `uniform`.
  - `#[gpu_type(uniform)]` aplica as regras de uniform: alinhamento 16 para struct/array membros, gap de `roundUp(16, size)` depois de um struct e stride de array múltiplo de 16 (erro, porque não se corrige com pad).
  - Um tipo uniform é sempre válido em storage, com o mesmo layout e os `@align/@size` explícitos. O contrário não é verdade.
  - `UNIFORM_OK` propaga-se para os structs aninhados.
  - Sugestão: o binding tipado (§7.2) recusa `GpuBuffer<T>` em `var<uniform>` se `!T::UNIFORM_OK`.
- Genéricos não são suportados no spike. É possível para o derive, mas não para o `auto_pad`, cujos pads dependem de consts de tipos genéricos (`generic_const_exprs` instável).

**§6.1**
- `GpuBuffer<T: GpuType>` sobre `ShaderBuffer::from(Vec<T>)` e `cast_slice` funciona tal como descrito. O `min_binding_size` deve vir de `T::SIZE`, não de `ShaderType`.
- O readback tipado deve usar `bytemuck::cast_slice`, e não `to_shader_type`, que exige encase.
- Para uniform buffers, ou o `GpuType` gera o impl de `ShaderType` (memcpy), ou o Prism contorna `AsBindGroup #[uniform]` com o seu próprio binding tipado.

## Notas de API (Bevy 0.20.1)

- `ShaderBuffer::from(Vec<T: NoUninit>)` guarda um `AlignedVec` com o `align_of::<T>()`. `ShaderBuffer::with_size(bytes, usage)` cria um buffer não inicializado, que o wgpu zera.
  - O uso padrão é `STORAGE | COPY_SRC | COPY_DST`. Para `var<uniform>`, é preciso juntar `BufferUsages::UNIFORM`.
- `Readback::buffer(handle)` lê todos os frames. `ReadbackComplete` é `Deref<Target = Vec<u8>>` e tem `data: Vec<u8>`.
  - Para saber quando o compute já correu, o spike escreve um marcador (`0xC0FFEE`) no fim de `extra` e espera 3 frames.
- O render system de compute é `add_systems(RenderGraph, fn(RenderContext, …))`, e o bind group é criado em `RenderSystems::PrepareBindGroups` com `BindGroupLayoutDescriptor` + `pipeline_cache.get_bind_group_layout`.
- Para correr headless: `DefaultPlugins.set(WindowPlugin { primary_window: None, exit_condition: DontExit, .. }).disable::<WinitPlugin>()` + `ScheduleRunnerPlugin::run_loop`.
- Os atributos do encase são `#[shader(align(N))]` e `#[shader(size(N))]`, e não `#[align]`/`#[size]`.
- No glam do Bevy 0.20 em aarch64, `Vec4`/`Mat4` têm align 16 (SIMD) e `Vec3A`/`Mat3A` têm align 16. Todos estão ≤ ao align WGSL, o que é verificado em `const`.
- `panic!("{}", s)` com `s: &str` montado num buffer `const` funciona em Rust estável e dá mensagens de erro dinâmicas no `E0080`.
