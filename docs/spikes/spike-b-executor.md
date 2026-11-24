# Spike B — Executor de compute como sistemas de render do Bevy 0.20

> Bevy 0.20.1 (wgpu 30), macOS / M4 Pro / Metal. Protótipo descartável, apenas para obter evidências.

## Perguntas

1. **Estágio global:** um sistema no schedule `RenderGraph` com `.before(camera_driver)` consegue despachar dois kernels A→B (B lê a saída de A) com o resultado correto? Quais são os sets exatos de `RenderGraphSystems`, onde fica o `camera_driver`, e qual é um bom ponto para o "FrameEnd"?
2. **Estágio por view:** um sistema de compute dentro do `Core3d`, entre `Core3dSystems::Prepass` e `Core3dSystems::MainPass`, recebendo a view por `ViewQuery<..>`, roda uma vez por câmera?
3. **Ordenação:** dois sistemas do Prism que tocam o mesmo buffer da GPU sem conflito no ECS podem ser reordenados? `.after()` forte mantém a ordem? A ordem de gravação na GPU é igual à ordem dos sistemas?
4. **Boilerplate mínimo** de um dispatch (para orientar o codegen).

## O que foi feito

- `spikes/spike_b_executor/` (app Bevy completo, janela, 2 câmeras 3D com viewports de 320 e 400 px físicos):
  - `src/main.rs`: plugin com `RenderStartup` (pipelines) → `Render/PrepareBindGroups` (bind groups) → executores no `RenderGraph` (FrameStart: `frame_start → kernel_a → kernel_b`; FrameEnd: `frame_end`) e no `Core3d` (`per_view_system`).
  - `src/kernels.wesl` (A: `a[i]=2i`; B: `b[i]=a[i]+1`), `src/stamp.wesl` (carimbo de ordem), `src/per_view.wesl` (`import bevy_render::view::View;`, lê `view.viewport` com offset dinâmico).
  - **Medição da ordem real na GPU:** um buffer `trace` (contador atômico em `trace[0]`; cada dispatch faz `t = atomicAdd(&trace[0],1)` e grava o seu `STAGE` em `trace[1+t]`), zerado com `clear_buffer` no FrameStart e lido de volta com `Readback`. O `STAGE` de cada carimbo é uma *override constant* (`ComputePipelineDescriptor::constants`). `a` e `b` também são zerados no FrameStart, então se B rodasse antes de A o resultado seria `b[i]=1`.
- `spikes/spike_b_shuffle/` (só `bevy_ecs` com a feature `debug`, para usar `ScheduleBuildSettings::shuffle_seed` sem recompilar o `bevy` inteiro): reproduz o mecanismo do `RenderContext` (um `Deferred<SystemBuffer>` que anexa "comandos" a um recurso no `queue`) e testa 16 seeds.

Comandos (a partir de `spikes/`):

```sh
CARGO_INCREMENTAL=0 cargo run -p spike_b_executor -- main          # Q1 + Q2
CARGO_INCREMENTAL=0 cargo run -p spike_b_executor -- none   xy     # Q3: par sem ordenação, X inserido antes de Y
CARGO_INCREMENTAL=0 cargo run -p spike_b_executor -- none   yx     #     ... Y inserido antes de X
CARGO_INCREMENTAL=0 cargo run -p spike_b_executor -- weak   xy|yx  # Q3: X.before_weak(Y)
CARGO_INCREMENTAL=0 cargo run -p spike_b_executor -- strong xy|yx  # Q3: X.before(Y)
CARGO_INCREMENTAL=0 cargo run -p spike_b_shuffle                   # Q3: 16 seeds de shuffle
```

## Resultados

### Q1 — Estágio global no `RenderGraph`: ✅ viável

Saída (`main`):

```
[Q1] b[i] == 2i+1 para 4096 de 4096 elementos (b[0..4]=[1, 3, 5, 7])
[trace GPU último frame] START → A → B → VIEW(w=320) → VIEW(w=400) → END
[Q1] frames com START primeiro, A antes de B, END último: 30/30
[Q2] frames com exatamente 2 dispatches per-view de views distintas (após B): 30/30
PASS
```

Estrutura do `RenderGraph` (fonte):

