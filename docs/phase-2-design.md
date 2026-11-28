# Fase 2 — Desenho e plano (Compute completo)

> Base: v0.1.0 (Fase 1) e Bevy 0.20.1. A visão está em `docs/proposal.md` §6–§8, §11 e §14; a API real da Fase 1 está em `docs/phase-1-design.md` (incluindo as seções "Desvios").
> Cada leva acrescenta aqui uma seção **"Leva N — API e desvios"** com a API pública final.

## Levas e donos

| Leva | Agente | Beads | Crates (dono) |
|---|---|---|---|
| 1 | Grafo | E2_DAG, E2_SYS, E2_VIEW, E2_TIM, E2_IND | `prism_graph` (nova lógica), `prism_compute/src/render*` (executor) |
| 1 | Robustez | E2_REC, RBREC, bug de latência, E2_CAP, E2_TEST, E2_HDL | `prism_gpu` (readback/recovery/capabilities), `prism_test`, `prism_bevy_compat/src/error.rs` |
| 2 | API de jobs | E2_JOB, E2_CMD, E2_DBL, E2_SEQ, E2_RUN | `prism_compute` (job/plugin/kernel), `prism_macros/src/kernel.rs` |
| 2 | Instâncias | E2_INST | `prism_compute/src/instances*` ou crate própria |
| 3 | std | E2_SCAN, E2_RED, E2_SORT, E2_CMP, E2_IMG | `prism_std` |
| 4 | Exemplos | E2_FLU, E2_PAR, X6, M2 | `bevy_prism/examples`, `docs/` |

## Regras (as mesmas da Fase 1)

- O acesso de baixo nível ao Bevy passa só pela `prism_bevy_compat`; o `tests/boundary.rs` tem de continuar verde.
- Seguir as regras de recovery (phase-0 §3.4) e gerar sempre arestas fortes.
- Rustdoc em português, sem warnings de `missing_docs`.
- Testes de GPU auto-verificáveis, que imprimem `SKIP` sem adapter.
- `CARGO_INCREMENTAL=0`; nunca `cargo clean`; parar se o disco tiver menos de 3 GB livres; não fazer commits.
- Terminar com `./scripts/check.sh` verde.

## Leva 1 — Grafo: API e desvios

Beads E2_DAG, E2_SYS, E2_VIEW, E2_TIM, E2_IND. Crates: `prism_graph` (nova, lógica pura), `prism_compute` (executor no render world, glue do main world), `prism_macros` (`#[view]`), `prism_bevy_compat::render` (reexports).

### API pública

**`prism_graph`** (sem GPU, testável na CPU; depende de `bevy`, `prism_bevy_compat` e `prism_gpu` só pelos tipos):

```rust
pub enum GpuStage { FrameStart, BeforePrepass, AfterPrepass, AfterMainPass, PostProcess, FrameEnd } // movido do prism_compute (reexportado lá)
pub enum Access { Read, Write, ReadWrite }                       // movido do prism_compute::kernel (reexportado)
pub enum Scope { Global, PerView }
pub enum GpuResource { Buffer(AssetId<ShaderBuffer>), Image(AssetId<Image>) } // From<&GpuBuffer<T>>, &GpuTexture, &Handle<Image>, ..
#[derive(Component)] pub struct GpuLabel(pub Cow<'static, str>);
#[derive(Component)] pub struct GpuOrder { pub after: Vec<String>, pub before: Vec<String> } // GpuOrder::after("x").and_before("y")
#[derive(Component)] pub struct GpuConsumer { pub stage: GpuStage, pub reads: Vec<GpuResource> } // materiais/GpuInstances (Fase 3)
#[derive(Component)] pub struct GpuAccesses { pub accesses, pub scope, pub min_stage, pub kind_name } // acessos de um nó executável
pub struct GpuNode { name, labels, kind: NodeKind, scope, stage: Option<GpuStage>, min_stage, order, seq, accesses, after, before } // + builder
pub enum NodeKind { Dispatch, RenderSystem, Consumer, Other(&'static str) }
#[derive(Resource)] pub struct GraphSettings { pub ambiguity: AmbiguityPolicy /* Ignore | Warn (padrão) | Deny */, pub batching: bool }
#[derive(Resource)] pub struct PrismGraph;
impl PrismGraph {
    pub fn build(nodes: Vec<GpuNode>, &GraphSettings) -> Self;
    pub fn nodes(), edges() -> &[GraphEdge /* from, to, kind: RAW|WAR|WAW(res)|Order(label) */], plan(i) -> NodePlan { stage, rank, batch, inferred },
           stage_order(stage), batches(stage), diagnostics() -> &[GraphDiagnostic], has_errors(), find(label), depends_on(to, from), to_dot();
}
pub struct GraphDiagnostic { severity, code /* prism::gpu_cycle | gpu_ambiguity | gpu_unknown_label | gpu_stage */, message, path, notes, help } // Display estilo rustc
```

**`prism_compute`** (novos itens; o prelude reexporta os de uso):

```rust
Dispatch::indirect(&args, byte_offset)            // Dispatch::Indirect { buffer, offset }
pub fn fold_workgroups(UVec3, max) -> Result<UVec3, String>
#[derive(GpuType)] DispatchIndirectArgs, DrawIndirectArgs, DrawIndexedIndirectArgs   // módulo WESL `bevy_prism::indirect`
pub trait IndirectAssetsExt for GpuAssets { indirect_dispatch_args, indirect_draw_args, indirect_counter /* [0,1,1] u32 + INDIRECT */, indirect_buffer }
// WESL `bevy_prism::dispatch::linear_index(global_id, num_workgroups, wg_x)` (registrado pelo plugin)

pub struct ViewBinding;                            // marcador dos campos #[view]
// #[view] / #[view(uniform)] → @group(1) var<uniform> v: View;  #[view(depth)] → texture_depth_2d;  #[view(normal)] → texture_2d<f32>
pub enum ViewResource { Uniform, Depth, Normal }; KernelBindingKind::View(..); KernelBinding { group, .. }; VIEW_BIND_GROUP = 1
pub fn view_bind_group_layout(..), kernel_accesses(bindings, resources)

pub trait PrismRenderSystemAppExt { fn add_prism_render_system<M>(&mut self, impl IntoPrismRenderSystem<M>) -> &mut Self; }
pub trait IntoPrismRenderSystem<M> { gpu_reads, gpu_writes, gpu_read_writes, gpu_stage, gpu_label, gpu_after, gpu_before } // em qualquer fn-sistema
pub struct PrismRenderSystem (+ per_view(), gpu_order(i32)); pub struct RenderSystemDesc; #[derive(Resource)] RenderSystemRegistry { get_mut(name) }
#[derive(SystemParam)] pub struct PrismResources { buffer(&GpuBuffer<T>), buffer_by_id, image(id), texture_view(&GpuTexture), texture(&GpuTexture) }

#[derive(Resource)] pub struct PrismTimingSettings { pub enabled: bool, pub diagnostics: bool }   // padrão: desligado
#[derive(Resource)] pub struct PrismTimings { supported: Option<bool>, inside_encoders, nodes: Vec<NodeTiming { name, stage, gpu_ms, runs }>, frames }
PrismComputeSystems::Graph                         // PostUpdate, depois do Plan: monta o PrismGraph
```

```rust
// Exemplo: sistema de render entre dois kernels.
fn copy(mut ctx: RenderContext, res: PrismResources, b: Res<Bufs>) { /* copy_buffer_to_buffer(res.buffer(&b.a)?, .., res.buffer(&b.b)?) */ }
app.add_prism_render_system(copy.gpu_reads(&bufs.a).gpu_writes(&bufs.b).gpu_label("copy_a_to_b"));
commands.spawn((Count { .. }, Dispatch::per_element(&input), GpuOrder::after("reset"), GpuLabel::new("count")));
```

### Semântica do grafo (`PrismGraph::build`)

1. **Restrições duras:** estágios explícitos (7 nós-barreira: `B_s → nó → B_{s+1}`) e `GpuOrder` (casa `GpuLabel`, nome do nó ou `Kernel::NAME`). Um ciclo é `error[prism::gpu_cycle]` com o caminho completo (inclui as barreiras, ex.: `‹início de BeforePrepass›`) e nota por aresta; a restrição que fecha o ciclo é ignorada e o frame continua.
2. **Dados**, por recurso, pela ordem de submissão `(JobOrder, spawn)`: WAW entre escritores consecutivos; leitor depois do último escritor anterior (RAW) e antes do próximo (WAR). Um leitor que vem antes de **todos** os escritores lê o resultado deste frame (RAW de cada escritor) — é o que reordena produtor/consumidor criados invertidos — a não ser que isso feche um ciclo (ping-pong), quando vira WAR (valor do frame anterior). Arestas de dados que contradizem restrições duras ou estágios explícitos são descartadas (leitura entre frames), sem erro.
3. **Inferência de estágio** (nós sem `GpuStage`, dos consumidores para os produtores): limites pelas barreiras alcançáveis; `Global` → o maior entre `FrameStart`/`FrameEnd` que cabe antes do primeiro consumidor (ex.: um job que alimenta um consumidor por câmera vai para `FrameStart`; um que alimenta um nó `FrameEnd`, para `FrameEnd`); `PerView` (kernels com `#[view]`) → o maior estágio por câmera antes do consumidor, ou, sem consumidor, o menor ≥ `min_stage` (`AfterPrepass` com depth/normal, senão `BeforePrepass`). Sem consumidor, `Global` fica em `FrameStart` (compatível com a Fase 1). Sem estágio possível: `warning[prism::gpu_stage]`.
4. **Ambiguidade:** dois escritores com o mesmo `JobOrder`, pelo menos um só-escrita, sem outro caminho entre eles → `warning[prism::gpu_ambiguity]` (`Deny` → erro). Acumulação `read_write`/`read_write` não é reportada.
5. **Ordem:** Kahn com prioridade `(estágio, JobOrder, spawn)`; **lotes:** dispatches consecutivos sem aresta direta entre si partilham um compute pass; sistemas de render ficam isolados.
6. Diagnósticos são logados uma vez cada (`error!`/`warn!`) e ficam em `PrismGraph::diagnostics()`.

