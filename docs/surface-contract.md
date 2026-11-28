# Contrato `bevy_prism::surface@1`

> Fonte de verdade do contrato dos surface materials (bead prism-aov.3). Desenho completo: `docs/phase-3-design.md` §2.
> Módulo WESL: `crates/prism_material/src/wesl/surface.wesl`, registrado como `embedded://bevy_prism/surface.wesl` (módulo `bevy_prism::surface`) pelo `PrismMaterialPlugin`, e espelhado em `target/prism/wesl/bevy_prism/surface.wesl` para o wgsl-analyzer.
> O teste `crates/prism_material/tests/contract.rs` verifica que esta doc e o módulo declaram a mesma versão e os mesmos campos.

```wesl
const SURFACE_CONTRACT_VERSION: u32 = 1u;
```

## 1. O que o usuário escreve

Um módulo WESL (asset, por exemplo `assets/materials/rock.wesl`) que importa **só** `bevy_prism::surface` (e, opcionalmente, `prism_generated::<material>` e a biblioteca `bevy_prism::*`). Nada do `bevy_pbr`.

```wesl
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::rock;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = rock::params.tint.rgb;
    s.roughness = 0.8;
    return s;
}
```

| Assinatura | Obrigatória | Notas |
|---|---|---|
| `fn surface(in: SurfaceInput) -> Surface` | sim | Chamada no forward, no deferred, no prepass (alpha/normal) e nas sombras de materiais masked. |
| `fn vertex(in: VertexInput) -> VertexOut` | não | Uma única função para todos os passes. Sem ela, o template usa `default_vertex`. |
| `struct Varyings { … }` + `fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut` + `fn surface(in: SurfaceInput, v: Varyings) -> Surface` | não | Escalares/vetores `f32`/`i32`/`u32` (inteiros viram `@interpolate(flat)`); no máximo 6 campos (locations 10–15). Prism v0.3 (prism-aov.11). |

## 2. Tipos

### 2.1 `SurfaceInput` (entrada de `surface()`)

| Campo | Tipo | Semântica |
|---|---|---|
| `world_position` | `vec3<f32>` | posição do fragmento no mundo |
| `world_normal` | `vec3<f32>` | normal geométrica, normalizada, já corrigida para double-sided/back face |
| `world_tangent` | `vec4<f32>` | tangente no mundo; `(1,0,0,1)` sem tangentes |
| `uv` | `vec2<f32>` | `UV_0`; `(0,0)` sem UV |
| `uv_b` | `vec2<f32>` | `UV_1`; igual a `uv` sem `UV_1` |
| `color` | `vec4<f32>` | cor de vértice; `(1,1,1,1)` sem cor |
| `view_dir` | `vec3<f32>` | do fragmento para a câmera (o `V` do Bevy) |
| `screen_uv` | `vec2<f32>` | `[0,1]` no viewport |
| `frag_coord` | `vec4<f32>` | `@builtin(position)` |
| `is_front_facing` | `bool` | |
| `instance_index` | `u32` | índice da instância **do usuário**: `GpuInstances` → instância; mesh comum → 0 |
| `tag` | `u32` | `MeshTag` (ou slot do `#[instance]`) |
| `time` | `f32` | `globals.time` do Bevy |

### 2.2 `Surface` (saída de `surface()`)

Sempre criada por `default_surface()`, que tem os defaults do `StandardMaterial::default()`.

| Campo | Tipo | Default | Feature |
|---|---|---|---|
| `base_color` | `vec3<f32>` | `(1,1,1)` | |
| `alpha` | `f32` | `1` | |
| `metallic` | `f32` | `0` | |
| `roughness` | `f32` | `0.5` (perceptual) | |
| `reflectance` | `f32` | `0.5` | |
| `normal` | `vec3<f32>` | `(0,0,1)` | |
| `normal_space` | `u32` | `NORMAL_SPACE_TANGENT` (0); `NORMAL_SPACE_WORLD` = 1 | |
| `emissive` | `vec3<f32>` | `(0,0,0)` | |
| `occlusion` | `f32` | `1` | |
| `clearcoat`, `clearcoat_roughness` | `f32` | `0`, `0.5` | `clearcoat` |
| `anisotropy`, `anisotropy_dir` | `f32`, `vec2<f32>` | `0`, `(1,0)` | `anisotropy` |
| `transmission`, `thickness`, `ior` | `f32` | `0`, `0`, `1.5` | `transmission` |
| `subsurface` | `f32` | `0` (= diffuse transmission) | `subsurface` |
| `custom` | `vec4<f32>` | `(0,0,0,0)` | livre: lido pelo `light()` (Fase 5) e pelo inspetor; ignorado pelo modelo `Lit` |