- `bevy_render-0.20.1/src/renderer/mod.rs:48-79`: `RenderGraph::base_schedule()` configura `(Begin, Render, Submit, Finish).chain_weak()`. `RenderGraphSystems::{Begin, Render, Submit, Finish}`.
- `bevy_render-0.20.1/src/renderer/mod.rs:82-94`: `render_system` (no `Render` schedule, set `RenderSystems::Render`) faz `world.run_schedule(RenderGraph)`; **depois** cria um encoder próprio com as cópias de screenshot e de **readback** (`gpu_readback::submit_readback_commands`) e faz `queue.submit` (`mod.rs:96-107`), e só então `present`.
- `bevy_core_pipeline-0.20.1/src/lib.rs:64-71`: `camera_driver.in_set(RenderGraphSystems::Render)`; `(submit_pending_command_buffers, handle_uncovered_swap_chains).chain().in_set(RenderGraphSystems::Submit)`.
- `bevy_core_pipeline-0.20.1/src/schedule.rs:136-248`: `camera_driver` (sistema exclusivo) percorre `SortedCameras` (+ views auxiliares `RootNonCameraView`, ex. sombras), insere `CurrentView(entity)` e roda `world.run_schedule(camera.schedule)` (`Core3d`/`Core2d`/custom).
- `bevy_core_pipeline-0.20.1/src/schedule.rs:270-284`: `submit_pending_command_buffers` faz `PendingCommandBuffers::finish()` + **um** `queue.submit` com todos os command buffers do frame.

Pontos de inserção validados:

| Ponto | Registro | Observação |
|---|---|---|
| **FrameStart** | `add_systems(RenderGraph, sys.before(camera_driver))` | Igual aos exemplos `compute_shader_game_of_life.rs:110` e `compute_mesh.rs:60`. Fica implicitamente em nenhum set; a aresta forte com o `camera_driver` (exclusivo) basta. |
| **FrameEnd** | `add_systems(RenderGraph, sys.after(camera_driver).in_set(RenderGraphSystems::Render))` | Roda depois de todas as câmeras e **antes** do `Submit` (o `submit_pending_command_buffers` é exclusivo, então a aresta weak `Render→Submit` é mantida). Os comandos entram no mesmo `queue.submit` do frame. |
| Depois do submit | `in_set(RenderGraphSystems::Finish)` | Só para trabalho de CPU/finalização; comandos gravados via `RenderContext` aqui **não** são submetidos neste frame (o submit já passou) — ficariam para o próximo `Submit`. Não usar para dispatch. |

### Q2 — Estágio por view no `Core3d`: ✅ viável

- Nomes exatos (`bevy_core_pipeline-0.20.1/src/schedule.rs:36-73`): schedule `Core3d` (`bevy::core_pipeline::schedule::Core3d`), sets `Core3dSystems::{Prepass, MainPass, EarlyPostProcess, PostProcess}` encadeados com `chain_weak()`; **`auto_insert_apply_deferred: false`**. O mesmo para `Core2d`/`Core2dSystems`.
- Registro usado (mesmo padrão do SSAO em `bevy_pbr-0.20.1/src/ssao/mod.rs:86-88` e do `copy_deferred_lighting_id` em `bevy_core_pipeline-0.20.1/src/core_3d/mod.rs:159-161`):

```rust
render_app.add_systems(
    Core3d,
    per_view_system.after(Core3dSystems::Prepass).before(Core3dSystems::MainPass),
);

fn per_view_system(view: ViewQuery<&ViewUniformOffset>, mut ctx: RenderContext, r: Option<Res<Ready>>) {
    let offset = view.into_inner();
    let mut pass = ctx.command_encoder().begin_compute_pass(&ComputePassDescriptor::default());
    pass.set_pipeline(&r.per_view);
    pass.set_bind_group(0, &r.view_bind_group, &[offset.offset]); // ViewUniforms, dinâmico
    pass.dispatch_workgroups(1, 1, 1);
}
```

