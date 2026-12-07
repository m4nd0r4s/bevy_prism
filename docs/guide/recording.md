# Recording the examples: video loops for the website

Every showcase example can record itself into a seamless video loop (`webm`, `mp4` and a poster).
The pipeline is two small pieces: **`PRISM_RECORD`** in the example harness
(`bevy_prism::example::record`) saves every frame of the capture camera as a PNG at a fixed 1/60 s
step, and **`scripts/record.sh`** turns the frames into the files the website expects.

```sh
scripts/record.sh physarum galaxy erosion          # build (release), record, encode
scripts/record.sh --secs 6 --size 1280x720 grass   # a shorter, smaller one
scripts/record.sh --fast grass                     # a quicker encode (x264 veryfast, VP9 cpu-used 5)
scripts/record.sh --codec av1 grass                # the WebM as AV1 (SVT-AV1): about 4x faster still
scripts/record.sh --website water                  # also copy into website/public/media/
scripts/record.sh --encode-only --keep-frames fluid  # re-encode frames that are already there
```

Results go to `docs/media/<example>/`:

| File | What |
|---|---|
| `loop.webm` | VP9, yuv420p |
| `loop.mp4` | H.264, yuv420p, `+faststart` |
| `poster.jpg` | a frame from the loop (the preset says which), at most 1600 px wide |

`--website` is the only thing that writes outside the repo's own folders: it copies the three files
to `website/public/media/<example>/<example>.{webm,mp4,jpg}`, the names `website/src/lib/prismData.ts`
(`media('<example>')`) expects. The PNG frames (`target/record/<example>/`) are deleted after the
encode unless `--keep-frames`.

## What the example provides: `RecordPreset`

An example inserts a `RecordPreset` resource; it costs nothing outside recording:

```rust
use bevy_prism::example::RecordPreset;

app.insert_resource(
    RecordPreset::new(8.0)                  // the loop is 8 s (`.out_fps(30)`: encode it at 30 fps)
        .warmup(14.0)                       // simulate 14 s before the first saved frame
        .xfade(1.5)                         // close the loop with a 1.5 s cross-fade (0: it loops by itself)
        .orbit(Vec3::ZERO, 12.0, 6.0, 0.0, 20.0), // swing ±20° around the target, back to the start
);
```

The camera that is recorded is the one marked `ExampleCaptureCamera`; if the example has none, the
first camera that renders into the window is marked (an example that reads the camera with an
unfiltered `Single<&Camera>` needs a filter such as `With<Camera2d>`, because the harness adds its
own presentation camera). The preset's **camera path** (`orbit`, `turntable`, `pan_2d` or any
`Fn(t, period, &mut Transform, &mut Projection)`) puts that camera on a deterministic course; keep
it **periodic in the loop length** so the last frame meets the first.

## Seamless loops

- *A deterministic period.* If the camera path and the simulation are both periodic in the loop
  length, `xfade(0.0)` is enough (nothing is blended).
- *A cross-fade* (the default, for anything that evolves). The recorder saves `xfade` extra seconds
  after the loop, and the encoder blends that tail into the head (frame `N + i` fades into frame `i`,
  smoothstep), so the last frame is followed by the first with no cut. A camera that is periodic
  keeps the blend free of ghosting.

## Environment variables

