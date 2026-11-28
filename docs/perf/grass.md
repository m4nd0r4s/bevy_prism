# Performance of the `grass` example (1M blades)

Measurements of the [`grass.rs`](../../crates/bevy_prism/examples/grass.rs) example (prism-aov.17; 1× scale in prism-aov.32; grass shadows and multiple cameras in v0.3.2, prism-aov.34).

## Setup

- Apple M4 Pro (14 cores, 48 GB), macOS 15.7.7, Metal, Bevy 0.20.1, `--release`.
- 1280×720 logical window (`resizable: false`), `PRISM_NO_VSYNC=1`, `PRISM_EXIT_AFTER=900` (900 frames; the mean and percentiles drop the first 25 %). With `PRISM_EXIT_AFTER` the check runs and stops the camera for ≈ 1.5 s; the p95 includes that stretch.
- 1M blades seeded; ≈ 321–347 thousand visible per frame after per-camera culling. Up to v0.3.1, no grass shadows (the instanced path did not cast shadows, prism-aov.22); in v0.3.2 the grass casts shadows (`PRISM_GRASS_SHADOWS=cascades|camera|off`).
- Window scale: `PRISM_SCALE_FACTOR=1` (1280×720 px) or `PRISM_SCALE_FACTOR=2` (2560×1440 px, the native scale of the Retina display used). The factor comes from `PrismExamplePlugin`, which prints the real window size in the output (`window: 1280x720 logical, 1280x720 px (scale 1)`).

```sh
PRISM_SCALE_FACTOR=1 PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=900 cargo run --release -p bevy_prism --example grass
PRISM_SCALE_FACTOR=2 PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=900 cargo run --release -p bevy_prism --example grass
PRISM_GPU_TIMINGS=1 ...   # GPU time of the Prism nodes (reset + culling + audit)
PRISM_CAPTURE=window ...   # the camera in the window (without the offscreen image and the check's presentation camera)
MTL_HUD_ENABLED=1 MTL_HUD_LOG_ENABLED=1 ...   # Metal HUD; the log (stderr) gives, per frame, the presentation interval and the GPU time
cargo run --release -p bevy_prism --example grass --features bevy/trace_chrome   # per-system trace (TRACE_CHROME=file.json)
```

## v0.3.2 (2026-11-25): grass with shadows

What changed in the scene: the grass casts shadows (directional light, 4 cascades up to 40 m), with its own culling in each cascade (`RunInShadowViews`: 4 more culls of 1M blades per frame and 4 audits), seven trees and a higher light.

Measured with the **screen unlocked** (prism-aov.42). The display is 120 Hz (ProMotion) and the window is composited by macOS (the Metal HUD shows "Composited"). All runs below printed `PASS`.

### fps

`PRISM_NO_VSYNC=1`, 1280×720 logical. One 900-frame run and one 600-frame run per cell (the 600 one with the Metal HUD enabled), except the author's.

**Default check mode** (camera into an offscreen image + presentation camera in the window):

| Mode (`PRISM_GRASS_SHADOWS`) | 1× fps | 1× p50 | 2× fps | 2× p50 |
|---|---|---|---|---|
| `off` (grass without shadows) | 135.6 / 134.3 | 5.6 ms | 87.2 / 92.1 | 6.9–7.0 ms |
| `camera` (camera list in the cascades) | 90.0 / 99.1 (author: 85.1 / 83.7) | 8.4–8.6 ms | 85.8 / 87.1 (author: 86.7 / 85.7) | 8.8 ms |
| `cascades` (default) | 95.6 / 99.2 (author: 88.8 / 88.1) | 8.5–8.7 ms | 83.8 / 84.6 (author: 83.2 / 83.5) | 8.9 ms |

**`PRISM_CAPTURE=window`** (the camera draws straight into the window, with no offscreen image or presentation camera):

| Mode | 1× fps | 1× p50 | 2× fps | 2× p50 |
|---|---|---|---|---|
| `off` | 162.1 / 158.5 | 5.4–5.5 ms | 122.2 / 120.0 | 5.9–6.0 ms |
| `camera` | 120.5 / 115.9 | 8.2–8.3 ms | 94.0 / 89.4 | 8.5–8.7 ms |
| `cascades` | 112.4 / 108.2 | 7.7–8.2 ms | 89.3 / 85.2 | 8.6–8.9 ms |

Grass without shadows in `PRISM_CAPTURE=window` reproduces v0.3.1 (160–166 fps at 1×, 122–123 at 2×). Enabling grass shadows costs ≈ 30 % at 1× (162 → 108–120 fps) and ≈ 25 % at 2× (122 → 85–94).

### What bounds the frame

1. **The GPU, because of drawing the blades in the cascades.** GPU time per frame (Metal HUD, `MTL_HUD_ENABLED=1 MTL_HUD_LOG_ENABLED=1`, p50 after warm-up; it is the span of the frame's command buffers, so it may include overlap with the previous frame; the log format is undocumented: we take the 2nd column of each per-frame pair as the GPU time, which is close to the HUD's on-screen "GPU" value: 12.5 ms in `cascades` 1× running without `PRISM_EXIT_AFTER`):

   | | `off` | `camera` | `cascades` |
   |---|---|---|---|
   | window, 1× | 4.5 ms | 11.4 ms | 11.6 ms |
   | window, 2× | 7.2 ms | 16.4 ms | 17.1 ms |
   | offscreen, 1× | 4.2 ms | 8.2 ms | 8.7 ms |
   | offscreen, 2× | 6.9 ms | 10.7 ms | 11.4 ms |

   Prism's compute is only 0.3 ms (`off`, `camera`) or 1.2–1.4 ms (`cascades`) of that (`PRISM_GPU_TIMINGS=1`). The rest of what shadows add (≈ 4–7 ms) is drawing the blades in the 4 shadow passes: ≈ 1M instances per frame in `cascades` (lists of 128–437 thousand per cascade) and ≈ 1.35M in `camera` (the camera's ≈ 340 thousand list in each of the 4 cascades). This cost does not depend on the window resolution.