Com `normal_space = NORMAL_SPACE_TANGENT`, `normal` é o valor de um normal map já em `[-1,1]` (`textura * 2 - 1`); `(0,0,1)` = sem perturbação. Sem tangentes na mesh, a normal tangente é ignorada.

### 2.3 `VertexInput` (entrada de `vertex()`)

| Campo | Tipo | Semântica |
|---|---|---|
| `local_position` | `vec3<f32>` | posição local (já com morph targets) |
| `local_normal` | `vec3<f32>` | `(0,1,0)` se a mesh não tiver normais |
| `local_tangent` | `vec4<f32>` | `(1,0,0,1)` sem tangentes |
| `uv`, `uv_b`, `color` | | como no `SurfaceInput` |
| `world_from_local` | `mat4x4<f32>` | já com skinning, se houver |
| `normal_from_local` | `mat3x3<f32>` | inversa-transposta (escala não uniforme) |
| `instance_index`, `tag` | `u32` | como no `SurfaceInput` |
| `time` | `f32` | no motion-vector prepass: tempo do frame anterior |

### 2.4 `VertexOut` (saída de `vertex()`), em espaço do **mundo**

`world_position: vec3<f32>`, `world_normal: vec3<f32>`, `world_tangent: vec4<f32>`, `uv: vec2<f32>`, `uv_b: vec2<f32>`, `color: vec4<f32>`. Sempre criado por `default_vertex(in)`.

### 2.5 Funções

| Função | O que faz |
|---|---|
| `default_surface() -> Surface` | defaults acima |
| `default_vertex(in: VertexInput) -> VertexOut` | transforma local → mundo com as matrizes do input (o que o Bevy faria sem hook) |
| `local_to_world(in, p: vec3<f32>) -> vec3<f32>` | `world_from_local * vec4(p, 1)` |
| `local_to_world_normal(in, n: vec3<f32>) -> vec3<f32>` | `normalize(normal_from_local * n)` (normal nula continua nula) |
| `local_to_world_tangent(in, t: vec4<f32>) -> vec4<f32>` | `xyz` pela parte 3×3 de `world_from_local`, `w` preservado |

## 3. Defs de shader estáveis

O módulo do usuário pode usar com `@if`:

| Def | Quando |
|---|---|
| `PRISM_FORWARD` | main pass forward (opaco, masked, transparente) |
| `PRISM_DEFERRED` | fragment do G-buffer (deferred) |
| `PRISM_PREPASS` | prepass (depth/normal/motion) **e** sombras |
| `PRISM_OIT` | fragment com OIT (`MATERIAL_OIT_ENABLED`) |
| `PRISM_GPU_INSTANCES` | caminho instanciado (`GpuInstances`, leva 3) |
| `<VARIANTE>` | `#[variant]` do material (leva 2) |
| `HAS_<CAMPO>` | `Option<Handle<Image>>` presente (leva 2) |

Distinguir **sombra** de **depth prepass** não faz parte do v1 (o Bevy não põe um def próprio para a sombra).

## 4. Mapeamento `Surface` → `PbrInput` (no `compat`, **não** no contrato)

Feito por `bevy_prism::compat::pbr_input_from_surface` (`crates/prism_bevy_compat/src/wesl/compat.wesl`). Pode mudar a cada versão do Bevy; os golden tests diferenciais contra o `StandardMaterial` são a rede de segurança.

