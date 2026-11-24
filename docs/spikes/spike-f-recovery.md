# Spike F — `RenderErrorHandler::Recover` com recursos customizados

> Bevy 0.20.1 (wgpu 30 / wgpu-core 30.0.2), macOS / M4 Pro / Metal.

## Perguntas

1. Onde ficam `RenderErrorHandler`, `RenderErrorPolicy` e `ErrorType` na 0.20 e como o fluxo funciona?
2. O que o Bevy recria num `Recover`: render world? `RenderDevice`? `PipelineCache`? `RenderAssets` (`GpuShaderBuffer`, `GpuImage`) re-enviados a partir dos assets do main world?
3. Que recursos customizados do render world (ids de pipeline, bind groups, buffers criados direto com `RenderDevice`) o Prism precisa recriar?

## O que foi feito

`spikes/spike_f_recovery/src/main.rs` (+ `fill.wesl`): app com janela, um kernel `out[i] = frame + i` no `RenderGraph`, e:

- `RenderErrorHandler(handler)` próprio: no 1º erro devolve `RenderErrorPolicy::Recover(RenderCreation::Automatic(Box::new(WgpuSettings::default())))`; num 2º erro devolve `StopRendering` e sai.
- Erro provocado **de verdade** no frame 60, de duas formas:
  - `validation`: `dispatch_workgroups(1_000_000, 1, 1)` (> 65535) → `ErrorType::Validation`;
  - `destroy`: `render_device.wgpu_device().destroy()` → `ErrorType::DeviceLost` real.
- Recursos observados: `gpu_only` (`ShaderBuffer` `RENDER_WORLD`, `Uninitialized`, escrito pelo kernel), `rw_init` (`ShaderBuffer::new(vec![7; 1024], RENDER_WORLD)`), `both_init` (mesmos dados, `MAIN_WORLD | RENDER_WORLD`); pipeline + uniform (`RenderDevice::create_buffer`) criados no `RenderStartup`; bind group recriado todo frame (`good`) ou criado uma vez com `.run_if(not(resource_exists::<..>))` (`stale`, padrão do exemplo `gpu_readback.rs`).
- Verificação de conteúdo com um readback **manual** (staging `MAP_READ` + `map_async` + `poll(wait)`) nos frames 50 e 200, e opcionalmente com o `Readback` do Bevy.
- `SPIKE_F_POLL=1`: um sistema faz `device.poll(PollType::Poll)` todo frame (set `RenderGraphSystems::Finish`).

Comandos (a partir de `spikes/`; `SPIKE_F_VERBOSE=1` imprime a descrição completa do erro):

```sh
CARGO_INCREMENTAL=0 cargo build -p spike_f_recovery
SPIKE_F_POLL=1 ../target/debug/spike_f_recovery validation good noreadback   # recupera
SPIKE_F_POLL=1 ../target/debug/spike_f_recovery destroy    good noreadback   # recupera (DeviceLost real)
              ../target/debug/spike_f_recovery destroy    good noreadback   # DeviceLost só detectado ~140 frames depois
SPIKE_F_POLL=1 ../target/debug/spike_f_recovery validation stale noreadback  # bind group velho → erro/aliasing
SPIKE_F_POLL=1 ../target/debug/spike_f_recovery validation good              # Readback do Bevy → 2º erro
SPIKE_F_POLL=1 ../target/debug/spike_f_recovery destroy    good              # Readback do Bevy → pânico
```

## Resultados

### Q1 — Tipos e fluxo: ✅ (lido no código e exercitado)

`bevy_render-0.20.1/src/error_handler.rs` (`bevy::render::error_handler`):

