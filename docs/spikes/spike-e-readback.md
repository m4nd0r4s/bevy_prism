# Spike E — GPU readback no Bevy 0.20

> Bevy 0.20.1 (wgpu 30), macOS / M4 Pro / Metal, janela 320×200 com `PresentMode::AutoNoVsync`, `PipelinedRenderingPlugin` ativo (padrão do `DefaultPlugins`).

## Perguntas

1. `bevy::render::gpu_readback::Readback` existe na 0.20? Qual é a API (`Readback::buffer` / `::texture`, observer `ReadbackComplete`)?
2. Qual é a latência (em frames e em ms) de ler de volta um `ShaderBuffer` de 1M de `u32` escrito por um kernel todo frame? Qual é o custo aproximado?
3. Como fica a API nova do `ShaderBuffer` (bytemuck, `ShaderBufferData::Uninitialized`, `cast_slice`) na prática?

## O que foi feito

- `spikes/spike_e_readback/src/main.rs` + `src/fill.wesl`: kernel `data[i] = frame + i` sobre um `ShaderBuffer` de 1 048 576 `u32` (4 MiB), onde `frame` é o `FrameCount` do main world extraído para o render world (uniform escrito com `RenderQueue::write_buffer` no `RenderSystems::Prepare`). O kernel roda no `RenderGraph`, `.before(camera_driver)`.
- Main world: `commands.spawn(Readback::buffer(handle)).observe(on_readback)`. O observer lê `data[0]` (= frame em que a GPU escreveu), compara com o `FrameCount` atual e com o `Instant` do início daquele frame, e confere os 1M elementos.
- Modos: `every` (readback todo frame), `off` (sem readback, linha de base), `once` (`ReadbackOnce` no frame 120).

Comandos (a partir de `spikes/`):

```sh
CARGO_INCREMENTAL=0 cargo run -p spike_e_readback -- every
CARGO_INCREMENTAL=0 cargo run -p spike_e_readback -- off
CARGO_INCREMENTAL=0 cargo run -p spike_e_readback -- once
```

## Resultados

### Q1 — API do `Readback`: ✅ existe e funciona (resolve o "⚠️ verificar" do §1 e §6.3)

Fonte: `bevy_render-0.20.1/src/gpu_readback.rs`. O `GpuReadbackPlugin` já vem no `RenderPlugin` (`bevy_render-0.20.1/src/lib.rs:416`), não é preciso adicioná-lo.

| Item | API 0.20 | Ref |
|---|---|---|
| Componente | `enum Readback { Texture(Handle<Image>), Buffer { buffer: Handle<ShaderBuffer>, start_offset_and_size: Option<(u64,u64)> } }` | `gpu_readback.rs:83-92` |
| Construtores | `Readback::texture(h)`, `Readback::buffer(h)`, `Readback::buffer_range(h, offset_bytes, size_bytes)` | `:94-116` |
| Uma vez só | `ReadbackOnce::{buffer, texture, buffer_range}(..)` → bundle `(Readback, ReadbackOnce)`; removido em `First` após o 1º resultado | `:118-149` |
| Evento | `#[derive(EntityEvent)] ReadbackComplete { entity, data: Vec<u8> }` (Deref para `Vec<u8>`), `to_shader_type::<T: ShaderType>()` via `encase` | `:151-171` |
| Uso | `commands.spawn(Readback::buffer(h)).observe(\|ev: On<ReadbackComplete>, ..\| { .. })` (observer com parâmetros de sistema) | exemplo `examples/shader/gpu_readback.rs` |
| Requisito | o buffer precisa de `BufferUsages::COPY_SRC` (já está no uso padrão do `ShaderBuffer`: `STORAGE \| COPY_SRC \| COPY_DST`, `storage.rs:96-104`); textura precisa de `TextureUsages::COPY_SRC` | |

Pipeline interno (para saber onde o Prism se encaixa):

