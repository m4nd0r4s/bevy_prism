# Compute avançado: grafo, comandos, sequências, views, instâncias e `prism_std`

Este guia continua o [primeiro kernel](first-kernel.md) e cobre o que a Fase 2 acrescentou: o grafo de dependências da GPU, os jobs imperativos (`GpuCommands`), as sequências com ping-pong, os modos de execução, os kernels por câmera, o desenho instanciado, os algoritmos prontos do `prism_std`, o recovery e os testes de GPU com `prism_test`. Os exemplos citados estão em [`crates/bevy_prism/examples/`](../../crates/bevy_prism/examples/), e a API completa com os desvios fica em [`docs/phase-2-design.md`](../phase-2-design.md).

| `fluid` (ComputeSequence + multigrid) | `particles` (1M, sort + colisão por depth) |
|---|---|
| ![fluid](../img/phase-2/fluid.jpg) | ![particles](../img/phase-2/particles.jpg) |

> Base: Bevy **0.20.1** e Prism 0.2.0 (Fase 2). Tudo o que aparece aqui vem do `bevy_prism::prelude` (o `prism_std` está em `bevy_prism::std_algos::prelude`).

## 1. O grafo da GPU: quem roda antes de quem

Cada job, comando, sequência, sistema de render do Prism e consumidor (por exemplo, um `GpuInstances`) vira um **nó** do `PrismGraph`. As arestas saem dos acessos que o kernel declara: `#[storage(read)]` lê, `write` escreve e `read_write` faz as duas coisas. A ordem de spawn não importa:

```rust
// Spawnados "ao contrário": o grafo põe o produtor antes do consumidor (RAW).
commands.spawn((Consume { data: d.clone(), out }, Dispatch::per_element(&d)));
commands.spawn((Produce { data: d.clone() }, Dispatch::per_element(&d)));
```

- **Dados:** escritor → leitor (RAW), leitor → próximo escritor (WAR) e escritor → escritor (WAW), na ordem de submissão (`JobOrder`, depois a ordem de spawn).
- **Estágio:** se faltar `GpuStage`, ele é **inferido**: o mais tarde possível antes do primeiro consumidor. Um job global sem consumidor vai para `FrameStart`, e um kernel com `#[view(depth)]` vai para `AfterPrepass`. Para fixar o estágio, ponha o componente `GpuStage::AfterPrepass` na entidade.
- **Restrições explícitas:** `GpuLabel::new("reset")` dá nome a um nó, e `GpuOrder::after("reset").and_before("draw")` força a ordem. Um ciclo vira `error[prism::gpu_cycle]` com o caminho completo; dois escritores sem ordem entre si viram `warning[prism::gpu_ambiguity]` (`GraphSettings { ambiguity: AmbiguityPolicy::Deny, .. }` transforma o aviso em erro).
- **Inspeção:** `Res<PrismGraph>`: `find("label")`, `plan(i)` (estágio, posição, lote), `depends_on(a, b)`, `diagnostics()` e `to_dot()` (Graphviz).
- **Lotes:** dispatches seguidos sem aresta direta entre si dividem um compute pass.

Sistemas de render escritos à mão entram no mesmo grafo:

```rust
fn copy(mut ctx: RenderContext, res: PrismResources, b: Res<Bufs>) {
    let (Some(src), Some(dst)) = (res.buffer(&b.a), res.buffer(&b.b)) else { return };
    ctx.command_encoder().copy_buffer_to_buffer(src, 0, dst, 0, None);
}
app.add_prism_render_system(copy.gpu_reads(&bufs.a).gpu_writes(&bufs.b).gpu_label("copy_a_to_b"));
```

## 2. Comandos imperativos: `GpuCommands` e `GpuAlgorithm`

Para trabalho que nasce de um evento, ou que muda todo frame, grave comandos de qualquer sistema do main world. Eles rodam **uma vez**, no frame em que foram gravados:

