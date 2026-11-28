# Partículas na GPU: `prism_vfx`

O `prism_vfx` empacota o pipeline de partículas que o exemplo `particles` da Fase 2 montava à mão: nascimento, simulação, colisão com a cena, compactação, ordenação e desenho instanciado, tudo na GPU. Você escreve um **módulo de efeito** em WESL com `spawn()` e `update()` e spawna um `ParticleEffect`. Os exemplos são o [`vfx.rs`](../../crates/bevy_prism/examples/vfx.rs) (fogos com sub-emissor e faíscas que quicam) e o [`particles.rs`](../../crates/bevy_prism/examples/particles.rs) (1M de partículas, 166 linhas).

![vfx](../img/phase-5/vfx.png)

> Base: Bevy **0.20.1** e Prism 0.5.0 (Fase 5). A feature `vfx` do `bevy_prism` é padrão, e o `PrismPlugins` já inclui o `PrismVfxPlugin`. Desenho e desvios em [`docs/phase-5-design.md`](../phase-5-design.md) §5 e "Desvios (Leva 5)". O `prism_vfx` só usa a API pública do Prism (compute, `prism_std`, instâncias, surface materials): é também um exemplo grande de como juntar as peças do [compute avançado](advanced-compute.md).

## 1. Um efeito

```rust
#[derive(VfxModule, Asset, TypePath, Clone)]
#[vfx(shader = "vfx/sparks.wesl", capacity = 65_536, collide = Depth)]
struct Sparks {
    #[param] speed: f32,
    #[param] gravity: f32,
}

app.add_vfx_module::<Sparks>();
commands.spawn((
    ParticleEffect::new(effects.add(Sparks { speed: 9.0, gravity: 9.8 }))
        .spawn_rate(6_000.0)                       // ou .burst(500), ou .on_death_of(pai, n)
        .render(VfxRender::billboard(spark_material))
        .sort(VfxSort::BackToFront)                // VfxSort::None para aditivo
        .collision(VfxCollision { bounce: 0.45, friction: 0.2, floor: Some(0.0), ..default() }),
    Transform::from_xyz(-6.0, 1.2, 1.5),
));
```

```wesl
// assets/vfx/sparks.wesl
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, random, random_direction};
import prism_generated::sparks;

fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;                           // na origem do emissor, parada, vida 1 s
    p.vel = random_direction(in.seed) * sparks::params.speed;
    p.life = 0.8 + 0.6 * random(in.seed ^ 0x9u);
    p.color = vec4<f32>(1.0, 0.7, 0.3, 1.0);
    return p;
}

fn update(in: UpdateInput, p: Particle) -> Particle {
    var q = p;
    q.vel.y -= sparks::params.gravity * in.dt;
    return q;
}
```

O `prism_vfx` integra `pos += vel * dt`, envelhece a partícula e a mata quando `age >= life`, **depois** do seu `update()`.

| `Particle` (fixo na v1) | |
|---|---|
| `pos`, `vel` | `vec3<f32>`, no mundo |
| `age`, `life` | segundos |
| `color` | `vec4<f32>` (o desenho lê) |
| `size` | lado do billboard, em metros |
| `custom` | `vec4<f32>` livre (atributos seus; o filho de um sub-emissor lê o do pai) |

`SpawnInput` traz `particle` (o padrão), `index`, `seed`, `time`, `dt`, `origin` e `world_from_local` (o `GlobalTransform` do emissor) e, num sub-emissor, `from_event` e `parent` (a partícula do pai no instante da morte). `UpdateInput` traz `index`, `seed`, `time`, `dt` e `origin`. Funções: `random`, `random3`, `random_direction`, `random_in_sphere`, `hash_seed`, `life01(p)` (idade de 0 a 1).

| `#[vfx(..)]` | |
|---|---|
| `shader = ".."` | o módulo do efeito |
| `capacity = N` | partículas no máximo (os buffers são criados com esse tamanho) |
| `collide = Depth` | colisão com a depth e as normais do prepass da câmera |

## 2. Nascimentos: taxa, burst e sub-emissores

- `.spawn_rate(r)`: `r` por segundo (acumulado entre frames); `.burst(n)`: `n` de uma vez. Os nascimentos ocupam slots de uma lista de partículas mortas mantida na GPU.
- **Sub-emissores:** `.on_death_of(pai, n)` faz nascer `n` partículas onde cada partícula do efeito `pai` morre, **no mesmo frame**. No `vfx`, cada foguete que morre vira 160 faíscas com a cor dele:

```rust
let rockets = commands.spawn(ParticleEffect::new(rocket).spawn_rate(2.5).render(..)).id();
commands.spawn(ParticleEffect::new(burst).on_death_of(rockets, 160).render(..).collision(floor));
```

```wesl
fn spawn(in: SpawnInput) -> Particle {
    var p = in.particle;
    p.pos = in.parent.pos;
    p.vel = in.parent.vel * 0.25 + random_direction(in.seed) * burst::params.speed;
    p.color = vec4<f32>(hsv_to_rgb(vec3<f32>(in.parent.custom.x, 0.75, 1.0)), 1.0);
    return p;
}
```

