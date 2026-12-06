# Recording the examples: video loops for the website

Every showcase example can record itself into a seamless video loop (`webm`, `mp4` and a poster).
The pipeline is two small pieces: **`PRISM_RECORD`** in the example harness
(`bevy_prism::example::record`) saves every frame of the capture camera as a PNG at a fixed 1/60 s
step, and **`scripts/record.sh`** turns the frames into the files the website expects.

```sh
scripts/record.sh physarum galaxy erosion          # build (release), record, encode
scripts/record.sh --secs 6 --size 1280x720 grass   # a shorter, smaller one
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
    RecordPreset::new(8.0)                  // the loop is 8 s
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

## Size

Each file is held to `--max-mb` (4 MB by default) at the recorded resolution. VP9 starts in
constrained-quality mode (CRF 32); if the file is over budget the retries are two-pass
average-bitrate encodes at a falling bitrate cap (which hold the size even for noise), and H.264
retries with a higher CRF. If four tries are not enough, a 720p variant (`loop-720.webm`/`.mp4`) is
written too. Very noisy content (the single-pixel dots of `boids`) is the reason a preset can pick
a smaller size or a shorter loop. Tune with `--crf-vp9`, `--crf-x264`, `--fps 30` (every second
frame), `--max-mb`.

## Screenshots

`PRISM_SCREENSHOT=file.png PRISM_EXIT_AFTER=N cargo run --release -p bevy_prism --example <name>`
saves frame `N` of the offscreen capture camera (the examples with an `ExampleCaptureCamera`; it is
independent of the display). The v0.7.1 showcase screenshots are in `docs/img/v0.7.1/`.
