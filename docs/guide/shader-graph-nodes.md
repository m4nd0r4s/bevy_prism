# Shader graph: node reference

> Generated from the node catalog and the `/// @node` annotations of the WESL libraries by `cargo test -p prism_nodes --test library` (`PRISM_UPDATE_GOLDEN=1` rewrites it). Do not edit it by hand: change the annotation, or the catalog, and run the test. The guide is [`shader-graph.md`](shader-graph.md).

328 nodes in 37 categories: 104 compiler intrinsics (emitted as operators and builtins, no call) and 224 library functions (`Call("bevy_prism::..")`, one per annotated WESL function). A graph also has the output nodes (`SurfaceOutput`, `VertexOutput`, `LightOutput`, `AmbientOutput`, `PostOutput`, `SpawnOutput` and `UpdateOutput`, and `SubOutput` in a subgraph), the `Subgraph("path")` and `SubInput` nodes of subgraphs, and the user's own functions with `/// @node` join the list.

| Category | Nodes |
|---|---|
| [Arithmetic](#arithmetic) | 15 |
| [Color](#color) | 20 |
| [Constants](#constants) | 4 |
| [Derivatives](#derivatives) | 3 |
| [Interpolation](#interpolation) | 7 |
| [Lighting](#lighting) | 30 |
| [Logic](#logic) | 7 |
| [Matrix](#matrix) | 7 |
| [Noise](#noise) | 17 |
| [Normal](#normal) | 9 |
| [Particle](#particle) | 4 |
| [Particle Forces](#particle-forces) | 7 |
| [Particle Math](#particle-math) | 7 |
| [Particle Orient](#particle-orient) | 4 |
| [Particle Over Life](#particle-over-life) | 4 |
| [Particle Random](#particle-random) | 10 |
| [Particle Shape](#particle-shape) | 12 |
| [Post](#post) | 2 |
| [Powers](#powers) | 7 |
| [Quaternion](#quaternion) | 3 |
| [Random](#random) | 11 |
| [Rotation](#rotation) | 5 |
| [Rounding](#rounding) | 7 |
| [SDF](#sdf) | 20 |
| [Scene](#scene) | 18 |
| [Scene Light](#scene-light) | 7 |
| [Shaping](#shaping) | 7 |
| [Sources](#sources) | 3 |
| [Space](#space) | 10 |
| [Static](#static) | 3 |
| [Structure](#structure) | 2 |
| [Texture](#texture) | 13 |
| [Time and View](#time-and-view) | 5 |
| [Trigonometry](#trigonometry) | 12 |
| [UV](#uv) | 7 |
| [Vector](#vector) | 14 |
| [View](#view) | 5 |


## Arithmetic

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `Abs` | `x` | `out` | any | The absolute value. |
| `Add` | `a`, `b` | `out` | any | `a + b`. |
| `Clamp` | `x`, `lo`, `hi` | `out` | any | `x` between `lo` and `hi`. |
| `Div` | `a`, `b` | `out` | any | `a / b`. |
| `Fma` | `a`, `b`, `c` | `out` | any | `a * b + c` in one rounding. |
| `Max` | `a`, `b` | `out` | any | The larger of two values. |
| `Min` | `a`, `b` | `out` | any | The smaller of two values. |
| `Mod` | `a`, `b` | `out` | any | `a % b`. |
| `Mul` | `a`, `b` | `out` | any | `a * b` over numbers, vectors and matrices (matrix times vector, matrix times matrix). |
| `Neg` | `x` | `out` | any | `-x`. |
| `OneMinus` | `x` | `out` | any | `1 - x`. |
| `Reciprocal` | `x` | `out` | any | `1 / x`. |
| `Saturate` | `x` | `out` | any | `x` between 0 and 1. |
| `Sign` | `x` | `out` | any | -1, 0 or 1. |
| `Sub` | `a`, `b` | `out` | any | `a - b`. |

## Color

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Blackbody**<br>`color::blackbody` | `kelvin: f32 = 6500.0` | `out: vec3<f32>` | any | Color (linear, normalized) of a black body at `kelvin` K (1000–40000); Tanner Helland's analytic approximation over sRGB. |
| **Blend Add**<br>`color::blend_add` | `base: vec3<f32>`, `blend: vec3<f32>` | `out: vec3<f32>` | any |  |
| **Blend Darken**<br>`color::blend_darken` | `base: vec3<f32>`, `blend: vec3<f32>` | `out: vec3<f32>` | any |  |
| **Blend Difference**<br>`color::blend_difference` | `base: vec3<f32>`, `blend: vec3<f32>` | `out: vec3<f32>` | any |  |
| **Blend Lighten**<br>`color::blend_lighten` | `base: vec3<f32>`, `blend: vec3<f32>` | `out: vec3<f32>` | any |  |
| **Blend Multiply**<br>`color::blend_multiply` | `base: vec3<f32>`, `blend: vec3<f32>` | `out: vec3<f32>` | any |  |
| **Blend Overlay**<br>`color::blend_overlay` | `base: vec3<f32>`, `blend: vec3<f32>` | `out: vec3<f32>` | any | Multiply where the base is dark, screen where it is light. |
| **Blend Screen**<br>`color::blend_screen` | `base: vec3<f32>`, `blend: vec3<f32>` | `out: vec3<f32>` | any |  |
| **Blend Soft Light**<br>`color::blend_soft_light` | `base: vec3<f32>`, `blend: vec3<f32>` | `out: vec3<f32>` | any | W3C compositing spec soft light. |
| **Blend Subtract**<br>`color::blend_subtract` | `base: vec3<f32>`, `blend: vec3<f32>` | `out: vec3<f32>` | any |  |
| **HSV To RGB**<br>`color::hsv_to_rgb` | `hsv: vec3<f32>` | `out: vec3<f32>` | any |  |
| **Linear To Oklab**<br>`color::linear_to_oklab` | `c: vec3<f32>` | `out: vec3<f32>` | any |  |
| **Linear To sRGB**<br>`color::linear_to_srgb` | `c: vec3<f32>` | `out: vec3<f32>` | any |  |
| **Luminance**<br>`color::luminance` | `c: vec3<f32>` | `out: f32` | any | Relative luminance (Rec. |
| **Oklab Mix**<br>`color::oklab_mix` | `a: vec3<f32>`, `b: vec3<f32>`, `t: f32 = 0.5` | `out: vec3<f32>` | any | Perceptual blend: `a` to `b` by `t` in Oklab (no hue shift through gray, unlike a linear mix). |
| **Oklab To Linear**<br>`color::oklab_to_linear` | `lab: vec3<f32>` | `out: vec3<f32>` | any |  |
| **Oklab To Oklch**<br>`color::oklab_to_oklch` | `lab: vec3<f32>` | `out: vec3<f32>` | any | Oklab (L, a, b) → Oklch (L, C, h), h in radians (-π, π]. |
| **Oklch To Oklab**<br>`color::oklch_to_oklab` | `lch: vec3<f32>` | `out: vec3<f32>` | any |  |
| **RGB To HSV**<br>`color::rgb_to_hsv` | `c: vec3<f32>` | `out: vec3<f32>` | any | HSV with h, s, v in [0, 1]. |
| **sRGB To Linear**<br>`color::srgb_to_linear` | `c: vec3<f32>` | `out: vec3<f32>` | any |  |

## Constants

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `E` |  | `out` | any | e. |
| `Golden` |  | `out` | any | The golden ratio. |
| `Pi` |  | `out` | any | π. |
| `Tau` |  | `out` | any | τ, 2π. |

## Derivatives

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `Ddx` | `x` | `out` | fragment | The change of a value to the next pixel in x (fragment only). |
| `Ddy` | `x` | `out` | fragment | The change of a value to the next pixel in y (fragment only). |
| `Fwidth` | `x` | `out` | fragment | `abs(ddx) + abs(ddy)` (fragment only). |

## Interpolation

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Inverse Lerp**<br>`math::inverse_lerp` | `a: f32 = 0.0`, `b: f32 = 1.0`, `x: f32` | `out: f32` | any | t such that mix(a, b, t) = x. |
| `Mix` | `a`, `b`, `t` | `out` | any | `a` to `b` by `t`. |
| **Remap**<br>`math::remap` | `x: f32`, `a0: f32 = 0.0`, `a1: f32 = 1.0`, `b0: f32 = 0.0`, `b1: f32 = 1.0` | `out: f32` | any | Maps x from [a0, a1] to [b0, b1] (no clamp). |
| **Remap 0-1**<br>`math::remap01` | `x: f32`, `a0: f32 = 0.0`, `a1: f32 = 1.0` | `out: f32` | any | Maps x from [a0, a1] to [0, 1], with clamp. |
| **Saturate Vec3**<br>`math::saturate3` | `v: vec3<f32>` | `out: vec3<f32>` | any |  |
| **Smootherstep**<br>`math::smootherstep` | `e0: f32 = 0.0`, `e1: f32 = 1.0`, `x: f32` | `out: f32` | any | 5th-order smoothstep (Perlin): zero 1st and 2nd derivatives at the ends. |
| `Smoothstep` | `e0`, `e1`, `x` | `out` | any | A smooth 0 to 1 between two edges. |

## Lighting

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `AmbientInput` |  | `out` | ambient | A field of the indirect light being shaded (`N`, `V`, `world_position`, `diffuse_occlusion`, `specular_occlusion`, `screen_uv`). |
| **Charlie Distribution**<br>`shading::brdf::d_charlie` | `sheen_roughness: f32`, `NdotH: f32` | `out: f32` | light | Charlie distribution (Estevez & Kulla 2017), α = sheen_roughness². |
| **Cloth Ambient**<br>`shading::cloth::ambient` |  | `out: vec3<f32>` | ambient | StandardMaterial's indirect light + an approximate sheen: the diffuse irradiance (ambient of a white material) × sheen color × 0.15 × (1 − roughness/2) (the Charlie integral with Neubelt lies between ~0.08 and ~0.2; Filament, "Cloth model"). |
| **Cloth Light**<br>`shading::cloth::light` |  | `out: vec3<f32>` | light |  |
| **Cloth Parameters**<br>`shading::brdf::cloth_params` | `sheen: vec3<f32> = (0.5, 0.5, 0.5)`, `roughness: f32 = 0.5` | `out: vec4<f32>` | any | Packs the parameters of the `Cloth` model into `Surface.custom` (connect it to `SurfaceOutput.custom`): the color of the sheen and its roughness. |
| **Custom Parameter**<br>`shading::brdf::param` | `v: f32`, `fallback: f32` | `out: f32` | light | `Surface.custom[i]`, or `fallback` when the component is 0 (not written). |
| **Diffuse Color**<br>`shading::brdf::diffuse_color` |  | `out: vec3<f32>` | light | Diffuse color (dielectric): base × (1 − metallic). |
| **F0**<br>`shading::brdf::f0` |  | `out: vec3<f32>` | light | StandardMaterial's F0: 0.16 × reflectance² for dielectrics, the base color for metals. |
| **Foliage Ambient**<br>`shading::foliage::ambient` |  | `out: vec3<f32>` | ambient |  |
| **Foliage Light**<br>`shading::foliage::light` |  | `out: vec3<f32>` | light | Wrap lighting + back translucency (with the shadow) + attenuated GGX. |
| **Foliage Parameters**<br>`shading::brdf::foliage_params` | `wrap: f32 = 0.5`, `translucency: f32 = 0.6`, `specular: f32 = 0.3` | `out: vec4<f32>` | any | Packs the parameters of the `Foliage` model into `Surface.custom` (connect it to `SurfaceOutput.custom`): the wrap of the diffuse light, the translucency (the light through the leaf, divided by `Surface.thickness`) and the strength of the specular. |
| **Fresnel Schlick**<br>`light_std::fresnel_schlick` | `f0: vec3<f32>`, `VdotH: f32` | `out: vec3<f32>` | light | Schlick Fresnel with f90 = 1. |
| **GGX Distribution**<br>`shading::brdf::d_ggx` | `roughness: f32`, `NdotH: f32` | `out: f32` | light | GGX (Trowbridge-Reitz), α = roughness². |
| **GGX Specular**<br>`light_std::specular_ggx` |  | `out: vec3<f32>` | light | Only the specular lobe of `standard` (GGX + height-correlated Smith + Fresnel with multiscatter), with the LightInput radiance: spec × radiance × N·L × shadow. |
| **Half Lambert**<br>`light_std::half_lambert` |  | `out: vec3<f32>` | light | Half-Lambert (Valve): (N·L × 0.5 + 0.5)² instead of N·L; lights the back side. |
| **Lambert Diffuse**<br>`light_std::lambert` |  | `out: vec3<f32>` | light | Lambert diffuse with the LightInput radiance: diffuse_color / π × radiance × N·L × shadow. |
| `LightInput` |  | `out` | light | A field of the light being shaded (`L`, `radiance`, `shadow`, `N`, `V`, `world_position`, `kind`). |
| **Neubelt Visibility**<br>`shading::brdf::v_neubelt` | `NdotV: f32`, `NdotL: f32` | `out: f32` | light | Neubelt & Pettineo (2013) visibility for the sheen. |
| **Schlick Fresnel**<br>`shading::brdf::f_schlick` | `f0: vec3<f32>`, `VdotH: f32` | `out: vec3<f32>` | light |  |
| **Sheen Color**<br>`shading::cloth::sheen_color` |  | `out: vec3<f32>` | light |  |
| **Sheen Roughness**<br>`shading::cloth::sheen_roughness` |  | `out: f32` | light |  |
| **Smith GGX Visibility**<br>`shading::brdf::v_smith_ggx_correlated` | `roughness: f32`, `NdotV: f32`, `NdotL: f32` | `out: f32` | light | Height-correlated Smith GGX (Heitz 2014). |
| **Standard Ambient**<br>`light_std::standard_ambient` |  | `out: vec3<f32>` | ambient | The indirect part of apply_pbr_lighting (pbr_functions.wesl:683-760, no lightmap): irradiance volume > env map (specular is left to SSR when it applies to the roughness) and ambient. |
| **Standard Diffuse**<br>`light_std::standard_diffuse` |  | `out: vec3<f32>` | light | Only the diffuse part of `standard` (Burley; rect: LTC-integrated Lambert, like Bevy), with l.shadow. |
| **Standard Light**<br>`light_std::standard` |  | `out: vec3<f32>` | light | StandardMaterial BRDF for one light (with l.shadow). |
| `SurfaceValue` |  | `out` | light, ambient | A field of the `Surface` that `surface()` returned. |
| **Toon Ambient**<br>`shading::toon::ambient` |  | `out: vec3<f32>` | ambient | StandardMaterial's indirect light in 2 levels: the ambient color seen from above, in full where the fragment's ambient exceeds half of it, and at half elsewhere. |
| **Toon Light**<br>`shading::toon::light` |  | `out: vec3<f32>` | light | Stepped diffuse, binarized shadow, hard highlight and rim (directional light only). |
| **Toon Parameters**<br>`shading::brdf::toon_params` | `bands: f32 = 3.0`, `size: f32 = 0.04`, `rim: f32 = 0.5`, `soft: f32 = 0.08` | `out: vec4<f32>` | any | Packs the parameters of the `Toon` model into `Surface.custom` (connect it to `SurfaceOutput.custom`): `bands` steps of N·L, the size of the hard highlight (in 1 − N·H), the strength of the rim on the directional light, and the softness of the band edges (a fraction of a step). |
| **Toon Steps**<br>`shading::brdf::toon_steps` | `x01: f32`, `bands: f32 = 3.0`, `soft: f32 = 0.05` | `out: f32` | light | Steps of N·L ∈ [0, 1] in `bands` levels, with the transition smoothed over `soft` (fraction of a step) at the top of each interval: continuous and equal to 1 at N·L = 1. |

## Logic

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `All` | `v` | `out` | any | True if every component is true. |
| `And` | `a`, `b` | `out` | any | `a && b` (per component for bool vectors). |
| `Any` | `v` | `out` | any | True if any component is true. |
| `Compare` | `a`, `b` | `out` | any | Compares two values. |
| `Not` | `x` | `out` | any | `!x`. |
| `Or` | `a`, `b` | `out` | any | `a \|\| b` (per component for bool vectors). |
| `Select` | `f`, `t`, `cond` | `out` | any | `t` where `cond` holds, `f` elsewhere (per component for vectors). |

## Matrix

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `Determinant` | `m` | `out` | any | The determinant of a matrix. |
| **Inverse 3x3**<br>`math::inverse3` | `m: mat3x3<f32>` | `out: mat3x3<f32>` | any | Inverse of a 3x3 matrix by cofactors; the zero matrix when it is singular. |
| **Look At**<br>`math::look_at` | `dir: vec3<f32>`, `up: vec3<f32> = (0.0, 1.0, 0.0)` | `out: mat3x3<f32>` | any | Orthonormal basis (columns: right, up, forward) that maps local +Z to `dir`. |
| `MakeMatrix` | `c0`, `c1`, `c2`, `c3` | `out` | any | A matrix from its columns. |
| **Rotation Matrix Y**<br>`math::rotation_y` | `a: f32` | `out: mat3x3<f32>` | any | Matrix of rotate_y (columns). |
| `SplitMatrix` | `m` | `c0`, `c1`, .. | any | The columns of a matrix. |
| `Transpose` | `m` | `out` | any | The transpose of a matrix. |

## Noise

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Curl Noise 2D**<br>`noise::curl2` | `p: vec2<f32>` | `out: vec2<f32>` | any | Curl of a scalar potential (perlin2): divergence-free 2D field. |
| **Curl Noise 3D**<br>`noise::curl3` | `p: vec3<f32>` | `out: vec3<f32>` | any | Curl of a vector potential: a divergence-free 3D field. |
| **Domain Warp 2D**<br>`noise::domain_warp2` | `p: vec2<f32>`, `amount: f32 = 0.1` | `out: vec2<f32>` | any | Warps the domain with two offset perlin2. |
| **FBM 2D**<br>`noise::fbm2` | `p: vec2<f32>`, `octaves: i32 = 4`, `lacunarity: f32 = 2.0`, `gain: f32 = 0.5` | `out: f32` | any | Fractal Brownian motion: layered perlin noise, `octaves` layers of `lacunarity` and `gain`, in about [-1, 1]. |
| **FBM 3D**<br>`noise::fbm3` | `p: vec3<f32>`, `octaves: i32 = 4`, `lacunarity: f32 = 2.0`, `gain: f32 = 0.5` | `out: f32` | any | Fractal Brownian motion: layered perlin noise, `octaves` layers of `lacunarity` and `gain`, in about [-1, 1]. |
| **Perlin Noise 2D**<br>`noise::perlin2` | `p: vec2<f32>` | `out: f32` | any | Gradient noise in about [-1, 1]. |
| **Perlin Noise 3D**<br>`noise::perlin3` | `p: vec3<f32>` | `out: f32` | any | Gradient noise in about [-1, 1]. |
| **Perlin Noise 4D**<br>`noise::perlin4` | `p: vec4<f32>` | `out: f32` | any | 4D perlin: 16 corners, quintic interpolation. |
| **Ridged Noise 2D**<br>`noise::ridged2` | `p: vec2<f32>`, `octaves: i32 = 4`, `lacunarity: f32 = 2.0`, `gain: f32 = 0.5` | `out: f32` | any | Simple ridged multifractal: sum of (1 - \|perlin\|)^2, in [0, 1]. |
| **Ridged Noise 3D**<br>`noise::ridged3` | `p: vec3<f32>`, `octaves: i32 = 4`, `lacunarity: f32 = 2.0`, `gain: f32 = 0.5` | `out: f32` | any | Ridged multifractal: sum of (1 - \|perlin\|)^2, in [0, 1]. |
| **Simplex Noise 2D**<br>`noise::simplex2` | `p: vec2<f32>` | `out: f32` | any | Simplex noise in about [-1, 1]. |
| **Simplex Noise 3D**<br>`noise::simplex3` | `p: vec3<f32>` | `out: f32` | any | Simplex noise in about [-1, 1]. |
| **Simplex Noise 4D**<br>`noise::simplex4` | `p: vec4<f32>` | `out: f32` | any | 4D simplex (Gustavson 2005): the simplex is picked by ranking the four offsets. |
| **Value Noise 2D**<br>`noise::value2` | `p: vec2<f32>` | `out: f32` | any | Value noise in about [-1, 1]. |
| **Value Noise 3D**<br>`noise::value3` | `p: vec3<f32>` | `out: f32` | any | Value noise in about [-1, 1]. |
| **Worley Noise 2D**<br>`noise::worley2` | `p: vec2<f32>` | `f1: f32`, `f2: f32` | any | Distance to the nearest (f1) and the second nearest (f2) seed, in unit cells. |
| **Worley Noise 3D**<br>`noise::worley3` | `p: vec3<f32>` | `f1: f32`, `f2: f32` | any | Distance to the nearest (f1) and the second nearest (f2) seed, in unit cells. |

## Normal

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Normal Blend RNM**<br>`uv::normal_blend_rnm` | `base: vec3<f32>`, `detail: vec3<f32>` | `out: vec3<f32>` | any | Reoriented normal mapping (Barre-Brisebois and Hill, 2012): `detail` laid over `base`. |
| **Normal Blend Whiteout**<br>`uv::normal_blend_whiteout` | `base: vec3<f32>`, `detail: vec3<f32>` | `out: vec3<f32>` | any | Whiteout blend (Golus 2017): the slopes add, the z components multiply. |
| **Normal From Gradient**<br>`uv::normal_from_gradient` | `dpdx: vec3<f32>`, `dpdy: vec3<f32>`, `dhdx: f32`, `dhdy: f32`, `n: vec3<f32>`, `strength: f32 = 1.0` | `out: vec3<f32>` | any | Bump mapping of an unparametrized surface (Mikkelsen 2010) from the derivatives of the position (`dpdx`, `dpdy`) and of the height (`dhdx`, `dhdy`) over the screen: the normal in the space of `n` and the derivatives (world, when they are), `strength` scales the slope. |
| **Normal From Height**<br>`uv::normal_from_height` | `h: f32`, `p: vec3<f32>`, `n: vec3<f32>`, `strength: f32 = 1.0` | `out: vec3<f32>` | fragment | The normal of a height field computed in the fragment: `h` is a value that changes over the surface (a noise, a texture sample), `p` the world position and `n` the world normal. |
| **Normal Strength**<br>`uv::normal_strength` | `n: vec3<f32>`, `strength: f32 = 1.0` | `out: vec3<f32>` | any | Scales the slope of a tangent-space normal: 0 is flat (0, 0, 1), 1 is `n`. |
| **Triplanar Normal**<br>`uv::triplanar_normal` | `t: Texture2d`, `p: vec3<f32>`, `n: vec3<f32>`, `sharpness: f32 = 4.0` | `out: vec3<f32>` | fragment |  |
| **Triplanar Normal Level**<br>`uv::triplanar_normal_level` | `t: Texture2d`, `p: vec3<f32>`, `n: vec3<f32>`, `sharpness: f32 = 4.0`, `level: f32 = 0.0` | `out: vec3<f32>` | any |  |
| **Triplanar Whiteout Blend**<br>`uv::triplanar_whiteout` | `tx: vec3<f32>`, `ty: vec3<f32>`, `tz: vec3<f32>`, `n: vec3<f32>`, `w: vec3<f32>` | `out: vec3<f32>` | any | Triplanar normal map with "whiteout blend" (Golus 2017). |
| **Unpack Normal**<br>`uv::unpack_normal` | `c: vec3<f32>` | `out: vec3<f32>` | any | A normal map texel (0..1 per channel) to a unit normal: normalize(c * 2 - 1). |

## Particle

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `Attribute` |  | `out` | spawn, update | An attribute of the particle being spawned (`in.particle`) or updated (`p`), as the hook found it. |
| `Curve` | `t` | `out` | spawn, update | Samples a `#[curve]` of the particle module at `t` (0 to 1). |
| `Gradient` | `t` | `out` | spawn, update | Samples a `#[gradient]` of the particle module at `t` (0 to 1). |
| `PlayerParam` |  | `out` | spawn, update | A `#[param]` of the particle module as a `Vfx` binds it per instance (`<field>_for(in.instance)`). |

## Particle Forces

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Attractor**<br>`particles::forces::attractor` | `pos: vec3<f32>`, `center: vec3<f32>`, `strength: f32 = 1.0`, `softening: f32 = 0.1` | `out: vec3<f32>` | compute | Acceleration toward `center` with Plummer softening: strength · d / (\|d\|² + s²)^1.5, where `softening` keeps it finite at the center. |
| **Curl Noise Force**<br>`particles::forces::curl_noise` | `pos: vec3<f32>`, `time: f32` | `out: vec3<f32>` | compute | Divergence-free noise velocity field (the curl of a 4D-noise vector potential; the 4th axis is `time`): particles swirl and never bunch up or spread out, which is what smoke and embers want. |
| **Drag**<br>`particles::forces::drag` | `vel: vec3<f32>`, `k: f32 = 1.0`, `dt: f32` | `out: vec3<f32>` | compute | Exponential drag: the speed shrinks by e^-k per second, the same for any step size. |
| **Gravity**<br>`particles::forces::gravity` | `vel: vec3<f32>`, `g: vec3<f32> = (0.0, -9.81, 0.0)`, `dt: f32` | `out: vec3<f32>` | compute | `vel` after `dt` seconds of the constant acceleration `g`. |
| **Linear Drag**<br>`particles::forces::linear_drag` | `vel: vec3<f32>`, `k: f32 = 1.0`, `dt: f32` | `out: vec3<f32>` | compute | Drag proportional to the step: `vel * (1 - k * dt)`, clamped at zero. |
| **Turbulence**<br>`particles::forces::turbulence` | `pos: vec3<f32>`, `time: f32`, `frequency: f32 = 1.0`, `strength: f32 = 1.0` | `out: vec3<f32>` | compute | Smooth random acceleration of size ~`strength`: three offset samples of 4D noise (position at `frequency`, and time as the 4th axis). |
| **Vortex**<br>`particles::forces::vortex` | `pos: vec3<f32>`, `center: vec3<f32>`, `axis: vec3<f32> = (0.0, 1.0, 0.0)`, `strength: f32 = 1.0`, `radius: f32 = 1.0` | `out: vec3<f32>` | compute | Acceleration that swirls particles around the line through `center` along `axis`: tangential, of size `strength` at distance `radius` from the axis, fading as the particle moves away (1 / (1 + (d / radius)²)) and zero on the axis. |

## Particle Math

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **HSV To RGB**<br>`particles::math::hsv_to_rgb` | `hsv: vec3<f32>` | `out: vec3<f32>` | any | Hue, saturation, value in [0, 1] → linear-ish RGB (the same as `bevy_prism::color`). |
| **Remap**<br>`particles::math::remap` | `x: f32`, `a0: f32 = 0.0`, `a1: f32 = 1.0`, `b0: f32 = 0.0`, `b1: f32 = 1.0` | `out: f32` | any | Maps `x` from [a0, a1] to [b0, b1] (not clamped). |
| **Remap Clamped**<br>`particles::math::remap_clamped` | `x: f32`, `a0: f32 = 0.0`, `a1: f32 = 1.0`, `b0: f32 = 0.0`, `b1: f32 = 1.0` | `out: f32` | any | Maps `x` from [a0, a1] to [b0, b1], clamped to the output range. |
| **Rotate Around Axis**<br>`particles::math::rotate_around_axis` | `v: vec3<f32>`, `axis: vec3<f32> = (0.0, 1.0, 0.0)`, `angle: f32` | `out: vec3<f32>` | any | Rotates `v` around the unit vector `axis` by `angle` radians (Rodrigues). |
| **Saturate**<br>`particles::math::saturate` | `x: f32` | `out: f32` | any |  |
| **Smooth Damp**<br>`particles::math::smooth_damp` | `current: f32`, `goal: f32`, `rate: f32 = 5.0`, `dt: f32` | `out: f32` | any | Moves `current` toward `target` with exponential smoothing: frame-rate independent (the same result for one step of 2*dt and two of dt). |
| **Smooth Damp 3D**<br>`particles::math::smooth_damp3` | `current: vec3<f32>`, `goal: vec3<f32>`, `rate: f32 = 5.0`, `dt: f32` | `out: vec3<f32>` | any |  |

## Particle Orient

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Align To Axis**<br>`particles::orient::align_to_axis` | `axis: vec3<f32> = (0.0, 1.0, 0.0)` | `out: vec4<f32>` | any | The shortest-arc rotation that takes +Y to `axis` (any length; a zero axis is the identity). |
| **Face Velocity Angle**<br>`particles::orient::face_velocity` | `vel: vec3<f32>`, `right: vec3<f32>`, `up: vec3<f32>` | `out: f32` | any | The billboard angle that points the quad's +Y along `vel` as seen in the view plane spanned by `right` and `up` (the camera's, or any basis for a fixed view): 0 when `vel` points along `up`, counter-clockwise positive. |
| **Face Velocity Quaternion**<br>`particles::orient::face_velocity_quat` | `vel: vec3<f32>`, `roll: f32 = 0.0` | `out: vec4<f32>` | any | `align_to_axis(vel)`, then a turn of `roll` radians around the velocity. |
| **Spin**<br>`particles::orient::spin` | `rotation: f32`, `rate: f32 = 1.0`, `dt: f32` | `out: f32` | compute | `rotation` advanced by `rate` rad/s. |

## Particle Over Life

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Fade In Out**<br>`particles::over_life::fade_in_out` | `t: f32`, `fade_in: f32 = 0.1`, `fade_out: f32 = 0.3` | `out: f32` | any | 0 → 1 over the first `fade_in` of the life, 1 → 0 over the last `fade_out`, linear: for alpha. |
| **Flipbook Frame Loop**<br>`particles::over_life::flipbook_frame` | `age: f32`, `fps: f32 = 12.0`, `frames: u32 = 16u` | `out: u32` | any | Flipbook frame of a looping animation: `fps` frames per second of `age`, over `frames` frames. |
| **Flipbook Frame Over Life**<br>`particles::over_life::flipbook_frame_over_life` | `t: f32`, `frames: u32 = 16u` | `out: u32` | any | Flipbook frame of an animation that plays once over the whole life. |
| **Scale In Out**<br>`particles::over_life::scale_in_out` | `t: f32`, `fade_in: f32 = 0.1`, `fade_out: f32 = 0.3` | `out: f32` | any | The same shape eased with a smoothstep at both ends: for size, so particles do not pop. |

## Particle Random

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Hash Seed**<br>`particles::random::hash_seed` | `a: u32`, `b: u32` | `out: u32` | any | Mixes two seeds. |
| **Random**<br>`particles::random::random` | `seed: u32` | `out: f32` | any | [0, 1). |
| **Random 2D**<br>`particles::random::random2` | `seed: u32` | `out: vec2<f32>` | any | Each component in [-1, 1]. |
| **Random 3D**<br>`particles::random::random3` | `seed: u32` | `out: vec3<f32>` | any | Each component in [-1, 1]. |
| **Random 4D**<br>`particles::random::random4` | `seed: u32` | `out: vec4<f32>` | any | Each component in [-1, 1]. |
| **Random Direction**<br>`particles::random::random_direction` | `seed: u32` | `out: vec3<f32>` | any | Uniform direction on the unit sphere. |
| **Random In Disc**<br>`particles::random::random_in_disc` | `seed: u32` | `out: vec3<f32>` | any | Uniform point inside the unit disc, in the XZ plane (y = 0). |
| **Random In Sphere**<br>`particles::random::random_in_sphere` | `seed: u32` | `out: vec3<f32>` | any | Uniform point inside the unit sphere. |
| **Random Range**<br>`particles::random::random_range` | `seed: u32`, `lo: f32 = 0.0`, `hi: f32 = 1.0` | `out: f32` | any | [lo, hi). |
| **Signed Unit**<br>`particles::random::signed_unit` | `v: u32` | `out: f32` | any | u32 → [-1, 1] (24 bits). |

## Particle Shape

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Box Surface Emitter**<br>`particles::shape::box_surface` | `seed: u32`, `half_extents: vec3<f32> = (0.5, 0.5, 0.5)` | `position: vec3<f32>`, `direction: vec3<f32>` | compute | The surface of a box of `half_extents` (uniform by area), emitting along the face's normal. |
| **Box Volume Emitter**<br>`particles::shape::box_volume` | `seed: u32`, `half_extents: vec3<f32> = (0.5, 0.5, 0.5)` | `position: vec3<f32>`, `direction: vec3<f32>` | compute | A box of `half_extents`, filled (uniform), emitting along +Y. |
| **Circle Emitter**<br>`particles::shape::circle` | `seed: u32`, `radius: f32 = 1.0` | `position: vec3<f32>`, `direction: vec3<f32>` | compute | The edge of a circle of `radius` in the XZ plane, emitting outward. |
| **Cone Emitter**<br>`particles::shape::cone` | `seed: u32`, `angle_deg: f32 = 25.0`, `radius: f32 = 0.5` | `position: vec3<f32>`, `direction: vec3<f32>` | compute | A cone opening along +Y from a disc of `radius` at the origin; `angle_deg` is the half-angle at which the particles spread (0 = parallel to +Y, 90 = across the disc's plane). |
| **Disc Emitter**<br>`particles::shape::disc` | `seed: u32`, `radius: f32 = 1.0` | `position: vec3<f32>`, `direction: vec3<f32>` | compute | A filled disc of `radius` in the XZ plane, emitting along +Y. |
| **Hemisphere Emitter**<br>`particles::shape::hemisphere` | `seed: u32`, `radius: f32 = 1.0`, `thickness: f32 = 1.0` | `position: vec3<f32>`, `direction: vec3<f32>` | compute | The upper (+Y) half of `sphere`. |
| **Line Emitter**<br>`particles::shape::line` | `seed: u32`, `a: vec3<f32> = (-1.0, 0.0, 0.0)`, `b: vec3<f32> = (1.0, 0.0, 0.0)` | `position: vec3<f32>`, `direction: vec3<f32>` | compute | A segment from `a` to `b`, emitting along +Y. |
| **Point Emitter**<br>`particles::shape::point` | `seed: u32` | `position: vec3<f32>`, `direction: vec3<f32>` | compute | A point at the origin, emitting in a random direction. |
| **Sphere Emitter**<br>`particles::shape::sphere` | `seed: u32`, `radius: f32 = 1.0`, `thickness: f32 = 1.0` | `position: vec3<f32>`, `direction: vec3<f32>` | compute | A sphere of `radius`, emitting outward. |
| **Torus Emitter**<br>`particles::shape::torus` | `seed: u32`, `major: f32 = 1.0`, `minor: f32 = 0.25` | `position: vec3<f32>`, `direction: vec3<f32>` | compute | The surface of a torus in the XZ plane (ring radius `major`, tube radius `minor`), emitting along the surface normal. |
| **Triangle Normal**<br>`particles::shape::triangle_normal` | `a: vec3<f32>`, `b: vec3<f32>`, `c: vec3<f32>` | `out: vec3<f32>` | any | The unit normal of the triangle `abc` (counter-clockwise: toward the viewer); a degenerate triangle gives +Y. |
| **Triangle Point**<br>`particles::shape::triangle_point` | `a: vec3<f32>`, `b: vec3<f32>`, `c: vec3<f32>`, `r1: f32`, `r2: f32` | `out: vec3<f32>` | any | A uniform point of the triangle `abc` from two random numbers in [0, 1) (the square-root parameterisation: every point is equally likely). |

## Post

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Load Source**<br>`post::load_source` | `p: vec2<i32>` | `out: vec4<f32>` | fragment | The source image at pixel `p`: unfiltered, and the edge outside the image. |
| **Sample Source**<br>`post::sample_source` | `uv: vec2<f32>` | `out: vec4<f32>` | fragment | The source image (the camera image before this effect) at `uv`: linear filter, mip 0. |

## Powers

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `Exp` | `x` | `out` | any | e to the power `x`. |
| `Exp2` | `x` | `out` | any | 2 to the power `x`. |
| `InverseSqrt` | `x` | `out` | any | `1 / sqrt(x)`. |
| `Log` | `x` | `out` | any | The natural logarithm. |
| `Log2` | `x` | `out` | any | The base 2 logarithm. |
| `Pow` | `a`, `b` | `out` | any | `a` to the power `b`. |
| `Sqrt` | `x` | `out` | any | The square root. |

## Quaternion

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Quaternion From Axis Angle**<br>`math::quat_from_axis_angle` | `axis: vec3<f32>`, `angle: f32` | `out: vec4<f32>` | any | The unit quaternion of a rotation of `angle` radians about `axis`. |
| **Quaternion Multiply**<br>`math::quat_mul` | `a: vec4<f32>`, `b: vec4<f32>` | `out: vec4<f32>` | any | Quaternions as vec4 (xyz = vector, w = scalar), same convention as glam. |
| **Quaternion Rotate**<br>`math::quat_rotate` | `q: vec4<f32>`, `v: vec3<f32>` | `out: vec3<f32>` | any | Rotates a vector by a unit quaternion. |

## Random

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Hash 2D To 1D**<br>`random::hash21` | `p: vec2<f32>` | `out: f32` | any | Hashes of f32 coordinates (by their bits): [0, 1). |
| **Hash 2D To 2D**<br>`random::hash22` | `p: vec2<f32>` | `out: vec2<f32>` | any | Hash of f32 coordinates (by their bits) to two numbers in [0, 1). |
| **Hash 3D To 3D**<br>`random::hash33` | `p: vec3<f32>` | `out: vec3<f32>` | any | Hash of f32 coordinates (by their bits) to three numbers in [0, 1). |
| **Hash Integer**<br>`random::hash_f32` | `v: u32` | `out: f32` | any | Hash of an integer in [0, 1). |
| **Integer To Unit**<br>`random::u32_to_unit` | `v: u32` | `out: f32` | any | u32 → [0, 1) with 24 bits. |
| **PCG Hash**<br>`random::pcg` | `v: u32` | `out: u32` | any | PCG (RXS-M-XS 32) of a state. |
| **PCG Hash 2D**<br>`random::pcg2d` | `p: vec2<u32>` | `out: vec2<u32>` | any | PCG hash of two integers (Jarzynski and Olano 2020). |
| **PCG Hash 3D**<br>`random::pcg3d` | `p: vec3<u32>` | `out: vec3<u32>` | any | PCG hash of three integers (Jarzynski and Olano 2020). |
| **PCG Hash 4D**<br>`random::pcg4d` | `p: vec4<u32>` | `out: vec4<u32>` | any | PCG hash of four integers (Jarzynski and Olano 2020). |
| **xxHash32**<br>`random::xxhash32` | `p: u32` | `out: u32` | any | xxHash32 of one integer. |
| **xxHash32 2D**<br>`random::xxhash32_2` | `p: vec2<u32>` | `out: u32` | any | xxHash32 of two integers. |

## Rotation

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Rotate 2D**<br>`math::rotate2` | `p: vec2<f32>`, `a: f32` | `out: vec2<f32>` | any | Counterclockwise 2D rotation by `a`. |
| **Rotate Axis**<br>`math::rotate_axis` | `p: vec3<f32>`, `axis: vec3<f32> = (0.0, 1.0, 0.0)`, `a: f32` | `out: vec3<f32>` | any | Rotation of `p` about `axis` (any length, normalized here) by `a` radians (Rodrigues; right-handed, like glam::Quat::from_axis_angle). |
| **Rotate X**<br>`math::rotate_x` | `p: vec3<f32>`, `a: f32` | `out: vec3<f32>` | any | Rotations about the axes (right-handed, like glam::Quat::from_rotation_*). |
| **Rotate Y**<br>`math::rotate_y` | `p: vec3<f32>`, `a: f32` | `out: vec3<f32>` | any |  |
| **Rotate Z**<br>`math::rotate_z` | `p: vec3<f32>`, `a: f32` | `out: vec3<f32>` | any |  |

## Rounding

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `Ceil` | `x` | `out` | any | The smallest integer not below `x`. |
| `Floor` | `x` | `out` | any | The largest integer not above `x`. |
| `Fract` | `x` | `out` | any | `x - floor(x)`. |
| **Posterize**<br>`math::posterize` | `x: f32`, `steps: f32 = 4.0` | `out: f32` | any | Quantizes x to `steps` levels: floor(x * steps) / steps. |
| `Round` | `x` | `out` | any | The nearest integer. |
| `Step` | `edge`, `x` | `out` | any | 0 below `edge`, 1 from it. |
| `Trunc` | `x` | `out` | any | The integer part. |

## SDF

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Box SDF 2D**<br>`sdf::sd_box2` | `p: vec2<f32>`, `b: vec2<f32> = (0.5, 0.5)` | `out: f32` | any | Rectangle with half-extent `b`. |
| **Box SDF 3D**<br>`sdf::sd_box` | `p: vec3<f32>`, `b: vec3<f32> = (0.5, 0.5, 0.5)` | `out: f32` | any | Box with half-extent `b`. |
| **Capsule SDF**<br>`sdf::sd_capsule` | `p: vec3<f32>`, `a: vec3<f32>`, `b: vec3<f32>`, `r: f32 = 0.25` | `out: f32` | any | Capsule around segment a–b with radius r. |
| **Circle SDF**<br>`sdf::sd_circle` | `p: vec2<f32>`, `r: f32 = 0.5` | `out: f32` | any | Signed distance to a circle of radius `r` at the origin. |
| **Cylinder SDF**<br>`sdf::sd_cylinder` | `p: vec3<f32>`, `h: f32 = 0.5`, `r: f32 = 0.25` | `out: f32` | any | Capped cylinder, Y axis: half-height h, radius r. |
| **Intersect**<br>`sdf::op_intersect` | `a: f32`, `b: f32` | `out: f32` | any |  |
| **Onion**<br>`sdf::op_onion` | `d: f32`, `t: f32 = 0.05` | `out: f32` | any | Shell of thickness t. |
| **Plane SDF**<br>`sdf::sd_plane` | `p: vec3<f32>`, `n: vec3<f32> = (0.0, 1.0, 0.0)`, `h: f32 = 0.0` | `out: f32` | any | Plane with normal `n` (normalized) at distance `h` from the origin. |
| **Round**<br>`sdf::op_round` | `d: f32`, `r: f32 = 0.1` | `out: f32` | any | Rounds (inflates) a distance. |
| **Round Box SDF 2D**<br>`sdf::sd_round_box2` | `p: vec2<f32>`, `b: vec2<f32> = (0.5, 0.5)`, `r: f32 = 0.1` | `out: f32` | any | Rectangle with half-extent `b` and rounded corners of radius `r`. |
| **Round Box SDF 3D**<br>`sdf::sd_round_box` | `p: vec3<f32>`, `b: vec3<f32> = (0.5, 0.5, 0.5)`, `r: f32 = 0.1` | `out: f32` | any | Box with half-extent `b` and rounded edges of radius `r`. |
| **SDF Normal**<br>`sdf::sdf_normal_from_samples` | `d_px: f32`, `d_nx: f32`, `d_py: f32`, `d_ny: f32`, `d_pz: f32`, `d_nz: f32`, `eps: f32 = 0.001` | `out: vec3<f32>` | any | Normal from the 6 central-difference samples (see the top of the module). |
| **Segment SDF**<br>`sdf::sd_segment` | `p: vec2<f32>`, `a: vec2<f32>`, `b: vec2<f32>` | `out: f32` | any | Segment a–b (unsigned distance; add `- r` for a 2D capsule). |
| **Smooth Intersect**<br>`sdf::op_smooth_intersect` | `a: f32`, `b: f32`, `k: f32 = 0.1` | `out: f32` | any |  |
| **Smooth Subtract**<br>`sdf::op_smooth_subtract` | `a: f32`, `b: f32`, `k: f32 = 0.1` | `out: f32` | any |  |
| **Smooth Union**<br>`sdf::op_smooth_union` | `a: f32`, `b: f32`, `k: f32 = 0.1` | `out: f32` | any | Smooth versions (polynomial, blend radius k > 0). |
| **Sphere SDF**<br>`sdf::sd_sphere` | `p: vec3<f32>`, `r: f32 = 0.5` | `out: f32` | any | Signed distance to a sphere of radius `r` at the origin. |
| **Subtract**<br>`sdf::op_subtract` | `a: f32`, `b: f32` | `out: f32` | any | `a` minus `b`. |
| **Torus SDF**<br>`sdf::sd_torus` | `p: vec3<f32>`, `t: vec2<f32> = (0.5, 0.15)` | `out: f32` | any | Torus in the XZ plane: t.x = major radius, t.y = minor radius. |
| **Union**<br>`sdf::op_union` | `a: f32`, `b: f32` | `out: f32` | any | The union of two distances. |

## Scene

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Fragment Depth**<br>`scene::fragment_depth_linear` | `frag: vec4<f32>` | `out: f32` | fragment | The same distance for the fragment itself. |
| **Has Scene Color**<br>`scene::has_color` |  | `out: bool` | fragment |  |
| **Has Scene Depth**<br>`scene::has_depth` |  | `out: bool` | fragment |  |
| **Has Scene Motion**<br>`scene::has_motion` |  | `out: bool` | fragment |  |
| **Has Scene Normal**<br>`scene::has_normal` |  | `out: bool` | fragment |  |
| **Linear Depth**<br>`scene::math::linear_depth` | `ndc_z: f32`, `near: f32` | `out: f32` | any | Distance (m, along the view) from the NDC depth of an infinite reversed-Z perspective; `DEPTH_NONE` for depth ≤ 0 (sky). |
| **NDC From UV**<br>`scene::math::ndc_from_uv` | `uv: vec2<f32>` | `out: vec2<f32>` | any |  |
| **Perspective Near**<br>`scene::math::perspective_near` | `clip_from_view: mat4x4<f32>` | `out: f32` | any | Near plane of an infinite reversed-Z perspective projection (Bevy's): `clip_from_view[3][2]`. |
| **Project To Screen**<br>`scene::math::project` | `clip_from_world: mat4x4<f32>`, `p: vec3<f32>` | `out: vec3<f32>` | any | Projects `p` (world): `(uv.x, uv.y, ndc_z)`. |
| **Scene Color**<br>`scene::color` | `uv: vec2<f32>` | `out: vec3<f32>` | fragment | Scene color at `uv` (0..1 in the viewport): in a material, the opaques with exposure already applied; in post-processing, the image before this effect. |
| **Scene Depth**<br>`scene::depth_linear` | `frag: vec4<f32>` | `out: f32` | fragment | Distance (m, along the view) of the opaque surface behind the fragment. |
| **Scene Depth Raw**<br>`scene::depth_raw` | `frag: vec4<f32>` | `out: f32` | fragment | Prepass depth in NDC (reversed Z: 1 = near plane, 0 = infinity/sky); 0 without a prepass. |
| **Scene Motion**<br>`scene::motion` | `frag: vec4<f32>` | `out: vec2<f32>` | fragment | Screen-space motion of the surface behind the fragment: this frame's uv − the previous one's. |
| **Scene Normal**<br>`scene::normal` | `frag: vec4<f32>` | `out: vec3<f32>` | fragment | Normal (world space, normalized) of the opaque surface behind the fragment. |
| **Scene World Position**<br>`scene::world_position` | `frag: vec4<f32>` | `out: vec3<f32>` | fragment | World position of the opaque surface behind the fragment (without depth: the point on the pixel ray SCENE_DEPTH_NONE meters from the camera, along the view). |
| **Screen UV**<br>`scene::screen_uv` | `frag: vec4<f32>` | `out: vec2<f32>` | fragment |  |
| **UV From NDC**<br>`scene::math::uv_from_ndc` | `ndc: vec2<f32>` | `out: vec2<f32>` | any |  |
| **World Position From Depth**<br>`scene::math::world_position` | `world_from_clip: mat4x4<f32>`, `uv: vec2<f32>`, `ndc_z: f32` | `out: vec3<f32>` | any | World position of the point at `uv` with NDC depth `ndc_z`. |

## Scene Light

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Ambient Light Color**<br>`scene::ambient_light_color` |  | `out: vec3<f32>` | fragment | The scene's ambient light (`AmbientLight`: color times brightness). |
| **Directional Light Color**<br>`scene::directional_light_color` | `i: u32` | `out: vec3<f32>` | fragment | Directional light `i`'s color relative to the brightest of the view's first four: the brightest has its largest channel at 1, a light half as bright 0.5 (the tint and the proportion, without the illuminance, so a cheap term does not depend on the scene's exposure). |
| **Directional Light Count**<br>`scene::directional_light_count` |  | `out: u32` | fragment |  |
| **Directional Light Direction**<br>`scene::directional_light_direction` | `i: u32` | `out: vec3<f32>` | fragment | The unit vector from the surface toward directional light `i`. |
| **Has Main Light**<br>`scene::has_main_light` |  | `out: bool` | fragment | Is there a directional light? (Only in the main pass of a material.) |
| **Main Light Color**<br>`scene::main_light_color` |  | `out: vec3<f32>` | fragment | The first directional light's color at unit brightness (its largest channel is 1): the tint without the illuminance, for a cheap term that does not depend on the scene's exposure. |
| **Main Light Direction**<br>`scene::main_light_direction` |  | `out: vec3<f32>` | fragment | The unit vector from the surface toward the view's first directional light. |

## Shaping

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `Append` | `a`, `b` | `out` | any | A vector and one more component (`vec2` and `f32` give `vec3`). |
| `Bitcast` | `v` | `out` | any | Reinterprets the 32 bits of an `f32`, `i32` or `u32`. |
| `Cast` | `v` | `out` | any | A value as another scalar kind of the same width. |
| `Combine` | `x`, `y`, `z`, `w` | `out` | any | A `vec2` to `vec4` from components. |
| `Split` | `v` | `x`, `y`, `z`, `w` | any | The components of a vector. |
| `Swizzle` | `v` | `out` | any | Components of a vector in any order (`zyx`, `xxx`). |
| `ToInt` | `x` | `out` | any | An `f32` as an `i32`. |

## Sources

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `Const` |  | `out` | any | A constant: a number, a vector, a color, an integer or a bool. |
| `Input` |  | `out` | any | A field of `SurfaceInput` (or `VertexInput` in the vertex chain). |
| `Property` |  | `out` (a color: `rgba`, `rgb`, `a`) | any | Reads a property of the material. |

## Space

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Clip To World Position**<br>`scene::clip_to_world` | `c: vec4<f32>` | `out: vec3<f32>` | any | A clip-space position in world space (with the perspective divide). |
| **Inverse Transform Direction**<br>`math::inverse_transform_direction` | `m: mat4x4<f32>`, `d: vec3<f32>` | `out: vec3<f32>` | any | `inverse(m) * d` for a direction (no translation), with an affine `m`. |
| **Inverse Transform Point**<br>`math::inverse_transform_point` | `m: mat4x4<f32>`, `p: vec3<f32>` | `out: vec3<f32>` | any | The point of the space that `m` (an affine matrix: rotation, scale, translation) maps to `p`: `inverse(m) * p` for a position, and for a direction (no translation). |
| **Tangent Basis**<br>`math::tangent_basis` | `n: vec3<f32>`, `t: vec4<f32>` | `out: mat3x3<f32>` | any | The orthonormal tangent frame (columns: tangent, bitangent, normal) of a unit normal `n` and a tangent `t` whose `w` is the handedness (+1 or -1): the tangent is made perpendicular to `n`, so an interpolated, slightly skewed pair still gives a rotation matrix. |
| `Transform` | `v` | `out` | by space (object: vertex, tangent: fragment) | A position, a direction or a normal from one space to another. |
| **View To World Direction**<br>`scene::view_to_world_dir` | `d: vec3<f32>` | `out: vec3<f32>` | any | A view-space direction in world space. |
| **View To World Position**<br>`scene::view_to_world` | `p: vec3<f32>` | `out: vec3<f32>` | any | A view-space position in world space. |
| **World To Clip Position**<br>`scene::world_to_clip` | `p: vec3<f32>` | `out: vec4<f32>` | any | A world position in clip space (`w` is the distance along the view for a perspective camera). |
| **World To View Direction**<br>`scene::world_to_view_dir` | `d: vec3<f32>` | `out: vec3<f32>` | any | A world direction (no translation) in view space. |
| **World To View Position**<br>`scene::world_to_view` | `p: vec3<f32>` | `out: vec3<f32>` | any | A world position in the camera's view space (the camera at the origin, looking down -z). |

## Static

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `StaticSwitch` | `on`, `off` | `out` | any | Picks `on` or `off` by a condition on the material's variants, resolved when the shader is built. |
| `StaticSwitchEnum` |  | `out` | any | Picks the input named like the current value of an enum variant, resolved when the shader is built. |
| `Varying` | `v` | `out` | any | Carries a value of the vertex chain into the fragment chain. |

## Structure

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `Expression` | `a`, `b`, `c`, `d` | `out` | any | One WESL expression over the inputs `a` to `d`, pasted as written. |
| `Reroute` | `v` | `out` | any | A knot on a wire; emits no code. |

## Texture

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Flipbook Blend**<br>`uv::flipbook_blend` | `t: Texture2d`, `uv: vec2<f32>`, `frame: f32`, `cols: u32 = 4u`, `rows: u32 = 4u` | `out: vec4<f32>` | fragment | Blends frame floor(frame) with the next one by fract(frame). |
| **Flipbook Blend Level**<br>`uv::flipbook_blend_level` | `t: Texture2d`, `uv: vec2<f32>`, `frame: f32`, `cols: u32 = 4u`, `rows: u32 = 4u`, `level: f32 = 0.0` | `out: vec4<f32>` | any |  |
| `SampleTexture2d` | `tex`, `uv` | `out` | fragment | Samples a texture (fragment only). |
| `SampleTexture2dArray` | `tex`, `uv`, `layer` | `out` | fragment | Samples one layer of a 2D array texture (fragment only). |
| `SampleTexture2dArrayLevel` | `tex`, `uv`, `layer`, `level` | `out` | any | Samples one layer of a 2D array texture at a mip level (any stage). |
| `SampleTexture2dLevel` | `tex`, `uv`, `level` | `out` | any | Samples a texture at a mip level (any stage). |
| `SampleTexture3d` | `tex`, `uvw` | `out` | fragment | Samples a 3D texture (fragment only). |
| `SampleTexture3dLevel` | `tex`, `uvw`, `level` | `out` | any | Samples a 3D texture at a mip level (any stage). |
| `SampleTextureCube` | `tex`, `dir` | `out` | fragment | Samples a cube texture along a direction (fragment only). |
| `SampleTextureCubeLevel` | `tex`, `dir`, `level` | `out` | any | Samples a cube texture at a mip level (any stage). |
| **Triplanar Sample**<br>`uv::triplanar_sample` | `t: Texture2d`, `p: vec3<f32>`, `n: vec3<f32>`, `sharpness: f32 = 4.0` | `out: vec4<f32>` | fragment | Coordinates of each projection: X uses p.zy, Y uses p.xz, Z uses p.xy. |
| **Triplanar Sample Level**<br>`uv::triplanar_sample_level` | `t: Texture2d`, `p: vec3<f32>`, `n: vec3<f32>`, `sharpness: f32 = 4.0`, `level: f32 = 0.0` | `out: vec4<f32>` | any |  |
| **Triplanar Weights**<br>`uv::triplanar_weights` | `n: vec3<f32>`, `sharpness: f32 = 4.0` | `out: vec3<f32>` | any | Weights of the three projections (X, Y, Z) for the normal `n` (world or object): sum to 1. |

## Time and View

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `Fresnel` | `n`, `v`, `power` | `out` | any | `pow(1 - dot(n, v), power)`: bright where the surface turns away from the camera. |
| `ScreenPosition` |  | `out` | fragment | The fragment's position in the viewport, 0 to 1 (fragment only). |
| `SinTime` |  | `out` | any | `sin(time)`. |
| `Time` |  | `out` | any | Seconds since startup. |
| `ViewDirection` |  | `out` | fragment | The direction from the fragment to the camera (fragment only). |

## Trigonometry

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `Acos` | `x` | `out` | any | The arccosine, in radians. |
| `Asin` | `x` | `out` | any | The arcsine, in radians. |
| `Atan` | `x` | `out` | any | The arctangent, in radians. |
| `Atan2` | `y`, `x` | `out` | any | The angle of the vector `(x, y)`. |
| `Cos` | `x` | `out` | any | The cosine of an angle in radians. |
| `Cosh` | `x` | `out` | any | The hyperbolic cosine. |
| `Degrees` | `x` | `out` | any | Radians to degrees. |
| `Radians` | `x` | `out` | any | Degrees to radians. |
| `Sin` | `x` | `out` | any | The sine of an angle in radians. |
| `Sinh` | `x` | `out` | any | The hyperbolic sine. |
| `Tan` | `x` | `out` | any | The tangent of an angle in radians. |
| `Tanh` | `x` | `out` | any | The hyperbolic tangent. |

## UV

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Flipbook UV**<br>`uv::flipbook_uv` | `uv: vec2<f32>`, `frame: f32`, `cols: u32 = 4u`, `rows: u32 = 4u` | `out: vec2<f32>` | any | UV of frame `frame` (integer part, wrapping) in a cols×rows grid; frame 0 is the top-left corner and the order is row by row. |
| **Parallax Occlusion**<br>`uv::parallax_occlusion` | `t: Texture2d`, `uv: vec2<f32>`, `view_ts: vec3<f32>`, `scale: f32 = 0.05`, `steps: i32 = 16` | `out: vec2<f32>` | any | Parallax occlusion mapping: marches `steps` layers in the R channel of `t` (depth) and interpolates between the last two. |
| **Parallax Offset**<br>`uv::parallax_offset` | `uv: vec2<f32>`, `view_ts: vec3<f32>`, `depth: f32 = 0.0`, `scale: f32 = 0.05` | `out: vec2<f32>` | any | Simple offset. |
| **Polar Coordinates**<br>`uv::polar` | `uv: vec2<f32>`, `center: vec2<f32> = (0.5, 0.5)` | `out: vec2<f32>` | any | (radius, angle in [0, 1)) around `center`. |
| **Rotate UV**<br>`uv::rotate_uv` | `uv: vec2<f32>`, `center: vec2<f32> = (0.5, 0.5)`, `angle: f32` | `out: vec2<f32>` | any |  |
| **Tile UV**<br>`uv::tile_uv` | `uv: vec2<f32>`, `tiles: vec2<f32> = (2.0, 2.0)` | `out: vec2<f32>` | any |  |
| **Tiling And Offset**<br>`uv::tiling_offset` | `uv: vec2<f32>`, `tiling: vec2<f32> = (1.0, 1.0)`, `offset: vec2<f32> = (0.0, 0.0)` | `out: vec2<f32>` | any | UV scaled by `tiling` and moved by `offset` (no wrap: see `tile_uv` for fract). |

## Vector

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| `Cross` | `a`, `b` | `out` | any | The cross product of two `vec3`. |
| `Distance` | `a`, `b` | `out` | any | The distance between two points. |
| `Dot` | `a`, `b` | `out` | any | The dot product. |
| `FaceForward` | `n`, `i`, `nref` | `out` | any | `n` flipped to face against `nref`. |
| `Length` | `v` | `out` | any | The length of a vector. |
| **Length Squared**<br>`math::length_squared` | `v: vec3<f32>` | `out: f32` | any | v · v, without the square root. |
| **Length Squared 2D**<br>`math::length_squared2` | `v: vec2<f32>` | `out: f32` | any | v · v for a `vec2`: WGSL has no overloads, so each width is its own function and node. |
| **Length Squared 4D**<br>`math::length_squared4` | `v: vec4<f32>` | `out: f32` | any | v · v for a `vec4`. |
| `Normalize` | `v` | `out` | any | A vector of length 1 in the same direction. |
| **Project**<br>`math::project` | `a: vec3<f32>`, `b: vec3<f32>` | `out: vec3<f32>` | any | The component of `a` along `b` (the projection of a onto b); zero when `b` is zero. |
| **Project 2D**<br>`math::project2` | `a: vec2<f32>`, `b: vec2<f32>` | `out: vec2<f32>` | any | `project` for a `vec2`. |
| **Project 4D**<br>`math::project4` | `a: vec4<f32>`, `b: vec4<f32>` | `out: vec4<f32>` | any | `project` for a `vec4`. |
| `Reflect` | `i`, `n` | `out` | any | `i` reflected about the normal `n`. |
| `Refract` | `i`, `n`, `eta` | `out` | any | `i` refracted through the surface of normal `n`. |

## View

| Node | Inputs | Outputs | Stage | What it does |
|---|---|---|---|---|
| **Camera Forward**<br>`scene::camera_forward` |  | `out: vec3<f32>` | any | Where the camera looks (the view's −z). |
| **Camera Position**<br>`scene::camera_position` |  | `out: vec3<f32>` | any | The view's camera (both backends): world position and axes (`world_from_view`). |
| **Camera Right**<br>`scene::camera_right` |  | `out: vec3<f32>` | any |  |
| **Camera Up**<br>`scene::camera_up` |  | `out: vec3<f32>` | any |  |
| **Delta Time**<br>`scene::delta_time` |  | `out: f32` | any | Seconds the last frame took (`globals.delta_time`): in a material (main pass and prepass) and in post-processing. |
