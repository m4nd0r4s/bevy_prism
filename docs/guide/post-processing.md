# Post-processing: `PostProcessMaterial`

A post-processing effect in Prism is a **camera component** with a WESL module that writes `fn post(in: PostInput) -> vec4<f32>`. The derive generates the bindings (as with surface materials) and Prism runs the effect at the requested stage, on 3D and 2D cameras, reading the prepass depth, normals and motion when the effect asks for them. The examples are [`post_effects.rs`](../../crates/bevy_prism/examples/post_effects.rs) (outline + vignette), the [`toon_scene.rs`](../../crates/bevy_prism/examples/toon_scene.rs) demo and the 2D post-processing in the [`sprite_game.rs`](../../crates/bevy_prism/examples/sprite_game.rs) demo.

| `post_effects`: `Outline` (depth + normal) and vignette | `sprite_game`: scanlines on a `Camera2d` |
|---|---|
| ![post_effects](../img/phase-5/post_effects.png) | ![sprite_game](../img/phase-5/sprite_game.png) |

> Baseline: Bevy **0.20.1** and Prism 0.5.0 (Phase 5). Design and deviations in [`docs/phase-5-design.md`](../phase-5-design.md) §3 and "Deviations (Wave 3)". Not sure which derive you need? See [choosing a contract](contracts.md).

## 1. An effect

```rust
#[derive(PostProcessMaterial, Component, Clone)]
#[post(shader = "post/outline.wesl", stage = BeforeTonemap, reads(depth, normal))]
struct Outline {
    #[param] color: LinearRgba,
    #[param(range = 0.5..=4.0)] thickness: f32,
    #[param] depth_threshold: f32,
    #[param] normal_threshold: f32,
}

app.add_post_process_material::<Outline>();
commands.spawn((
    Camera3d::default(),
    DepthPrepass, NormalPrepass, Msaa::Off,      // what reads(..) requires
    Outline { color: LinearRgba::BLACK, thickness: 1.5, depth_threshold: 0.04, normal_threshold: 0.6 },
));
```

```wesl
// assets/post/outline.wesl
import bevy_prism::post::PostInput;
import bevy_prism::scene;
import prism_generated::outline::params;

fn post(in: PostInput) -> vec4<f32> {
    let f = in.frag_coord;
    let d = scene::depth_linear(f);
    let n = scene::normal(f);
    var edge = false;
    let offsets = array<vec2<f32>, 4>(vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0));
    for (var i = 0; i < 4; i++) {
        let p = vec4<f32>(clamp(f.xy + offsets[i] * params.thickness, vec2(0.5), in.size - 0.5), f.zw);
        if abs(scene::depth_linear(p) - d) > params.depth_threshold * d { edge = true; }
        if dot(scene::normal(p), n) < params.normal_threshold { edge = true; }
    }
    return select(in.color, params.color, edge);
}
```

`PostInput` carries `uv`, `frag_coord`, `size` (the target size in pixels), `time` and `color` (the image before this effect, at the pixel). `bevy_prism::post::{sample_source(uv), load_source(p)}` read the source at other points (blur, distortion). `bevy_prism::scene` ([materials](materials.md) §10) works the same way in post-processing: `depth_linear`, `normal`, `motion`, `world_position`, `color(uv)` (= the source) and the camera axes.

## 2. Attributes