### Desvios

- **Executor (E2_DAG/E2_SYS):** cada estágio continua a ter um único executor com arestas fortes no schedule do Bevy (mesma tabela da phase-0 §3.2), mas agora é um **sistema exclusivo** que percorre os nós na ordem do grafo: cada lote vira um compute pass gravado por um sistema one-shot com `RenderContext` (`run_system_cached_with`) e cada sistema do usuário roda como one-shot (`register_boxed_system` no render world) entre eles. Como `run_system` aplica o `Deferred` do `RenderContext` logo após cada execução, a ordem dos command buffers é a do grafo. Consequência: os sistemas `add_prism_render_system` **não** entram no schedule do Bevy nem recebem `.after()/.before()` — a posição é garantida por construção, independente do scheduler (mais forte que arestas). Por isso `add_prism_render_system` recebe só o sistema (o estágio vai em `.gpu_stage(..)`, ou é inferido), e não `(Core3d, sistema)` como na proposta §7.6. Nos estágios por câmera, o sistema roda uma vez por câmera (`CurrentView`/`ViewQuery` funcionam; `ViewQuery` que não casa = sistema pulado).
- **Onde o grafo é montado:** no **main world** (`PostUpdate`, `PrismComputeSystems::Graph`), a partir dos jobs válidos (`GpuAccesses`, calculado no `plan_jobs` de cada kernel), dos `GpuConsumer` e do `RenderSystemRegistry`. O plano de cada job (componente interno `JobSchedule`: estágio, posição, lote, nome) e o dos sistemas (`RenderSystemSchedule`) são extraídos; o render world só ordena por posição. Assim o `PrismGraph` é um recurso do main world (inspector) sem canal extra.
- **`JobOrder`** passou a ser uma **preferência** do grafo: decide a direção das dependências de dados e desempata; para restrições duras, `GpuOrder`. `GpuStage` sem componente agora é **inferido** (antes: sempre `FrameStart`).
- **`GpuStage` e `Access`** moraram para o `prism_graph` (reexportados com o mesmo caminho em `prism_compute`). `KernelBinding` ganhou `group`; `Kernel::resources()` continua só com o `@group(0)` (os `#[view]` não têm recurso por instância).
- **`#[view]` (E2_VIEW):** campos marcadores `ViewBinding` (`#[view]`, `#[view(uniform)]`, `#[view(depth)]`, `#[view(normal)]`), em `@group(1)`; a view uniform é `bevy_render::view::View` com offset dinâmico (`ViewUniformOffset`); depth/normal vêm do `ViewPrepassTextures` (`DepthPrepass`/`NormalPrepass` na câmera). Bind group por (kernel, câmera) em cache pelos ids do wgpu. Câmera com MSAA (textura multisampled) ou sem a textura pedida: o job não roda nela (aviso uma vez). Um kernel com `#[view]` num estágio global explícito → `JobStatus::Error`. Views auxiliares (sombras) não passam pelo `Core3d` (phase-0).
- **Indireto/dobra (E2_IND):** `Dispatch::indirect` valida `BufferUsages::INDIRECT` e o offset (erro → `JobStatus::Error` com mensagem clara) e conta como leitura do buffer no grafo. A dobra (> `max_compute_workgroups_per_dimension`) vale para `threads*`/`per_element`/`per_pixel` 1D: `y = ceil(x/max)`, `x = ceil(x/y)`; o shader **tem de** linearizar com `num_workgroups` (`bevy_prism::dispatch::linear_index`) e testar o limite. 2D/3D acima do limite → `JobStatus::Error`. `Dispatch::workgroups` é passado como está (o teste de recovery da Robustez usa 1 000 000 workgroups para provocar um erro de validação real).
- **Timings (E2_TIM):** implementação própria (o `RenderDiagnosticsPlugin` do Bevy só mede na GPU em Vulkan/DX12). `QuerySet` de 512 timestamps + 3 slots de resolve/readback (recurso `init_gpu_resource`, recriado no recover); resolve no `RenderGraph` depois do executor `FrameEnd`, `map_async` no `RenderSystems::Cleanup`, leitura no frame seguinte. Com os timings ligados, os lotes são desfeitos (um pass por dispatch) para medir por nó; sistemas do usuário só são medidos com `TIMESTAMP_QUERY_INSIDE_ENCODERS` (o Metal do M4 Pro não tem: sem linha para `copy_a_to_b`). `PrismTimingSettings::diagnostics` publica `prism/gpu/<nó>` (ms) no `DiagnosticsStore`. Debug groups: pass `prism_<estágio>/lote<N>` (ou `/<nó>`), e `push_debug_group(<nó>)` por dispatch.
- **Compat:** `render` ganhou `CurrentView`, `ViewUniform`, `ViewUniforms`, `ViewPrepassTextures` e `wgpu_extra::{QuerySet, QuerySetDescriptor, QueryType, ComputePassTimestampWrites}` (a dependência `wgpu` foi acrescentada pela Robustez).
- **Shuffle de schedule:** não rodado. A ordem dentro do estágio não depende mais do scheduler (um único sistema exclusivo grava tudo em sequência), e os executores mantêm as mesmas arestas fortes da Fase 1. O equivalente barato está em `prism_graph/tests/dag.rs::input_order_does_not_change_plan` (permutações da entrada → mesmo plano). Rodar com `#[prism_test(shuffle_seeds = N)]` exige a feature `prism_test/shuffle` (recompila o Bevy inteiro): fica para quando o disco/tempo permitirem.

### Testes

- `crates/prism_graph/tests/dag.rs` (19 testes de CPU): RAW com spawn invertido, cadeia, ping-pong (com e sem seed), WAR entre escritores, leitor antes de todos os escritores com `GpuOrder`, desempate `JobOrder`→spawn, direção pelos `JobOrder`, invariância à ordem de entrada, ciclo de `GpuOrder` com o caminho, `GpuOrder` contra estágio explícito, leitura entre frames, inferência (FrameEnd, consumidor por câmera, PostProcess em cadeia, sem consumidor, `min_stage`, depois de `AfterMainPass`), `PerView` em estágio global, lotes, ambiguidade (`Warn`/`Deny`/`Ignore` e os casos não ambíguos), rótulo desconhecido com sugestão, DOT.
- `crates/prism_compute/tests/gpu_graph.rs` (GPU, `harness = false`, `SKIP` sem adapter):

```
PASS DAG: produtor antes do consumidor (spawn invertido, sem JobOrder)
PASS sistema de render intercalado entre dois kernels
PASS ordem do PrismGraph (produce → copy → consume; view_probe em AfterPrepass)
PASS #[view] + #[view(depth)]: cada câmera lê os próprios dados (64, 96)
PASS Dispatch::indirect com args escritos por kernel (reset → count → fill)
PASS Dispatch::threads > 65535 workgroups dobrado em Y
PASS timings de GPU por nó
```

- `gpu_kernels.rs` (Fase 1) continua com as 9 verificações `PASS` no executor novo; `prism_test --test recovery` (Robustez) passa (`device_lost` e `validation`); exemplos `boids` e `game_of_life` com `PRISM_EXIT_AFTER=200`: `PASS`, sem diagnósticos do grafo.

## Leva 1 — Robustez: API e desvios

Beads: E2_REC (prism-qzi.12), RBREC (prism-qzi.24), bug de latência (prism-qzi.25), E2_CAP (prism-qzi.13), E2_TEST (prism-qzi.14), E2_HDL (prism-qzi.15).

### Readback próprio (`prism_gpu::readback`, RBREC)

```rust
#[derive(Resource, Default)] pub enum ReadbackBackend { #[default] Prism, Bevy }  // lido quando o readback é criado
pub const READBACK_RING_SLOTS: usize = 3;
pub struct GpuRead<T> { pub entity, data, pub frame_age: u32, pub frame: u32 }      // + frame (novo)
impl CpuMirror<T> { pub fn frame(&self) -> u32; /* latest, frame_age, updates como antes */ }
#[derive(Resource)] pub struct ReadbackLatency(pub u32);                            // última idade medida
```

- `GpuRead`/`CpuMirror` usam **sempre** o caminho do Prism (o do Bevy fica disponível para comparação com `ReadbackBackend::Bevy`). A API pública (`commands.readback(&b).once()/.every_frame()`, `CpuMirror::new`) não mudou.
- Fluxo: pedido extraído → no `RenderSystems::Cleanup` (depois do submit do frame), `copy_buffer_to_buffer` para um staging `MAP_READ` livre do ring do pedido + `submit` próprio + `map_async` → no `ExtractSchedule` seguinte, `poll` não bloqueante e cópia direta do staging para o destino no main world (`MainWorld`, novo reexport em `compat::readback`): o `Vec<T>` do `CpuMirror` é reaproveitado; o `GpuRead<T>` é disparado no `PreUpdate`. Com todos os stagings em voo, o pedido pula a cópia daquele frame.
- O ring é `init_gpu_resource` (recriado no `RenderStartup`). O callback do `map_async` só grava um estado atômico; `get_mapped_range` (que no wgpu 30 devolve `Result`) roda fora do callback e dentro de um `catch_unwind`. Em `DeviceLost`, o staging vira "falhou" e é descartado, sem pânico (provado em `prism_test/tests/recovery.rs`, que lê por `CpuMirror` antes, durante e depois do recover).
- **Desempenho** (`readback_bench`, 1M `u32`/frame, headless, release; detalhes em `docs/perf/readback.md`): sem readback p50 ≈ 1,09 ms; Prism ≈ 1,20 ms; Bevy ≈ 1,54 ms. O caminho do Prism é mais barato que o do Bevy, por isso é o padrão sempre (não só com recovery).

