# Primeiro kernel: do zero aos boids

Este guia monta, passo a passo, o exemplo [`boids.rs`](../../crates/bevy_prism/examples/boids.rs): 100 mil boids simulados na GPU, desenhados numa textura exibida num `Sprite` e com uma contagem lida de volta na CPU. No fim há uma seção sobre como os erros aparecem e outra de troubleshooting.

![boids](../img/phase-1/boids.jpg)

> Base: Bevy **0.20.1** e Prism 0.1.0 (Fase 1, compute MVP). A API ainda pode mudar até a 1.0. As mudanças ficam registradas em `docs/phase-1-design.md` e no `CHANGELOG.md`.

## 1. `Cargo.toml`

O Prism ainda não está publicado, então use uma dependência por caminho:

```toml
[package]
name = "meu_jogo"
edition = "2024"

[dependencies]
# O bevy_prism já ativa a feature "3d" do Bevy; "2d" é para exibir a textura num Sprite.
bevy = { version = "0.20.1", default-features = false, features = ["2d", "3d"] }
bevy_prism = { path = "../prism/crates/bevy_prism" }

# Recomendado no Bevy: dependências otimizadas mesmo em debug.
[profile.dev.package."*"]
opt-level = 2
```

`bevy = { version = "0.20.1" }`, com as features padrão, também funciona. Os shaders ficam em `assets/`, como qualquer asset do Bevy. Com `cargo run`, o Bevy procura `assets/` no diretório do pacote (`CARGO_MANIFEST_DIR`).

## 2. O `App`

```rust
use bevy::prelude::*;
use bevy_prism::prelude::*;

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, PrismPlugins))
        .add_kernel::<Boids>()          // depois dos DefaultPlugins
        .add_systems(Startup, setup)
        .run();
}
```

`PrismPlugins` junta três plugins: `PrismShaderPlugin` (módulos WESL gerados, reflection, erros), `PrismGpuPlugin` (buffers, readback) e `PrismComputePlugin` (execução dos kernels). `add_kernel::<K>()` registra o módulo de bindings do kernel, publica os tipos que ele usa e passa a observar o shader.

## 3. Dados compartilhados: `#[gpu_type]`

```rust
#[gpu_type(module = "boids::types", auto_pad)]
#[derive(Clone, Copy)]
struct Boid {
    pos: Vec2,
    vel: Vec2,
}
```

- O layout Rust passa a ser **idêntico** ao do WGSL. Com `auto_pad`, o Prism insere o padding necessário (por exemplo, depois de um `Vec3`). Sem `auto_pad`, um layout incompatível vira **erro de compilação** que aponta o campo e os offsets.
- `module = "boids::types"` publica o struct como módulo WESL (`import boids::types::Boid;`). Em vez de escrever o struct à mão no shader, você o importa.
- Para usar o tipo em `#[uniform]`, acrescente `uniform`: `#[gpu_type(auto_pad, uniform)]`. A regra de alinhamento de 16 bytes dos arrays é verificada em tempo de compilação.

Módulo gerado (o Prism espelha em `target/prism/wesl/boids/types.wesl` para o editor):

```wgsl
// Gerado pelo Prism a partir de tipos `GpuType`. Não edite.
struct Boid {
    pos: vec2<f32>,  // offset 0
    vel: vec2<f32>,  // offset 8
}  // size 16
```

Enums também podem ser `GpuType` (`#[derive(GpuType)] #[gpu(module = "..")] #[repr(u32)]`). São úteis como `#[variant]` (ver abaixo).

## 4. O kernel: `#[derive(Kernel)]`

