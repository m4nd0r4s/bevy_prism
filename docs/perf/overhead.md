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
- **Próximo passo recomendado (feito na leva 5, abaixo):** juntar os sistemas por kernel num sistema por fase (planejar, extrair e preparar), que percorre um registro apagado de kernels.

## Leva 5 (prism-3xc.7): custo fixo por kernel

**Medido em:** 2026-11-25, mesma máquina, load average ≈ 3–7. Antes e depois foram medidos **intercalados** (o binário do `HEAD` anterior e o atual, alternando por modo, 5 rodadas, medianas), para que a carga da máquina afete os dois igualmente. As variantes `nocompute` (só shader + gpu) e `nostd` (sem o `prism_std`) do `idle` e a coluna de CPU do processo (`ps -o cputime`, depois do aquecimento) vieram de uma cópia local do exemplo, não versionada. A rodada final do `bench_raw_vs_prism` versionado dá os mesmos números (prism 0,416 contra raw 0,332, +25,5%).

### Perfil antes da mudança

Camada por camada (`idle`, p50): shader + gpu = +0,016 ms sobre o `empty`; `PrismComputePlugin` sem kernels = +0,061 ms; os 19 kernels do `prism_std` = **+0,110 ms**, todos sem jobs. Cada kernel registrava 4 sistemas por frame: `mark_changed::<K>` e `plan_jobs::<K>` no `PostUpdate`, `extract_jobs::<K>` no `ExtractSchedule` e `prepare_jobs::<K>` no `Render`. Eram ≈ 77 sistemas que não faziam nada e custavam ≈ 1,4 µs cada no executor multithread. O `sample` do macOS no modo `prism` mostrou ainda trabalho repetido por job **todo frame**, mesmo sem mudanças: `Kernel::variant_key`, o hash da WGSL inteira de cada variante, `ShaderWatch::status` (que aloca a chave) e um `JobPlan` novo com clones de defs e constantes. Isso dava ≈ 8 µs/frame com 4 jobs. Além disso, o `plan_erased_entities` criava um `QueryState` por frame (≈ 3 µs/frame, mesmo sem `ComputeJob`).

### O que mudou

1. **Registro apagado por fase** (`prism_compute/src/registry.rs`). O `add_kernel::<K>()` não adiciona mais sistemas: os sistemas do kernel (`BoxedSystem`) vão para um registro por fase, com um portão `fn`. Um sistema por fase percorre o registro: `plan_kernels` no `PrismComputeSystems::Plan`, `run_phase::<ExtractPhase>` no `ExtractSchedule` e, dentro do `prepare_erased`, a preparação no `PrismRenderSystems::Prepare`. Um kernel sem jobs custa uma leitura atômica (contador de entidades `K` mantido por observers `Add`/`Remove`) ou a busca de um recurso. O `mark_changed` do `ComputeJob`/`ComputeSequence` usa o mesmo registro. Os conjuntos públicos de sistemas não mudaram.
2. **Plano sem trabalho repetido.** O `plan_jobs::<K>` pula o job se `K` e `Dispatch` não mudaram (detecção de mudanças do Bevy), se o estágio é o mesmo e se nenhuma variante do kernel mudou de resultado (`PlanMemo`). As variantes só consultam o `ShaderWatch` quando ele mudou (novo `ShaderWatch::generation`, `#[doc(hidden)]`) ou enquanto estão pendentes. O contador de frames da validação passou a ser global (`PlanFrame`), porque sequências e comandos validam por ele mesmo sem jobs tipados.
3. **`plan_erased_entities`** usa um `QueryState` em cache e sai cedo sem jobs apagados.
4. **Registro sob demanda dos kernels do `prism_std` não foi feito.** Com o registro, um kernel sem jobs custa ≈ 0 (o `idle` com e sem o `prism_std` ficou igual, ver abaixo), e registrar no primeiro `gpu.run` atrasaria a carga do shader para o primeiro uso.

### Resultados (ms por frame, p50, medianas de 5 rodadas intercaladas)

| Modo | Antes | Depois |
|---|---|---|
| empty | 0.271 | 0.276 |
| raw | 0.339 | 0.332 |
| idle sem compute (`nocompute`) | 0.287 | 0.288 |
| idle sem `prism_std` (`nostd`) | 0.348 | 0.359 |
| idle (Prism sem jobs) | 0.458 | 0.354 |
| prism | 0.546 | 0.423 |
| **prism − raw** | **+0.207 (+61%)** | **+0.091 (+27%)** |
| custo fixo (`idle` − `empty`) | 0.187 | 0.078 |
| custo dos 4 jobs (`prism` − `idle`) | 0.088 | 0.069 (raw: 0.056–0.061) |
| `Render` p50 do prism | 0.244 | 0.205 (raw: 0.200) |
| CPU do processo, prism (ms/frame, todas as threads) | 1.176 | 0.808 (raw: 0.592) |

Sistemas (`PRISM_BENCH_SYSTEMS=1`, modo `prism`): main world de 108 para 67 (`PostUpdate` de 72 para 31), `ExtractSchedule` de 60 para 41, e os 20 `prepare_jobs::<K>` saíram do `Render`. Registrar mais um kernel não acrescenta nenhum sistema.

### Leitura honesta: a meta de < 5% continua não atingida