```rust
fn explode(mut gpu: GpuCommands, keys: Res<ButtonInput<KeyCode>>, e: Single<&Emitter>) {
    if keys.just_pressed(KeyCode::Space) {
        gpu.dispatch(SpawnBurst { particles: e.buffer.clone(), origin: e.pos.extend(1.0) })
            .threads(500)
            .stage(GpuStage::FrameStart)
            .label("burst");
    }
}
```

- Dentro do mesmo estágio, a **ordem de gravação** é uma restrição dura, mesmo entre sistemas diferentes.
- `gpu.run(algoritmo)` grava um `GpuAlgorithm`, ou seja, vários dispatches **atômicos**: ou rodam todos no frame ou nenhum. O `RecordedRange` devolvido aplica `.stage(..)`, `.label(..)` e `.after(..)` a todos eles.
- Um comando cujo shader ainda carrega é **adiado**, com tudo o que foi gravado depois dele (a fila é FIFO). Para quem grava o mesmo trabalho todo frame, `gpu.pending()` diz se o trabalho anterior ainda está na fila. Assim não se empilham cópias enquanto os shaders carregam:

```rust
fn frame_commands(mut gpu: GpuCommands, b: Res<Bufs>) {
    if gpu.pending() > 0 { return; }          // os shaders ainda carregam
    gpu.run(Compact::new(&b.pairs, &b.flags, &b.alive, &b.count)).stage(GpuStage::AfterPrepass);
    gpu.run(RadixSort::new(&b.keys, &b.scratch).values(&b.vals)).stage(GpuStage::AfterPrepass);
}
```

Seu próprio algoritmo é um `impl GpuAlgorithm { fn record(self, gpu: &mut GpuCommands) {..} fn register(app) {..} }`, registrado com `app.add_gpu_algorithm::<A>()`.

Existe também o nível dinâmico, por nome, sem struct Rust: `ComputeJob::new(kernel_assets.load("shaders/x.wesl#entry")).bind("src", &buf).set("radius", 4.0)`.

## 3. Sequências e ping-pong

`DoubleBuffer<T>` e `DoubleTexture` são dois recursos com uma paridade compartilhada. No kernel, `#[storage(ping_pong)] x: DoubleBuffer<T>` gera `x_in` (leitura, a frente) e `x_out` (escrita, o verso); `#[storage_texture(ping_pong, format = "rgba16float")]` faz o mesmo com texturas (`x_in: texture_2d<f32>`, `x_out: texture_storage_2d`).

- Um **job** troca os lados sozinho depois de cada execução (auto-swap).
- Uma **`ComputeSequence`** são vários dispatches num único nó do grafo, sem auto-swap: as trocas são os `.swap(&x)` que você escreve.

O exemplo [`fluid.rs`](../../crates/bevy_prism/examples/fluid.rs) tem cerca de 50 dispatches por frame numa sequência só:

```rust
let fluid = ComputeSequence::new("fluid")
    .step(Splat { vel: v.clone(), dye: dye.clone(), params: params.clone() }, grid.clone())
    .swap(&vel)
    .swap(&dye)
    .step(Advect { vel: v.clone(), params: params.clone() }, grid.clone())
    .swap(&vel)
    .step(Divergence { vel: v.clone(), div: div.clone(), p: pr.clone() }, grid.clone())
    .swap(&p)
    .repeat(40, |s, _| s.step(Jacobi { p: pr.clone(), rhs: div.clone(), n: 512 }, grid.clone()).swap(&pr))
    .step(Project { vel: v.clone(), p: pr.clone() }, grid.clone())
    .swap(&vel);
commands.spawn((fluid, RunEvery::Frame));
```

Notas:

- **Os passos são imutáveis** depois de montados. Para parâmetros que mudam a cada frame (mouse, `dt`), use um `GpuBuffer` pequeno com cópia na CPU, reescrito com `gpu.write_range(&params, 0, &[p])`. O Bevy reusa o buffer da GPU (`write_buffer`), sem recriar bind groups.
- **Um kernel que só lê** um recurso duplo também declara `ping_pong` e lê `x_in`. Ele **não** pode receber `x.front().clone()`, porque o lado da frente é decidido quando o comando é gravado, não quando a sequência é montada.
- Os nomes dos campos não podem ser palavras reservadas do WGSL (`active`, `filter`, `final`, ..). O erro aparece no shader, com arquivo e linha.
- Uma pressão resolvida só com Jacobi (40 iterações a 512²) apenas "difunde" a divergência. Por isso o `fluid` usa as mesmas 40 iterações como suavizador de um V-cycle multigrid, montado em Rust com `ComputeSequence` (`PRISM_FLUID_SOLVER=jacobi` mostra a diferença).

## 4. Quando rodar: `RunEvery`, `RunOnce`, `RunOnChange`, `RunManual`

| Componente | Execuções |
|---|---|
| `RunEvery::Frame` (padrão) | uma por frame |
| `RunEvery::FixedHz(30.0)` | 30 por segundo de `Time` virtual (até 16 num frame) |
| `RunEvery::Fixed` | uma por execução do `FixedMain` (segue o `FixedUpdate`) |
| `RunOnce` | uma vez (com `RerunOnRecovery`, de novo depois de um recover) |
| `RunOnChange` | quando o componente do kernel muda ou quando um buffer/imagem ligado recebe `AssetEvent::Modified` (escritas da GPU não contam) |
| `RunManual` | uma execução por `gpu.trigger(entidade)` |
| `Paused` | nenhuma |

Valem para jobs e para sequências. `PipelinePolicy::BlockOnFirstUse` faz o primeiro frame esperar o pipeline compilar. O padrão, `SkipUntilReady`, pula frames até o pipeline ficar pronto.

## 5. Kernels por câmera: `#[view]`

```rust
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/collide.wesl")]
struct Collide {
    #[storage(read_write)] particles: GpuBuffer<Particle>,
    #[view] view: ViewBinding,                 // var<uniform> view: View (bevy_render::view::View)
    #[view(depth)] depth: ViewBinding,         // texture_depth_2d (prepass)
    #[view(normal)] normal: ViewBinding,       // texture_2d<f32> (normais do prepass, n*0.5+0.5)
}
commands.spawn((Collide { .. }, Dispatch::per_element(&particles), GpuStage::AfterPrepass));
commands.spawn((Camera3d::default(), Msaa::Off, DepthPrepass, NormalPrepass));
```

- O job roda **uma vez por câmera**, em `@group(1)`; nunca nas views auxiliares das sombras de luzes pontuais/spot, nem numa câmera com `NoPrismViewJobs` (câmeras de apresentação/depuração que não devem repetir o compute). A câmera precisa de `DepthPrepass`/`NormalPrepass` e de `Msaa::Off`: uma textura multisampled não serve. Sem isso, o job não roda naquela câmera (com um aviso, uma vez).
- A depth é com Z invertido e perspectiva infinita: a distância na view é `view.clip_from_view[3][2] / depth`.
- Colisão em espaço de tela só vê o que a câmera vê. Na colisão do `prism_vfx` ([`crates/prism_vfx/src/wesl/collide.wesl`](../../crates/prism_vfx/src/wesl/collide.wesl), um kernel `#[view]` como este, com `bevy_prism::scene::math`), a espessura do teste cresce com o deslocamento do frame, e uma partícula abaixo do chão onde a depth não sabe nada (fora da tela, atrás de um objeto) morre. Desde a v0.5.0 o exemplo [`particles.rs`](../../crates/bevy_prism/examples/particles.rs) usa o `prism_vfx` em vez de kernels próprios; o guia de [partículas](vfx.md) mostra a API.
- Comandos e sequências **não** aceitam kernels com `#[view]`: spawne-os como job.