### Latência real (bug prism-qzi.25)

- Cada cópia leva a etiqueta `FrameCount` extraído − 1 (= o frame do main world cujo estado foi renderizado); na entrega, `frame_age = FrameCount atual − etiqueta`. É medido, não estimado.
- Medição (`prism_test/tests/readback_latency.rs`, kernel que grava o `FrameCount` na GPU, 300 frames, `frame_age == FrameCount − valor gravado` em 100% das chegadas): Prism sem pipelined → 2 (alguns 3); Prism com pipelined → 2 ou 3 (conforme a GPU termina antes do extract seguinte). O caminho do Bevy chega com **3** com e sem pipelined (a estimativa antiga dizia 2/1); a estimativa do `ReadbackLatency` para o backend Bevy passou a 3.

### Recovery (`prism_gpu::recovery`, E2_REC)

```rust
pub fn prism_error_handler(..) -> RenderErrorPolicy;    // instalado pelo PrismGpuPlugin::finish
#[derive(Resource)] pub struct UserRenderErrorHandler(pub RenderErrorHandlerFn);
pub fn recover_on_device_lost(..); pub fn always_recover(..);   // handlers prontos
#[derive(Resource)] pub struct GpuRecoverySettings { residual_window_frames: u32 /*3*/, max_recoveries: u32 /*8*/, wgpu_settings: WgpuSettings }
#[derive(Resource)] pub struct GpuRecoveryState;        // recoveries(), residual_errors(), is_recovering()
#[derive(Resource)] pub struct GpuDeviceGeneration;     // .get(): +1 a cada RenderStartup (Arc nos dois mundos)
#[derive(Message)] pub struct GpuStateLost { error: ErrorType, description, recovery: u32, gpu_only_buffers: Vec<AssetId<ShaderBuffer>> }
// prism_compute:
#[derive(Component)] pub struct RerunOnRecovery;        // no prelude
```

- O wrapper delega ao handler que estava instalado (do usuário ou o padrão do Bevy, que sai do app). Se o usuário inserir outro `RenderErrorHandler` depois, um sistema no `First` move-o para `UserRenderErrorHandler` e reinstala o wrapper. Ou seja, **o Prism não muda a política**: para recuperar, o handler do usuário devolve `Recover` (ou usa `recover_on_device_lost`/`always_recover`).
- Em `Recover`: emite `GpuStateLost` (os buffers sem `MAIN_WORLD` vão em `gpu_only_buffers`) e abre a janela de tolerância. Um erro que chega enquanto o recover não terminou, ou até `residual_window_frames` depois, é **residual** (regra 4): vira outro `Recover` silencioso, sem mensagem nova. Acima de `max_recoveries`, devolve `StopRendering` e `AppExit::error()`.
- `poll` não bloqueante por frame no `Render` (`Cleanup`), além do `poll` do extract do readback (regra 3). Com ele, o `DeviceLost` de um `destroy()` é tratado já no frame seguinte.
- `keep_cpu_copy`: verificado. `params` (com cópia na CPU) volta com os dados; o buffer só-GPU volta zerado e é re-semeado pelo `RunOnce` + `RerunOnRecovery`.
- Ganchos no `prism_compute` (arquivo próprio `src/recovery.rs`; uma linha no `plugin.rs`, `mod`/`pub use` no `lib.rs`): `rerun_after_recovery` (no `GpuStateLost`, os jobs `RerunOnRecovery` + `Paused` sem `RunOnce` voltam a ter `RunOnce`), `apply_compute_disabled` e `init_kernel_render_resources::<K>(app)` (`#[doc(hidden)]`: inicializa `KernelPipelines<K>` quando o kernel é registrado depois do `RenderStartup`, usado pelo `prism_test`).
- Teste (`cargo test -p prism_test --test recovery`): 100k partículas, `RecSeed` (`RunOnce` + `RerunOnRecovery`) num buffer só-GPU, `RecClear` + `RecStep` por frame, `CpuMirror` do contador. Cenário `device_lost` (`wgpu::Device::destroy()` real) e `validation` (job com 1 000 000 de workgroups). Os dois dão `PASS`: `GpuStateLost` com o buffer certo, geração do device 1 → 2, `RecSeed` rodou 2×, 100 000 partículas válidas e o tick a avançar 30 frames depois, e `params` lido de volta igual. No `device_lost`, o erro de validação residual do device destruído foi absorvido (`residuais 1`).

### Capacidades (`prism_gpu::capabilities`, E2_CAP)

```rust
#[derive(Resource)] pub struct GpuCapabilities { has_device, adapter_name, backend, compute, subgroups, subgroup_min_size, subgroup_max_size,
    mesh_shaders, timestamps, timestamps_inside_passes, texture_binding_arrays, buffer_binding_arrays, storage_binding_arrays,
    max_binding_array_elements, max_workgroups_per_dimension, max_invocations_per_workgroup, max_workgroup_size: UVec3,
    max_workgroup_storage_bytes, max_storage_buffer_binding_size, max_storage_buffers_per_stage, storage_formats: Vec<StorageFormatSupport> }
impl GpuCapabilities { fn none(); fn from_parts(..); fn from_device(&RenderDevice, Option<&RenderAdapter>, Option<&RenderAdapterInfo>); fn storage_format(fmt) }
#[derive(Resource, Default)] pub enum ComputeFallback { Error, #[default] Warn, Disable }
impl ComputeFallback { pub fn decide(self, &GpuCapabilities) -> FallbackAction }   // lógica pura
#[derive(Resource)] pub struct ComputeDisabled { pub reason: String }
```

- O recurso é calculado no `finish` do `PrismGpuPlugin` (já existe no `Startup`) e recalculado no `First` quando o `RenderDevice` do main world muda (recover). Sem device: `GpuCapabilities::none()`.
- `Error` → `error!` + `AppExit::error()`; `Warn` → aviso; `Disable` → insere `ComputeDisabled`, e o `prism_compute` pausa todos os jobs (com `JobStatus::Error`) e os despausa se o compute voltar.
- Testes sem GPU: perfil WebGL2 falso (`WgpuLimits::downlevel_webgl2_defaults`, sem `COMPUTE_SHADERS`), desktop falso, `decide` e os sistemas (insere/remove `ComputeDisabled`, emite `AppExit`).
- A compat (`error.rs`) ganhou: `RenderAdapter`, `RenderAdapterInfo`, `RenderDevice`, `WgpuFeatures`/`WgpuLimits`/`DownlevelFlags`/`DownlevelCapabilities`/`TextureFormatFeatureFlags`, `poll_device`, `destroy_device` (testes), `downlevel_capabilities`, `texture_format_features` e `probe_adapter`. Para isso a compat depende do `wgpu` 30.0.2 diretamente (mesma versão e features do Bevy, sem recompilação).

### `prism_test` (E2_TEST)

```rust
pub struct GpuTestContext;   // App headless: DefaultPlugins sem janela/winit, sem PipelinedRenderingPlugin (padrão) + plugins do Prism
impl GpuTestContext {
    fn new() -> Option<Self>; fn with_config(GpuTestConfig { pipelined, shuffle_seed }) -> Option<Self>;
    fn buffer<T>(Vec<T>) -> GpuBuffer<T>; fn buffer_uninit<T>(n) -> GpuBuffer<T>; fn buffer_desc(desc); fn assets(|&mut GpuAssets| ..);
    fn add_kernel::<K>(); fn run<K: Kernel>(kernel, dispatch);   // RunOnce + BlockOnFirstUse, espera executar; pânico com o JobStatus::Error
    fn read<T>(&GpuBuffer<T>) -> Vec<T>; fn update(); fn update_n(n); fn update_until(what, max_frames, |&mut World| bool) -> u32;
    fn spawn(bundle) -> Entity; fn app(); fn world(); fn world_mut(); fn adapter_name(); fn set_frame_budget(n);
}
#[prism_test] fn t(gpu: &mut GpuTestContext) { .. }                  // prism_macros/src/prism_test.rs; corpo pode devolver Result<(), E>
#[prism_test(shuffle_seeds = N)] fn t(gpu: &mut GpuTestContext) { .. }
```

- **Desvio:** `gpu.run(kernel, dispatch)` recebe o `Dispatch` (o exemplo da proposta não tinha). Os kernels podem ser registrados depois do primeiro frame (`init_kernel_render_resources`).
- SKIP: `PRISM_SKIP_GPU`, ou `probe_adapter()` sem adapter, ou sem render world → `None`; o `#[prism_test]` imprime `SKIP <nome>` e passa. Um mutex global serializa os contextos do mesmo binário; o `LogPlugin` só entra no primeiro. As esperas falham na hora se o app pedir para sair (erro de render com o handler padrão), em vez de esperar o timeout.
- **Shuffle:** o `shuffle_seed` do `ScheduleBuildSettings` só existe com a feature `debug` do `bevy_ecs`. A feature opt-in `prism_test/shuffle` liga `bevy/debug` (uma dependência direta de `bevy_ecs` quebraria os derives do Bevy na crate, porque o `BevyManifest` passaria a resolver `bevy_ecs`). Com ela, cada semente cria um contexto novo e aplica `shuffle_seed` a **todos** os schedules do main e do render world. Sem ela, o teste roda 1× e avisa. Custo medido: ligar a feature cria um segundo conjunto de artefatos do Bevy (`cargo test -p prism_compute --features prism_test/shuffle --test prism_test_kernels`: 40 s e +0,35 GB com o cache deste `target/`, que já tinha artefatos com `debug`; a phase-0 estima um build frio do Bevy em ~3 min e ~3 GB). Por isso não está no `check.sh`. Resultado: `produce_consume_order_is_schedule_independent` ok com 4 sementes.
- Migração: `crates/prism_compute/tests/prism_test_kernels.rs` reescreve os cenários 1 (ordem produce/consume com `JobOrder`, com `shuffle_seeds = 4`), 2 (`RunOnce` + `override WG`) e 4 (`#[variant]`) do `gpu_kernels.rs` com `#[prism_test]` (o `gpu_kernels.rs` continua, porque cobre a execução simultânea dos cenários num app só). `prism_compute` ganhou a dev-dependency `prism_test` (ciclo de dev-dependency, permitido pelo Cargo).
- Bead prism-aov.16 (golden images, Fase 3) segue aberto. O TODO está no rustdoc do `prism_test`.

