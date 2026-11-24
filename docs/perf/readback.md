# Custo do readback: 1M `u32` por frame (bead RBPERF)

**Medido em:** 2026-11-24, Apple M4 Pro (14 núcleos, 48 GB), macOS 15.7.7, Metal, Bevy 0.20.1, perfil `release`. A máquina **não estava ociosa**: havia outras sessões de desenvolvimento rodando, o que explica os valores atípicos marcados abaixo.

## Método

Exemplo [`readback_bench.rs`](../../crates/bevy_prism/examples/readback_bench.rs): um kernel escreve `data[i] = tick + i` num `GpuBuffer<u32>` de 1 048 576 elementos (4 MiB) todo frame. Com `PRISM_READBACK=1`, um `CpuMirror<u32>` lê o buffer inteiro de volta todo frame (`Readback` do Bevy: cópia para buffer de staging, `map_async` e cópia para um `Vec` no main world). A verificação confere `data[i] == data[0] + i` numa amostra e imprime `PASS`.

As estatísticas (`PrismExamplePlugin`) cobrem o tempo de frame do main world (`Time<Real>`) e ignoram os primeiros 25% dos frames (aquecimento).

```sh
cargo build --release -p bevy_prism --examples
export BEVY_ASSET_ROOT=$PWD/crates/bevy_prism
# sem janela, sem limite de frames (mede o custo do pipeline; o compositor não interfere)
PRISM_HEADLESS=1 PRISM_READBACK=0 PRISM_EXIT_AFTER=6000 target/release/examples/readback_bench
PRISM_HEADLESS=1 PRISM_READBACK=1 PRISM_EXIT_AFTER=6000 target/release/examples/readback_bench
# com janela, vsync desligado
PRISM_NO_VSYNC=1 PRISM_READBACK=1 PRISM_EXIT_AFTER=2000 target/release/examples/readback_bench
```

## Resultados

### Sem janela (`PRISM_HEADLESS=1`), 6000 frames, 6 rodadas intercaladas

| Rodada | Sem readback: média / p50 / p95 (ms) | Com readback: média / p50 / p95 (ms) |
|---|---|---|
| 1 | 1.03 / 1.02 / 1.20 | 1.39 / 1.38 / 1.64 |
| 2 | 1.08 / 1.09 / 1.23 | 1.40 / 1.41 / 1.59 |
| 3 | 1.04 / 1.04 / 1.18 | 1.49 / 1.50 / 1.66 |
| 4 | 1.26 / 1.11 / 1.68 | 1.43 / 1.42 / 1.66 |
| 5 | 1.15 / 1.10 / 1.30 | 1.38 / 1.38 / 1.57 |
| 6 ⚠️ | 1.34 / 1.24 / 2.04 | 2.50 / 1.92 / 5.18 |

**Mediana das rodadas 1–5:** sem readback 1.08 ms (p95 1.23 ms); com readback 1.40 ms (p95 1.64 ms). Isso dá **≈ 0,3–0,4 ms por frame** para ler 4 MiB, e cerca de +0,4 ms no p95. A rodada 6 coincidiu com carga externa na máquina (as duas variantes pioraram).

Em todas as rodadas com readback, `data[0]` no último frame foi `frames − 3`: os dados chegam **3 frames** depois do dispatch (o `ReadbackLatency` estima 2 com pipelined rendering).

### Com janela, vsync desligado (`PRISM_NO_VSYNC=1`), 2000 frames, 3 rodadas

| Rodada | Sem readback: média / p50 / p95 (ms) | Com readback: média / p50 / p95 (ms) |
|---|---|---|
| 1 | 7.97 / 5.86 / 17.14 | 6.25 / 4.25 / 14.41 |
| 2 | 6.25 / 4.20 / 15.09 | 6.61 / 4.74 / 14.60 |
| 3 | 6.82 / 5.07 / 15.55 | 7.64 / 5.25 / 17.46 |

Com janela, o tempo de frame é dominado pelo ritmo de apresentação do macOS (`AutoNoVsync` não remove o limite do compositor; a distribuição é bimodal, com p95 de cerca de 15 ms nas duas variantes). A diferença do readback fica dentro do ruído. Com vsync ligado (120 Hz), as duas variantes ficam em 8,33 ms.

## Conclusões

- Ler 1M `u32` por frame custa **≈ 0,35 ms/frame** nesta máquina (memória unificada; numa GPU dedicada, a cópia PCIe deve custar mais). Isso cabe no orçamento de 60 fps, mas não é de graça: para dados grandes, prefira reduzir na GPU (contadores, histogramas) e ler só o resultado, como fazem os exemplos `boids` e `game_of_life`.
- A latência é de 3 frames e deve ser documentada como "2–3 frames". O `CpuMirror::frame_age()` (que vem do `ReadbackLatency`) subestima em 1 frame neste caso. Fica como nota para a Fase 2 (medir a idade real com um tick escrito pela GPU).
- Repetir numa máquina ociosa e numa GPU dedicada antes de fechar o bead de vez.

## Desempenho dos exemplos (mesma máquina, release, 1500 frames)

| Exemplo | vsync (120 Hz): média / p95 | sem vsync: média / p50 / p95 |
|---|---|---|
| `game_of_life` (1024², 2 gerações/frame) | 8.33 ms (120 fps) / 8.62 ms | 6.24 / 3.67 / 15.87 ms (160 fps) |
| `boids` (100k, 4 passos) | 8.35 ms (120 fps) / 8.61 ms | 6.40 / 4.69 / 14.22 ms (156 fps) |

Os dois ficam no limite do display com vsync, bem acima da meta de 60 fps. Sem vsync, valem as mesmas ressalvas do compositor descritas acima.

## Fase 2: readback próprio do Prism vs `Readback` do Bevy (bead RBREC)

**Medido em:** 2026-11-24, mesma máquina, release, `PRISM_HEADLESS=1`, 6000 frames, 11 rodadas intercaladas (sem readback / Prism / Bevy). A máquina estava **muito carregada** (load average ~20, outros builds), então as rodadas com p95 > 2 ms foram descartadas como contaminadas.

```sh
PRISM_HEADLESS=1 PRISM_READBACK=1 PRISM_EXIT_AFTER=6000 target/release/examples/readback_bench                                  # Prism (padrão)
PRISM_HEADLESS=1 PRISM_READBACK=1 PRISM_READBACK_BACKEND=bevy PRISM_EXIT_AFTER=6000 target/release/examples/readback_bench     # Bevy
```

| Variante | p50 nas rodadas limpas (ms) | Mediana p50 | Custo do readback |
|---|---|---|---|
| sem readback | 1.08, 1.16, 1.14, 1.05, 1.09 | **1.09** | — |
| Prism (ring próprio) | 1.19, 1.18, 1.24, 1.22, 1.20 | **1.20** | ≈ 0,11 ms/frame |
| Bevy (`Readback`) | 1.58, 1.65, 1.40, 1.50, 1.54, 1.54 | **1.54** | ≈ 0,45 ms/frame |

O caminho do Prism custa cerca de um quarto do caminho do Bevy: reaproveita os stagings e o `Vec` do `CpuMirror`, e faz uma cópia a menos. Também é o único que sobrevive a um recover. Por isso é o padrão. Com o Prism, a idade dos dados no fim do bench passou de `frames − 3` para `frames − 2`. Repetir numa máquina ociosa.