| `#[post(..)]` | |
|---|---|
| `shader = "..."` | the user module |
| `stage = Early \| BeforeTonemap \| AfterTonemap` | `Early` (before Bevy's effect stack), `BeforeTonemap` (default; color in linear HDR) or `AfterTonemap` (color already in output space) |
| `core = "3d" \| "2d" \| "both"` | which cameras the effect runs on (default `3d`) |
| `reads(depth, normal, motion)` | prepass textures the effect reads |
| `order = N` | default order of the type among Prism effects in the same stage |
| `name = "..."` | the name of the generated module (`prism_generated::<name>`) and of the pipeline label |

Fields: `#[param]` (`params` uniform), `#[texture]` (with `Option<Handle<Image>>` and the `HAS_<FIELD>` def), `#[variant]` (defs, another pipeline), `#[weight]` (`f32`, blend with the input image: 0 = no effect, 1 = full effect) and `#[order]` (`i32`, the order of this instance). Changing a `#[param]` does not create a pipeline (the `post_effects` example checks this with `PostPipelineCount`).

**`PostWeight(f32)`** on the camera multiplies the weight of all of its Prism effects: `PostWeight(0.0)` turns post-processing off (the effect does not even enter the stack). The demos toggle post-processing with it, and the scripts use the capture at weight 0 as the control.

## 3. `reads(..)`, prepass and MSAA

- `reads(depth)` reads the depth **from the prepass** (`DepthPrepass`), not the main pass one; `reads(normal)` and `reads(motion)` require `NormalPrepass` and `MotionVectorPrepass`.
- Without the requested prepass, or with `Msaa` ≠ `Off`, the effect is **skipped** on that camera, with **one** warning per (camera, effect, reason) saying what is missing. The frame proceeds normally. The multisampled variant is prism-0cz.41.
- Effects without `reads` run with MSAA (they read the resolved image).

## 4. 2D post-processing

A `Camera2d` has no prepass: a 2D effect does not declare `reads`. `sprite_game` adds scanlines after tonemapping:

```rust
#[derive(PostProcessMaterial, Component, Clone)]
#[post(shader = "post/crt.wesl", stage = AfterTonemap, core = "2d")]
struct Crt {
    #[param] tint: LinearRgba,
    #[param] line_px: f32,
    #[param(range = 0.0..=1.0)] line_dark: f32,
}
commands.spawn((Camera2d, Msaa::Off, Crt { tint: LinearRgba::WHITE, line_px: 2.0, line_dark: 0.7 }));
```

```wesl
fn post(in: PostInput) -> vec4<f32> {
    let row = u32(in.frag_coord.y / params.line_px) % 2u;
    let k = select(1.0, params.line_dark, row == 1u);
    return vec4<f32>(in.color.rgb * k * params.tint.rgb, in.color.a);
}
```

The script measures the luminance ratio between the dark and the bright lines: 0.83–0.84 with the effect and 1.00 with `PostWeight(0)`.

## 5. v0.5 limits

- Ordering relative to Bevy's own effects in the same stage (vignette/aberration from `post_processing`, `depth_of_field`, FXAA/SMAA/CAS) is not guaranteed: Bevy's systems are private in 0.20.1 (prism-0cz.40).
- No `#[storage]` in post-processing (a histogram from a job, for example) and no validation of the user module against the generated layout (prism-0cz.39).
- No inspector panel and no `.mat.ron` for effects (decision P5 of Phase 5). A GPU error attributed to `prism_post_<name>` quarantines the effect (v0.5.1, prism-0cz.46): the effect component is taken off the camera (`PostQuarantined<T>` keeps it) and comes back when the user module is modified or with the Errors panel's Restore ([inspector guide](inspector.md) §3 (Quarantine)).
- The numbers (user vignette = Bevy's `Vignette` at 0/255, outline with a golden, weight and order) are in the tests `crates/prism_material/tests/post_process.rs`.

## 6. A graph as the effect (`kind: Post`)

`#[post(shader = "post/vignette_graph.pgraph")]` takes a shader graph instead of WESL: the graph writes `post()` and the type is the host that owns the `#[param]`s and `reads(..)`. The nodes are `Input("uv" | "frag_coord" | "size" | "time" | "color")`, **Sample Source** and **Load Source** (`sample_source`, `load_source`), the `bevy_prism::scene` nodes (checked against `reads(..)` at registration) and the basic set, ending in `PostOutput`. `graph_post` runs the vignette of this guide as a graph and finds it equal to the WESL one, pixel for pixel. See [the graph guide](shader-graph.md) §11.

## 7. Running

```sh
cargo run -p bevy_prism --example post_effects        # Space toggles post-processing
cargo run -p bevy_prism --example toon_scene
cargo run -p bevy_prism --example graph_post         # the vignette as a graph (PASS: 0 differing pixels)
cargo run -p bevy_prism --features 2d --example sprite_game
PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example post_effects   # PASS/FAIL
```