## 3. Colisão com a cena

Com `collide = Depth`, um kernel por câmera (`#[view]` com a depth e a normal do prepass, a mesma técnica do [compute avançado](advanced-compute.md) §5, com as contas do `bevy_prism::scene::math`) faz a partícula quicar no que a câmera vê. A câmera precisa de `DepthPrepass`, `NormalPrepass` e `Msaa::Off`. A resposta é do efeito, `VfxCollision`:

| Campo | |
|---|---|
| `bounce` | fração da velocidade normal devolvida |
| `friction` | fração da velocidade tangencial perdida |
| `thickness` | espessura mínima atrás da superfície que ainda conta como "acabou de atravessar" (cresce com o deslocamento do frame) |
| `floor: Some(y)` | o chão da cena: abaixo dele, onde a depth não vê nada (fora da tela, atrás de um objeto), a partícula morre |

Colisão em espaço de tela só vê o que a câmera vê: uma partícula atrás de um objeto não colide com o que está escondido.

## 4. Desenho

`VfxRender::billboard(material)` desenha cada partícula viva como um quad virado para a câmera, com um `SurfaceMaterial` **seu** pelo `InstancedMaterial` (forward, transparente, ordenado pela GPU com `VfxSort::BackToFront`). O material implementa `VfxMaterial` (recebe o buffer de instâncias) e lê a instância num `#[storage(read)]`:

```rust
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/vfx_spark.wesl", model = Unlit, blend = AlphaBlend,
           prepass = false, shadows = false, depth_write = false)]
struct Spark {
    #[param] intensity: f32,
    #[storage(read)] instances: GpuBuffer<InstanceTransform>,
}
impl VfxMaterial for Spark {
    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>) { self.instances = instances; }
}
// um asset de material por efeito:
VfxRender::billboard(sparks.add(Spark { intensity: 1.0, instances: gpu.buffer_uninit(1) }))
```

```wesl
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface};
import bevy_prism::vfx::draw::billboard;
import prism_generated::spark;

fn vertex(in: VertexInput) -> VertexOut {
    return billboard(in, spark::instances[in.instance_index]);   // usa scene::camera_right/up
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let color = spark::instances[in.instance_index].color;        // a cor da partícula
    let a = color.a * (1.0 - smoothstep(0.4, 1.0, length(in.uv * 2.0 - 1.0)));
    if a < 0.004 { discard; }
    s.base_color = color.rgb * spark::params.intensity;
    s.alpha = a;
    return s;
}
```

## 5. Contadores na CPU

`.with_stats()` lê da GPU, por efeito, um `ParticleEffectStats { frame, alive, inversions, tunnel, born, deaths }` (todos do mesmo frame): vivas, inversões na ordem desenhada, partículas abaixo do chão visto, nascimentos e mortes acumulados (`deaths` só num efeito com filhos). O `VfxRuntime` do efeito diz quantos nascimentos a CPU pediu até um frame (`spawned_until(frame)`). O roteiro do `vfx` confere com eles as verificações da §5.3 do desenho numa cena com janela: nascidos = pedidos nos emissores por taxa (0 de erro), foguetes vivos = nascidos − mortos, 0 inversões, 0 partículas atravessando o chão e nascimentos da explosão = 160 × mortes de foguetes.

## 6. Por frame

1. `FrameStart`: contadores, nascimentos (taxa e burst), `update()` (que reconstrói a lista de mortos e grava os eventos de morte), nascimentos dos sub-emissores.
2. Por câmera (`AfterPrepass`), com colisão ou ordem: colisão e chave de profundidade.
3. `Compact` das vivas → `RadixSort` (se ordenado) → `ArgsFromCount` → montagem das instâncias → desenho indireto (`GpuInstances::indirect_at` + `InstancedMaterial`).

Custo, no `particles` (1M, ordenado, com colisão; M4 Pro): 3,68 ms de GPU por frame, contra 3,62–3,66 ms da versão escrita à mão da v0.4.0. A partícula vive em dois buffers (o núcleo de 32 B que a colisão e a ordem leem, e a aparência, gravada só quando muda).

## 7. Limites da v1

- Um tipo de partícula fixo (atributos seus em `custom`); layout do usuário fica para a v2.
- A ordem e a colisão supõem **uma** câmera; vários pontos de vista e um material de billboard pronto (sem escrever o `surface()`) são o prism-0cz.47.
- Sem trilhas, sem malha por partícula, sem LOD por distância, sem física entre partículas.
- A simulação usa 8 storage buffers (o limite padrão do WebGPU).

## 8. Rodando

```sh
cargo run --release -p bevy_prism --example vfx
cargo run --release -p bevy_prism --example particles
PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example vfx        # PASS/FAIL
PRISM_GPU_TIMINGS=1 PRISM_EXIT_AFTER=600 cargo run --release -p bevy_prism --example particles
```