## 6. Do compute ao desenho: `GpuInstances`

```rust
commands.spawn((
    Mesh3d(meshes.add(Rectangle::new(1.0, 1.0))),
    GpuInstances::indirect_at(&draw, &count, 0),          // contagem = count[0], escrita na GPU
    GpuInstanceMaterial::with_shader(assets.load("shaders/draw.wgsl"))
        .with_blend(InstanceBlend::Alpha),
));
```

- `GpuInstances::count(&buf, n)` usa uma contagem fixa; `indirect(&buf, &args)` lê o `instance_count` de argumentos de desenho; `indirect_at(&buf, &contador, byte)` lê qualquer `u32`.
- O `GpuInstances` é um **consumidor** do grafo: os kernels que escrevem o buffer de instâncias e a contagem rodam antes do desenho.
- O material embutido é Lambert ou `unlit`. Para desenhar as instâncias com um surface material (sombras, prepass, os modelos de luz), use o `InstancedMaterial` ([materiais](materials.md) §9); é o que o `prism_vfx` faz. `with_shader(..)` troca o shader e mantém o contrato de bindings (tabela no rustdoc do `prism_instances`). `InstanceBlend::{Opaque, Alpha, Additive}` controla a mistura: com `Alpha`/`Additive`, a profundidade é testada mas não escrita, e as instâncias são desenhadas **na ordem do buffer**. Para transparência correta, ordene de trás para frente com o `RadixSort`.

## 7. Algoritmos prontos: `prism_std`

```rust
use bevy_prism::std_algos::prelude::*;

fn frame(mut gpu: GpuCommands, b: Res<Bufs>) {
    gpu.run(Compact::new(&b.all, &b.flags, &b.kept, &b.count));      // stream compaction
    gpu.run(ArgsFromCount::new(&b.count, &b.args, 256));              // dispatch indireto
    gpu.run(RadixSort::new(&b.keys, &b.scratch).values(&b.ids));      // LSD, estável
    gpu.run(ExclusiveSum::new(&b.counts, &b.offsets));
    gpu.run(Sum::new(&b.terms, &b.total));                             // u32 | f32; Min, Max, MinMax
}
```

Também há `Histogram`, `GaussianBlur`, `GenerateMips` e `JumpFlood`. Os algoritmos 1D leem o tamanho do buffer na GPU (`arrayLength`) e operam no buffer **inteiro**. Temporários O(n) são seus (`SortScratch::new(&mut gpu, n, true)`). Para ler um resultado na CPU, use `CpuMirror::new(&b.total)`. É assim que o exemplo `fluid` verifica a divergência e o `prism_vfx` conta as partículas vivas, as inversões de ordem e as que atravessaram o chão (`ParticleEffectStats`). Tempos em [`docs/perf/prism_std.md`](../perf/prism_std.md).

## 8. Recovery

```rust
use bevy_prism::gpu::recovery::{RenderErrorHandler, recover_on_device_lost};

app.insert_resource(RenderErrorHandler(recover_on_device_lost));        // Recover em DeviceLost
commands.spawn((Seed { .. }, Dispatch::per_element(&particles), RunOnce, RerunOnRecovery));
fn on_lost(mut ev: MessageReader<GpuStateLost>) { for e in ev.read() { warn!("GPU perdida: {}", e.description); } }
```

O Prism não muda a política do Bevy: quem decide é o handler (`always_recover` serve para testes). No recover, buffers com cópia na CPU voltam com os dados; buffers só-GPU voltam zerados e aparecem em `GpuStateLost::gpu_only_buffers`. Re-semeie-os com `RunOnce` + `RerunOnRecovery`. O readback (`CpuMirror`) sobrevive ao recover.

## 9. Testes de GPU: `prism_test`