### Headless (E2_HDL)

```rust
pub struct PrismHeadlessPlugin;   // bevy_prism (e prelude): App::new().add_plugins((MinimalPlugins, PrismHeadlessPlugin))
```

- Adiciona o que falta entre `WindowPlugin` (sem janela, `ExitCondition::DontExit`), `AssetPlugin`, `ImagePlugin`, `MeshPlugin`, `CameraPlugin`, `RenderPlugin`, `CorePipelinePlugin` e os três plugins do Prism. **Desvio da §7.8:** não dá para usar só o render mínimo. O `RenderPlugin` precisa de `Assets<Mesh>` (`MeshPlugin`) e do `ClearColor` (`CameraPlugin`), e os command buffers do `RenderGraph` só são submetidos pelo `submit_pending_command_buffers` do `CorePipelinePlugin`. Sem ele, os dispatches são gravados e marcados como executados, mas nunca chegam à GPU (o resultado vinha zerado).
- Exemplo `crates/bevy_prism/examples/headless_sum.rs` (`-- --len N`): 100M `u32` em 4 buffers de 25M (`keep_cpu_copy = false`), 4 jobs `RunOnce` com redução por workgroup e um contador atômico de 64 bits (vai-um pelo valor antigo do `atomicAdd`). Em release: `soma na GPU: 12751085686 (281 ms desde o início)`, `PASS: GPU == CPU (100000000 números)`, 1,3 s no total.

### Outros desvios e notas

- `readback_bench` aceita `PRISM_READBACK_BACKEND=bevy`.
- O `PrismGpuPlugin` agora registra o readback, o recovery e as capacidades. O `ReadbackLatency` inicial é 2 (Prism) ou 3 (Bevy).

## Leva 2 — Instâncias: API e desvios

Bead E2_INST (prism-qzi.10). Crate nova `prism_instances` (no `PrismPlugins` e no prelude do `bevy_prism`); compat: módulo novo `prism_bevy_compat::mesh_render`. Nenhuma linha no `prism_compute` (usa só a API pública: `GpuConsumer`, `add_prism_render_system`, `RenderSystemRegistry`, `PrismResources`).

### API pública

```rust
#[derive(GpuType)] #[gpu(module = "bevy_prism::instances")]
pub struct InstanceTransform { pub position_scale: Vec4 /* xyz pos local, w escala */, pub color: Vec4 } // ::new(pos, scale, cor)
#[derive(Component)] #[require(NoFrustumCulling, NoAutomaticBatching)]
pub struct GpuInstances;   // junto com Mesh3d(handle)
impl GpuInstances {
    fn count<T: GpuType>(&GpuBuffer<T>, n: u32) -> Self;
    fn indirect<T: GpuType, A: DrawArgs>(&GpuBuffer<T>, args: &GpuBuffer<A>) -> Self;   // A = DrawIndirectArgs | DrawIndexedIndirectArgs | u32
    fn indirect_at<T, A>(&GpuBuffer<T>, count_buffer: &GpuBuffer<A>, byte_offset: u64) -> Self; // ex.: contador atômico (0)
    fn set_count(&mut self, n); fn instances(); fn instance_count() -> &InstanceCount; fn consumer() -> GpuConsumer;
}
pub enum InstanceCount { Fixed(u32), Indirect { args: Handle<ShaderBuffer>, byte_offset: u64 } }
pub trait DrawArgs: GpuType { const INSTANCE_COUNT_OFFSET: u64 = 4; }
#[derive(Component, Default)] pub struct GpuInstanceMaterial { pub lighting: InstanceLighting /* Unlit | Lambert { direction, ambient } */, pub shader: Option<Handle<Shader>> }
// ::unlit(), ::with_shader(h)
pub struct PrismInstancesPlugin;  pub const INSTANCES_SHADER: Handle<Shader>; pub const INSTANCES_SHADER_SOURCE: &str; pub const COUNT_COPY_LABEL = "prism_instances::count";
```

```rust
// Culling na GPU (tests/gpu_instances.rs): reset → cull (atomicAdd em args[1]) → desenho indireto.
let args = gpu.indirect_buffer(vec![0u32; 5]);          // DrawIndexedIndirectArgs como u32 (atômicos)
commands.spawn((Mesh3d(cube), GpuInstances::indirect(&visible, &args), GpuInstanceMaterial::unlit()));
commands.spawn((Cull { all, visible, args: args.clone(), bounds }, Dispatch::per_element(&all), GpuOrder::after("reset")));
commands.spawn((CullReset { args }, Dispatch::threads(1), GpuLabel::new("reset")));
```

### Como funciona

- **Grafo:** um sistema no `PostUpdate` (antes de `PrismComputeSystems::Graph`) insere/atualiza o `GpuConsumer::new(AfterPrepass)` que lê o buffer de instâncias e o de contagem (removido junto com o `GpuInstances`). Um job global sem `GpuStage` que escreve esses buffers é inferido para `FrameStart` (no teste: `reset FrameStart#0, cull FrameStart#1, cópia AfterPrepass#2`).
- **Contagem indireta:** o buffer de argumentos que o desenho usa é **interno** (por entidade, refeito a cada frame) com `index_count`/`first_index`/`base_vertex` certos para a posição da mesh no `MeshAllocator` do Bevy (as meshes ficam em slabs partilhados: os argumentos escritos pelo usuário não teriam os offsets certos). O sistema de render `prism_instances::count` (registrado com `add_prism_render_system`, estágio `AfterPrepass`) copia **só** os 4 bytes do `instance_count` do buffer do usuário (`copy_buffer_to_buffer`). Os acessos dele (leitura de todos os buffers de contagem) são atualizados por frame via `RenderSystemRegistry::get_mut`, e ele fica desligado sem instâncias indiretas. O grafo ordena-o depois dos kernels que escrevem a contagem (RAW). O usuário só precisa de `COPY_SRC` (padrão do `GpuBuffer`), não de `INDIRECT`.
- **Render:** `SpecializedMeshPipeline` próprio (chave: formato do alvo da câmera, MSAA, topologia, shader); `@group(0)` = `ViewUniform` (offset dinâmico), `@group(1)` = `instances` (storage) + `InstanceParams` (`world_from_local` da entidade, luz, flags). Só a posição do vértice (`@location(0)`) é usada; a normal é plana, das derivadas da posição no fragment (funciona com qualquer mesh). Sempre `draw_indexed_indirect`/`draw_indirect` (também na contagem fixa). Um item `Transparent3d` (`add_transient`) por entidade e câmera.
- **Gancho da Fase 3:** `GpuInstances` só descreve a fonte (buffer + contagem); o material decide o desenho. `GpuInstanceMaterial::shader` já permite trocar o shader mantendo o contrato de bindings (tabela no rustdoc do crate). O `SurfaceMaterial` da Fase 3 deve ler a mesma fonte (o `PreparedInstances` do render world já tem, por entidade, o bind group `@group(1)` e os argumentos) e trocar só o pipeline.
- **Recovery:** pipeline e cache de especializações são `init_gpu_resource`; buffers de argumentos/parâmetros e bind groups são refeitos por frame.

### Desvios

- **Crate própria** em vez de `prism_compute/src/instances*`: zero conflito com a leva "API de jobs" e o `prism_compute` não passa a depender do pipeline 3D.
- **Material embutido mínimo, não PBR:** Lambert com uma luz direcional fixa (ou `Unlit`); as luzes da cena, sombras e o tonemapping no shader (câmeras sem HDR) não são aplicados.
- **Fase `Transparent3d`, não `Opaque3d`:** o item é ordenado e escreve/testa profundidade, mas é desenhado depois dos opacos e não entra no prepass (sem depth/normal prepass, sem SSAO/TAA motion vectors). O `Opaque3d` binned exige o protocolo `DirtySpecializations`/`PendingQueues` e fica para a Fase 3 com o `SurfaceMaterial`.
- **Culling do Bevy desligado:** `#[require(NoFrustumCulling)]` (o AABB da mesh não diz onde estão as instâncias); `NoAutomaticBatching` evita que o batching do Bevy funda dois `GpuInstances` com a mesma mesh num item só (o segundo seria pulado). `Visibility` é respeitada; `RenderLayers` não (o item vai para todas as câmeras 3D).
- **`GpuMesh::new(&vertices, &indices).indirect(&args)` não implementado** (geometria gerada na GPU; precisa de vertex pulling a partir de storage buffers). TODO no rustdoc do `prism_instances` e nota no bead prism-qzi.10.

### Testes

- `crates/prism_instances/tests/gpu_instances.rs` (GPU, `harness = false`, `SKIP` sem adapter; 3 câmeras com alvo `Image`, `Msaa::Off`, verificação por pixels dos `Screenshot::image`):