- `pub enum RenderErrorPolicy { Ignore, StopRendering, Recover(RenderCreation) }` (`:20-35`).
- `#[derive(Resource)] pub struct RenderErrorHandler(pub for<'a> fn(&'a RenderError, &'a mut World /*main*/, &'a mut World /*render*/) -> RenderErrorPolicy)` (`:46-49`) — é um **`fn` pointer**, sem captura: estado do Prism tem de vir dos mundos/recursos ou de statics. Vive no **main world** (`lib.rs:428-429`). Padrão: loga e sai do app (`:69-84`).
- `pub struct RenderError { ty: ErrorType, description: String, source: Option<WgpuErrorSource> }` (`:94-98`); `pub use wgpu_types::error::ErrorType` (`:9`) com `DeviceLost`, `OutOfMemory`, `Validation`, `Internal` (mapeamento em `:150-180`).
- Detecção: `DeviceErrorHandler::new` registra `set_device_lost_callback` e `on_uncaptured_error` no device (`:124-147`); guarda **só o primeiro** erro não capturado (`get_or_insert`) e dá precedência ao DeviceLost.
- Máquina de estados `RenderState { Initializing, Ready, Errored, Reinitializing }` (`:101-111`) avançada por `update_state` (`:189-236`), que roda **dentro do extract** (registrado como função de extração em `lib.rs:393-401`). `Recover` → `insert_future_resources` (cria instance/adapter/device/queue novos, `lib.rs:542-567`) → `Reinitializing` → quando prontos, `RenderResources::unpack_into` (`settings.rs:184-218`) → `Initializing` → **`RenderStartup` roda de novo** (`error_handler.rs:198-201`) → `Ready`.
- Enquanto não está `Ready`, o schedule `Render` não roda (`RenderRecovery` com `run_if(renderer_is_ready)`, `lib.rs:461-465`, `:510-512`).

### Q2 — O que o Bevy recria: ✅ (evidência)

Saída de `SPIKE_F_POLL=1 spike_f_recovery destroy good noreadback`:

```
[F] RenderStartup #1 (frame render None)
[F] own_readback frame 50: gpu_only   = [50, 51] (had_data=false)
[F] own_readback frame 50: rw_init    = [7, 7] (had_data=true)
[F] own_readback frame 50: both_init  = [7, 7] (had_data=true)
[F] frame 60: wgpu::Device::destroy()
ERROR bevy_render::error_handler: Caught DeviceLost error: Destroyed
[F] handler #1 no frame(main) 61: DeviceLost —
INFO bevy_render::renderer: AdapterInfo { name: "Apple M4 Pro", .. backend: Metal .. }
[F] RenderDevice do MAIN world substituído no frame 62
[F] RenderStartup #2 (frame render Some(60))
[F] own_readback frame 200: gpu_only   = [200, 201] (had_data=false)
[F] own_readback frame 200: rw_init    = [0, 0] (had_data=false)
[F] own_readback frame 200: both_init  = [7, 7] (had_data=true)
[F] RenderStartup executado 2 vezes
[F] RenderErrorHandler chamado 1 vezes
[F] último frame com dispatch do kernel: 239
PASS (recuperou e o kernel voltou a produzir)
```

(`validation good noreadback` dá o mesmo resultado, com `handler #1 .. Validation` e a recuperação em 2 frames.)

| Recurso | Recriado? | Evidência / ref |
|---|---|---|
| Render world | ❌ **não** — é o mesmo `World`; só os recursos abaixo são trocados | `unpack_into`, `settings.rs:184-218` |
| `RenderDevice`, `RenderQueue`, `RenderAdapter`, `RenderAdapterInfo`, `RenderInstance` | ✅ novos (render **e** main world) | `settings.rs:195-217`; "RenderDevice do MAIN world substituído no frame 62" |
| `PipelineCache` | ✅ **novo e vazio** (todos os `CachedComputePipelineId` antigos ficam inválidos); recarrega todos os `Assets<Shader>` (`needs_shader_reload: true`) | `settings.rs:209-212`, `pipeline_cache.rs:286`, `:952-963` |
| `DeviceErrorHandler` | ✅ novo, registrado no device novo | `settings.rs:213` |
| Tudo o que roda no `RenderStartup` (inclui `init_gpu_resource::<R>()`: `ViewUniforms`, `GlobalsBuffer`, `FallbackImage`, `TextureCache`, `MeshAllocator`, ...) | ✅ re-executado | `lib.rs:249-271`; "RenderStartup #2" |
| `RenderAssets<A>` (`GpuShaderBuffer`, `GpuImage`, `RenderMesh`, ...) | ✅ esvaziados no `RenderStartup` e **re-extraídos** do main world | `collect_render_assets_to_reextract`, `render_asset.rs:143`, `:279-288`, `:293-345` |
| ↳ asset com `MAIN_WORLD \| RENDER_WORLD` e dados | ✅ re-enviado com os dados | `both_init = [7, 7]` depois |
| ↳ asset **só `RENDER_WORLD`** com dados iniciais | ⚠️ recriado **vazio** (os dados foram tomados do main world na 1ª extração por `take_gpu_data`; na re-extração vem `Uninitialized`) | `rw_init = [0, 0] (had_data=false)`; `storage.rs:313-330`, `gpu_image.rs:39-55` |
| ↳ buffer só-GPU escrito por compute | ⚠️ recriado vazio; volta a ter dados porque o kernel roda de novo | `gpu_only = [200, 201]` |
| Superfície/janela | ✅ continuou apresentando (sem erro) | — |