1. `prepare_buffers` em `RenderSystems::PrepareResources` (`gpu_readback.rs:70`, `:294-365`): pega um staging `MAP_READ | COPY_DST` de um pool por tamanho (`GpuReadbackBufferPool`, `:182-247`).
2. `submit_readback_commands` é chamado por `render_system` **depois** de todo o `RenderGraph`, num encoder próprio, junto com as screenshots (`renderer/mod.rs:96-107`, `gpu_readback.rs:367-394`) → captura o estado do fim do frame (depois de compute, câmeras e FrameEnd).
3. `map_buffers` em `RenderSystems::Cleanup` (`:72`, `:401-421`): `map_async` com callback que copia para `Vec<u8>` e envia por um `async_channel`.
4. `sync_readbacks` no `ExtractSchedule` (`:66`, `:275-292`): `try_recv` e `main_world.trigger(ReadbackComplete { .. })`.
5. O Bevy **não** faz `device.poll` explícito; o callback do `map_async` é entregue pelo `poll` implícito do wgpu nos submits seguintes.

### Q2 — Latência e custo: ✅ 2 frames, estável

Saída (`every`):

```
[api] ShaderBuffer::from(Vec<u32>).cast_slice::<u32>() = [1, 2, 3, 4], buffer_size=16
=== spike_e_readback mode=every (N = 1048576 u32 = 4 MiB) ===
[tempo] frame time médio 11.149 ms, mediana 7.616 ms (340 frames)
[recebidos] 398 readbacks em 400 frames (primeiro no frame Some(4)); 0 com conteúdo inconsistente
[latência] frames (FrameCount na recepção − frame gravado): histograma [(2, 340)]
[latência] ms desde o início do frame que gerou os dados: média 18.23, mediana 16.79, p95 23.07
[custo CPU] cast_slice + verificação de 1M u32 no observer: média 4893.3 µs
PASS
```

`once`:

```
[once] ReadbackOnce disparado no frame 120
[once] recebido no frame 123 com data[0]=121 (frame gravado pela GPU)
[once] recebidos: 1 (esperado 1); latência [2]
```

- **Latência = 2 frames do main world, em 100% dos 340 frames medidos** (mais 1 frame entre o `spawn` e o primeiro frame renderizado com o componente no caso `once`: pedido no 120 → dados do 121 → recebidos no 123). Um frame vem do pipelined rendering (o render world renderiza o frame N enquanto o main world roda N+1) e outro do `map_async` (mapeado no `Cleanup` do frame N, entregue no extract do frame seguinte).
- Em tempo: ~17–22 ms (mediana) do início do frame que gerou os dados até o observer, com frames de 4–16 ms.
- **Todo frame entrega um resultado** (398/400; os 2 que faltam são o arranque); nenhum resultado com conteúdo inconsistente (o staging não é sobrescrito antes de ser lido: o pool só reutiliza buffers devolvidos).
- **Custo:** a diferença de frame time com/sem readback de 4 MiB/frame ficou **dentro do ruído** desta máquina (execuções repetidas: `off` 6.2–14.8 ms vs `every` 11.1–15.5 ms de média; outros builds rodavam em paralelo, o que torna a medida pouco confiável). O custo fixo de CPU por readback é uma cópia de 4 MiB para `Vec<u8>` no callback do map (thread do pool) + uma alocação nova por frame (não há reuso do `Vec`). A verificação de 1M elementos no observer (~4.9 ms) é custo do spike em `opt-level=0`, não do readback.
- ⚠️ Conclusão de custo: aceitável para dados pequenos/médios todo frame; para 4 MiB/frame vale medir em release e com um build ocioso antes de prometer "readback contínuo barato". O `Vec<u8>` novo a cada frame é o ponto a otimizar num `CpuMirror<T>` (o Prism pode manter o próprio ring de staging e reusar memória).

### Q3 — `ShaderBuffer` na 0.20: ✅

