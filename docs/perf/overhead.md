# Custo do Prism contra compute escrito à mão (X6, leva 4 da Fase 2)

**Medido em:** 2026-11-24, Apple M4 Pro (14 núcleos, 48 GB), macOS 15.7.7, Metal, Bevy 0.20.1, release. A máquina **não estava ociosa** (load average ≈ 10–15: outras compilações rodando). Por isso os números são medianas de 3 rodadas intercaladas e só as diferenças entre modos importam.

## Método

Exemplo [`bench_raw_vs_prism.rs`](../../crates/bevy_prism/examples/bench_raw_vs_prism.rs). O trabalho é o passo dos boids do exemplo `boids`: 100 mil boids, limpar a imagem 1024² e a grade, distribuir na grade e simular. São 3 dispatches por frame, mais a semente no primeiro. Os modos usam o **mesmo WESL** (`shaders/boids.wesl`) e os mesmos tamanhos de dispatch:

| Modo | O que é |
|---|---|
| `empty` | Os plugins de render sem janela (os mesmos do `PrismHeadlessPlugin`, sem o Prism), sem compute. É o piso do frame. |
| `raw` | A referência escrita à mão, no estilo do `compute_shader_game_of_life.rs` do Bevy: `RenderStartup` (layout + 4 pipelines com shader defs), `PrepareBindGroups` (bind group em cache e uniform reescrito por frame) e um sistema no schedule `RenderGraph` antes do `camera_driver`, com os 3 dispatches num compute pass. O shader é o `boids.wesl` com os `import` trocados pelas declarações escritas à mão. |
| `idle` | `PrismHeadlessPlugin` (shader + gpu + compute + `prism_std`) **sem nenhum job**. É o custo fixo dos plugins. |
| `prism` | `#[derive(Kernel)]` + 4 jobs, como no exemplo `boids`. |

- **CPU:** sem janela e sem pipelined rendering, o frame é só CPU (main world + extract + render world) e a GPU não dita o ritmo. Medimos o tempo de frame (`Time<Real>`) e a duração do schedule `Render` (de `ExtractCommands` a `Cleanup`, que inclui o `RenderGraph` com os dispatches). São 3000 frames, sem os 500 primeiros, e cada modo roda num processo próprio.
- **GPU:** com timestamp queries. No `raw`, no início e no fim do compute pass. No `prism`, pelos `PrismTimings` (soma dos nós). Com os timings ligados, o Prism grava um pass por dispatch.

```sh
cargo run --release -p bevy_prism --example bench_raw_vs_prism          # os 4 modos, 3 rodadas + GPU
cargo run --release -p bevy_prism --example bench_raw_vs_prism -- prism # um modo
PRISM_BENCH_SYSTEMS=1 cargo run --release -p bevy_prism --example bench_raw_vs_prism -- prism  # nº de sistemas
```

## Resultados

### CPU (ms por frame; medianas de 3 rodadas)

| Modo | Frame (média) | Frame (p50) | `Render` (média) | `Render` (p50) |
|---|---|---|---|---|
| empty | 0.278 | 0.275 | 0.142 | 0.138 |
| raw | 0.352 | 0.346 | 0.220 | 0.216 |
| idle (Prism sem jobs) | 0.449 | 0.450 | 0.189 | 0.187 |
| prism | 0.535 | 0.538 | 0.243 | 0.240 |

| Comparação (p50) | raw | prism | Diferença |
|---|---|---|---|
| Frame inteiro | 0.346 | 0.538 | **+0.192 ms (+55%)** |
| Só o compute (frame − `empty`) | 0.071 | 0.263 | +0.192 ms |
| ... dos quais custo fixo dos plugins (`idle` − `empty`) | — | 0.175 | |
| ... dos quais custo dos 4 jobs (`prism` − `idle`) | 0.071 | 0.088 | +0.017 ms (+24%) |
| Render world (`Render`) | 0.216 | 0.240 | +0.024 ms (+11%) |

### GPU (ms por frame)

| Modo | GPU | Amostras |
|---|---|---|
| raw (1 pass, 3 dispatches) | 0.381 | 79 |
| prism (soma dos 3 nós, 1 pass por nó) | 0.413 | 2591 |

O trabalho de GPU é o mesmo shader com os mesmos dispatches. A diferença (≈ 8%) está dentro do que muda entre um pass com os 3 dispatches e 3 passes medidos um a um. Ela não vem de trabalho extra do Prism.

## Leitura honesta

- **A meta "< 5% de custo de CPU sobre o código à mão" não foi atingida neste caso.** Num frame quase vazio, o Prism custa **+0,19 ms** de CPU por frame (+55% sobre o `raw`). Em relação ao orçamento de um frame a 60 fps (16,7 ms), isso é **1,2%**. A 144 fps (6,9 ms), é 2,8%.
- **O custo é quase todo fixo, não por job.** O `idle` (Prism sem nenhum job) já custa 0,175 ms a mais que o `empty`. Os 4 jobs custam 0,088 ms, contra 0,071 ms do código à mão (+0,017 ms). No render world, a preparação e a gravação custam +0,024 ms (+11%).
- **De onde vem o custo fixo:** do número de sistemas. Com `PRISM_BENCH_SYSTEMS=1`, o main world passa de 45 para 105 sistemas, principalmente no `PostUpdate`, que vai de 23 para 70. O `ExtractSchedule` passa de 35 para 59. Cada kernel registrado tem os próprios `plan_jobs::<K>`, `extract_jobs::<K>` e `prepare_jobs::<K>`, e o `prism_std` registra cerca de 20 kernels. O perfil (`sample` do macOS) mostra o tempo no executor multithread do Bevy (acordar threads, filas, mutexes), não no código do Prism.
- **Otimizações feitas nesta leva** (frame p50 do `prism` de 0,610 para 0,538 ms, −12%):
  1. `extract_jobs::<K>` não faz nada para um kernel sem jobs: não pega o lock do `JobFeedback` nem insere o recurso por `Commands`. O recurso do frame anterior é reaproveitado no lugar.
  2. `build_graph` reaproveita o `PrismGraph` quando a entrada (nós + `GraphSettings`) é igual à do frame anterior, sem marcar mudança. Comandos gravados todo frame mudam a entrada (seq novo), então eles ainda refazem o grafo.
- **Próximo passo recomendado:** juntar os sistemas por kernel num sistema por fase (planejar, extrair e preparar), que percorre um registro apagado de kernels. Isso tiraria ≈ 50 sistemas do `PostUpdate` e ≈ 20 do `ExtractSchedule`, que hoje formam a maior parte do custo fixo. Outra opção é registrar os kernels do `prism_std` sob demanda, no primeiro `gpu.run`.