- Evidência: `per_view_system chamado 236 vezes` em ~118 frames (= 2 por frame), e o trace mostra `VIEW(w=320) → VIEW(w=400)`, ou seja, cada dispatch leu a `View` uniform **da sua câmera** (larguras diferentes), na ordem das câmeras (`Camera::order`), depois do FrameStart e antes do FrameEnd.
- `ViewQuery<D, F>` (`bevy_render-0.20.1/src/renderer/render_context.rs:317-405`) lê o recurso `CurrentView` e faz `query.get(entity)`; se a view não casa com a query, o sistema é **pulado** (`SystemParamValidationError::skipped`), não dá erro. Isso é útil para filtrar câmeras (ex. `ViewQuery<.., With<PrismCompute>>`).
- Cuidado: views auxiliares (`RootNonCameraView`, sombras de point/spot light) rodam **outro** schedule (`schedule.rs:221-228`), não o `Core3d`. Um `Scope::PerView` do Prism só vê câmeras.

### Q3 — Ordenação: ⚠️ viável com regra (sempre usar arestas explícitas; weak é seguro só por um detalhe)

**(a) Ordem da GPU == ordem topológica dos sistemas.** Lido no código:

- `RenderContext` (`render_context.rs:233-239`) guarda o encoder num `Deferred<RenderContextState>`. No `SystemBuffer::queue` (`render_context.rs:204-228`) o encoder é finalizado como pendente e **anexado** a `PendingCommandBuffers`.
- Os buffers `Deferred` são aplicados pelo executor em **ordem de índice topológico**: `multi_threaded.rs:764-770` (`for system_index in unapplied_systems.ones()`), no fim do schedule (`multi_threaded.rs:297`) ou nos sync points `ApplyDeferred`. No `Core3d` (sem sync points automáticos) tudo é aplicado no fim de cada execução por câmera, em ordem topológica, mesmo que os sistemas tenham rodado em paralelo.
- `PendingCommandBuffers::finish` (`render_context.rs:117-148`) finaliza encoders em paralelo mas **reordena pelo índice original** (`sort_unstable_by_key(index)`), e o `submit_pending_command_buffers` faz um único `queue.submit` → a GPU executa na ordem de anexação.
- Logo: **ordem na GPU = ordem topológica do schedule** (não a ordem temporal em que as threads rodaram). Confirmado empiricamente pelo trace atômico em todos os modos.

**(b) Sem aresta, a ordem é arbitrária.** Na app real, invertendo só a ordem de inserção:

```
none xy : ... B → rgY → rgX → c3Q → VIEW(w=320) → c3P → c3Q → VIEW(w=400) → c3P → END   (Y antes de X em 30/30 frames)
none yx : ... B → rgX → rgY → c3P → VIEW(w=320) → c3Q → c3P → VIEW(w=400) → c3Q → END   (X antes de Y em 30/30 frames)
```

Ou seja, dois dispatches sobre o mesmo buffer da GPU, sem conflito de ECS e sem aresta, saem na ordem que a toposort escolher — que muda com detalhes irrelevantes (ordem de registro de plugins).

**(c) `before_weak`/`chain_weak` entre sistemas com `RenderContext` é preservado — mas por um detalhe.** Resultado empírico:

```
weak xy  : X antes de Y em 30 frames; P antes de Q em 60 views
weak yx  : X antes de Y em 30 frames; P antes de Q em 60 views
strong xy/yx : idem
```

Motivo (`bevy_ecs-0.20.1/src/schedule/schedule.rs:1504-1527`, `systems_conflict`): a resolução de arestas weak (`resolve_weak_edges`, `schedule.rs:1396-1431`) considera que há conflito se **`from_system.has_deferred()`** (linha 1521). Como `RenderContext` contém um `Deferred`, **toda aresta weak que sai de um sistema com `RenderContext` é mantida**. Além disso, no `RenderGraph` (`auto_insert_apply_deferred = true`) o sync point inserido entre os dois sistemas "quebra" a aresta weak em duas (`flat_node_edges`, comentário em `schedule.rs:1475-1477`), que deixam de ser tratadas como weak. É assim que o próprio Bevy mantém `Prepass → MainPass → ...` (sets `chain_weak`) corretos.

**(d) Shuffle (16 seeds):** ver a saída de `spike_b_shuffle` abaixo.

Saída de `cargo run -p spike_b_shuffle` (par X/Y com `Res<SharedGpuBuffer>` só leitura; "comandos" anexados no `SystemBuffer::queue`, como o `RenderContext`):