```rust
use prism_test::{GpuTestContext, prism_test};

#[prism_test]
fn soma_dobra(gpu: &mut GpuTestContext) {
    gpu.add_kernel::<Double>();
    let data = gpu.buffer(vec![1.0f32; 1024]);
    gpu.run(Double { data: data.clone() }, Dispatch::per_element(&data)); // espera executar
    assert!(gpu.read(&data).iter().all(|&v| v == 2.0));
}
```

Sem adapter (ou com `PRISM_SKIP_GPU=1`), o teste imprime `SKIP` e passa. `update_until(o_que, max_frames, |w| ..)` espera uma condição. `#[prism_test(shuffle_seeds = N)]` embaralha os schedules (feature `prism_test/shuffle`) para provar que a ordem vem do grafo e não do acaso.

## 10. Jobs em arquivo: `.kernel.ron`

Um `ComputeJob` (o kernel por nome, sem tipo Rust) pode ser descrito num arquivo. Os buffers e imagens continuam sendo criados em código e são registrados por nome:

```rust
use prism_asset::prelude::*;
use prism_compute::GpuResourceNames;

app.add_plugins(KernelPresetPlugin);

fn setup(mut commands: Commands, server: Res<AssetServer>, mut gpu: GpuAssets,
         mut names: ResMut<GpuResourceNames>) {
    let heights = gpu.buffer(vec![0.0f32; 64 * 64]);
    names.insert("terrain.heights", &heights);
    // ...
    commands.spawn(KernelPresetJob(server.load("jobs/erosion.kernel.ron")));
}
```

```ron
// assets/jobs/erosion.kernel.ron
(
    kernel: "shaders/erosion.wesl#erode",
    set: ( rate: 0.3, iterations: U32(50), rain: (0.01, 0.0) ),
    bind: ( heights: "terrain.heights", water: "terrain.water", eroded: "terrain.eroded" ),
    defs: ( HIGH_QUALITY: true ),
    dispatch: PerElement("terrain.heights"),   // Threads(x, y, z), Workgroups(..), PerPixel("img")
    run: Every(Frame),                         // Every(FixedHz(30.0)), Every(Fixed), Once, Manual, OnChange
    stage: FrameStart, scope: Global,
)
```

- `set` segue as regras do `.set(..)` do `ComputeJob`: `0.3` é `f32`, `(x, y)` é `vec2`, inteiros são `U32(..)`/`I32(..)`.
- Um nome que não existe (no shader ou no `GpuResourceNames`) vira um `ShaderError` com "você quis dizer" e o job fica parado com `JobStatus::Error`.
- Com hot reload, mudar `set` só troca valores (mesmo pipeline), mudar `defs` cria um pipeline e mudar `kernel` troca o shader.
- Hot reload do `.wesl` de um `ComputeJob`: mudar só o corpo recompila o pipeline no mesmo id; mudar os bindings (layout) cria uma cópia do shader para o layout novo, e o pipeline antigo continua válido. Uma cópia sem job por `ComputeJobCache::keep_frames` frames (padrão 120) é solta, com o núcleo de pipelines do layout (v0.4.0, `hot_kernel_edits_free_copies`).
- O resultado é o mesmo, bit a bit, do job montado em código (`tests/kernel_preset.rs`).

## 11. Medir

- `PrismTimingSettings { enabled: true, diagnostics: true }`: tempo de GPU por nó em `Res<PrismTimings>` (e `prism/gpu/<nó>` no `DiagnosticsStore`). Com os timings ligados, os lotes são desfeitos (um pass por dispatch).
- `PRISM_EXIT_AFTER=N PRISM_NO_VSYNC=1 cargo run --release --example ..`: tempo de frame e `PASS`/`FAIL` dos exemplos.
- Custo de CPU do Prism contra o código à mão: [`docs/perf/overhead.md`](../perf/overhead.md).
- Inspetor de thread (os valores de uma thread de um kernel e os elementos que ela lê): [debug nos shaders](debug.md).