### Q3 — O que o Prism precisa recriar: ⚠️ viável com regras estritas

**Regra 1 — tudo que guarda um handle da GPU tem de nascer no `RenderStartup` (ou ser recriado por frame).** Recursos customizados criados no `RenderStartup` (pipelines enfileirados no `PipelineCache` novo, buffers via `RenderDevice::create_buffer`, layouts) foram recriados automaticamente (`RenderStartup #2`). Já um bind group criado uma vez fora do `RenderStartup` (`run_if(not(resource_exists))`) **não** é recriado. Resultado (`validation stale noreadback`):

```
[F] RenderStartup #2 (frame render Some(60))
[F] handler #2 no frame(main) 64: Validation — ... The BindGroupLayout with 'StandardMaterial' label of current set
    BindGroup with 'StandardMaterial' label at index 0 is not compatible with the corresponding BindGroupLayout with
    'spike_f' label of ComputePipeline ...
```

O bind group velho **aponta para um objeto do device novo** (o bind group `StandardMaterial` do Bevy!). O wgpu-core guarda recursos num storage indexado por `(index, epoch)` (`wgpu-core-30.0.2/src/storage.rs:138-146`); um handle do hub antigo usado no hub novo pode **apelidar** outro recurso, gerar erro de validação ou **entrar em pânico** (`Cannot get non-existent resource`, observado numa das execuções em `storage.rs:143`). Ou seja: handle velho depois do Recover não é um erro limpo, é comportamento indefinido do ponto de vista do app. O Prism não pode deixar nenhum `Buffer`/`BindGroup`/`Texture`/`ComputePipeline` sobreviver ao Recover.

**Regra 2 — caches de pipeline especializado.** `SpecializedComputePipelines<S>`/`SpecializedRenderPipelines<S>` guardam `Key → CachedPipelineId` (`pipeline_specializer.rs:105-108`). O Bevy registra a maioria com `init_gpu_resource` (ex. `tonemapping/mod.rs:99`, `fxaa/mod.rs:97`), mas não todos (`wireframe.rs:97` usa `init_resource`). O Prism deve usar `init_gpu_resource` para **todos** os seus caches (ids apontam para o `PipelineCache` antigo).

**Regra 3 — detectar o DeviceLost a tempo.** Sem `poll`, o callback de device lost só foi entregue ~140 frames depois (no primeiro `poll(wait)` do spike, frame 200); nesse intervalo o Bevy continuou "renderizando" num device destruído, sem erros:

```
(sem SPIKE_F_POLL) [F] frame 60: wgpu::Device::destroy()
                   ... Caught DeviceLost error: Destroyed
                   [F] handler #1 no frame(main) 201: DeviceLost
                   [F] handler #2 no frame(main) 202: Validation — Validation Error
(com SPIKE_F_POLL) [F] handler #1 no frame(main) 61: DeviceLost
```

Com `device.poll(PollType::Poll)` não bloqueante por frame, a detecção foi imediata. (Num DeviceLost causado pelo driver/SO, e não por `destroy()`, o momento de entrega pode diferir — não testado.)

**Regra 4 — o handler deve tolerar um 2º erro logo depois do Recover.** Erros acumulados no `DeviceErrorHandler` **antigo** são entregues num frame seguinte (o `poll` devolve primeiro o DeviceLost e depois o erro de validação guardado), sobrescrevendo `Reinitializing` por `Errored` (`error_handler.rs:190-192`). Observado acima (`handler #2 .. Validation` no frame 202). O wrapper do Prism deve, por exemplo, responder `Recover` de novo (ou ignorar) durante uma janela curta depois de um `Recover`, em vez de parar.