| `Surface` | `PbrInput` (Bevy 0.20.1) | Condição |
|---|---|---|
| `base_color`, `alpha` | `material.base_color = vec4(base_color, alpha)` | sempre; `alpha_discard` aplica `Mask`/opaco |
| `metallic` | `material.metallic` | |
| `roughness` | `material.perceptual_roughness` | |
| `reflectance` | `material.reflectance = vec3(reflectance)` | o Bevy usa `vec3` (tint especular); o v1 expõe escalar |
| `normal`, `normal_space` | `N` via `compat::surface_world_normal` | com `LOAD_PREPASS_NORMALS`, `N` vem do prepass, escrito pela mesma função |
| `emissive` | `material.emissive = vec4(emissive, 0)` | `.a` = peso de exposição |
| `occlusion` | `diffuse_occlusion = vec3(occlusion)`, `min` com SSAO + `specular_occlusion` | |
| `clearcoat`, `clearcoat_roughness` | `material.clearcoat`, `material.clearcoat_perceptual_roughness`, `clearcoat_N = N` | def `STANDARD_MATERIAL_CLEARCOAT` |
| `anisotropy`, `anisotropy_dir` | `material.anisotropy_strength/rotation` | def `STANDARD_MATERIAL_ANISOTROPY` + tangentes |
| `transmission`, `thickness`, `ior` | `material.specular_transmission`, `thickness`, `ior` | defs `STANDARD_MATERIAL_SPECULAR_TRANSMISSION` (só com `VIEW_TRANSMISSION_TEXTURE`) |
| `subsurface` | `material.diffuse_transmission` | def `STANDARD_MATERIAL_DIFFUSE_TRANSMISSION`; força `Forward` |
| `custom` | não mapeado | |
| (Rust) `blend`, `double_sided`, `fog`, `Unlit` | `material.flags` + `alpha_cutoff` (campos ocultos do uniform `params`) | |

`Unlit`: o compat soma `emissive` à cor base e o forward pula o `apply_pbr_lighting` (como o `pbr.wesl`).

## 5. Estabilidade e versionamento

- **Estável dentro do `@1`:** nomes, tipos e semântica dos campos acima; as assinaturas de `surface()`/`vertex()`; `default_surface()`/`default_vertex()` e as funções da §2.5; os defs da §3; os nomes de módulo `bevy_prism::surface` e `prism_generated::<nome>`.
- **Mudança compatível (v1.x):** acrescentar campos a `Surface`/`SurfaceInput`/`VertexInput` com default, funções e defs novos. **Regra para o usuário:** criar `Surface`/`VertexOut` sempre por `default_surface()`/`default_vertex()`. Construtor literal (`Surface(...)`) não é suportado e quebra entre minors.
- **Incompatível (v2):** remover, renomear ou mudar o tipo de um campo; mudar a semântica de espaço (tangente/mundo, local/mundo); mudar assinaturas. O v2 vira um módulo novo, `bevy_prism::surface2`, e o material escolhe com `#[material(contract = 2)]` (padrão `1`). Os dois convivem por pelo menos uma versão minor do Prism.
- **Não faz parte do contrato:** o `compat`, os templates, os bindings do Bevy e a ordem dos passes. Mudam com o Bevy.

## 6. Diferenças em relação à proposta

- `VertexOut` em espaço do **mundo** (a proposta e o spike C usavam espaço local): necessário para instâncias que se posicionam sozinhas (grama) e para não esconder o skinning.
- `subsurface_color` fora do v1 (o Bevy 0.20 não tem equivalente; a transmissão difusa usa a cor base).
- `local_to_world_tangent` acrescentado às funções do contrato (usado por `default_vertex`).

## 7. Contrato de luz `bevy_prism::light@1` (Fase 5)

> Módulo WESL: `crates/prism_material/src/wesl/light.wesl`, registrado como `embedded://bevy_prism/light.wesl` (módulo `bevy_prism::light`) pelo `PrismMaterialPlugin`. Não importa nada do Bevy. Desenho: `docs/phase-5-design.md` §2. O teste `crates/prism_material/tests/contract.rs` confere a versão e os campos desta seção.

```wesl
const LIGHT_CONTRACT_VERSION: u32 = 1u;
```