```
--- auto_insert_apply_deferred = false (como Core3d/Core2d)
      none: XY= 8 YX= 8  (16 seeds)
      weak: XY=16 YX= 0  (16 seeds)
    strong: XY=16 YX= 0  (16 seeds)
weak_nodef: XY= 8 YX= 8  (16 seeds)
--- auto_insert_apply_deferred = true (como RenderGraph)
      none: XY= 8 YX= 8  (16 seeds)
      weak: XY=16 YX= 0  (16 seeds)
    strong: XY=16 YX= 0  (16 seeds)
weak_nodef: XY= 8 YX= 8  (16 seeds)
PASS (weak com Deferred e strong preservam X→Y em 16 seeds)
```

- `none`: reordenado em 8/16 seeds → a ordem de submissão segue a toposort embaralhada.
- `weak` com `Deferred` (= `RenderContext`): mantido 16/16 (regra `has_deferred` ⇒ conflito).
- `weak_nodef` (mesma aresta weak, mas o sistema grava num `Mutex` dentro de um `Res`, sem `Deferred`): **descartada**, reordenado em 8/16 → é exatamente o cenário do §8.
- `strong`: mantido 16/16.

**Conclusão Q3:** o risco descrito no §8 é real para sistemas **sem nenhuma aresta** (o caso comum quando dois plugins/jobs diferentes tocam o mesmo buffer) e para sistemas que gravem comandos **sem** `Deferred` (ex. encoder guardado num recurso com `Mutex`). Arestas weak saindo de sistemas com `RenderContext` são mantidas hoje, mas isso depende de um detalhe de implementação (`has_deferred` ⇒ conflito) — o Prism deve gerar **arestas fortes** (`.after()/.before()`) a partir do DAG de recursos e não confiar em weak. `.after()` forte manteve a ordem em todas as execuções e seeds.

### Q4 — Boilerplate mínimo de um dispatch: ✅ (base para o codegen)

Por kernel, o código manual tem 4 partes (≈ 60 linhas no spike):

1. **Main world → render world:** handles dos `ShaderBuffer`/`Image` num `#[derive(Resource, ExtractResource, Clone)] #[extract_app(RenderApp)]` + `ExtractResourcePlugin::<T>`. Shader: `Assets<Shader>::add(Shader::from_wesl(src, "path.wesl"))` ou `asset_server.load(..)`.
2. **`RenderStartup`** (re-executado após recovery, ver spike F): `BindGroupLayoutDescriptor::new(label, &BindGroupLayoutEntries::sequential(ShaderStages::COMPUTE, (storage_buffer_sized(false, None), uniform_buffer::<ViewUniform>(true), ..)))` e `pipeline_cache.queue_compute_pipeline(ComputePipelineDescriptor { layout: vec![layout], shader, entry_point: Some("main".into()), constants: vec![("WG".into(), 64.0)], shader_defs, .. })` → guarda `CachedComputePipelineId` num `Resource`.
3. **`Render` / `RenderSystems::PrepareBindGroups`:** `RenderAssets<GpuShaderBuffer>::get(&handle)` → `gpu.buffer`; `pipeline_cache.get_compute_pipeline(id)` (None = pendente); `render_device.create_bind_group(label, &pipeline_cache.get_bind_group_layout(&layout_desc), &BindGroupEntries::sequential((buf.as_entire_binding(), ..)))`. Bindings que dependem da view (`ViewUniforms::uniforms.binding()`) mudam de buffer entre frames → recriar por frame ou cachear por id de buffer.
4. **Executor:** sistema com `RenderContext` (+ `ViewQuery` para per-view): `ctx.command_encoder().begin_compute_pass(..)`, `set_pipeline`, `set_bind_group(0, bg, &dynamic_offsets)`, `dispatch_workgroups`.

Notas para o codegen:

- Um único sistema executor por estágio pode gravar vários dispatches em ordem topológica, dentro de um ou vários `ComputePass` do mesmo encoder — o wgpu insere as barreiras entre dispatches no mesmo pass (A→B correto no spike, inclusive com A e B em passes separados do mesmo encoder).
- `clear_buffer` no encoder (`CommandEncoder::clear_buffer(buf, 0, None)`) funciona como `fill(0)` na GPU.
- *Override constants* (`override STAGE: u32;` + `ComputePipelineDescriptor::constants`) funcionam com WESL na 0.20 → `#[kernel(constants(WG = 128))]` pode mapear direto para isso.
- Política "SkipUntilReady": o spike só insere o recurso `Ready` quando **todos** os pipelines estão compilados; os executores recebem `Option<Res<Ready>>` e retornam se `None`.
- Nomes de sistemas só aparecem com a feature `debug` (`<Enable the debug feature to see the name>` sem ela) — relevante para o dump/inspector do `prism_graph`.

