# GPU time of the `prism_std` algorithms (Phase 2, wave 3)

**Measured on:** 2026-11-24, Apple M4 Pro (14 cores, 48 GB), macOS 15.7.7, Metal, Bevy 0.20.1. Subgroups enabled (`GpuCapabilities::subgroups`, size 32). The machine **was not idle** (other development sessions running), which explains the gap between median and minimum in some cases.

## Method

Example [`std_bench.rs`](../../crates/bevy_prism/examples/std_bench.rs), windowless, with `PrismTimingSettings { enabled: true }`. Each case records the algorithm with `GpuCommands::run` every frame. A frame's time is the sum of the `prism_std::<algorithm>/*` nodes in `PrismTimings` (timestamps per compute pass). The first 10 frames are discarded and the table shows the median and minimum of 30 samples.

```sh
cargo run --release -p bevy_prism --example std_bench
PRISM_BENCH_SIZES=1 cargo run -p bevy_prism --example std_bench   # 1M only
```

Caveats:

- With timings enabled, the executor splits the batches (one compute pass per dispatch). The time includes the transitions between passes, which in a normal frame stay in a single batch. In practice, the numbers are an upper bound.
- "Gelem/s" is `n / median`. For images, `n` = pixels.
- Inputs: random `u32` in `[0, 256)` (scan, sum and histogram), `f32` in `[0, 65536)`, random 32-bit sort keys with values `0..n`, 50% compaction flags, `rgba16float` images and empty seeds in the JFA (the cost does not depend on the content).

## Release

| Algorithm | Size | GPU median (ms) | GPU min. (ms) | Gelem/s |
|---|---|---|---|---|
| scan::ExclusiveSum (u32) | 1M | 0.244 | 0.114 | 4.30 |
| reduce::Sum (u32) | 1M | 0.162 | 0.067 | 6.46 |
| reduce::Sum (f32) | 1M | 0.162 | 0.062 | 6.49 |
| reduce::MinMax (f32) | 1M | 0.084 | 0.064 | 12.50 |
| sort::RadixSort (u32 keys) | 1M | 1.489 | 1.441 | 0.70 |
| sort::RadixSort (key + value) | 1M | 1.599 | 1.566 | 0.66 |
| compact::Compact (u32, 50%) | 1M | 0.087 | 0.083 | 12.10 |
| histogram::Histogram (256 bins) | 1M | 0.072 | 0.068 | 14.59 |
| image::GaussianBlur (rgba16f, σ = 4) | 1024×1024 | 0.368 | 0.361 | 2.85 |
| image::GenerateMips (rgba16f) | 1024×1024 | 0.070 | 0.060 | 15.02 |
| image::JumpFlood | 1024×1024 | 1.099 | 1.083 | 0.95 |
| scan::ExclusiveSum (u32) | 16M | 1.020 | 1.010 | 16.45 |
| reduce::Sum (u32) | 16M | 0.429 | 0.428 | 39.09 |
| reduce::Sum (f32) | 16M | 0.427 | 0.425 | 39.27 |
| reduce::MinMax (f32) | 16M | 0.432 | 0.429 | 38.84 |
| sort::RadixSort (u32 keys) | 16M | 17.085 | 16.771 | 0.98 |
| sort::RadixSort (key + value) | 16M | 24.922 | 16.963 | 0.67 |
| compact::Compact (u32, 50%) | 16M | 1.167 | 0.441 | 14.37 |
| histogram::Histogram (256 bins) | 16M | 0.857 | 0.850 | 19.58 |
| image::GaussianBlur (rgba16f, σ = 4) | 4096×4096 | 7.013 | 3.492 | 2.39 |
| image::GenerateMips (rgba16f) | 4096×4096 | 0.922 | 0.897 | 18.21 |
| image::JumpFlood | 4096×4096 | 20.079 | 19.719 | 0.84 |

## Debug

The shaders and the driver are the same; the profile only changes the CPU side. The numbers are within the release noise.

| Algorithm | Size | GPU median (ms) | GPU min. (ms) | Gelem/s |
|---|---|---|---|---|
| scan::ExclusiveSum (u32) | 1M | 0.294 | 0.119 | 3.56 |
| reduce::Sum (u32) | 1M | 0.095 | 0.060 | 11.08 |
| reduce::Sum (f32) | 1M | 0.161 | 0.067 | 6.51 |
| reduce::MinMax (f32) | 1M | 0.163 | 0.060 | 6.42 |
| sort::RadixSort (u32 keys) | 1M | 1.733 | 1.472 | 0.61 |
| sort::RadixSort (key + value) | 1M | 1.613 | 1.590 | 0.65 |
| compact::Compact (u32, 50%) | 1M | 0.129 | 0.091 | 8.13 |
| histogram::Histogram (256 bins) | 1M | 0.109 | 0.091 | 9.63 |
| image::GaussianBlur (rgba16f, σ = 4) | 1024×1024 | 0.492 | 0.382 | 2.13 |
| image::GenerateMips (rgba16f) | 1024×1024 | 0.123 | 0.097 | 8.53 |
| image::JumpFlood | 1024×1024 | 1.289 | 1.088 | 0.81 |
| scan::ExclusiveSum (u32) | 16M | 1.098 | 1.035 | 15.28 |
| reduce::Sum (u32) | 16M | 0.442 | 0.434 | 37.95 |
| reduce::Sum (f32) | 16M | 0.475 | 0.433 | 35.34 |
| reduce::MinMax (f32) | 16M | 0.465 | 0.442 | 36.08 |
| sort::RadixSort (u32 keys) | 16M | 17.217 | 17.053 | 0.97 |
| sort::RadixSort (key + value) | 16M | 22.776 | 17.100 | 0.74 |
| compact::Compact (u32, 50%) | 16M | 1.221 | 1.183 | 13.74 |
| histogram::Histogram (256 bins) | 16M | 0.892 | 0.867 | 18.80 |
| image::GaussianBlur (rgba16f, σ = 4) | 4096×4096 | 7.061 | 6.564 | 2.38 |
| image::GenerateMips (rgba16f) | 4096×4096 | 0.987 | 0.918 | 16.99 |
| image::JumpFlood | 4096×4096 | 20.045 | 19.808 | 0.84 |

## Reading

- **Scan, reduce, compact and histogram** are memory-bandwidth bound at 16M. The scan reads the input twice and writes once: 192 MiB in 1.02 ms, ≈ 190 GB/s. The reduction reads 64 MiB in 0.43 ms, ≈ 150 GB/s. At 1M, the fixed cost of 4 to 6 dispatches (setup + levels) dominates.
- **Radix sort** (≈ 1 Gkey/s at 16M) is the weak spot. The scatter sorts each 256-key chunk with 8 1-bit splits, i.e. 8 workgroup scans per chunk. A scatter with per-subgroup multisplit (8-bit ballot, Onesweep style) or with 4-bit digits and packed scans should give 3 to 5×. Left as a TODO (`sort` rustdoc and the bead).
- **JFA** at 4096² is 13 full steps of 9 reads per pixel, plus the extra step: ≈ 1.4 ms per step.