Com `#[material(model = Custom)]` (ou `Toon`/`Foliage`/`Cloth`, §7.4) o fragment gerado troca o `apply_pbr_lighting` do Bevy por um loop de luz próprio (cópia do `apply_pbr_lighting` 0.20.1, no template `prism_bevy_compat/src/wesl/templates/light.wesl.in`) que chama o `light()` do módulo uma vez por luz e o `ambient()` uma vez por fragmento:

```wesl
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::light_std::{lambert, standard_ambient};

fn surface(in: SurfaceInput) -> Surface { return default_surface(); }

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    // Duas bandas de difuso, sombra binarizada.
    var l2 = l;
    l2.shadow = step(0.5, l.shadow);
    return lambert(l2, s) * step(0.3, dot(l.N, l.L)) / max(dot(l.N, l.L), 1e-4);
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return standard_ambient(a, s) * 0.5;
}
```

| Assinatura | Obrigatória | Notas |
|---|---|---|
| `fn light(l: LightInput, s: Surface) -> vec3<f32>` | sim (`Custom`) | radiância refletida por esta luz, antes da exposição. Assinatura errada ou ausente: erro `prism::light` com `arquivo:linha` quando o módulo carrega (log, `SurfaceDiagnostics`, `ShaderError`, portão do hot reload) |
| `fn ambient(a: AmbientInput, s: Surface) -> vec3<f32>` | não | o indireto (env map, irradiance volume, ambiente); sem ela, `bevy_prism::light_std::standard_ambient` |

**Cor final** (no template, como o `StandardMaterial`): `view.exposure × (Σ light + ambient) + emissive × mix(1, exposure, emissive.a)`, depois neblina, tonemapping e OIT (`main_pass_post_lighting_processing`).

### 7.1 `LightInput`

| Campo | Tipo | Semântica |
|---|---|---|
| `kind` | `u32` | `LIGHT_KIND_DIRECTIONAL` (0), `LIGHT_KIND_POINT` (1), `LIGHT_KIND_SPOT` (2), `LIGHT_KIND_RECT` (3) |
| `index` | `u32` | opaco: índice nos buffers do Bevy (só para os helpers do `light_std`) |
| `L` | `vec3<f32>` | direção normalizada do fragmento para a luz (rect: para o centro do retângulo) |
| `radiance` | `vec3<f32>` | cor × intensidade × atenuação (× cone² no spot), antes da exposição; na convenção do Bevy, `light()` multiplica pela BRDF e por `N·L` (Lambert = `cor_difusa / π × radiance × N·L`) |
| `shadow` | `f32` | visibilidade [0,1] do shadow map (× contact shadows, × `directional_shadow_factor`); **crua** (o usuário decide, ex. `step(0.5, shadow)`) |
| `N` | `vec3<f32>` | normal de shading no mundo (com o normal map) |
| `V` | `vec3<f32>` | do fragmento para a câmera |
| `world_position` | `vec3<f32>` | |

**Rect lights** (`RectLight`, só com a feature `area_lights` do `bevy_prism`, achado C12): `L` e `radiance` aproximados por uma fonte pequena no centro (`cor × largura × altura × cos θ_luz / d² × falloff`); o `light_std::standard` usa o LTC exato pelo `index`. Erro medido da aproximação (difuso, cena `SpheresRow` com a rect 1,6×0,8 a ~2,2 m): max 24/255, média 0,16/255, 1,3 % dos pixels > 2, 0,26 % > 8 (a rect sozinha muda 9,5 % dos pixels > 8) — `docs/phase-5-design.md`, "Desvios (Leva 2)".

### 7.2 `AmbientInput`

| Campo | Tipo | Semântica |
|---|---|---|
| `N`, `V`, `world_position` | `vec3<f32>` | como no `LightInput` |
| `diffuse_occlusion` | `vec3<f32>` | `Surface.occlusion` × SSAO (combinados como no Bevy) |
| `specular_occlusion` | `f32` | |
| `screen_uv` | `vec2<f32>` | `[0,1]` no viewport (o `standard_ambient` reconstrói o cluster a partir dele) |

### 7.3 Helpers `bevy_prism::light_std` (lado compat)

Importam o `bevy_pbr` (mudam com o Bevy); o usuário só os chama.