## Implicações para a proposta

Mapeamento `GpuStage` → schedule/sets (substitui os "⚠️ verificar ponto exato" do §7.3 e §17):

| `GpuStage` | Schedule | Registro | Scope padrão |
|---|---|---|---|
| `FrameStart` | `RenderGraph` | `.before(camera_driver)` (opcionalmente `.in_set(RenderGraphSystems::Render)`) | Global |
| `BeforePrepass` | `Core3d` / `Core2d` | `.before(Core3dSystems::Prepass)` | PerView |
| `AfterPrepass` | `Core3d` / `Core2d` | `.after(Core3dSystems::Prepass).before(Core3dSystems::MainPass)` | PerView |
| `AfterMainPass` | `Core3d` / `Core2d` | `.after(Core3dSystems::MainPass).before(Core3dSystems::EarlyPostProcess)` | PerView |
| `PostProcess` | `Core3d` / `Core2d` | `.in_set(Core3dSystems::PostProcess)` (antes de `tonemapping` se precisar de HDR: `.before(tonemapping)`) | PerView |
| `FrameEnd` | `RenderGraph` | `.after(camera_driver).in_set(RenderGraphSystems::Render)` (antes do `Submit`) | Global |
| (readback) | — | o `Readback` do Bevy copia **depois** de todo o `RenderGraph`, em `render_system` | — |

- §8: o argumento central (o scheduler não vê buffers da GPU) está **confirmado** para o caso sem arestas; corrigir o texto: "a ordenação weak só ordena sistemas com acesso conflitante — **e sistemas com buffers `Deferred`, como o `RenderContext`, contam como conflitantes**". A recomendação de o Prism materializar **arestas fortes** continua válida e é a única que não depende de detalhe interno.
- §8.5: "a ordem dos sistemas de render é a ordem dos comandos na GPU" deve ser precisado para "**ordem topológica** (índice no `SystemSchedule`), não a ordem temporal".
- §8.7: o teste com `shuffle_seed` é viável sem recompilar o `bevy` todo só se o teste depender de `bevy_ecs` com `debug`; numa app completa, `features = ["debug"]` no `bevy` recompila tudo (custo de disco/tempo relevante).
- §7.3 `Scope::PerView`: confirmado; `ViewQuery` filtra câmeras e pula as que não casam. Views auxiliares (sombras) não passam pelo `Core3d`.
- §17: o diagrama pode ficar como está, trocando os ⚠️ pela tabela acima; acrescentar que o FrameEnd ainda está **dentro** do mesmo submit do frame e que o `Readback` é anexado depois do `RenderGraph`.

## Notas de API para a implementação real

- Imports: `bevy::core_pipeline::{Core3dSystems, schedule::{Core3d, camera_driver}}`, `bevy::render::renderer::{RenderContext, RenderGraph, RenderGraphSystems, ViewQuery, RenderDevice}`, `bevy::render::render_resource::binding_types::{storage_buffer_sized, uniform_buffer}`, `bevy::render::view::{ViewUniform, ViewUniformOffset, ViewUniforms}`, `bevy::render::{Render, RenderApp, RenderStartup, RenderSystems}`.
- `ComputePipelineDescriptor` (agora em `bevy_material::descriptor`, reexportado em `render_resource`): campos `label, layout: Vec<BindGroupLayoutDescriptor>, immediate_size, shader, shader_defs, entry_point: Option<Cow<str>>, zero_initialize_workgroup_memory, constants: Vec<(Cow<str>, f64)>`.
- `pipeline_cache.get_bind_group_layout(&BindGroupLayoutDescriptor)` devolve o `BindGroupLayout` cacheado (não é preciso criar layouts à mão).
- `RenderContext::add_command_buffer` existe para buffers pré-gravados; `FlushCommands` permite submeter antes do `Submit` (não necessário).
- Sistemas no `Core3d` não têm sync points automáticos: comandos do ECS (`Commands`) emitidos lá só são aplicados no fim de cada execução por câmera.