Usado no spike (fonte `bevy_render-0.20.1/src/storage.rs`):

- Só-GPU: `ShaderBuffer::with_size(bytes, RenderAssetUsages::RENDER_WORLD)` → `ShaderBufferData::Uninitialized(bytes)` (`storage.rs:129-135`).
- Com dados: `ShaderBuffer::from(Vec<T: bytemuck::NoUninit>)` / `ShaderBuffer::new(vec, usage)` → `ShaderBufferData::Initialized { data: AlignedVec, buffer_size }` (`:118-126`, `:268-273`).
- Leitura sem cópia na CPU: `cast_slice::<T: AnyBitPattern>() -> Option<&[T]>` e `cast_slice_mut` (`:190-215`) — `[1, 2, 3, 4]` no spike. Só funciona enquanto os dados ainda estão no main world (com `RENDER_WORLD` apenas, `take_gpu_data` troca `data` por `Uninitialized(len)` na extração, `:313-330`).
- `resize` (CPU+GPU) e `resize_buffer` (só GPU) em `:221-258`; `copy_on_resize` preserva o conteúdo na GPU (`:395-409`).
- Lado render: `RenderAssets<GpuShaderBuffer>::get(&handle)` → `GpuShaderBuffer { buffer, label, buffer_usage, had_data }` (`:293-302`).
- Na resposta do readback: `bytemuck::cast_slice::<u8, u32>(&ev.data)` funciona direto (o `Vec<u8>` veio de um mapeamento alinhado); `ev.to_shader_type::<Vec<u32>>()` também (via `encase`, com cópia).

## Implicações para a proposta

- §1 (tabela, linha Readback) e §6.3: remover o ⚠️. O `Readback` existe e o Prism deve **construir em cima dele** para o caso simples: `commands.readback(&buf).once()` → `ReadbackOnce::buffer`; `.every_frame()` → `Readback::buffer`; `GpuRead<T>` = `ReadbackComplete` + `bytemuck::cast_slice`.
- **Latência exposta:** documentar `frame_age = 2` (pipelined) para `CpuMirror<T>::frame_age()`; com `PipelinedRenderingPlugin` desligado espera-se 1 (não medido).
- §17: o diagrama diz "executor FrameEnd → cópias de readback (staging ring)". Com o `Readback` do Bevy, a cópia acontece **depois** de todo o `RenderGraph` (em `render_system`), não no FrameEnd; o FrameEnd do Prism só precisa existir se o Prism fizer o próprio ring (por exemplo, para reusar memória, ler um *range* dinâmico ou ler no meio do frame).
- Limitações que justificam um caminho próprio do Prism no futuro: um `Vec<u8>` novo por resultado; sem reuso de memória; `Readback::Buffer` só aceita `Handle<ShaderBuffer>` (não um `wgpu::Buffer` criado direto pelo Prism); o pool interno não sobrevive a um device recovery e o callback **entra em pânico** em device lost (ver spike F) → o Prism precisa de um modo "readback tolerante a recovery".

## Notas de API para a implementação real

- Imports: `bevy::render::gpu_readback::{Readback, ReadbackComplete, ReadbackOnce}`, `bevy::render::storage::{ShaderBuffer, ShaderBufferData, GpuShaderBuffer}`, `bevy::diagnostic::FrameCount` (o `FrameCount` é extraído para o render world por `bevy_render::globals`, `globals.rs:32`).
- Observer com parâmetros: `.observe(|ev: On<ReadbackComplete>, frame: Res<FrameCount>, mut s: ResMut<S>| ..)`.
- Para ler só uma parte: `Readback::buffer_range(h, offset_bytes, size_bytes)` (entra em pânico se passar do fim do buffer, `gpu_readback.rs:338-347`).
- O pool descarta stagings sem uso depois de `max_unused_frames` (10 por padrão; `GpuReadbackPlugin { max_unused_frames }` é privado, então o padrão é fixo pelo `RenderPlugin`).
