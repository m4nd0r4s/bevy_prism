# Readback cost: 1M `u32` per frame (bead RBPERF)

**Measured on:** 2026-11-24, Apple M4 Pro (14 cores, 48 GB), macOS 15.7.7, Metal, Bevy 0.20.1, `release` profile. The machine **was not idle**: other development sessions were running, which explains the outliers marked below.

## Method

Example [`readback_bench.rs`](../../crates/bevy_prism/examples/readback_bench.rs): a kernel writes `data[i] = tick + i` into a `GpuBuffer<u32>` of 1,048,576 elements (4 MiB) every frame. With `PRISM_READBACK=1`, a `CpuMirror<u32>` reads the whole buffer back every frame (Bevy's `Readback`: copy to a staging buffer, `map_async` and copy into a `Vec` in the main world). The check verifies `data[i] == data[0] + i` on a sample and prints `PASS`.

The statistics (`PrismExamplePlugin`) cover the main world's frame time (`Time<Real>`) and ignore the first 25% of frames (warm-up).

```sh
cargo build --release -p bevy_prism --examples
export BEVY_ASSET_ROOT=$PWD/crates/bevy_prism
# windowless, no frame cap (measures the pipeline cost; the compositor does not interfere)
PRISM_HEADLESS=1 PRISM_READBACK=0 PRISM_EXIT_AFTER=6000 target/release/examples/readback_bench
PRISM_HEADLESS=1 PRISM_READBACK=1 PRISM_EXIT_AFTER=6000 target/release/examples/readback_bench
# with a window, vsync off
PRISM_NO_VSYNC=1 PRISM_READBACK=1 PRISM_EXIT_AFTER=2000 target/release/examples/readback_bench
```

## Results

### Windowless (`PRISM_HEADLESS=1`), 6000 frames, 6 interleaved runs

| Run | No readback: mean / p50 / p95 (ms) | With readback: mean / p50 / p95 (ms) |
|---|---|---|
| 1 | 1.03 / 1.02 / 1.20 | 1.39 / 1.38 / 1.64 |
| 2 | 1.08 / 1.09 / 1.23 | 1.40 / 1.41 / 1.59 |
| 3 | 1.04 / 1.04 / 1.18 | 1.49 / 1.50 / 1.66 |
| 4 | 1.26 / 1.11 / 1.68 | 1.43 / 1.42 / 1.66 |
| 5 | 1.15 / 1.10 / 1.30 | 1.38 / 1.38 / 1.57 |
| 6 ⚠️ | 1.34 / 1.24 / 2.04 | 2.50 / 1.92 / 5.18 |

**Median of runs 1–5:** no readback 1.08 ms (p95 1.23 ms); with readback 1.40 ms (p95 1.64 ms). That gives **≈ 0.3–0.4 ms per frame** to read 4 MiB, and about +0.4 ms on the p95. Run 6 coincided with external load on the machine (both variants got worse).

In every run with readback, `data[0]` on the last frame was `frames − 3`: the data arrives **3 frames** after the dispatch (`ReadbackLatency` estimates 2 with pipelined rendering).

### With a window, vsync off (`PRISM_NO_VSYNC=1`), 2000 frames, 3 runs

| Run | No readback: mean / p50 / p95 (ms) | With readback: mean / p50 / p95 (ms) |
|---|---|---|
| 1 | 7.97 / 5.86 / 17.14 | 6.25 / 4.25 / 14.41 |
| 2 | 6.25 / 4.20 / 15.09 | 6.61 / 4.74 / 14.60 |
| 3 | 6.82 / 5.07 / 15.55 | 7.64 / 5.25 / 17.46 |

With a window, the frame time is dominated by the macOS presentation cadence (`AutoNoVsync` does not remove the compositor's cap; the distribution is bimodal, with a p95 of about 15 ms in both variants). The readback difference is within the noise. With vsync on (120 Hz), both variants sit at 8.33 ms.

## Conclusions

- Reading 1M `u32` per frame costs **≈ 0.35 ms/frame** on this machine (unified memory; on a discrete GPU, the PCIe copy should cost more). That fits in a 60 fps budget, but it is not free: for large data, prefer reducing on the GPU (counters, histograms) and reading only the result, as the `boids` and `game_of_life` examples do.
- The latency is 3 frames and should be documented as "2–3 frames". `CpuMirror::frame_age()` (which comes from `ReadbackLatency`) underestimates by 1 frame in this case. Left as a note for Phase 2 (measure the real age with a GPU-written tick).
- Repeat on an idle machine and on a discrete GPU before closing the bead for good.

## Example performance (same machine, release, 1500 frames)

| Example | vsync (120 Hz): mean / p95 | no vsync: mean / p50 / p95 |
|---|---|---|
| `game_of_life` (1024², 2 generations/frame) | 8.33 ms (120 fps) / 8.62 ms | 6.24 / 3.67 / 15.87 ms (160 fps) |
| `boids` (100k, 4 steps) | 8.35 ms (120 fps) / 8.61 ms | 6.40 / 4.69 / 14.22 ms (156 fps) |

Both sit at the display limit with vsync, well above the 60 fps target. Without vsync, the same compositor caveats described above apply.

## Phase 2: Prism's own readback vs Bevy's `Readback` (bead RBREC)

**Measured on:** 2026-11-24, same machine, release, `PRISM_HEADLESS=1`, 6000 frames, 11 interleaved runs (no readback / Prism / Bevy). The machine was **heavily loaded** (load average ~20, other builds), so runs with p95 > 2 ms were discarded as contaminated.

```sh
PRISM_HEADLESS=1 PRISM_READBACK=1 PRISM_EXIT_AFTER=6000 target/release/examples/readback_bench                                  # Prism (default)
PRISM_HEADLESS=1 PRISM_READBACK=1 PRISM_READBACK_BACKEND=bevy PRISM_EXIT_AFTER=6000 target/release/examples/readback_bench     # Bevy
```

| Variant | p50 in the clean runs (ms) | Median p50 | Readback cost |
|---|---|---|---|
| no readback | 1.08, 1.16, 1.14, 1.05, 1.09 | **1.09** | — |
| Prism (own ring) | 1.19, 1.18, 1.24, 1.22, 1.20 | **1.20** | ≈ 0.11 ms/frame |
| Bevy (`Readback`) | 1.58, 1.65, 1.40, 1.50, 1.54, 1.54 | **1.54** | ≈ 0.45 ms/frame |

The Prism path costs about a quarter of the Bevy path: it reuses the stagings and the `CpuMirror`'s `Vec`, and does one fewer copy. It is also the only one that survives a recover. That is why it is the default. With Prism, the data age at the end of the bench went from `frames − 3` to `frames − 2`. Repeat on an idle machine.