| Função | O que faz |
|---|---|
| `standard(l, s) -> vec3<f32>` | BRDF do `StandardMaterial` para a luz (× `l.shadow`); rect pelo LTC exato. `light = standard` + `ambient = standard_ambient` = `StandardMaterial` em 0/255 (`light_custom_equals_standard`) |
| `standard_diffuse(l, s)` | só o difuso do `standard` (Burley; rect: Lambert por LTC) |
| `standard_ambient(a, s)` | o indireto do `apply_pbr_lighting`: irradiance volume > env map (especular cede ao SSR) + ambiente |
| `lambert(l, s)` | `cor_difusa / π × radiance × saturate(N·L) × shadow` |
| `half_lambert(l, s)` | Lambert com `(N·L × 0,5 + 0,5)²` |
| `specular_ggx(l, s)` | só o lóbulo especular do `standard` (GGX, Smith correlacionado, Fresnel com multiscatter) com a radiância do `LightInput` |
| `fresnel_schlick(f0, VdotH) -> vec3<f32>` | Schlick com f90 = 1 |

### 7.4 Restrições e modelos prontos

- `model = Custom | Toon | Foliage | Cloth` **força `Forward`** (`render_method = Deferred` é erro do derive) e não aceita `features(clearcoat | anisotropy | transmission | subsurface)` (erro do derive). Lightmaps: o loop ignora o `enable_diffuse` por luz do Bevy (o difuso direto soma por cima do lightmap). Prepass, sombras e o caminho instanciado (`GpuInstances`) funcionam como no `Lit`.
- O `.mat.ron` dinâmico aceita `model: Custom` (e os prontos).
- Modelos prontos (`bevy_prism::shading::<modelo>`, `light()` e `ambient()` prontos, parâmetros em `Surface.custom`): ver §7.5.
- **Estabilidade:** como o `surface@1` (§5): campos novos com default num v1.x; `LightInput`/`AmbientInput` só são criados pelo template (o usuário lê, ou copia e muda um campo).

### 7.5 Modelos prontos (`bevy_prism::shading::*`)

`#[material(model = Toon | Foliage | Cloth)]`: o módulo do usuário só escreve `surface()`; `light()` e `ambient()` vêm de `bevy_prism::shading::<modelo>` (WESL em `crates/prism_material/src/wesl/shading/`, sem import do Bevy; os termos puros em `bevy_prism::shading::brdf`). Parâmetros por fragmento em `Surface.custom`; **componente 0 = padrão** (para desligar um termo, use um valor ínfimo, ex. `1e-6`).

| Modelo | `light()` | `ambient()` | `Surface.custom` (padrão) |
|---|---|---|---|
| `Toon` | difuso (Lambert) com `N·L` em `bandas` degraus (aresta suavizada por `smoothstep` em fração do degrau), sombra binarizada (`step(0,5, shadow)`), highlight duro (`N·H ≥ 1 − tamanho`, cor F0), rim na direcional (`1 − N·V ≥ 0,7`) | `standard_ambient` em 2 níveis: a cor do ambiente visto de cima, inteira ou pela metade conforme a luminância do fragmento passa da metade dela | `x` bandas (3), `y` tamanho do highlight (0,04), `z` força do rim (0,5), `w` suavidade da aresta (0,08) |
| `Foliage` | wrap `(N·L + w)/(1 + w)` + translucidez por trás (`saturate(−N·L) × base × y / thickness`) + GGX × `z`, tudo × sombra | `standard_ambient` | `x` wrap (0,5), `y` translucidez (0,6), `z` especular (0,3); `Surface.thickness` (0 → 1) |
| `Cloth` | Lambert + sheen de Charlie (Estevez & Kulla) com a visibilidade de Neubelt | `standard_ambient` + irradiância × cor do sheen × 0,15 × (1 − rugosidade/2) | `rgb` cor do sheen (√base), `w` rugosidade do sheen (0,5) |

As BRDFs são conferidas contra a CPU num kernel (`tests/shading_brdf.rs`, ≤ 1e-4) e cada modelo tem um golden (`tests/shading_models.rs`); o exemplo `shading_models` mostra os cinco modelos com o mesmo `surface()`.