| Variable | Effect |
|---|---|
| `PRISM_RECORD=<secs>` | turns recording on; `0` or empty uses the preset's length (8 s without a preset) |
| `PRISM_RECORD_SIZE=WxH` | frame size (default: the preset's, 1920x1080) |
| `PRISM_RECORD_DIR=<dir>` | where the frames and `record.env` go (default `target/record/<example>`) |
| `PRISM_RECORD_WARMUP=<secs>` | simulated time before the first saved frame |
| `PRISM_RECORD_XFADE=<secs>` | the cross-fade (`0`: none) |

The step is fixed at 1/60 s whatever the example chose, and the recorder waits until every Prism job
has a ready pipeline (and two seconds of real time have passed) before the first frame, so the first
frames are not blank. `record.env` in the frames' folder tells the encoder the loop length, the
cross-fade, the frame rate, the size and the poster position.

## Size and speed

Each file is held to `--max-mb` (4 MB by default) at the recorded resolution. VP9 is a two-pass
constrained-quality encode (CRF 32 with an average-bitrate cap); H.264 is CRF 22 under a VBV cap. If
a file is over budget the cap is lowered **in proportion to the overshoot** and only the second VP9
pass (or the x264 run) repeats. If four tries are not enough, a 720p variant
(`loop-720.webm`/`.mp4`) is written too. Tune with `--crf-vp9`, `--crf-x264`, `--max-mb`.

How the encode is organised (prism-cdw.14), measured on an M4 Pro with the 8 s grass loop (570
1080p60 frames, a noisy worst case):

| | Time | webm / mp4 |
|---|---|---|
| before (PNG decode and blend per pass, two VP9 passes per try, x264 `medium`, serial) | 101 s | 3.8 / 4.0 MB |
| now (one lossless y4m for every try; pass 1 once; webm and mp4 in parallel; VP9 cpu-used 4) | 51-70 s | 3.9 / 3.6 MB |
| `--fast` (VP9 cpu-used 5, x264 `veryfast`) | 51 s | 3.9 / 3.5 MB |
| `--codec av1` (SVT-AV1 preset 8, capped CRF) for the WebM | 18 s | 3.8 / 3.6 MB |
| the preset's `out_fps(30)` or `--out-fps 30` (half the frames) | 31 s | 3.2 / 3.4 MB |

(On the same loop VMAF, 1 = noise, measured 47.4 for the old WebM, 47.7 for cpu-used 4 with its first
cap, and 48.4 for AV1 at a similar size.) The old numbers in the bug report (65 min for `grass`)
were not reproducible on an idle machine: the encode is bound by the VP9 second pass, and a
retry (or a loaded machine) multiplies it. The pieces that matter: the **first pass runs at
cpu-used 4 whatever `--fast` says** (it is 7x slower at 5), libvpx **overshoots its cap by 10-25%
on noisy frames** at cpu-used 3 and up, so the first cap is 72% of the budget, and a noisy loop is
better encoded at 30 fps (`RecordPreset::out_fps(30)`): the file is smaller and the encode twice as
fast. AV1 in a WebM plays in Chrome and Firefox (and in Safari on recent hardware), and the MP4
stays H.264, so `--codec av1` is an option for the WebM, not the default.

## A scene that schedules things inside the loop

`RecordClock` (a resource, always present) says where the recording is: `t` is the seconds since the
first saved frame (`None` while warming up and outside a recording) and `loop_secs` the length of
the loop. A lightning strike at `t = 2.4`, or a lighthouse beam that turns half a turn per loop,
lands at the same frame of every take, whatever the warm-up took. Keep one-off events out of the
cross-fade zone (the first `xfade` seconds and the ones past `loop_secs`).

## Screenshots

`PRISM_SCREENSHOT=file.png PRISM_EXIT_AFTER=N cargo run --release -p bevy_prism --example <name>`
saves frame `N` of the offscreen capture camera (the examples with an `ExampleCaptureCamera`; it is
independent of the display). The v0.7.1 showcase screenshots are in `docs/img/v0.7.1/`.

## Screenshots of the graphs in the editor, and Convert to code

The graph demos (`four_styles`, `material_zoo`, `dissolve`) show their graphs next to the render. The recording
captures the scene camera only, so the editor is shown as stills: `graph_editor` can tour any graphs.

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR_CHECK=1 PRISM_INSPECTOR=Nodes PRISM_EXIT_AFTER=6000 \
PRISM_INSPECTOR_SHOTS=docs/img/v0.7.1 PRISM_GRAPH_TOUR_CONVERT=1 \
PRISM_GRAPH_TOUR="materials/material_zoo/lava.pgraph=material_zoo-lava-graph=flow+n1+crust_m+heat+lava+emit" \
  cargo run --release -p bevy_prism --features inspector --example graph_editor
```

`PRISM_GRAPH_TOUR` is a comma list of `path=name[=node+node..]`: the graph is opened in the canvas with its
thumbnails on, the window is saved as `<name>.png`, and the listed nodes are framed for `<name>-detail.png`.
`PRISM_GRAPH_TOUR_CONVERT=1` presses **Convert to code** on each graph (`<graph name>.wesl` and `.rs` land next to
the graph, in `crates/bevy_prism/assets`), and `PRISM_GRAPH_TOUR_WAIT=<frames>` (default 200) gives a heavy graph's
thumbnails longer. A light graph opened on its own has no thumbnails (prism-c9z.83).