2. **Not the CPU.** Per-system trace (`--features bevy/trace_chrome`, `PRISM_CAPTURE=window`, 1×, mean per frame): the main world takes 1.2 ms; the render world takes 7.8 ms in `cascades` (5.5 ms in `off`), of which **5.0 ms (2.8 ms in `off`) is `prepare_windows` waiting for the swapchain's next drawable**, i.e. waiting for the GPU and the compositor. `render_system` (recording and submitting the passes) takes 1.3 ms; the Prism systems (`record_batch`, `exec_stage`) add up to < 0.2 ms. Removing 0.9 ms of compute (`camera`) changes nothing because the CPU is already idle.
3. **Presentation quantizes the frame time.** Even with `AutoNoVsync`, the composited window only releases a drawable on the display's 8.33 ms interval: the HUD shows presentation intervals of exactly 8.33, 16.67 and 25.00 ms, and pairs of frames add up to multiples of 8.33 ms (3.0 + 13.7; 3.1 + 22.0). A frame that exceeds ≈ 8.3 ms of GPU waits for the next interval; the mean fps becomes a mix of 1-, 2- and 3-interval frames (which is why the p50 sits at ≈ 8.5 ms and the p95 at 17 or 22 ms). As a result, GPU differences of 1–3 ms (1× vs 2×, `camera` vs `cascades`) barely change the fps. **fps is not a linear measure of cost on this machine**: to compare costs, use the GPU time.
4. **The offscreen check mode costs more**: with `PRISM_EXIT_AFTER` and without `PRISM_CAPTURE=window`, the presentation camera draws its own directional shadow cascades (prism-aov.47), there is one more offscreen image and the presentation quad. At 1× without grass shadows: 162 → 135 fps. That is why the default check mode gives 1× ≈ 2× with shadows: both sit between 1 and 2 display intervals.

### Prism GPU

`PRISM_GPU_TIMINGS=1`, 1×, mean per frame; with timings enabled there is one compute pass per dispatch:

| Mode | What runs | Prism GPU |
|---|---|---|
| `PRISM_GRASS_SHADOWS=off` | reset + camera culling and audit; grass without shadows | 0.27–0.37 ms |
| `PRISM_GRASS_SHADOWS=camera` | the same; the cascades draw the camera list | 0.27–0.33 ms |
| default (`cascades`) | + culling and audit in each of the 4 cascades | **1.16–1.37 ms** |
| `PRISM_GRASS_CAMERAS=2` | 2 cameras + 4 cascades each (10 views) | 3.65–3.72 ms |

- Per-cascade culling costs ≈ 0.9 ms (≈ 0.22 ms per cascade for 1M blades). The scale does not change the compute (1.20 ms at 1× and at 2×).
- Per-frame lists: the camera sees 321–347 thousand blades; the cascades, 127–440 thousand (shadow LOD by distance to the camera); 0 blades left without a slot in the list (`CAP` = 520 thousand per view).
- `cascades` vs `camera`: per-cascade culling costs 0.9 ms of compute and saves drawing ≈ 0.35M instances in the shadows; in GPU time the two tie (11.4–11.6 ms at 1× in the window). The advantage of `cascades` is correctness (off-screen blades cast shadows; see "Deviations (v0.3.2)" in `docs/phase-3-design.md`), not cost.
- With the screen locked (previous session) every example sat at 60.0 fps, even `surface_basic`: those measurements are not usable.

## Results (2026-11-25, v0.3.1)

Three runs per scale, interleaved (1×, 2×, 1×, 2×, 1×, 2×), load average ≈ 6–8 (other builds on the machine). All printed `PASS`.

| Scale | Pixels | fps (mean) | Mean frame time | p50 | p95 |
|---|---|---|---|---|---|
| 1× | 1280×720 | **165.8 / 160.4 / 164.9** | 6.03 / 6.23 / 6.06 ms | 5.47 / 5.45 / 5.49 ms | 14.6 ms |
| 2× | 2560×1440 | **121.8 / 123.3 / 122.5** | 8.21 / 8.11 / 8.16 ms | 5.97 / 5.94 / 5.99 ms | 16.8 ms |

- Prism GPU (reset + culling + audit, `PRISM_GPU_TIMINGS=1`, 1×): **0.41 ms** mean per frame (p50 0.35 ms).
- The difference between scales (≈ 2 ms/frame) is the per-pixel cost of drawing the blades and the terrain (4× more pixels). The compute does not depend on resolution.
- The v0.3.0 measurement (2× only: 111.6 and 120.7 fps) is consistent with the current one (122–123 fps).
- The prism-aov.17 criterion ("1M at 60 fps") holds comfortably at both scales.
