# Prism

Materiais e compute shaders de primeira classe para o **Bevy 0.20**. O objetivo é que sejam tão fáceis de usar quanto no Godot ou no Unity, e tão poderosos quanto no Unreal.

> **Fase 5 concluída** (expansão, v0.5.0) contra o Bevy 0.20.1: luz própria nos surface materials (`light()`/`ambient()` do usuário, contrato `light@1`) com os modelos prontos `Toon`, `Foliage` e `Cloth`; `bevy_prism::scene` completo (depth, normal, motion, cor e posição da cena, em materiais e no pós); `PostProcessMaterial` com executor próprio (3D e 2D, lendo o prepass); materiais 2D (`SurfaceMaterial2d`) e sprites (`SpriteSurface`, feature `2d`); partículas na GPU com sub-emissores e colisão (`prism_vfx`); quarentena de material num erro de GPU; e três demos (`toon_scene`, `sprite_game`, `vfx`). Antes: Fase 4 (assets e ferramentas, v0.4.0). Próximo passo: v0.5.1 (ferramentas e pendências da Fase 5). Ver o [CHANGELOG](CHANGELOG.md).

- **Proposta completa:** [docs/proposal.md](docs/proposal.md)
- **Guias:** [primeiro kernel, do zero aos boids](docs/guide/first-kernel.md) · [surface materials, do primeiro `surface()` à grama (e `.mat.ron`, hot reload, glTF)](docs/guide/materials.md) · [compute avançado (grafo, comandos, sequências, views, instâncias, prism_std, recovery, testes)](docs/guide/advanced-compute.md) · [iluminação própria e modelos prontos](docs/guide/lighting.md) · [pós-processamento](docs/guide/post-processing.md) · [2D e sprites](docs/guide/2d.md) · [partículas (`prism_vfx`)](docs/guide/vfx.md) · [debug nos shaders](docs/guide/debug.md) · [inspector](docs/guide/inspector.md) · [editor (wgsl-analyzer)](docs/guide/editor-wgsl-analyzer.md)
- **Fase 5 (expansão: luz, pós, 2D e VFX):** [docs/phase-5-design.md](docs/phase-5-design.md) · contrato de luz em [docs/surface-contract.md](docs/surface-contract.md) §7
- **Fase 4 (assets e ferramentas):** [docs/phase-4-design.md](docs/phase-4-design.md)
- **Fase 3 (surface materials):** [docs/phase-3-design.md](docs/phase-3-design.md) · contrato em [docs/surface-contract.md](docs/surface-contract.md)
- **Fase 2 (compute completo):** [docs/phase-2-design.md](docs/phase-2-design.md) · desempenho: [prism_std](docs/perf/prism_std.md), [custo de CPU contra código à mão](docs/perf/overhead.md)
- **Fase 1 (compute MVP):** [docs/phase-1-design.md](docs/phase-1-design.md) · desempenho do readback em [docs/perf/readback.md](docs/perf/readback.md)
- **Fase 0 (viabilidade, concluída):** [docs/phase-0.md](docs/phase-0.md) · decisões em [docs/decisions.md](docs/decisions.md) · spikes em `spikes/`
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

O passo a passo completo está no [guia](docs/guide/first-kernel.md). Exemplos prontos (em `crates/bevy_prism/examples/`):

