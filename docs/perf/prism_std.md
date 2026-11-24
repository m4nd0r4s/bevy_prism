# Tempo de GPU dos algoritmos do `prism_std` (leva 3 da Fase 2)

**Medido em:** 2026-11-24, Apple M4 Pro (14 núcleos, 48 GB), macOS 15.7.7, Metal, Bevy 0.20.1. Subgroups ligados (`GpuCapabilities::subgroups`, tamanho 32). A máquina **não estava ociosa** (outras sessões de desenvolvimento rodando), o que explica a distância entre mediana e mínimo em alguns casos.

## Método

Exemplo [`std_bench.rs`](../../crates/bevy_prism/examples/std_bench.rs), sem janela, com `PrismTimingSettings { enabled: true }`. Cada caso grava o algoritmo com `GpuCommands::run` em todos os frames. O tempo de um frame é a soma dos nós `prism_std::<algoritmo>/*` do `PrismTimings` (timestamps por compute pass). Os 10 primeiros frames são descartados e a tabela mostra a mediana e o mínimo de 30 amostras.

```sh
cargo run --release -p bevy_prism --example std_bench
PRISM_BENCH_SIZES=1 cargo run -p bevy_prism --example std_bench   # só 1M
```

Ressalvas:

- Com os timings ligados, o executor desfaz os lotes (um compute pass por dispatch). O tempo inclui as transições entre passes, que num frame normal ficam num lote só. Na prática, os números são um limite superior.
- "Gelem/s" é `n / mediana`. Para as imagens, `n` = pixels.
- Entradas: `u32` aleatórios em `[0, 256)` (scan, soma e histograma), `f32` em `[0, 65536)`, chaves de sort aleatórias de 32 bits com valores `0..n`, flags de compactação 50%, imagens `rgba16float` e sementes vazias no JFA (o custo não depende do conteúdo).

## Release

| Algoritmo | Tamanho | GPU mediana (ms) | GPU mín. (ms) | Gelem/s |
|---|---|---|---|---|
| scan::ExclusiveSum (u32) | 1M | 0.244 | 0.114 | 4.30 |
| reduce::Sum (u32) | 1M | 0.162 | 0.067 | 6.46 |
| reduce::Sum (f32) | 1M | 0.162 | 0.062 | 6.49 |
| reduce::MinMax (f32) | 1M | 0.084 | 0.064 | 12.50 |
| sort::RadixSort (chaves u32) | 1M | 1.489 | 1.441 | 0.70 |
| sort::RadixSort (chave + valor) | 1M | 1.599 | 1.566 | 0.66 |
| compact::Compact (u32, 50%) | 1M | 0.087 | 0.083 | 12.10 |
| histogram::Histogram (256 bins) | 1M | 0.072 | 0.068 | 14.59 |
| image::GaussianBlur (rgba16f, σ = 4) | 1024×1024 | 0.368 | 0.361 | 2.85 |
| image::GenerateMips (rgba16f) | 1024×1024 | 0.070 | 0.060 | 15.02 |
| image::JumpFlood | 1024×1024 | 1.099 | 1.083 | 0.95 |
| scan::ExclusiveSum (u32) | 16M | 1.020 | 1.010 | 16.45 |
| reduce::Sum (u32) | 16M | 0.429 | 0.428 | 39.09 |
| reduce::Sum (f32) | 16M | 0.427 | 0.425 | 39.27 |
| reduce::MinMax (f32) | 16M | 0.432 | 0.429 | 38.84 |
| sort::RadixSort (chaves u32) | 16M | 17.085 | 16.771 | 0.98 |
| sort::RadixSort (chave + valor) | 16M | 24.922 | 16.963 | 0.67 |
| compact::Compact (u32, 50%) | 16M | 1.167 | 0.441 | 14.37 |
| histogram::Histogram (256 bins) | 16M | 0.857 | 0.850 | 19.58 |
| image::GaussianBlur (rgba16f, σ = 4) | 4096×4096 | 7.013 | 3.492 | 2.39 |
| image::GenerateMips (rgba16f) | 4096×4096 | 0.922 | 0.897 | 18.21 |
| image::JumpFlood | 4096×4096 | 20.079 | 19.719 | 0.84 |

## Debug

Os shaders e o driver são os mesmos; o perfil só muda o lado da CPU. Os números ficam dentro do ruído do release.

| Algoritmo | Tamanho | GPU mediana (ms) | GPU mín. (ms) | Gelem/s |
|---|---|---|---|---|
| scan::ExclusiveSum (u32) | 1M | 0.294 | 0.119 | 3.56 |
| reduce::Sum (u32) | 1M | 0.095 | 0.060 | 11.08 |
| reduce::Sum (f32) | 1M | 0.161 | 0.067 | 6.51 |
| reduce::MinMax (f32) | 1M | 0.163 | 0.060 | 6.42 |
| sort::RadixSort (chaves u32) | 1M | 1.733 | 1.472 | 0.61 |
| sort::RadixSort (chave + valor) | 1M | 1.613 | 1.590 | 0.65 |
| compact::Compact (u32, 50%) | 1M | 0.129 | 0.091 | 8.13 |
| histogram::Histogram (256 bins) | 1M | 0.109 | 0.091 | 9.63 |
| image::GaussianBlur (rgba16f, σ = 4) | 1024×1024 | 0.492 | 0.382 | 2.13 |
| image::GenerateMips (rgba16f) | 1024×1024 | 0.123 | 0.097 | 8.53 |
| image::JumpFlood | 1024×1024 | 1.289 | 1.088 | 0.81 |
| scan::ExclusiveSum (u32) | 16M | 1.098 | 1.035 | 15.28 |
| reduce::Sum (u32) | 16M | 0.442 | 0.434 | 37.95 |
| reduce::Sum (f32) | 16M | 0.475 | 0.433 | 35.34 |
| reduce::MinMax (f32) | 16M | 0.465 | 0.442 | 36.08 |
| sort::RadixSort (chaves u32) | 16M | 17.217 | 17.053 | 0.97 |
| sort::RadixSort (chave + valor) | 16M | 22.776 | 17.100 | 0.74 |
| compact::Compact (u32, 50%) | 16M | 1.221 | 1.183 | 13.74 |
| histogram::Histogram (256 bins) | 16M | 0.892 | 0.867 | 18.80 |
| image::GaussianBlur (rgba16f, σ = 4) | 4096×4096 | 7.061 | 6.564 | 2.38 |
| image::GenerateMips (rgba16f) | 4096×4096 | 0.987 | 0.918 | 16.99 |
| image::JumpFlood | 4096×4096 | 20.045 | 19.808 | 0.84 |

## Leitura

- **Scan, reduce, compact e histograma** ficam limitados pela banda de memória em 16M. O scan lê a entrada duas vezes e escreve uma vez: 192 MiB em 1,02 ms, ≈ 190 GB/s. A redução lê 64 MiB em 0,43 ms, ≈ 150 GB/s. Em 1M, o custo fixo de 4 a 6 dispatches (setup + níveis) domina.
- **Radix sort** (≈ 1 Gchave/s em 16M) é o ponto fraco. O espalhamento ordena cada pedaço de 256 chaves com 8 splits de 1 bit, ou seja, 8 scans de workgroup por pedaço. Um espalhamento com multisplit por subgroup (ballot de 8 bits, estilo Onesweep) ou com dígitos de 4 bits e scans empacotados deve dar 3 a 5×. Fica como TODO (rustdoc do `sort` e o bead).
- **JFA** em 4096² são 13 passos completos de 9 leituras por pixel, mais o passo extra: ≈ 1,4 ms por passo.