```
plano: reset FrameStart#0, cull FrameStart#1, cópia AfterPrepass#2
PASS culling na GPU + GpuInstances::indirect: instance_count = Some(5000) (esperado 5000), metade esquerda 66.0% coberta, metade direita 0 px
PASS GpuInstances::count(&buf, 4): 4 quadrantes verdes true, centro [0, 0, 0, 255] (5ª instância não desenhada)
PASS GpuInstanceMaterial::with_shader (instâncias Vec4): centro [255, 0, 255, 255], canto [0, 0, 0, 255]
PASS grafo: reset → cull → cópia do instance_count (prism_instances::count)
```

- Exemplo `crates/bevy_prism/examples/instances.rs`: 100 489 cubos (grade 317²) animados por um kernel (onda), `GpuInstances::count`, Lambert. `PRISM_EXIT_AFTER=300 PRISM_NO_VSYNC=1`, release, M4 Pro, janela 1280×720 (escala 2×): média 6,25 ms (160 fps), p50 5,71 ms, p95 15,02 ms; `PASS: 100489 instâncias; altura do cubo 0 = 0.65 (219 valores distintos)`. Screenshot: `docs/img/phase-2/instances.jpg`.

![instances](img/phase-2/instances.jpg)

## Leva 2 — API de jobs: API e desvios

Beads E2_JOB, E2_CMD, E2_DBL, E2_SEQ, E2_RUN. Crates: `prism_compute` (arquivos novos `dynamic.rs`, `commands.rs`, `double.rs`, `sequence.rs`, `runs.rs`, `step.rs`; `render.rs`/`plugin.rs`/`graph.rs`/`kernel.rs`/`job.rs` alterados) e `prism_macros/src/kernel.rs` (`ping_pong`). Nenhum item público existente foi renomeado (`GpuStage`, `Access`, `GpuConsumer`, `PrismResources`, `Dispatch`, `DrawIndirectArgs` continuam iguais).

### API pública

```rust
// E2_JOB — nível 1, dinâmico por nome
#[derive(Asset)] pub struct KernelAsset { pub shader: Handle<Shader>, pub entry: String, pub path: Option<String> }
#[derive(SystemParam)] pub struct KernelAssets;   // .load("shaders/x.wesl#entry") -> Handle<KernelAsset> (sem #: "main"), .add, .get
pub fn load_kernel_asset(&mut World, &str) -> Handle<KernelAsset>;
#[derive(Component)] pub struct ComputeJob;       // requer JobStatus etc. (como os kernels)
impl ComputeJob { new(h), bind(nome, &GpuBuffer|&GpuTexture|&Handle<Image>|JobResource::sampler(..)), bind_sampler,
                  bind_double(nome, &DoubleBuffer) /* nome_in/nome_out */, bind_double_texture, set(nome, f32|u32|i32|bool|VecN|UVecN|IVecN|Mat4),
                  set_uniform(nome, &T: GpuType), shader_def(ShaderDefVal), named(..) }
pub fn resolve_compute_job(nome, entry, &ComputeJob, &ShaderReflection) -> Result<ResolvedJob, ShaderDiagnostic>; // lógica pura, testada na CPU

// E2_CMD — nível 3, imperativo
#[derive(SystemParam)] pub struct GpuCommands;
impl GpuCommands { dispatch(impl IntoComputeStep) -> DispatchBuilder, swap(&impl Swappable), run(impl GpuAlgorithm) -> RecordedRange, trigger(Entity) }
impl DispatchBuilder { threads, threads_3d, workgroups, per_element, per_pixel, indirect, with(Dispatch), stage, label, after, before, order, policy }
impl RecordedRange { stage, label, after, before, len }        // aplica a todos os comandos do algoritmo
pub trait GpuAlgorithm { fn record(self, &mut GpuCommands); fn register(&mut App) {} }
pub trait GpuAlgorithmAppExt { fn add_gpu_algorithm<A: GpuAlgorithm>(&mut self) }
pub trait IntoComputeStep  /* K: Kernel, ComputeJob, ComputeStep */;  pub struct ComputeStep;  // kernel sem o tipo

// E2_DBL — ping-pong
pub struct DoubleBuffer<T>;  // new(a, b), front(), back(), buffers(), swap(), swap_state(), resources()
pub struct DoubleTexture;    // idem com GpuTexture
pub struct SwapState;        // paridade partilhada (Arc); front_index(), swap()
pub enum PingPongSide { In, Out };  pub trait Swappable;  pub trait DoubleAssetsExt for GpuAssets { double_buffer, double_buffer_uninit, double_texture_2d, double_texture_3d }
// #[storage(ping_pong)] x: DoubleBuffer<T>                      → x_in: var<storage, read> + x_out: var<storage, read_write>
// #[storage_texture(ping_pong, format = "..")] x: DoubleTexture → x_in: texture_2d<f32> + x_out: texture_storage_2d<fmt, write>
// KernelResource::{DoubleBuffer, DoubleImage} { ids, swap, side }

// E2_SEQ
#[derive(Component)] pub struct ComputeSequence;  // new(nome), step(k, Dispatch), step_labeled(rótulo, k, Dispatch), swap(&x), repeat(n, |s, i| ..), len()

// E2_RUN
pub enum RunEvery { Frame, FixedHz(f32), Fixed }   // perdeu `Eq` (f32)
#[derive(Component)] pub struct RunOnChange;  #[derive(Component)] pub struct RunManual;
PrismComputeSystems::{PlanDynamic, Runs}            // novos conjuntos em PostUpdate: Plan → PlanDynamic → Runs → Graph
```

### Como funciona

- **Passos apagados (`step.rs`).** `ComputeJob`, `ComputeSequence` e `GpuCommands` usam o mesmo mecanismo: um passo guarda o kernel sem o tipo (`Box<dyn StepKernel>`, implementado para todo `K: Kernel` e para `ComputeJob`). No main world, o passo valida a sua variante (a mesma validação/cache por variante dos jobs tipados — `plan_variant::<K>` saiu de `plan_jobs` — ou a resolução por nome do `ComputeJob`) e produz um `ExtractedStep`; no render world, o `ExtractedStep` leva a função que o prepara com o núcleo de pipelines do seu kernel (`PipelineCore`, partilhado com o caminho tipado). Os jobs tipados spawnados como entidade continuam no caminho por kernel (`prepare_jobs::<K>`).
- **`PipelineCore` (render).** O que era o `KernelPipelines<K>` virou um núcleo não genérico (layouts, pipelines por variante + entry point + constantes, bind groups por `(chave, combinação de paridades)`, bind groups de view). Os bind groups não usados no frame anterior são descartados (antes: por entidade viva). Kernels dinâmicos têm núcleos em `DynamicPipelines` (`init_gpu_resource`, recriado no recover), por shader + entry + layout.
- **Ping-pong.** A paridade de cada recurso duplo é um `Arc` partilhado pelos dois mundos, mas **só o render world a troca**: ao gravar um dispatch, os bind groups das 2^N combinações de paridade (N ≤ 4 recursos duplos distintos) já estão preparados e o executor escolhe o da paridade atual; depois do dispatch aplica as trocas (auto-swap e `.swap()`). Por isso é exato com pipelined rendering, com várias execuções no mesmo frame e entre passos de sequência. `DoubleBuffer::swap()` no main world é enfileirado e aplicado no `ExtractSchedule` (main world parado → sem corrida). No grafo, os dois lados contam como `ReadWrite`.
- **Execuções (`runs.rs`).** Componente interno `JobRuns` (obrigatório em todo job), decidido em `PrismComputeSystems::Runs`. `Frame`/`FixedHz`/`Fixed` = N execuções neste frame (perdidas se o pipeline não estiver pronto); `RunOnChange`/`RunManual` = contador monotônico de pedidos, e o render world guarda por entidade quantos já executou (o mesmo canal `JobFeedback` do `RunOnce`), então um pedido nunca roda duas vezes nem se perde. Jobs com 0 execuções continuam a ser extraídos (o pipeline é preparado e o `JobStatus` fica `Ready` antes do primeiro disparo). Várias execuções no frame = o mesmo dispatch repetido seguido no mesmo nó. Prioridade: `RunOnce` > `RunManual` > `RunOnChange` > `RunEvery`. `FixedHz` usa o `Time` virtual (máx. 16 por frame); `Fixed` conta as execuções do `FixedMain` (sistema no `FixedFirst`, zerado no `First`). `RunOnChange` = `Changed<componente>` (inclusive na criação) ou `AssetEvent::Modified` de um buffer/imagem ligado (`PrismComputeSystems::Plan` agora roda depois de `AssetEventSystems`); escritas da GPU não contam; mudanças antes de executar coalescem.
- **Sequência.** Decisão: **um nó** do grafo (acessos = união dos passos; estágio do `GpuStage` da entidade ou inferido). No render world os passos viram dispatches consecutivos com o mesmo `rank`/lote (um compute pass; a ordenação estável mantém a ordem), repetidos se a sequência roda mais de uma vez no frame. Tudo ou nada: só roda se todos os passos estão prontos; `JobStatus` = pior dos passos. Dentro da sequência **não há auto-swap** (as trocas são os `.swap()` escritos, como no exemplo da proposta §7.5). O `ComputeSequence::new(nome)` insere `GpuLabel(nome)` se faltar; os timings são por passo com o nome `"<sequência>/<kernel>"` (repetições somam em `PrismTimings`, `runs` = número de execuções).
- **Comandos.** `GpuCommands` grava num recurso (`GpuCommandQueue`); `plan_commands` (`PlanDynamic`) planeja e cada comando vira um nó do grafo com os acessos do kernel. Ordem de gravação = restrição dura entre comandos com o mesmo estágio (explícito ou ambos inferidos), via rótulos ocultos `__prism_cmd_<seq>`; entre sistemas vale a ordem em que rodaram. Rodam uma vez, no frame em que foram planejados (gravados antes de `PlanDynamic`; depois, no seguinte). Política padrão `BlockOnFirstUse`. O cache de bind groups de um comando é chaveado por (nome, n-ésimo comando com esse nome no frame), estável entre frames.