```rust
#[derive(GpuType, Clone, Copy, PartialEq, Eq)]
#[gpu(module = "boids::types")]
#[repr(u32)]
enum Pass { Seed, Clear, Bin, Simulate }

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/boids.wesl")]          // entry = "main" é o padrão
struct Boids {
    #[storage(read_write)]
    boids: GpuBuffer<Boid>,
    #[storage(read_write, atomic)]
    grid: GpuBuffer<i32>,
    #[storage_texture(write, format = "rgba8unorm")]
    image: GpuTexture,
    #[storage(read_write, atomic)]
    inside: GpuBuffer<u32>,
    #[uniform]
    dt: f32,
    #[variant]
    pass: Pass,
}
```

O struct é a **definição** do kernel: shader, entry point e bindings. Cada campo anotado vira um binding, no `@group(0)` e na ordem dos campos:

| Anotação | Campo | WGSL gerado |
|---|---|---|
| `#[storage(read \| write \| read_write)]` (+ `atomic`) | `GpuBuffer<T>` | `var<storage, read \| read_write> x: array<T>` (ou `array<atomic<T>>`) |
| `#[uniform]` | `T: GpuType` válido em uniform | `var<uniform> x: T` |
| `#[storage_texture(acesso, format = "..", dim = "2d" \| "3d")]` | `GpuTexture` / `Handle<Image>` | `texture_storage_2d<fmt, acesso>` |
| `#[texture(sampler, dim = ..)]` | `GpuTexture` / `Handle<Image>` | `texture_2d<f32>` (+ `x_sampler: sampler`) |
| `#[variant]` | `bool`, `u32`, `i32`, enum `GpuType` | shader def: `@if(CAMPO)`, `constants::CAMPO`, `@if(CAMPO_VARIANTE)` |

Outros detalhes:

- `#[derive(Kernel)]` também implementa `Component`. Não derive `Component` junto.
- `#[storage(write)]` vira `read_write` no WGSL, que não tem storage só de escrita.
- Constantes `override` são passadas com `#[kernel(constants(WG = 64))]`. Inclusive o `@workgroup_size(WG)` é resolvido.
- Mudar um campo `#[variant]` troca de pipeline (os pipelines ficam em cache). Mudar um `#[uniform]` só reescreve o buffer.

O Prism gera o módulo `prism_generated::boids` (o nome é o do struct em snake_case; pode ser mudado com `#[kernel(name = "..")]`):

```wgsl
// Gerado pelo Prism a partir de `#[derive(Kernel)]` (kernel `boids`). Não edite.
import boids::types::Boid;

@group(0) @binding(0) var<storage, read_write> boids: array<Boid>;
@group(0) @binding(1) var<storage, read_write> grid: array<atomic<i32>>;
@group(0) @binding(2) var image: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(3) var<storage, read_write> inside: array<atomic<u32>>;
@group(0) @binding(4) var<uniform> dt: f32;
```

## 5. O shader (WESL)

`assets/shaders/boids.wesl` (versão completa em [`crates/bevy_prism/assets/shaders/boids.wesl`](../../crates/bevy_prism/assets/shaders/boids.wesl)):

```wgsl
import prism_generated::boids::{boids, grid, image, inside, dt};
import boids::types::Boid;

@if(PASS_SEED)
fn run(id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&boids) { return; }
    boids[i] = Boid(/* posição e velocidade pseudoaleatórias */);
}

@if(PASS_CLEAR)    fn run(id: vec3<u32>) { /* limpa imagem, grade e contador */ }
@if(PASS_BIN)      fn run(id: vec3<u32>) { /* atomicAdd na célula de cada boid */ }
@if(PASS_SIMULATE) fn run(id: vec3<u32>) {
    // ... alinhamento, coesão, separação ...
    boids[i] = Boid(p, v);
    textureStore(image, vec2<u32>(p), cor);
    if p.x < 512.0 { atomicAdd(&inside[0], 1u); }   // conta os da metade esquerda
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    run(id);
}
```

- **Nada de números de binding no shader.** Você importa os nomes do módulo gerado (decisão D4). Se o Rust mudar, o módulo muda junto.
- O `#[variant] pass: Pass` com `Pass::Bin` define `PASS = 2`, `PASS_BIN = true` e as outras flags `PASS_* = false`. Cada `@if` escolhe uma versão de `run`, e cada variante é um pipeline próprio. Um único struct e um único shader dão os quatro passos.
- Os `import` vêm antes de qualquer declaração (regra do WESL).
- Kernels separados (um struct e um arquivo por passo) também funcionam. A variante aqui só deixa o exemplo menor.