**Regra 5 — o `Readback` do Bevy não sobrevive ao Recover.**

- `GpuReadbackBufferPool` e `GpuReadbacks` são `init_resource` comuns (`gpu_readback.rs:63-64`), não `init_gpu_resource`: o pool mantém stagings do device antigo. Depois de um Recover por validação (`validation good`): `handler #2 .. Copy at offset 0 for 4096 bytes would end up overrunning the bounds of the Destination buffer of size 16` — o staging antigo de 4096 bytes apelida um buffer de 16 bytes do device novo.
- Em DeviceLost (`destroy good`), o callback do `map_async` **entra em pânico** numa thread do `ComputeTaskPool`: `gpu_readback.rs:411` (`get_mapped_range().unwrap()` → "Buffer with 'Readback Buffer' label has been destroyed") e `gpu_readback.rs:409` (`res.expect("Failed to map buffer")`).
- Consequência: enquanto isso não for corrigido no Bevy, o Prism precisa de **readback próprio** tolerante a recovery (ou remover todos os `Readback` antes do Recover e limpar o pool, o que não é possível de fora porque os tipos são privados).

## Implicações para a proposta

§6.4 (Capabilities e recovery) — o desenho se confirma, com ajustes:

- "o Prism instala um wrapper sobre o `RenderErrorHandler` do usuário": viável, mas o handler é um `fn` sem captura; o wrapper guarda o handler do usuário num recurso do main world (ex. `PrismUserErrorHandler(fn ..)`) e o `fn` do Prism lê esse recurso.
- "invalida os caches (layouts, pipelines, bind groups)": basta **registrar todos os recursos de GPU do Prism com `init_gpu_resource`/sistemas no `RenderStartup`** — o próprio Bevy re-executa o `RenderStartup` depois de reinicializar. Bind groups devem ser cacheados por (id do buffer, geração do device) e nunca persistir fora disso. Um contador `DeviceGeneration` incrementado num sistema do `RenderStartup` é o jeito barato de invalidar caches.
- "re-envia os buffers com cópia na CPU": o Bevy já faz isso **se** o `ShaderBuffer`/`Image` tiver `RenderAssetUsages::MAIN_WORLD`. Logo, `GpuBuffer` com `keep_cpu_copy` = `RenderAssetUsages::default()` (MAIN|RENDER); sem `keep_cpu_copy` = `RENDER_WORLD`, que **volta vazio** → disparar `GpuStateLost` e re-executar os jobs `rerun_on_recovery`/`RunOnce` (confirmado: só o kernel por frame restaurou `gpu_only`).
- Acrescentar: o Prism deve fazer `poll(PollType::Poll)` por frame (ou outro mecanismo) para que o DeviceLost seja percebido rapidamente; e tolerar o 2º erro (Regra 4).
- §6.3/§17: readback do Prism tolerante a recovery (Regra 5); não depender do `Readback` do Bevy em apps que usam `Recover`.
- §14 (`prism_test`): o spike mostra que dá para testar recovery de forma determinística: `wgpu_device().destroy()` (DeviceLost real) ou um dispatch inválido (Validation), com um `RenderErrorHandler` de teste.

## Notas de API para a implementação real

- Imports: `bevy::render::error_handler::{RenderError, RenderErrorHandler, RenderErrorPolicy, ErrorType}`, `bevy::render::settings::{RenderCreation, WgpuSettings}`, `bevy::render::{RenderStartup, GpuResourceAppExt}` (`render_app.init_gpu_resource::<R>()`).
- `RenderCreation::Automatic(Box<WgpuSettings>)` usa a janela primária (`PrimaryWindow` + `RawHandleWrapperHolder`) para escolher o adapter; `RenderCreation::manual(..)` aceita recursos prontos.
- `RenderDevice::wgpu_device()` dá o `wgpu::Device`; `RenderDevice::poll(PollType)` existe (`render_device.rs:130`).
- `RenderStartup` roda com `SingleThreadedExecutor` (`lib.rs:456-460`, `set_executor(SingleThreadedExecutor)`); o `FrameCount` já existe no render world na 2ª execução (`Some(60)`), então sistemas de `RenderStartup` conseguem distinguir "primeira inicialização" de "recovery".
- No render world, `Res<RenderDevice>::is_changed()` também serve para detectar a troca (o recurso é reinserido).