### Desvios

- **`Handle<Kernel>` → `Handle<KernelAsset>` via `KernelAssets::load`**, não `asset_server.load("x.wesl#entry")`: no Bevy 0.20, com rótulo no caminho o loader é escolhido pela extensão (`AssetLoaders::find`), o que colidiria com o `ShaderLoader` do `.wesl`. O `load` carrega o `Shader` e cria o asset na hora (mesmo caminho → mesmo handle).
- **`ComputeJob` só usa `@group(0)`**; texturas amostradas só `f32` filtráveis sem multisample; sem storage texture atômica nem `sampler_comparison`. Todo binding do shader composto (de todos os entry points do arquivo) precisa de `.bind` — a reflection não diz quais o entry point usa. Uniforms não são ligados a buffers: são montados a partir dos `.set` (membros sem valor = 0). A resolução roda a cada frame (barata; sem cache por job).
- **`.set` em override aceita qualquer escalar** (conversão para o `f64` das constantes, com verificação de inteiro/sinal para `u32`/`i32`); em uniform o tipo WGSL e o tamanho têm de casar exatamente.
- **Comandos/sequências não aceitam kernels com `#[view]`** (erro no `JobStatus`/log). Kernels tipados usados por eles têm de estar registrados com `add_kernel` (um `GpuAlgorithm` faz isso em `register`).
- **Comando com shader ainda não carregado é descartado** (`debug!`), não adiado. *(Mudou na leva 3: agora é adiado, ver "Leva 3 — prism_std".)*
- **Ping-pong em estágios por câmera**: o auto-swap acontece a cada execução gravada, ou seja, uma vez por câmera.
- **`KernelBinding::name` continua `&'static str`**: os nomes descobertos pela reflection são internados (um por nome distinto no processo).
- `TriggerGpu` como `EntityCommands` não foi feito: o disparo é `GpuCommands::trigger(e)`.

### Testes

- `crates/prism_compute/tests/jobs_api.rs` (`#[prism_test]`, 7 testes; shaders `dyn_scale`, `dyn_seed`, `append`, `pp_inc`, `jacobi`, `tick` em `crates/prism_compute/assets/shaders/`):

```
PASS ComputeJob dinâmico: bind/set por nome (uniform, membro, override)
PASS ComputeJob: nome errado → ShaderError com "você quis dizer"
PASS RunEvery::FixedHz(30): 29.8 execuções/s
PASS RunEvery::Fixed: 64 execuções para 64 FixedUpdate
PASS GpuCommands: ordem de gravação entre dois sistemas ([1, 2, 3, 1, 2, 3, 1, 2, 3])
PASS DoubleBuffer: 39 execuções, frente = 39, trás = 38
PASS DoubleBuffer: troca explícita e 3 execuções no mesmo frame (frente = 42)
PASS RunManual: só roda com trigger (2 + 1 disparos → 3 execuções)
PASS RunOnChange: 3 execuções (criação, componente, buffer) em 80+ frames
PASS ComputeSequence: Jacobi 40 iterações == CPU (erro máx. 0e0)
PASS ComputeSequence: timings por passo (jacobi/jacobi × 40)
```

- `tests/kernel_cpu.rs`: `ping_pong_generates_in_out_bindings` e `compute_job_resolution_by_name` (bind/set/override, acessos, "você quis dizer", binding não ligado, tipo errado, entry point). Testes de unidade em `double.rs`, `runs.rs`, `render.rs`.
- `gpu_kernels.rs`, `gpu_graph.rs`, `prism_test_kernels.rs` e `prism_test --test recovery` continuam verdes; `PRISM_EXIT_AFTER=200` em `boids` e `game_of_life`: `PASS`. `./scripts/check.sh` verde.

## Leva 3 — prism_std: API e desvios

Beads E2_SCAN, E2_RED, E2_SORT, E2_CMP, E2_IMG. Crate `prism_std` (no `PrismPlugins` e no `PrismHeadlessPlugin`; reexportada como `bevy_prism::std_algos`, também no prelude, para não sombrear o `std` do Rust). Usa só a API pública das outras crates, mais uma correção no `prism_compute::commands` (abaixo).

### API pública

```rust
pub struct PrismStdPlugin;                    // = add_gpu_algorithm de todos (idempotente)
pub const MAX_ELEMENTS: u32 = 1 << 28;        // limite dos algoritmos 1D (arena de somas)
pub fn subgroups_enabled() -> bool;           // GpuCapabilities::subgroups do device atual
// todos os algoritmos 1D: .subgroups(bool) força o caminho com/sem subgroups

scan::{ExclusiveSum, InclusiveSum}::new(&input: GpuBuffer<u32>, &output)          // wrapping
reduce::{Sum, Min, Max}::<T>::new(&input: GpuBuffer<T>, &out: GpuBuffer<T>)       // T: u32 | f32 (ReduceElement)
reduce::MinMax::<T>::new(&input, &out: GpuBuffer<T::Pair>)                       // UVec2 | Vec2, 1 elemento
sort::SortScratch::new(&mut GpuAssets, capacity, with_values)
sort::RadixSort::new(&keys: GpuBuffer<u32>, &scratch).values(&vals: GpuBuffer<T /* 4 bytes */>)
compact::Compact::<T>::new(&src: GpuBuffer<T>, &flags: GpuBuffer<u32>, &dst, &count: GpuBuffer<u32>)  // T: múltiplo de 4 bytes
indirect::ArgsFromCount::new(&count, &args: GpuBuffer<A>, workgroup_size).count_index(i).args_index(j)
histogram::Histogram::new(&data: GpuBuffer<u32>, &bins: GpuBuffer<u32>).shift(s).accumulate()
image::StdImageFormat { Rgba8Unorm, Rgba16Float (padrão), Rgba32Float }
image::GaussianBlur::new(&DoubleTexture, sigma).format(f)  |  ::with_scratch(&img, &tmp, sigma)
image::MipChain::new(&mut GpuAssets, &base, size, format, levels /* 0 = completa */); GenerateMips::new(&chain)
image::JfaScratch::new(&mut GpuAssets, size); JumpFlood::new(&seeds, &sdf_out /* r32float */, &scratch).empty_distance(d)
image::gaussian_radius(sigma) -> u32
prelude::*   // os tipos acima
```

```rust
fn frame(mut gpu: GpuCommands, b: Res<Bufs>) {
    gpu.run(Compact::new(&b.all, &b.visible, &b.kept, &b.count));
    gpu.run(ArgsFromCount::new(&b.count, &b.args, 64));
    gpu.run(RadixSort::new(&b.keys, &b.scratch).values(&b.ids));
    gpu.run(ExclusiveSum::new(&b.counts, &b.offsets)).label("offsets");
}
```

### Como funciona

- **Shaders embutidos.** Cada kernel interno é um `#[derive(Kernel)]` com `shader = "embedded://prism_std/k/<kernel>.wesl"`. O WESL vem de um modelo em `src/shaders/*.wesl` (`include_str!`): `{{K}}` vira o módulo de bindings gerado do kernel e `{{ENTRY}}` os entry points com e sem subgroups. O resultado é registrado no `EmbeddedAssetRegistry`. Um só modelo serve, por exemplo, aos três formatos do blur. O código partilhado (scan de workgroup, constantes) está no módulo `prism_std::common` (`register_wesl_module`). Nada depende da pasta `assets` do usuário.
- **Tamanhos na GPU.** Os algoritmos 1D começam com um dispatch de 1 thread (`setup`). Ele lê `arrayLength` da entrada (ou `256 × tiles`, no histograma de dígitos do sort) e escreve `n`, os blocos por nível e os argumentos indiretos, dobrados em Y acima de 65 535. Os passes seguintes usam `Dispatch::indirect`. A CPU nunca precisa saber `n`, e o algoritmo opera sobre o buffer inteiro.
- **Arena com handles constantes.** `info` (8 slots × 4 `u32`), `args` (8 slots × 2 níveis × 3 `u32`, `INDIRECT`), `sums` (2¹⁹ + 4096 `u32`, ≈ 2 MB) e dois buffers mudos. São `ShaderBuffer`s em `uuid_handle!` constantes, criados pelo plugin, então o `record` (sem acesso ao `World`) referencia-os por `GpuBuffer::from_handle`. Algoritmos gravados no mesmo frame usam a arena em sequência: a ordem de gravação é restrição dura entre comandos e o grafo ordena pelos acessos. Os slots são scan/reduce/compact (0), chaves do sort (1), histograma de dígitos do sort (2) e histograma (3).
- **Scan** (blocos de 1024 = 256 threads × 4): setup, somas dos blocos dos níveis 0 e 1, scan do nível 2 (1 workgroup), do nível 1 e do nível 0 com o deslocamento. São 6 dispatches. O scan de workgroup usa `subgroupInclusiveAdd` mais o scan serial dos totais dos subgroups (qualquer tamanho de subgroup) com `@if(SUBGROUPS)`; sem subgroups, Hillis-Steele em memória compartilhada.
- **Reduce:** a mesma estrutura de níveis sobre pares `(x, y)` em bits `u32`. `FLOAT` faz `bitcast<f32>`, e `constants::OP` escolhe soma, mínimo, máximo ou mínimo+máximo. Com subgroups, a redução de workgroup é uma borboleta com `subgroupShuffleXor`; sem eles, uma árvore em memória compartilhada.
- **Compact:** setup, as somas por bloco dos flags (`p.z = 1`: valor = `flag != 0`), o scan delas e um passe que refaz o scan dos flags dentro do bloco e copia `size_of::<T>() / 4` palavras. Nenhum temporário O(n). A thread do último elemento grava `count[0]`.
- **Radix sort** (LSD, 4 passes de 8 bits, tiles de 4096 chaves): `count` (histograma de dígitos em memória compartilhada → `hist[dígito × tiles + tile]`), o scan exclusivo do `hist` (o mesmo scan, slot 2) e `scatter`. No `scatter`, cada pedaço de 256 chaves é ordenado pelo dígito em memória compartilhada com splits estáveis de 1 bit (8 scans de workgroup; um bit extra no pedaço incompleto leva os inválidos para o fim). Cada chave vai para `offset[dígito, tile]` + as do mesmo dígito já gravadas no tile + a posição no pedaço. As chaves (e valores) vão e voltam entre o buffer do usuário e o `SortScratch`, e terminam no buffer do usuário.
- **Histograma:** clear (opcional) e contagem por tiles de 4096. Com ≤ 4096 bins, atômicos em memória compartilhada somados no global no fim; acima disso, atômicos globais.
- **Imagens:** entradas como `#[texture]` (`textureLoad`, sem sampler) e saídas como `#[storage_texture(write)]` com o formato no kernel (`StdBlurRgba8/16f/32f`, `StdDown*`). O blur faz dois passes (frente → trás → frente). O JFA usa `#[storage(ping_pong)]` com auto-swap a cada passo: `init`, passos `2^(k-1)..1` mais um passo extra de 1 (JFA+1) e `final` (distância euclidiana → `r32float`).