## 6. Execução: `Dispatch`, `RunEvery`, `RunOnce`, `GpuStage`

Rodar um kernel é spawnar uma entidade com o kernel e um `Dispatch`:

```rust
fn setup(mut commands: Commands, mut gpu: GpuAssets) {
    let image = gpu.storage_texture_2d((1024, 1024), TextureFormat::Rgba8Unorm);
    let boids = gpu.buffer_uninit::<Boid>(100_000);
    let inside = gpu.counter();
    let k = Boids {
        boids: boids.clone(),
        grid: gpu.buffer_uninit(64 * 64 * 5),
        image: image.clone(),
        inside: inside.clone(),
        dt: 0.0,
        pass: Pass::Seed,
    };
    // Mesmo estágio (FrameStart): rodam na ordem de spawn.
    commands.spawn((k.clone(), Dispatch::per_element(&boids), RunOnce));
    commands.spawn((Boids { pass: Pass::Clear, ..k.clone() }, Dispatch::per_pixel(&image)));
    commands.spawn((Boids { pass: Pass::Bin, ..k.clone() }, Dispatch::per_element(&boids)));
    commands.spawn((Boids { pass: Pass::Simulate, ..k }, Dispatch::per_element(&boids)));
    commands.spawn(CpuMirror::new(&inside));
    commands.spawn(Camera2d);
    commands.spawn(Sprite { custom_size: Some(Vec2::splat(720.0)), ..Sprite::from_image(image.0) });
}
```