| Exemplo | O que mostra | Comando |
|---|---|---|
| `game_of_life` | 1024², ping-pong entre duas `GpuTexture` | `cargo run -p bevy_prism --example game_of_life` |
| `boids` | 100k boids, `#[variant]`, contagem via `CpuMirror` | `cargo run -p bevy_prism --example boids` |
| `instances` | 100k cubos animados por kernel, `GpuInstances` | `cargo run -p bevy_prism --example instances` |
| `fluid` | fluido 2D 512² numa `ComputeSequence` (≈ 50 dispatches, `DoubleBuffer`/`DoubleTexture`, multigrid), mouse | `cargo run --release -p bevy_prism --example fluid` |
| `particles` | 1M partículas com o `prism_vfx`: colisão com a depth do prepass, `Compact` + `RadixSort` de trás para frente, desenho instanciado com mistura alfa | `cargo run --release -p bevy_prism --example particles` |
| `surface_basic` | um surface material derivado: `#[param]`, `#[texture]` pintada por kernel, `#[variant]` | `cargo run --release -p bevy_prism --example surface_basic` |
| `rock` | rochas com musgo: triplanar, musgo como `#[variant]`, umidade por `#[instance]` (frente de chuva) | `cargo run --release -p bevy_prism --example rock` |
| `water` | água: ondas no `vertex()`, transmissão, depth fade (`bevy_prism::scene`), espuma | `cargo run --release -p bevy_prism --example water` |
| `grass` | 1M lâminas: culling por view num kernel (câmeras e cascatas de sombra, `RunInShadowViews`) → `GpuInstances::per_view` + `InstancedMaterial`, vento por `MaterialGlobals`; a grama projeta sombra e recebe a das árvores; `PRISM_GRASS_CAMERAS=2` divide a tela. M4 Pro, v0.3.1 sem sombra da grama: ≈ 160–166 fps a 1280×720 px e ≈ 122 fps a 2560×1440 px; v0.3.2: culling das cascatas ≈ +0,9 ms de GPU (fps não medido: tela bloqueada) ([números](docs/perf/grass.md)) | `cargo run --release -p bevy_prism --example grass` |
| `material_lab` | demo da Fase 4: editar um `.mat.ron` ao vivo no inspector e salvar (uma linha muda), `rocks.glb` com os materiais remapeados, uma lava dinâmica com NaN achado por F6/F7 | `cargo run -p bevy_prism --example material_lab --features inspector` |
| `shading_models` | os modelos `Lit`, `Custom` (`light()` do usuário), `Toon`, `Foliage` e `Cloth` com o mesmo `surface()` | `cargo run -p bevy_prism --example shading_models` |
| `post_effects` | `PostProcessMaterial`: contorno por depth + normal do prepass e uma vinheta escrita pelo usuário | `cargo run -p bevy_prism --example post_effects` |
| `material2d` | `SurfaceMaterial2d` (água animada, ladrilhos com `#[instance]`, vidro com `vertex2d()`) e sprites com `SpriteSurface` | `cargo run -p bevy_prism --features 2d --example material2d` |
| `toon_scene` | demo da Fase 5: personagens `model = Toon` com sombras de direcional e pontual, `Outline` e vinheta | `cargo run -p bevy_prism --example toon_scene` |
| `sprite_game` | demo da Fase 5: `Camera2d`, inimigos com flash e dissolve (`SpriteSurface`), céu `SurfaceMaterial2d`, pós 2D | `cargo run -p bevy_prism --features 2d --example sprite_game` |
| `vfx` | demo da Fase 5: fogos com sub-emissor e faíscas que quicam na cena (`prism_vfx`) | `cargo run --release -p bevy_prism --example vfx` |
| `headless_sum` | 100M números somados sem janela (`PrismHeadlessPlugin`) | `cargo run --release -p bevy_prism --example headless_sum` |
| `std_bench` | tempos de GPU do `prism_std` | `cargo run --release -p bevy_prism --example std_bench` |
| `readback_bench` | custo do readback | `PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=2000 cargo run --release -p bevy_prism --example readback_bench` |
| `bench_raw_vs_prism` | custo de CPU do Prism contra o mesmo compute escrito à mão | `cargo run --release -p bevy_prism --example bench_raw_vs_prism` |

```sh
# Teste de fumaça: sai depois de N frames e imprime PASS/FAIL (e o tempo de frame)
PRISM_EXIT_AFTER=300 cargo run -p bevy_prism --example particles
# Tempo de GPU por frame (PrismTimings) e screenshot
PRISM_GPU_TIMINGS=1 PRISM_SCREENSHOT=shot.png PRISM_EXIT_AFTER=300 cargo run --release -p bevy_prism --example fluid
# Medir fps sem vsync e com a janela em 1 pixel físico por pixel lógico (telas Retina)
PRISM_SCALE_FACTOR=1 PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=900 cargo run --release -p bevy_prism --example grass
```

| `game_of_life` | `boids` |
|---|---|
| ![game of life](docs/img/phase-1/game_of_life.jpg) | ![boids](docs/img/phase-1/boids.jpg) |

| `fluid` | `particles` |
|---|---|
| ![fluid](docs/img/phase-2/fluid.jpg) | ![particles](docs/img/phase-2/particles.jpg) |

![grass](docs/img/phase-3/grass.jpg)

| `rock` | `water` |
|---|---|
| ![rock](docs/img/phase-3/rock.jpg) | ![water](docs/img/phase-3/water.jpg) |

| `material_lab`: slider e Save | `material_lab`: F6 (NaN em magenta) |
|---|---|
| ![material_lab](docs/img/phase-4/material_lab_3_saved.jpg) | ![material_lab NaN](docs/img/phase-4/material_lab_5_nan.jpg) |

| `toon_scene` | `sprite_game` |
|---|---|
| ![toon_scene](docs/img/phase-5/toon_scene.png) | ![sprite_game](docs/img/phase-5/sprite_game.png) |

| `vfx` | `shading_models` |
|---|---|
| ![vfx](docs/img/phase-5/vfx.png) | ![shading_models](docs/img/phase-5/shading_models.png) |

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
| 1 | Compute MVP ✅ (v0.1.0) |
| 2 | Compute completo ✅ (v0.2.0) |
| 3 | Surface materials ✅ (v0.3.0, v0.3.1, v0.3.2) |
| 4 | Assets e ferramentas ✅ (v0.4.0) |
| 5 | Expansão (custom lighting, post, 2D, VFX) ✅ (v0.5.0) |
| 6 | Shader graph |
| 7 | Upstream para o Bevy |

## Licença

MIT ou Apache-2.0 (a definir).