### Correção de biblioteca (prism_compute, `commands.rs`)

- **Bug:** um comando cujo shader (ou uma variante nova) ainda não estava pronto era **descartado** no `plan_commands`. Num `GpuAlgorithm` de vários dispatches, isso fazia rodar só **parte** do algoritmo: os passes já prontos rodavam com os dados intermediários de outro frame, ou com lixo. Toda variante nova (por exemplo `.subgroups(true)`, `inclusive`) começa pendente por um frame. Assim, qualquer `gpu.run(algoritmo)` gravado uma vez, no início ou com uma variante nova, era perdido ou corrompido.
- **Correção:** os comandos de um `GpuCommands::run` formam um **grupo atômico** (`RecordedCommand::group`, aplicado também às trocas). O plano processa blocos (um grupo ou um comando avulso). Um bloco pendente volta para a fila **com tudo o que vem depois dele** (FIFO: a ordem de gravação se mantém) e roda no primeiro frame em que estiver pronto. Um bloco com erro é descartado inteiro. Depois de `MAX_COMMAND_DEFER_FRAMES` (600) frames pendente, o comando é descartado com `warn!`. `GpuCommandQueue::len()/is_empty()` contam os adiados: depois do `PostUpdate`, `is_empty()` quer dizer "tudo o que foi gravado roda neste frame". É o que os testes usam para esperar um algoritmo.
- Consequência documentada: um comando gravado **todo frame** antes de o shader carregar acumula e roda N vezes no primeiro frame pronto.
- Teste: `prism_compute/tests/jobs_api.rs::gpu_algorithm_deferred_until_shader_ready`, sem aquecimento. Grava `TwoTags` (2 dispatches) e mais um comando avulso antes de o shader carregar e confere `[3, 1, 2, 3]` (contagem 3, ordem 1, 2, 3). Antes da correção, o log ficava vazio.

### Desvios

- **Temporários O(n) são do chamador** (estilo CUB): `RadixSort::new(&keys, &scratch)` em vez de `RadixSort::new(&keys)`, e `JumpFlood::new(&seeds, &sdf, &scratch)`. O `record` não tem acesso ao `World` (não dá para criar assets lá) nem sabe `n` (o `GpuBuffer` não guarda o tamanho). Tudo o que é O(1) ou limitado fica na arena interna.
- **`GaussianBlur::new(&DoubleTexture, sigma)`** em vez de `(&img, sigma)`: a textura de trás é a intermediária (ou `with_scratch(&img, &tmp, sigma)`). O formato vai em `.format(..)`, porque o `GpuTexture` não diz o formato e ele faz parte do kernel.
- **`GenerateMips::new(&MipChain)` com níveis em texturas separadas**, não os mips de uma única `Image`: o Prism só liga a view inteira de uma imagem (não há binding de um nível de mip como storage texture), e o `DownsamplePipeline` do Bevy roda fora dos comandos/grafo do Prism. TODO para a Fase 3: `KernelResource` com view por nível de mip; aí `GenerateMips::new(&img)` passa a escrever os mips da própria `Image`.
- **Subgroups decididos ao gravar:** um `AtomicBool` global copiado de `GpuCapabilities::subgroups` no `First`. O `record` não lê recursos. Num processo com dois devices diferentes, vale o do último `App` atualizado; `.subgroups(bool)` força.
- **Limites:** 2²⁸ elementos nos algoritmos 1D; `Rgba32Float` precisa de `FLOAT32_FILTERABLE` para ser lido; JFA até 65 535 px por lado (coordenadas em 16 bits).
- **Desempenho do sort:** ≈ 1 Gchave/s em 16M (17 ms). Os splits de 1 bit no `scatter` são o gargalo; multisplit por subgroup (ballot) fica como TODO.

### Testes

`crates/prism_std/tests/std_algorithms.rs` (`#[prism_test]`, 9 testes; com e sem subgroups quando o device tem; `n ∈ {1, 31, 256, 1000, 65537, 1M}`; shaders auxiliares de E/S de texturas em `crates/prism_std/assets/shaders/`):

```
PASS scan exclusivo/inclusivo (shared|subgroups) n = [1, 31, 256, 1000, 65537, 1000000]
PASS reduce Sum/Min/Max/MinMax u32 e f32 (shared|subgroups)     // f32: |erro| ≤ 1e-5 · Σ|x|
PASS RadixSort chave-valor estável (shared|subgroups) + duplicadas/iguais/invertidas/ordenadas
PASS RadixSort só chaves (n = 70000)
PASS Compact<u32> (shared|subgroups); PASS Compact<Vec4> (n = 5000, 715 mantidos)
PASS ArgsFromCount (0, 1, 1000, 64×65535, 64×65536 → dobra em Y)
PASS Histogram (256 bins locais, 10000 globais, accumulate, shift)
PASS GaussianBlur rgba16float 64×48 σ=2 / 37×53 σ=4 / 130×9 σ=0.8: erro máx. ≤ 8.9e-4; rgba8unorm 40×30: 3.3e-3
PASS GenerateMips 64×64 (7 níveis) e 40×24 (6 níveis): erro máx. 4.3e-4 vs média 2×2
PASS JumpFlood 64×48 (12 sementes), 100×37 (40), 33×65 (1): erro máx. 0.000 px vs força bruta, 100% exatos
PASS Compact → RadixSort → Histogram → ExclusiveSum → Sum no mesmo frame (n = 300000)
```

Desempenho: exemplo `crates/bevy_prism/examples/std_bench.rs` (`PrismTimings`, 1M e 16M; imagens 1024² e 4096²). Tabelas debug e release em [`docs/perf/prism_std.md`](perf/prism_std.md). Em release, 16M: scan 1,02 ms, soma 0,43 ms, compact 1,17 ms, histograma 0,86 ms, sort 17 ms (chaves) / 17–25 ms (chave+valor). Em 4096²: blur σ=4 7,0 ms, mips 0,92 ms, JFA 20 ms.

## Leva 4 — Exemplos: desvios

Beads E2_FLU, E2_PAR e X6, mais a documentação. Exemplos em `crates/bevy_prism/examples/` (`fluid.rs`, `particles.rs`, `bench_raw_vs_prism.rs`), shaders em `crates/bevy_prism/assets/shaders/{fluid,particles}/`. Os exemplos usam só o `bevy_prism::prelude` (e o `std_algos::prelude`). O `bench_raw_vs_prism` usa as APIs internas do Bevy de propósito, porque é a referência sem Prism (os exemplos ficam fora do `tests/boundary.rs`). Por isso o `bevy_prism` ganhou a dev-dependency `prism_bevy_compat`, para o `QuerySet` do cronômetro.

### Mudanças de biblioteca (com testes)

- **`InstanceBlend::{Opaque, Alpha, Additive}`** (`prism_instances`, campo `GpuInstanceMaterial::blend` + `with_blend`). Antes, o desenho era só opaco, o que tirava o sentido de ordenar partículas de trás para frente. Com `Alpha`/`Additive`, o pipeline mistura (`BlendState::ALPHA_BLENDING` / aditivo), testa a profundidade mas não a escreve, e o shader embutido devolve o alfa da instância (`flags.y`). A ordem de desenho é a do buffer. A chave de especialização ganhou o `blend`. Teste: cenário 4 de `prism_instances/tests/gpu_instances.rs` (`PASS InstanceBlend::Alpha (vermelha 50% sobre verde): centro [188, 188, 0, 255]`).
- **`GpuCommands::pending()`** (`prism_compute`): número de comandos na fila, adiados ou gravados no frame. Quem grava o mesmo trabalho todo frame (o `particles`) espera `pending() == 0` para não empilhar cópias enquanto os shaders carregam. Sem isso, rodariam todas juntas no primeiro frame pronto. O `GpuCommandQueue` não serve para isso dentro de um sistema que já tem `GpuCommands`, porque o acesso conflita (B0002). Teste de unidade: `commands::tests::pending_counts_recorded_items`.
- **Kernel não registrado numa sequência/comando agora é logado.** O `StepPlan::Error` era tratado como "já reportado", mas o "não foi registrado: chame app.add_kernel" não era logado em lugar nenhum: só aparecia no `JobStatus`. Variante nova `StepPlan::Unreported`.
- **Custo fixo de CPU** (ver X6): `extract_jobs::<K>` sai cedo para kernels sem jobs (sem lock do `JobFeedback`, sem `Commands::insert_resource`; o recurso é reaproveitado no lugar), e `build_graph` reaproveita o `PrismGraph` quando os nós e as `GraphSettings` não mudaram (sem marcar mudança). Os testes de grafo e de GPU existentes continuam verdes.
- **`PRISM_GPU_TIMINGS=1`** no `PrismExamplePlugin`: liga os `PrismTimings` e imprime o tempo de GPU médio por frame na saída.