- **`GpuAssets`** (`SystemParam`) cria os recursos: `buffer(vec)` (com cópia na CPU), `buffer_uninit::<T>(n)` (só na GPU, zerado), `counter()` (um `u32` zerado, para atômicos), `storage_texture_2d/3d` (zerada, `STORAGE_BINDING | TEXTURE_BINDING`, pode ir num `Sprite`/material), `resize`, `write_range`, `read`.
- **`Dispatch`**: `per_element(&buf)` (uma thread por elemento; acompanha um `resize`), `per_pixel(&img)` (uma por pixel), `threads(n)`/`threads_3d(v)` ou `workgroups(v)`. Os workgroups saem do `@workgroup_size` refletido.
- **Quando roda**: sem nada, todo frame (igual a `RunEvery::Frame`). `RunOnce` roda uma vez, assim que o pipeline está pronto, e depois vira `Paused`. Para rodar de novo: `remove::<Paused>().insert(RunOnce)`. `Paused` suspende o job.
- **Onde no frame**: `GpuStage::FrameStart` (padrão, antes das câmeras), `BeforePrepass`, `AfterPrepass`, `AfterMainPass` e `PostProcess` (dentro do frame de cada câmera), ou `FrameEnd`. Um job sem `#[view]` roda **uma vez por frame** em qualquer estágio, por mais câmeras e luzes que haja: nos estágios por câmera, na primeira câmera (no `BeforePrepass`, na primeira view do frame, que pode ser a sombra de uma luz pontual/spot, para alimentá-la também). Um job com `#[view]` roda uma vez por câmera (ver [compute avançado](advanced-compute.md#5-kernels-por-câmera-view)). Dentro de um estágio, a ordem é `JobOrder(i32)` e, em caso de empate, a ordem de spawn.
- **Estado**: `JobStatus` (`Pending`, `Ready` ou `Error(msg)`), sincronizado do render world. `PipelinePolicy::BlockOnFirstUse` espera a compilação do pipeline no primeiro uso, em vez de pular frames.
- Para atualizar um uniform, mude o componente:

```rust
fn tick(time: Res<Time>, mut kernels: Query<&mut Boids>) {
    kernels.iter_mut().for_each(|mut k| k.dt = time.delta_secs().min(1.0 / 30.0));
}
```

## 7. Resultados na CPU: `CpuMirror` e `readback`

```rust
fn report(mirror: Single<&CpuMirror<u32>>, mut window: Single<&mut Window>) {
    let Some(&[inside]) = mirror.latest() else { return };
    window.title = format!("{inside} boids na metade esquerda");
}
```

- `CpuMirror::new(&buf)` lê o buffer inteiro **todo frame**. `latest()` devolve a cópia mais recente, `updates()` conta quantas chegaram, e a change detection do Bevy (`Ref<CpuMirror<T>>::is_changed()`) diz se chegou uma nova neste frame.
- Para ler uma vez só: `commands.readback(&buf).once().observe(|ev: On<GpuRead<u32>>| { ev.data() ... })`. `.every_frame()` faz o mesmo continuamente.
- **Latência:** os dados chegam 2 ou 3 frames depois de escritos (pipelined rendering). Com `ReadbackLatency` ou `frame_age()` você obtém essa estimativa.
- **Custo:** ler 1M de `u32` (4 MB) todo frame custa cerca de 0,35 ms por frame nesta máquina (Apple M4 Pro, release, sem janela; ver [`docs/perf/readback.md`](../perf/readback.md)). Para contadores e estatísticas pequenas, o custo é desprezível.

## 8. Como os erros aparecem

Os erros de shader saem no log como `ERROR` no formato do rustc, com arquivo e linha **originais** (não do WGSL composto), e também como a mensagem `ShaderError` (`MessageReader<ShaderError>`). O job afetado fica em `JobStatus::Error` e **não roda**: um layout errado nunca chega ao wgpu, e os outros jobs continuam.

**Binding incompatível com o Rust.** O shader declara `dt` à mão como `vec2<f32>`, mas o campo Rust é `f32`:

```text
error[prism::binding]: tamanho incompatível no binding `dt`: shader espera 8 bytes, Rust fornece 4
 --> shaders/boids.wesl:9:1
  |
9 | @group(0) @binding(4) var<uniform> dt: vec2<f32>;
  | ^ `vec2<f32>` tem 8 bytes no layout do WGSL
  = note: `f32` (crates/bevy_prism/examples/boids.rs:43) tem 4 bytes
  = help: use um #[derive(GpuType)] (com `auto_pad`) para gerar o tipo WGSL a partir do Rust
```

**Identificador inexistente** (`insde` em vez de `inside`, dentro de uma das alternativas `@if`):

```text
error: no definition in scope for identifier: `insde`
   --> shaders/boids.wesl:102:20
    |
102 |         atomicAdd(&insde[0], 1u);
    |                    ^ unknown identifier
```

**Import de módulo que não existe** (`prism_generated::boid` em vez de `boids`, ou um kernel que nunca foi registrado com `add_kernel`). Esse erro sai depois de 60 frames de carência, porque módulos podem ser registrados mais tarde:

```text
error[prism::missing_import]: import não resolvido: o módulo `prism_generated::boid` não existe
 --> shaders/boids.wesl:6:8
  |
6 | import prism_generated::boid::{boids, grid, image, inside, dt};
  |        ^ módulo inexistente
  = note: o Bevy deixaria este shader em `ShaderImportNotYetAvailable` para sempre, sem erro
  = help: você quis dizer `prism_generated::boids`?
  = help: registre o módulo com `GeneratedModules::register`/`register_wesl_module` ou carregue o arquivo com `AssetServer::load`
```

(Os três diagnósticos acima são saídas reais do exemplo `boids` com o shader alterado de propósito.)

Os tipos com layout incompatível (`Vec3` seguido de `f32` sem `auto_pad`, `Mat3`, `[Vec3; N]`, `f64`) são erros de **compilação Rust**, apontando o campo.

## 9. Rodando os exemplos

```sh
cargo run -p bevy_prism --example game_of_life
cargo run -p bevy_prism --example boids
```

Os exemplos usam o `bevy_prism::example::PrismExamplePlugin`, um helper fora do prelude que serve como teste de fumaça:

| Variável | Efeito |
|---|---|
| `PRISM_EXIT_AFTER=N` (ou `--frames N`) | sai depois de N frames, imprime o tempo de frame (média, p50, p95) e `PASS`/`FAIL` |
| `PRISM_SCREENSHOT=arquivo.png` | salva um screenshot da janela no frame N |
| `PRISM_NO_VSYNC=1` | desliga o vsync para medir desempenho |

```sh
$ PRISM_EXIT_AFTER=1500 cargo run --release -p bevy_prism --example boids
frames: 1500 | tempo de frame (sem os primeiros 25%): média 8.35 ms (119.8 fps), p50 8.33 ms, p95 8.61 ms
PASS: 53127 de 100000 boids na metade esquerda (1ª leitura: 50343)
```

## 10. Troubleshooting

| Sintoma | Causa provável |
|---|---|
| Nada acontece, sem erro; `JobStatus::Pending` para sempre | O shader não foi encontrado: procure `Path not found` no log do `bevy_asset`. Ao rodar o binário fora do `cargo run`, defina `BEVY_ASSET_ROOT` com o diretório que contém `assets/`. |
| `add_kernel::<K>: shader não carregado (sem AssetServer?)` | `add_kernel` foi chamado antes dos `DefaultPlugins`. |
| `conflicting implementations of trait Component` | `#[derive(Component)]` junto com `#[derive(Kernel)]`: o derive já implementa `Component`. |
| Os primeiros frames mostram zeros | O pipeline ainda está compilando (`SkipUntilReady`). Use `PipelinePolicy::BlockOnFirstUse` ou espere `JobStatus::Ready`. Um `RunOnce` de inicialização spawnado antes dos outros jobs roda antes deles no mesmo estágio. |
| `unexpected token import` | Os `import` têm de vir antes de qualquer declaração no WESL. |
| `invalid builtin attribute` | Os nomes dos builtins são os do WGSL: `global_invocation_id`, `local_invocation_index`, `workgroup_id`, ... |
| Erro ao ler textura de storage como `read`/`read_write` | `read_write` só existe para `r32float`/`r32uint`/`r32sint`. Para ler a geração anterior, use `#[texture]` (amostrável, `textureLoad`) e `#[storage_texture(write, ..)]` para a saída, como no `game_of_life.rs`. |
| `per_element` com mais de 65 535 × `workgroup_size` elementos | Ainda não há dobra 1D→2D (Fase 2). Use workgroups maiores ou `Dispatch::workgroups`. |
| Contadores atômicos crescem sem parar | Os buffers não são zerados por frame. Limpe-os num passo próprio (como o `Pass::Clear`) ou trate os valores como cumulativos (como no `game_of_life.rs`). |
| Readback devolve dados "velhos" | Latência de 2–3 frames; ver §7. |
| O editor não acha `prism_generated::...` | Configure o wgsl-analyzer com o espelho `target/prism/wesl`: [editor-wgsl-analyzer.md](editor-wgsl-analyzer.md). |

## Próximos passos

- O exemplo [`game_of_life.rs`](../../crates/bevy_prism/examples/game_of_life.rs) faz ping-pong entre duas `GpuTexture`s com dois jobs por frame.
- A referência completa da API está no rustdoc: `cargo doc -p bevy_prism --open`.
- O desenho e os desvios da Fase 1 estão em [`docs/phase-1-design.md`](../phase-1-design.md).
