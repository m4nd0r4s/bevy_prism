# Prism

Materiais e compute shaders de primeira classe para o **Bevy 0.20**. O objetivo é que sejam tão fáceis de usar quanto no Godot ou no Unity, e tão poderosos quanto no Unreal.

> Fase 1 concluída (compute MVP, v0.1.0) contra o Bevy 0.20.1. Próximo passo: Fase 2 (compute completo). Ver o [CHANGELOG](CHANGELOG.md).

- **Proposta completa:** [docs/proposta.md](docs/proposta.md)
- **Guia:** [primeiro kernel, do zero aos boids](docs/guia/primeiro-kernel.md) · [editor (wgsl-analyzer)](docs/guia/editor-wgsl-analyzer.md)
- **Fase 1 (compute MVP):** [docs/fase-1-design.md](docs/fase-1-design.md) · desempenho do readback em [docs/perf/readback.md](docs/perf/readback.md)
- **Fase 0 (viabilidade, concluída):** [docs/fase-0.md](docs/fase-0.md) · decisões em [docs/decisoes.md](docs/decisoes.md) · spikes em `spikes/`
- **Roadmap:** no beads (`bd ready`, `bd list --type epic`, `bd graph`)

## Começo rápido

```toml
# Cargo.toml (o Prism ainda não está publicado: dependência por caminho)
[dependencies]
bevy = "0.20.1"
bevy_prism = { path = "../prism/crates/bevy_prism" }
```

```rust
use bevy::prelude::*;
use bevy_prism::prelude::*;

#[gpu_type(module = "boids::types", auto_pad)]
#[derive(Clone, Copy)]
struct Boid { pos: Vec2, vel: Vec2 }

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/boids.wesl")]
struct Simulate {
    #[storage(read_write)] boids: GpuBuffer<Boid>,
    #[storage_texture(write, format = "rgba8unorm")] image: GpuTexture,
    #[storage(read_write, atomic)] inside: GpuBuffer<u32>,
    #[uniform] dt: f32,
}

fn setup(mut commands: Commands, mut gpu: GpuAssets) {
    let boids = gpu.buffer(initial_boids());             // Vec<Boid>
    let image = gpu.storage_texture_2d((1024, 1024), TextureFormat::Rgba8Unorm);
    let inside = gpu.counter();
    let k = Simulate { boids: boids.clone(), image: image.clone(), inside: inside.clone(), dt: 1.0 / 60.0 };
    commands.spawn((k, Dispatch::per_element(&boids), RunEvery::Frame));
    commands.spawn(CpuMirror::new(&inside));             // contagem lida de volta na CPU
    commands.spawn((Camera2d, Sprite::from_image(image.0)));
}

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, PrismPlugins))
        .add_kernel::<Simulate>()
        .add_systems(Startup, setup)
        .run();
}

fn initial_boids() -> Vec<Boid> {
    (0..100_000)
        .map(|i| {
            let a = i as f32 * 2.4;
            let pos = Vec2::splat(512.0) + Vec2::from_angle(a) * (i % 400) as f32;
            Boid::new(pos, Vec2::from_angle(a + 1.6) * 60.0)
        })
        .collect()
}
```

```wgsl
// assets/shaders/boids.wesl: os bindings vêm do módulo gerado a partir do struct Rust
import prism_generated::simulate::{boids, image, inside, dt};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= arrayLength(&boids) { return; }
    var b = boids[id.x];
    b.pos += b.vel * dt;
    boids[id.x] = b;
    textureStore(image, vec2<u32>(b.pos), vec4(1.0));
    if b.pos.x < 512.0 { atomicAdd(&inside[0], 1u); }
}
```

O passo a passo completo está no [guia](docs/guia/primeiro-kernel.md). Exemplos prontos:

```sh
cargo run -p bevy_prism --example game_of_life   # 1024², ping-pong entre duas GpuTexture
cargo run -p bevy_prism --example boids          # 100k boids + contagem via CpuMirror
# Teste de fumaça: sai depois de N frames e imprime PASS/FAIL
PRISM_EXIT_AFTER=300 cargo run -p bevy_prism --example boids
```

| `game_of_life` | `boids` |
|---|---|
| ![game of life](docs/img/fase-1/game_of_life.jpg) | ![boids](docs/img/fase-1/boids.jpg) |

## Ideias centrais

1. **Uma única fonte de verdade:** os tipos Rust (`#[derive(GpuType)]`) geram módulos WESL, e a reflection do shader gera os layouts.
2. **Compute sem `RenderApp`:** um dispatch é uma entidade ou um comando no main world. O Prism gera os sistemas de render e a ordenação por recurso da GPU.
3. **Surface materials:** você escreve `fn surface(in) -> Surface` e o resto (forward, deferred, prepass, shadow e OIT) é gerado, sobre um contrato estável `surface@1`.
4. **`GpuBuffer<T>`:** um `ShaderBuffer` tipado que circula entre compute e materiais sem passar pela CPU.
5. **Ferramentas:** erros com arquivo:linha, hot reload, inspector, inspeção de pixel e de thread, testes headless.

## Fases

| Fase | Entrega |
|---|---|
| 0 | Spikes de viabilidade contra o Bevy 0.20 |
| 1 | Compute MVP |
| 2 | Compute completo |
| 3 | Surface materials |
| 4 | Assets e ferramentas |
| 5 | Expansão (custom lighting, post, 2D, VFX) |
| 6 | Shader graph |
| 7 | Upstream para o Bevy |

## Licença

MIT ou Apache-2.0 (a definir).