### E2_FLU — `fluid`

- Uma `ComputeSequence` (`RunEvery::Frame`) com splat → advecção da velocidade → divergência (+ zera a pressão) → pressão → projeção → advecção do corante → medição. Velocidade e pressão são `DoubleBuffer` (`Vec2`/`f32`), o corante é uma `DoubleTexture` `rgba16float`, e o `Sprite` mostra uma terceira textura `rgba8unorm`, escrita pela medição. As trocas são os `.swap(..)`. Parâmetros do frame (mouse/roteiro, `dt`) num `GpuBuffer<FluidParams>` reescrito com `write_range`, porque os passos de uma sequência são imutáveis.
- **Discretização:** grade colocada lida como "staggered" (divergência por diferença para a frente, gradiente para trás). Assim `div(∇p)` é exatamente o laplaciano de 5 pontos do Jacobi, e a divergência medida depois da projeção é o resíduo do solver. Jacobi **amortecido** (ω = 0,8): o puro não amortece o modo xadrez.
- **Desvio: multigrid.** Com 40 iterações de Jacobi a 512², a projeção praticamente não remove divergência. O Jacobi só a "difunde": Σ|div| depois/antes = 97% por frame, e o campo fica com Σ|div| ≈ 59% de Σ(|∂u/∂x|+|∂v/∂y|). Confirmado numa simulação numpy da mesma discretização (0,88–0,90 com 40 iterações a partir de zero). As **mesmas 40 iterações** viraram o suavizador de um V-cycle (512² → 16²: 3 + 3 iterações em 5 níveis e 10 no mais grosso; `MgRestrict` soma o resíduo em blocos 2×2, `MgProlong` interpola bilinear). O V-cycle é montado em Rust com `ComputeSequence` (≈ 50 dispatches). O kernel `Jacobi` recebe o lado da grade (`#[uniform] n`) e serve a todos os níveis. `PRISM_FLUID_SOLVER=jacobi` volta ao Jacobi puro da proposta §7.5 (a verificação falha de propósito).
- **Aquecimento a frio:** a pressão começa em 0 a cada frame. Reusar a do frame anterior aplicava de novo um gradiente já descontado (piorava: depois/antes ≈ 1,0).
- **Verificação** (`Sum<f32>` × 4 por frame via `GpuCommands`, lidos com `CpuMirror` e casados pelo `frame`): com jatos, Σ|div| depois/antes da projeção < 40%; sem jatos, Σ|div| < 1% de Σ(|∂u/∂x|+|∂v/∂y|); massa de corante depois do roteiro em [0,7; 1,1]. A semi-Lagrangiana não conserva massa: −17% em 450 frames.
- Nomes de campo de `GpuType` que são palavras reservadas do WGSL (`active`) quebram o módulo gerado. O erro sai bem (arquivo, linha e coluna), mas só em runtime: TODO para a Fase 3, avisar no `derive`.

```
PASS: projeção: com jatos Σ|div| depois/antes = 33% (média de 141 frames); sem jatos Σ|div| ≤ 0.15% de Σ(|∂u/∂x|+|∂v/∂y|) (428 frames); massa de corante 0.833..1.000 × 45569
```

Release, `PRISM_NO_VSYNC=1`, 600 frames, M4 Pro, máquina carregada (load 10–16): **157–165 fps** (6,1–6,4 ms em média, p50 4,3–4,9 ms) nas rodadas mais limpas e 96–112 fps nas mais carregadas. GPU (`PRISM_GPU_TIMINGS=1`): **0,57 ms/frame** para os ≈ 50 dispatches (um pass por dispatch). Em debug: ≈ 120 fps (vsync).

### E2_PAR — `particles`

- 1 048 576 partículas (`Particle { pos, age, vel, life }`, 32 bytes). `Simulate` é global, com estágio inferido `FrameStart`: nasce com probabilidade por frame, integra a gravidade e mata por idade ou pelo plano de corte. `Collide` é um job **por câmera** (`#[view]` + `#[view(depth)]` + `#[view(normal)]`, `GpuStage::AfterPrepass`; câmera com `DepthPrepass`, `NormalPrepass` e `Msaa::Off`). Depois, comandos em `AfterPrepass`, na ordem gravada: `Compact::<KeyId>` das vivas → `Split` (chaves/valores, cauda com chave máxima) → `RadixSort` → `ArgsFromCount` → `Gather` (`Dispatch::indirect`, só as vivas, `linear_index`) → `Stats` + 3 × `Sum<u32>`. Desenho: `GpuInstances::indirect_at(&draw, &count, 0)` com um shader de billboard próprio (`draw.wgsl`, disco suave) e `InstanceBlend::Alpha`.
- **Chave:** distância na view quantizada em 24 bits, invertida (as distantes primeiro: de trás para frente). As mortas ficam com a chave máxima.
- **Desvio: o sort ordena o buffer inteiro (N), não só as vivas.** Os algoritmos 1D do `prism_std` usam o `arrayLength`. A compactação tira as mortas do **desenho** (contagem indireta) e do `Gather`. O `Split` põe chave máxima depois de `count[0]`.
- **Colisão:** distância da superfície = `clip_from_view[3][2] / depth` (Z invertido, perspectiva infinita). Se a partícula está atrás da superfície até uma espessura, volta para ela e quica pela normal do prepass (restituição 0,35, atrito 0,85). A espessura é `0,3 + 4·|v|·dt`. Uma espessura fixa (0,6 m) deixava passar centenas de partículas por frame nos frames lentos (dt maior, raio rasante), visto com um contador de diagnóstico por categoria. **Partículas abaixo do chão onde a depth não sabe nada** (fora da tela, ou atrás de um objeto mais que a espessura) morrem no `Collide`. A colisão em espaço de tela não tem como segurá-las.
- **Verificação:** 0 inversões na ordem das chaves (`unsorted[k] = keys[k] > keys[k+1]`, sobre o buffer inteiro); `tunnel` (viva, abaixo do chão, num pixel onde a depth mostra o chão) ≤ 10 por frame, medido 0; vivas abaixo do chão em qualquer lugar ≤ 0,1% (medido 0); contagem de vivas plausível; grafo sem erros.

```
PASS: 579 frames: vivas 545263..1047012 de 1048576; inversões na ordem das chaves: 0; atravessaram o chão visível: máx. 0 por frame; vivas abaixo do chão: máx. 0
```

Release, `PRISM_NO_VSYNC=1`, 600 frames, 1M partículas (≈ 1,04M vivas), janela 1152×1914 px (o gerenciador de janelas redimensiona), M4 Pro carregado: **≈ 90–99 fps** (10,1–11,1 ms em média, p50 8,3–9,0 ms) nas rodadas mais limpas e ≈ 60–70 fps nas mais carregadas. GPU só do compute (`PRISM_GPU_TIMINGS=1`): **3,2 ms/frame** (p50), metade disso no `RadixSort` de 1M chave+valor. O resto do frame é o desenho de 1M quads com mistura alfa. Screenshot: `docs/img/phase-2/particles.jpg`.

### X6 — `bench_raw_vs_prism`

Detalhes em [`docs/perf/overhead.md`](perf/overhead.md). Mesmo WESL e mesmos dispatches (boids 100k, 3 dispatches por frame), sem janela, release, medianas de 3 rodadas. CPU p50: `empty` 0,275 ms, `raw` 0,346, `idle` (Prism sem jobs) 0,450, `prism` 0,538. **O Prism custa +0,19 ms de CPU por frame (+55%) contra o código à mão: a meta de < 5% não foi atingida.** É 1,2% de um frame a 60 fps. O custo é quase todo fixo, no número de sistemas: o main world passa de 45 para 105 e o `ExtractSchedule` de 35 para 59. Os 4 jobs custam +0,017 ms a mais que o código à mão, e o render world +0,024 ms. As otimizações desta leva baixaram o `prism` de 0,610 para 0,538 ms. GPU: raw 0,38 ms contra prism 0,41 ms (o mesmo trabalho; a diferença vem de 1 pass contra 3 passes medidos). Próximo passo: um sistema por fase com um registro apagado de kernels, em vez de três sistemas por kernel.

### Documentação

Guia novo [`docs/guide/advanced-compute.md`](guide/advanced-compute.md); README (status, tabela de exemplos), CHANGELOG 0.2.0, [`docs/perf/overhead.md`](perf/overhead.md) e screenshots `docs/img/phase-2/{fluid,particles}.jpg` (≤ 200 KB).

### Pendências

- Juntar os sistemas por kernel (custo fixo de CPU, X6).
- Avisar no `derive(GpuType)`/`derive(Kernel)` sobre nomes reservados do WGSL.
- Advecção conservativa (MacCormack) no `fluid`, se a massa importar.
- A janela dos exemplos segue o gerenciador de janelas do macOS (screenshots com proporção de retrato nesta máquina).
