# Fase 2 — Desenho e plano (Compute completo)

> Base: v0.1.0 (Fase 1) e Bevy 0.20.1. A visão está em `docs/proposta.md` §6–§8, §11 e §14; a API real da Fase 1 está em `docs/fase-1-design.md` (incluindo as seções "Desvios").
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
- Seguir as regras de recovery (fase-0 §3.4) e gerar sempre arestas fortes.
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

- **Executor (E2_DAG/E2_SYS):** cada estágio continua a ter um único executor com arestas fortes no schedule do Bevy (mesma tabela da fase-0 §3.2), mas agora é um **sistema exclusivo** que percorre os nós na ordem do grafo: cada lote vira um compute pass gravado por um sistema one-shot com `RenderContext` (`run_system_cached_with`) e cada sistema do usuário roda como one-shot (`register_boxed_system` no render world) entre eles. Como `run_system` aplica o `Deferred` do `RenderContext` logo após cada execução, a ordem dos command buffers é a do grafo. Consequência: os sistemas `add_prism_render_system` **não** entram no schedule do Bevy nem recebem `.after()/.before()` — a posição é garantida por construção, independente do scheduler (mais forte que arestas). Por isso `add_prism_render_system` recebe só o sistema (o estágio vai em `.gpu_stage(..)`, ou é inferido), e não `(Core3d, sistema)` como na proposta §7.6. Nos estágios por câmera, o sistema roda uma vez por câmera (`CurrentView`/`ViewQuery` funcionam; `ViewQuery` que não casa = sistema pulado).
- **Onde o grafo é montado:** no **main world** (`PostUpdate`, `PrismComputeSystems::Graph`), a partir dos jobs válidos (`GpuAccesses`, calculado no `plan_jobs` de cada kernel), dos `GpuConsumer` e do `RenderSystemRegistry`. O plano de cada job (componente interno `JobSchedule`: estágio, posição, lote, nome) e o dos sistemas (`RenderSystemSchedule`) são extraídos; o render world só ordena por posição. Assim o `PrismGraph` é um recurso do main world (inspector) sem canal extra.
- **`JobOrder`** passou a ser uma **preferência** do grafo: decide a direção das dependências de dados e desempata; para restrições duras, `GpuOrder`. `GpuStage` sem componente agora é **inferido** (antes: sempre `FrameStart`).
- **`GpuStage` e `Access`** moraram para o `prism_graph` (reexportados com o mesmo caminho em `prism_compute`). `KernelBinding` ganhou `group`; `Kernel::resources()` continua só com o `@group(0)` (os `#[view]` não têm recurso por instância).
- **`#[view]` (E2_VIEW):** campos marcadores `ViewBinding` (`#[view]`, `#[view(uniform)]`, `#[view(depth)]`, `#[view(normal)]`), em `@group(1)`; a view uniform é `bevy_render::view::View` com offset dinâmico (`ViewUniformOffset`); depth/normal vêm do `ViewPrepassTextures` (`DepthPrepass`/`NormalPrepass` na câmera). Bind group por (kernel, câmera) em cache pelos ids do wgpu. Câmera com MSAA (textura multisampled) ou sem a textura pedida: o job não roda nela (aviso uma vez). Um kernel com `#[view]` num estágio global explícito → `JobStatus::Error`. Views auxiliares (sombras) não passam pelo `Core3d` (fase-0).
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
- **Shuffle:** o `shuffle_seed` do `ScheduleBuildSettings` só existe com a feature `debug` do `bevy_ecs`. A feature opt-in `prism_test/shuffle` liga `bevy/debug` (uma dependência direta de `bevy_ecs` quebraria os derives do Bevy na crate, porque o `BevyManifest` passaria a resolver `bevy_ecs`). Com ela, cada semente cria um contexto novo e aplica `shuffle_seed` a **todos** os schedules do main e do render world. Sem ela, o teste roda 1× e avisa. Custo medido: ligar a feature cria um segundo conjunto de artefatos do Bevy (`cargo test -p prism_compute --features prism_test/shuffle --test prism_test_kernels`: 40 s e +0,35 GB com o cache deste `target/`, que já tinha artefatos com `debug`; a fase-0 estima um build frio do Bevy em ~3 min e ~3 GB). Por isso não está no `check.sh`. Resultado: `produce_consume_order_is_schedule_independent` ok com 4 sementes.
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