- Faltam **+0,09 ms** (+27%) contra o `raw`. Num frame de 16,7 ms, isso é 0,5% (era 1,2%).
- **O `prism_std` agora custa ≈ 0.** O `idle` com e sem o `prism_std` dá 0,354 contra 0,359 ms. Pelos jobs, o Prism custa só ≈ 0,01 ms a mais que o código à mão, e o render world fica no mesmo nível do `raw`.
- **O que sobra é o custo fixo do `PrismComputePlugin` em si**, ≈ 0,07 ms (`nostd` − `nocompute`), mais ≈ 0,01 ms do shader + gpu. São ≈ 15 sistemas no main world, 5 no `ExtractSchedule`, 4 no `RenderGraph` e ≈ 8 no `Render`: devolver o `JobStatus`, timings, recovery, fallback de capacidades, `RunEvery`/disparos, grafo, readback e executores por estágio. O `sample` do `idle` sem `prism_std` mostra o corpo dessas funções em ≈ 0 amostras (todas saem cedo sem jobs). O tempo está no executor multithread do Bevy (agendar, acordar threads, sincronizar), ≈ 2 µs por sistema. O `raw` não paga nada disso porque não tem essas funções.
- **Para chegar a < 5%** seria preciso tirar ≈ 0,075 ms, ou seja, quase todo o plugin base. Isso exigiria juntar sistemas **entre** conjuntos públicos (`PrismComputeSystems::{Plan, PlanDynamic, Runs, Graph}`, `ApplyFeedback`, `PrismRenderSystems`), em que outros plugins e usuários se encaixam (o `prism_instances` roda antes de `Graph`). Também exigiria rodar só quando há jobs, o que muda a API/contrato da fase 2. Não foi feito nesta leva. Uma alternativa compatível, a avaliar, é um run condition barato ("há algum job Prism vivo?") nos sistemas base, o que levaria o `idle` para perto do `nocompute`, mas não muda o caso com jobs.

## v0.3.1 (prism-3xc.9): sistemas-base só com trabalho

**Medido em:** 2026-11-25, mesma máquina, load average ≈ 5–6. O binário de antes (sem a mudança) e o de depois rodaram **intercalados** (5 rodadas, alternando a ordem a cada rodada; medianas), com `BEVY_ASSET_ROOT` apontando para `crates/bevy_prism` (sem ele, rodando o binário fora do `cargo run`, o shader do `prism` não carrega e o modo não despacha nada). O exemplo ganhou o modo `nocompute` (os plugins do `empty` + `PrismShaderPlugin` + `PrismGpuPlugin`), então `idle − nocompute` é o custo do `PrismComputePlugin` + `prism_std` sem jobs.

### O que mudou

`prism_compute::activity`: os conjuntos-base (`ApplyFeedback`, `Plan`, `PlanDynamic`, `Runs`, `Graph`) e os sistemas soltos do plugin (recovery, `reset_fixed_runs`, `count_fixed_run`) têm o run condition `compute_active`; no render world, a extração, os conjuntos `PrismRenderSystems::*`, os executores (`RenderGraph`, `Core3d`, `Core2d`) e o `map_timing` têm o `render_compute_active`. Há trabalho quando há uma entidade de job viva (qualquer kernel tipado, `ComputeJob`, `ComputeSequence`, contadas pelos observers que já existiam no registro), um comando de `GpuCommands` a planejar ou um sistema de render do Prism habilitado. Os sistemas continuam por 8 frames depois do último trabalho (`GRACE_FRAMES`: grafo refeito vazio, limpeza do render world, retorno de `JobStatus`). O `track_subgroups` do `prism_std` passou a rodar só quando o `GpuCapabilities` muda. Os conjuntos públicos não mudaram.

### Resultados (ms por frame, p50, medianas de 5 rodadas intercaladas)

| Modo | Antes | Depois |
|---|---|---|
| empty | 0.247 | 0.245 |
| raw | 0.324 | 0.325 |
| nocompute | 0.260 | 0.259 |
| idle (Prism sem jobs) | 0.319 | **0.271** |
| prism | 0.398 | 0.402 |
| **idle − nocompute** (compute sem jobs) | **+0.059** | **+0.011** |
| idle − empty (todos os plugins do Prism sem jobs) | +0.072 | +0.025 |
| prism − raw | +0.074 (+22,9 %) | +0.077 (+23,8 %) |
| `Render` p50 do idle | 0.146 | 0.132 (nocompute: 0.131) |

Uma segunda medida só do binário novo (9 rodadas intercaladas `nocompute`/`idle`/`empty`) deu `idle − nocompute` = **+0.015 ms** (0.2747 contra 0.2596). GPU do `prism` (timings): 0.376 ms por frame.

### Leitura honesta

- **O critério do bead (idle ≤ 0.01 ms) ficou no limite, não abaixo:** +0.011 a +0.015 ms, contra +0.059 antes (−75 a −80 %). O `Render` do idle já está no nível do `nocompute`; o que sobra é do main world.
- **De onde vem o resto:** os sistemas continuam no schedule (66 no main world, como antes; o run condition só evita que rodem), e o executor multithread do Bevy ainda faz a contabilidade de cada sistema pulado e avalia as condições. O registro do asset `KernelAsset` (sistemas de asset do Bevy) responde por ≈ 0.002 ms (medido desligando-o). Tirar o resto exigiria tirar os sistemas do schedule quando não há jobs (por exemplo, um schedule próprio rodado por um único sistema), o que muda os conjuntos públicos em que outros plugins se encaixam. Fica registrado como pendência.
- **Com jobs, nada muda:** `prism − raw` continua em ≈ +0.075 ms (+23 %), dentro do ruído entre as duas medidas. A meta de < 5 % contra o código à mão continua não atingida, como na leva 5.
