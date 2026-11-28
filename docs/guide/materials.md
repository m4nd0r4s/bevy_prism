# Surface materials: do primeiro `surface()` à grama de 1 milhão de lâminas

Este guia mostra como escrever materiais com o Prism. Você escreve uma função `surface()` em WESL e um struct Rust com `#[derive(SurfaceMaterial)]`. O resto é gerado: os bindings, o forward, o deferred, o prepass, as sombras e o OIT. O guia começa num material de uma cor e termina nos exemplos [`rock.rs`](../../crates/bevy_prism/examples/rock.rs), [`water.rs`](../../crates/bevy_prism/examples/water.rs) e [`grass.rs`](../../crates/bevy_prism/examples/grass.rs).

| `rock` | `water` |
|---|---|
| ![rock](../img/phase-3/rock.jpg) | ![water](../img/phase-3/water.jpg) |

![grass](../img/phase-3/grass.jpg)

> Base: Bevy **0.20.1** e Prism 0.5.0 (Fase 3, surface materials; Fase 4, materiais em arquivo; Fase 5, `bevy_prism::scene` completo e luz própria). O contrato `bevy_prism::surface@1` é estável dentro da 1.x. O resto da API ainda pode mudar até a 1.0. Os desvios ficam em [`docs/phase-3-design.md`](../phase-3-design.md) e no `CHANGELOG.md`. O contrato completo está em [`docs/surface-contract.md`](../surface-contract.md).

Este guia supõe o [primeiro kernel](first-kernel.md) (o `Cargo.toml`, `#[gpu_type]`, kernels). As seções 9 e 10 usam o [compute avançado](advanced-compute.md) (`#[view]`, `GpuInstances`).

## 1. O primeiro material

```rust
use bevy::prelude::*;
use bevy_prism::prelude::*;

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/paint.wesl")]
struct Paint {
    #[param] color: LinearRgba,
    #[param] roughness: f32,
}

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, PrismPlugins))
        .add_surface_material::<Paint>()          // depois dos DefaultPlugins
        .add_systems(Startup, setup)
        .run();
}

fn setup(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut paints: ResMut<Assets<Paint>>) {
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(1.0))),
        MeshMaterial3d(paints.add(Paint { color: LinearRgba::rgb(0.8, 0.2, 0.1), roughness: 0.4 })),
    ));
    // + uma luz e uma Camera3d
}
```

```wesl
// assets/materials/paint.wesl
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::paint;      // gerado a partir do struct: params, texturas, buffers

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = paint::params.color.rgb;
    s.roughness = paint::params.roughness;
    return s;
}
```

- O material é um `MeshMaterial3d` comum: entra no batching, nas sombras, no prepass, no SSAO, no deferred e no OIT do Bevy.
- O módulo gerado se chama `prism_generated::<nome>`, com o nome em `snake_case` do tipo (`Paint` → `paint`). Para outro nome, use `#[material(name = "x")]`. Os `#[param]` ficam em `<nome>::params` (um uniform). O Prism espelha o módulo em `target/prism/wesl/` para o editor.
- Crie `Surface` sempre por `default_surface()`. Os padrões são os do `StandardMaterial`, e campos novos num 1.x não quebram o seu shader.

## 2. O contrato `surface@1`

`SurfaceInput` é o fragmento em espaço do mundo:

| Campo | Conteúdo |
|---|---|
| `world_position`, `world_normal`, `world_tangent` | geometria (a normal já corrigida para double-sided) |
| `uv`, `uv_b`, `color` | atributos da mesh (`(0,0)`/branco quando faltam) |
| `view_dir`, `screen_uv`, `frag_coord`, `is_front_facing` | câmera e tela |
| `instance_index`, `tag` | instância do `GpuInstances` (§9) e `MeshTag`/slot do `#[instance]` (§7) |
| `time` | o tempo do Bevy |

`Surface` tem os parâmetros PBR com a semântica do `StandardMaterial`: `base_color`, `alpha`, `metallic`, `roughness` (perceptual), `reflectance`, `normal` + `normal_space`, `emissive`, `occlusion`, as features (`clearcoat`, `anisotropy`, `transmission`/`thickness`/`ior`, `subsurface`) e `custom`.

`normal` está em espaço tangente por padrão (`(0,0,1)` = sem perturbação). Para devolver uma normal no espaço do mundo, como a do triplanar, use `s.normal_space = NORMAL_SPACE_WORLD`.

## 3. Texturas

```rust
#[texture] albedo: Handle<Image>,
#[texture(normal_map)] normal: Option<Handle<Image>>,   // None → HAS_NORMAL desligado
```

Cada `#[texture]` gera `<nome>::albedo` e `<nome>::albedo_sampler`. Com `Option`, o binding existe sempre (o Bevy liga a `FallbackImage`). O def `HAS_<CAMPO>` diz ao shader se há imagem:

```wesl
@if(HAS_NORMAL) {
    n = triplanar_normal(rock::normal, rock::normal_sampler, p, in.world_normal, 4.0);
}
```

Uma textura pode vir de um kernel: `GpuAssets::storage_texture_2d` dá uma `GpuTexture` que um kernel escreve (`#[storage_texture(write, ..)]`) e um material amostra (`#[texture]` com o `Handle<Image>` dela). O grafo põe o kernel antes do material. O `rock` pinta assim as suas três texturas (albedo, normal map e musgo), uma vez, com `RunOnce`. O sampler vem da `Image`: para repetir a textura, troque o `sampler` da imagem logo depois de criá-la (ver `repeat_sampler` no `rock.rs`).

## 4. Variantes: `#[variant]`

```rust
#[variant] triplanar: bool,      // def TRIPLANAR
#[variant] mossy: bool,          // def MOSSY
```

Cada combinação de variantes é um pipeline próprio, especializado e guardado em cache. O shader usa `@if`:

```wesl
@if(TRIPLANAR) {
    base = triplanar_sample(rock::albedo, rock::albedo_sampler, p, in.world_normal, 4.0).rgb;
}
@if(!TRIPLANAR) {
    base = textureSample(rock::albedo, rock::albedo_sampler, in.uv * rock::params.scale).rgb;
}
```

Os tipos aceitos são `bool`, `u32` e enums `GpuType` (`#[repr(u32)]`). Use variantes para o que muda o código. Para o que muda só valores, use `#[param]`: materiais com os mesmos defs partilham o pipeline. No `rock`, as rochas com e sem musgo são dois assets do mesmo tipo com `mossy` diferente. O chão usa `triplanar: false`.

## 5. Estado de render e modelos

```rust
#[material(
    shader = "materials/x.wesl",
    model = Lit,                     // Lit | Unlit (cor = base_color + emissive) | Custom | Toon | Foliage | Cloth
    blend = Opaque,                  // Opaque | Masked(0.5) | AlphaBlend | Premultiplied | Additive | Multiply | AlphaToCoverage
    cull = Back, double_sided = false,
    prepass = true, shadows = true,  // por tipo
    features(clearcoat, transmission, subsurface),   // liga os caminhos do PBR (custo)
)]
```

`Custom` troca a luz do PBR pelo `light()`/`ambient()` do seu módulo, e `Toon`, `Foliage` e `Cloth` são modelos prontos com a mesma ideia: ver o guia de [iluminação](lighting.md). As features só valem quando ligadas: `s.transmission` sem `features(transmission)` é ignorado. A transmissão especular (água, vidro) ainda depende de a câmera ter `ScreenSpaceTransmission`. Sem ele, o Bevy refrata só o environment map, e a água sai escura (§10).

## 6. `vertex()` e `Varyings`

Um `fn vertex` no mesmo módulo é chamado em **todos** os passes (main, prepass, sombras, deferred e motion vectors), e a sombra acompanha a geometria deslocada.

```wesl
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};

fn vertex(in: VertexInput) -> VertexOut {
    var out = default_vertex(in);                  // local → mundo, como o Bevy faria
    out.world_position.y += sin(out.world_position.x + in.time) * 0.1;
    return out;
}
```

Para passar dados do vértice ao fragmento, declare `struct Varyings` (até 6 campos escalares/vetores; inteiros são `flat`) e use as assinaturas com o ponteiro:

```wesl
struct Varyings { height01: f32, tint: f32 }

fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut { (*v).height01 = in.local_position.y; ... }
fn surface(in: SurfaceInput, v: Varyings) -> Surface { ... v.height01 ... }
```

A água ([`water.wesl`](../../crates/bevy_prism/assets/materials/water.wesl)) soma três ondas no `vertex()` e calcula a normal analítica pelas derivadas parciais.

## 7. Por entidade: `#[instance]`

```rust
#[instance] wetness: f32,
```

O derive gera o componente `RockInstance { wetness }`. Cada entidade com o mesmo asset de material pode ter o seu valor, e todas continuam **no mesmo lote** (um buffer por tipo, indexado pelo `MeshTag` que o Prism atribui):

```rust
let rock = Rock { /* .. */ wetness: 0.0 };
let dry = rock.default_instance();            // os valores #[instance] do material
let handle = rocks.add(rock);
commands.spawn((Mesh3d(mesh), MeshMaterial3d(handle), dry, Transform::default()));
// depois: q.single_mut().wetness = 1.0;   // só esta entidade muda
```

```wesl
let wet = rock::instance_at(in.tag).wetness;
```

Mudar um valor reenvia o buffer inteiro do tipo. Isso serve para centenas ou milhares de entidades que mudam de vez em quando (a frente de chuva do `rock` muda a umidade de 11 rochas todo frame). Para milhões de valores que mudam todo frame, use um `#[storage]` escrito por um kernel (§9).

## 8. Parâmetros globais: `MaterialGlobals`

```rust
#[derive(MaterialGlobals, Resource, Default, Clone)]
struct Weather { wind_dir: Vec2, wind_strength: f32, time: f32 }

#[material(shader = "materials/grass.wesl", globals(Weather))]  // num material
#[kernel(shader = "shaders/grass/cull.wesl", globals(Weather))] // e/ou num kernel
```

```wesl
import bevy_prism::globals::weather::weather;
let bend = weather.wind_strength * ...;
```

O recurso `Weather` é a fonte: mude-o num sistema comum (`ResMut<Weather>`) e materiais e kernels veem o valor novo no mesmo frame. `add_surface_material`/`add_kernel` registram o global sozinhos. Na grama, o kernel de culling e o `vertex()` do material leem o mesmo `Weather`. A verificação do exemplo confere que o valor ecoado pelo kernel é o que a CPU acabou de pôr.

## 9. Do compute ao material

**Um buffer lido pelo material.** `#[storage(read)] blades: GpuBuffer<Blade>` liga um buffer escrito por kernels (`var<storage, read>`). O material vira um consumidor no grafo da GPU, então o kernel que escreve o buffer roda antes, no mesmo frame. Se o escritor estiver num estágio que não pode vir antes (por exemplo, `AfterMainPass`), o Prism avisa no log e registra em `MaterialGraphReport`: o material veria o frame anterior.

**Uma storage texture lida pelo material.** `#[storage_texture(read, format = "rgba16float")] field: GpuTexture` liga uma textura escrita por kernels como `texture_storage_2d<rgba16float, read>` (`dim = "3d"` para 3D). Sem sampler: leia com `textureLoad(material::field, texel)`. Como o `#[storage(read)]`, o material vira consumidor no grafo e o kernel que escreve roda antes, no mesmo frame. O formato precisa de suporte a storage só leitura no device (`GpuCapabilities::storage_formats`). Para amostrar com filtro, use `#[texture]` sobre a mesma `GpuTexture`.

**Limites por estágio (storage buffers, storage textures, uniform buffers).** `#[storage]`, `#[instance]` e cada global ocupam um storage buffer no vertex e no fragment, junto com os do Bevy (no main pass, 4 no fragment: luzes clusterizadas e `mesh[]`; com OIT na câmera, 7). No WebGPU o limite é 8 por estágio, então sobram ≈ 4 para o material (≈ 1 com OIT). `#[storage_texture]` conta contra o limite de storage textures (4 no WebGPU) e os uniforms (os `#[param]` são um só, `params`) contra o de uniform buffers (12; o Bevy usa 4 no fragment do main pass). Acima do limite do device, o pipeline falha com a lista dos bindings no log (`error[prism::binding]`); para validar no desktop o que vai rodar na web, chame `prism_gpu::capabilities::set_stage_limit_override(StageResource::StorageBuffers, Some(8))` (ou `StorageTextures`/`UniformBuffers`). Kernels têm a mesma verificação.

**Muitas instâncias: `GpuInstances` + `InstancedMaterial`.** Para desenhar N cópias de uma mesh com dados vindos da GPU:

```rust
let visible = gpu.buffer_uninit::<Blade>(1_000_000);
let args = gpu.buffer(vec![0u32; 5]);                 // um kernel escreve args[1] = instance_count
let material = grass.add(Grass { /* .. */ blades: visible.clone() });
commands.spawn((
    Mesh3d(meshes.add(blade_mesh())),
    GpuInstances::indirect(&visible, &args),
    InstancedMaterial::new(material),                 // não MeshMaterial3d
));
```

```wesl
fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {
    let b = grass::blades[in.instance_index];         // a instância deste desenho
    var out = default_vertex(in);
    out.world_position = b.position + rotate_y(in.local_position * vec3(b.width, b.height, 1.0), b.facing);
    return out;
}
```

O `world_from_local` é o da entidade, igual para todas as instâncias; é o `vertex()` que posiciona cada uma. O mesmo `surface()`/`vertex()` serve a uma mesh comum (`instance_index = 0`) e ao caminho instanciado (def `PRISM_GPU_INSTANCES`).

**Passes** (v0.3.2, prism-aov.22): as instâncias entram no main pass, no prepass (depth, normal, motion: SSAO e TAA as veem), no G-buffer (material deferred numa câmera deferred) e **projetam sombra** (cascatas direcionais e faces de luzes pontuais/spot), como uma mesh comum; `NotShadowCaster` na entidade desliga a sombra, e `#[material(prepass = false, shadows = false)]` tira o material desses passes. Os testes comparam N instâncias com N entidades comuns: 0/255 com sombras, com prepass + SSAO e no deferred. Elas não passam pelo frustum culling do Bevy: o culling é trabalho de um kernel.

**Uma lista por view** (v0.3.2): com várias câmeras, ou para fazer o culling também nas sombras, use `GpuInstances::per_view(&visible, &counts, CAP)`. O Prism numera as views do frame (`PrismViewSlots`: câmeras, depois as cascatas de cada câmera, depois as faces de luzes pontuais/spot); a view de slot `s` desenha `counts[s]` instâncias a partir de `visible[s * CAP]`. O kernel de culling recebe o slot por `#[view(info)] info: ViewBinding` (`info.slot`, `info.kind`, `info.camera_slot`, `info.camera_position`) e escreve a lista daquele slot. Por padrão um job `#[view]` só roda nas câmeras; `RunInShadowViews` no job o faz rodar também em cada view de sombra, antes dos shadow passes. Sem culling por sombra, `.with_shadow_slots(ShadowSlots::Camera)` desenha nas cascatas a lista da câmera dona (só projeta sombra o que a câmera vê).

**A grama, inteira** ([`grass.rs`](../../crates/bevy_prism/examples/grass.rs)):

1. `SeedGrass` (`RunOnce`) gera 1M lâminas sobre o terreno.
2. `CullReset` (`FrameStart`) zera as contagens por view.
3. `CullGrass` roda **por view** (`#[view] view` + `#[view(info)] info`, `GpuStage::BeforePrepass`, `RunInShadowViews`): em cada câmera e em cada cascata da sombra. Testa cada lâmina contra os planos do frustum (`view.clip_from_world`; numa cascata, só os laterais) e rareia as distantes pela distância à câmera (`info.camera_position`; nas sombras, mais), alargando as que ficam. Calcula a rajada de vento com `weather` e compacta as visíveis na lista do slot com `atomicAdd(&counts[info.slot], 1u)`.
4. `GpuInstances::per_view` + `InstancedMaterial<Grass>` desenham a lista de cada view. O `vertex()` curva cada lâmina, e o `surface()` dá a cor, a oclusão na raiz e a transmissão difusa (`features(subsurface)`). A grama projeta sombra nela mesma e no terreno, e recebe a das árvores.

Como o material entra nas sombras, o consumidor dele fica no `BeforePrepass`, no mesmo estágio do culling (o grafo põe o culling antes). Com `PRISM_GRASS_CAMERAS=2` o exemplo divide a tela em duas câmeras, cada uma com a própria lista.

## 10. O que a cena já desenhou: `bevy_prism::scene`

O módulo `bevy_prism::scene` lê o que a câmera já desenhou: a profundidade, a normal e o movimento do prepass, a cor da cena e a posição no mundo atrás do fragmento. A mesma API vale num material (main pass) e num `PostProcessMaterial` ([pós-processamento](post-processing.md)); só a fonte muda. A água do exemplo `water` usa a profundidade para o depth fade:

```wesl
import bevy_prism::scene;

let depth = scene::depth_linear(in.frag_coord) - scene::fragment_depth_linear(in.frag_coord); // metros de água
let fade = saturate(depth / water::params.fade_distance);
```

| Função | Num material | Sem a fonte |
|---|---|---|
| `has_depth()`, `depth_raw(frag)`, `depth_linear(frag)` | depth do prepass (`DepthPrepass`); `depth_raw` em NDC (Z invertido), `depth_linear` em metros ao longo da view | `false`, 0, `SCENE_DEPTH_NONE` (1e9) |
| `fragment_depth_linear(frag)` | a mesma distância para o próprio fragmento | — |
| `has_normal()`, `normal(frag)` | normal do prepass no mundo (`NormalPrepass`) | `false`, `(0, 0, 0)` |
| `has_motion()`, `motion(frag)` | movimento na tela, uv deste frame − uv do anterior (`MotionVectorPrepass`) | `false`, `(0, 0)` |
| `has_color()`, `color(uv)` | cor dos opacos (`ScreenSpaceTransmission` na câmera e `#[material(reads_scene_color)]`) | `false`, `(0, 0, 0)` |
| `world_position(frag)` | posição da superfície opaca atrás do fragmento | o ponto do raio do pixel a `SCENE_DEPTH_NONE` m |
| `screen_uv(frag)` | `[0, 1]` na viewport | — |
| `camera_position()`, `camera_right()`, `camera_up()`, `camera_forward()` | eixos da câmera no mundo (também no `vertex()`, para billboards) | — |

`frag` é o `in.frag_coord` do `SurfaceInput`. Os nomes da Fase 3 (`has_scene_depth`, `scene_depth_linear`) continuam valendo.

Requisitos:

- Na câmera: o prepass que a função lê (`DepthPrepass`, `NormalPrepass`, `MotionVectorPrepass`) e `Msaa::Off` (uma textura multisampled não serve).
- No material: `prepass = false`. A depth lida tem de ser a do fundo, não a do próprio material. O `add_surface_material` avisa quando `reads_scene_color` e `prepass = true` estão juntos.
- Para `color(uv)`: `#[material(reads_scene_color)]` põe o material na fase transmissiva (desenhado depois da cópia dos opacos), e a câmera precisa de `ScreenSpaceTransmission`. Sem o atributo, o material desenha antes da cópia e lê lixo; o `has_color()` vem da câmera, não do material. O `.mat.ron` ainda não tem a opção (prism-0cz.36).

Para kernels, as contas puras estão em `bevy_prism::scene::math` (biblioteca do `prism_shader`, sem nada do Bevy): `ndc_from_uv`, `uv_from_ndc`, `perspective_near(clip_from_view)`, `linear_depth(ndc_z, near)`, `world_position(world_from_clip, uv, ndc_z)` e `project(clip_from_world, p)`. É com elas que a colisão do `prism_vfx` usa o `view` e a `depth` de um kernel `#[view]` ([partículas](vfx.md)).

Os números contra a CPU (depth 2,5e-5 m, posição 2,6e-5 m, normal dentro de um passo do `Rgb10a2`) estão em [`docs/phase-5-design.md`](../phase-5-design.md), "Desvios (Leva 1)".

## 11. A biblioteca WESL

| Módulo | Conteúdo |
|---|---|
| `bevy_prism::math` | `PI`, `TAU`, `remap`, `saturate3`, `rotate_x/y/z`, `rotate2`, quaternions, `look_at` |
| `bevy_prism::random` | `pcg*`, `xxhash32*`, `hash21/22/33`, `rand_f32`, amostragem de esfera/disco/hemisfério |
| `bevy_prism::color` | sRGB ↔ linear, Oklab/Oklch, HSV, `luminance`, `blackbody` |
| `bevy_prism::noise` | value/perlin/simplex 2D e 3D, worley, `fbm*`, `ridged*`, `curl*`, `domain_warp2` |
| `bevy_prism::sdf` | primitivas 2D/3D e operações (`op_smooth_union`, ...) |
| `bevy_prism::uv` | `triplanar_sample`/`triplanar_normal`, parallax, flipbook, `polar`, `rotate_uv` |

Todas servem em kernels e em materiais. As funções com textura (`uv`) só funcionam em materiais, porque os kernels não têm sampler.

## 12. Materiais em arquivo: `.mat.ron`

Com o `prism_asset` (Fase 4), um surface material também pode vir de um arquivo. O tipo Rust continua dizendo o layout; o arquivo só dá os valores.

```rust
use prism_asset::prelude::*;

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Default)]
#[material(shader = "materials/rock.wesl")]
struct Rock {
    #[param(range = 0.0..=1.0, ui = "slider")] moss_amount: f32,
    #[param] tint: LinearRgba,
    #[texture] moss: Option<Handle<Image>>,
    #[variant] triplanar: bool,
    #[blend] blend: Blend,
}

app.add_surface_material_asset::<Rock>();   // também faz o add_surface_material
let rock: Handle<Rock> = asset_server.load("materials/rock.mat.ron");
```

```ron
// assets/materials/rock.mat.ron
(
    type: "rock",                            // o nome do material ou o caminho Rust (game::Rock)
    params: (
        tint: Srgba(0.62, 0.58, 0.52, 1.0),  // Rgba(..) linear, Srgba(..), Srgb(..), Hex("#9e9485")
        moss_amount: 0.6,
    ),
    textures: ( moss: "textures/moss.png" ), // None num Option
    variants: ( triplanar: true ),
    blend: Masked(0.5),                      // só com um campo #[blend]
)

// assets/materials/rock_mossy.mat.ron: herda tudo e troca o musgo
( parent: "materials/rock.mat.ron", params: ( moss_amount: 0.9 ) )
```

- `type:` aceita o nome curto do material (`"rock"`, o `#[material(name)]` ou o nome derivado do tipo) e o caminho Rust (`"game::Rock"`). **Prefira o nome curto**: ele é portável; o caminho Rust (`TypePath`) muda se o tipo trocar de crate ou de módulo. O "salvar como" escreve o caminho Rust; troque à mão se quiser.
- As seções são structs anônimos `( nome: valor )`, não mapas `{ .. }`.
- Campos ausentes vêm do pai e, por último, do `Default` do tipo. Um campo desconhecido é erro com arquivo:linha:coluna e "você quis dizer". Um ciclo de `parent` (`a → b → a`) falha o carregamento com a cadeia na mensagem.
- Variantes iguais às do pai = o mesmo pipeline (o `rock_mossy` não compila nada novo).
- Campos de GPU (`#[storage]`, `#[storage_texture]`, `#[instance]`, params que são structs `GpuType`) não vêm do arquivo: ficam com o `Default`.

**Sem tipo Rust:** com `shader:` no lugar de `type:`, o arquivo vira um `DynamicSurfaceMaterial` (plugin `DynamicSurfaceMaterialPlugin`, componente `DynamicMaterial3d`). Os tipos dos params saem do literal (`2.0` é `f32`, `(1.0, 2.0)` é `vec2`, `Rgba(..)` é cor; inteiros são `U32(8)`/`I32(-1)`), e o módulo `prism_generated::<nome>` (nome = `name:` ou o nome do arquivo do shader) é gerado igual ao do derive. Em runtime, `material.set("moss_amount", 0.9)` muda o valor sem pipeline novo. O módulo gerado é um por nome: dois dinâmicos vivos com o mesmo nome e definições diferentes dão um aviso com os dois arquivos (`DynamicDefs::conflicts`), e o segundo desenha com o layout do primeiro; dê um `name:` diferente a um deles.

**Salvar:** `prism_asset::save_material(world, id)` grava no arquivo só o que difere do pai, editando o texto no lugar: comentários, ordem e formatação ficam, e uma edição muda uma linha. Para um material criado em código, `save_material_as(world, id, "materials/novo.mat.ron")` gera um arquivo novo.

### Hot reload

Com a feature `hot_reload` do `bevy_prism` (o watcher de arquivos do Bevy; a primeira compilação baixa o `notify`), editar um arquivo com o jogo rodando atualiza no frame seguinte:

| Mudança | O que acontece | Pipeline novo? |
|---|---|---|
| valor em `params`, caminho em `textures` | o material é re-preparado | não |
| conteúdo de uma imagem | a textura é atualizada; se o tamanho mudar, o Prism toca os materiais que a usam | não |
| `variants` | especializa de novo | só na primeira vez que a variante aparece |
| corpo de um `.wesl` (ou de um módulo importado) | recompila só os pipelines que dependem dele | não (mesmo id) |
| `.wesl` inválido | o **portão de shaders** mantém a última versão boa e mostra o erro com arquivo:linha; o material continua visível | não |
| `vertex()`/`Varyings` acrescentados ou removidos | os templates são regerados; o portão valida o `.wesl` contra os templates novos | não (mesmo id) |
| `parent` | os filhos recarregam | não |
| param novo num material dinâmico, binding novo num `ComputeJob` | layout novo | sim |

```sh
BEVY_ASSET_ROOT=$PWD/crates/bevy_prism cargo run -p bevy_prism --example rock --features hot_reload
```

O `BEVY_ASSET_ROOT` precisa ser absoluto com o watcher. Um `.wesl` rejeitado fica guardado e é tentado de novo quando outro arquivo do mesmo material muda (por exemplo, você usou `params.boost` antes de declarar `boost` no `.mat.ron`). O reload que o próprio `save_material` provoca é ignorado: edições feitas no meio não se perdem.

No macOS a troca é síncrona: custa um engasgo no frame, nunca um frame sem desenho. Em Linux e Windows o pipeline novo compila em segundo plano e o material pode sumir por alguns frames (validado antes da v1, prism-blr.6).

### Pre-warm de pipelines

O primeiro frame em que um material (ou uma variante) aparece compila os pipelines dele: no Mac, um engasgo. Para tirar o engasgo, grave as especializações uma vez e reproduza-as na próxima execução:

```rust
use prism_asset::prelude::*;

app.insert_resource(PipelineRecord::file("prism_pipelines.ron"));   // grava e relê
commands.prewarm(&[rock.untyped()]);                                // sob demanda (tela de carregamento)
```

Com o arquivo, cada material (tipado ou dinâmico) é pré-aquecido quando aparece como asset, antes de ter entidades: o spawn não compila nada. O arquivo é gravado no `AppExit` (ou com `save_pipeline_record(world)`) e carimbado com as versões do Bevy e do Prism e o adapter; um arquivo de outra combinação é ignorado com um aviso. Versione-o com o jogo. No teste `prewarm_no_hitch` (3 materiais × 2 variantes, 18 pipelines), o frame do spawn caiu de ~240 ms para ~5 ms.

### Materiais de glTF

Os materiais de um `.glb`/`.gltf` chegam como `StandardMaterial`. Com regras, o Prism troca pelos seus:

```rust
app.add_gltf_material_remap(GltfRemap::new()
    .by_name("rock*", MaterialRef::of::<Rock>("materials/rock.mat.ron")
        .texture_from_gltf("albedo", GltfTex::BaseColor))     // a textura vem do glTF
    .by_extras("prism_material", MaterialRef::path)            // extras: { "prism_material": "materials/x.mat.ron" }
    .file("gltf_material_map.ron"));                           // regras em arquivo (recarregam)
```

```ron
// assets/gltf_material_map.ron
( rules: [
    ( name: "rock*", material: "materials/rock.mat.ron", textures: ( albedo: BaseColor ) ),
    ( extras_key: "prism_material" ),
] )
```

A primeira regra que casa vence. Sem regra, ou enquanto o material Prism carrega, fica o `StandardMaterial` do glTF. Com texturas do glTF, o Prism cria um material por material do glTF, partilhado por todas as entidades da cena. A entidade trocada ganha `GltfRemapped`, com o `StandardMaterial` original. O exemplo `material_lab` usa as regras em `assets/models/gltf_material_map.ron` com o `assets/models/rocks.glb`.

## 13. Rodando os exemplos

```sh
cargo run --release -p bevy_prism --example surface_basic
cargo run --release -p bevy_prism --example rock
cargo run --release -p bevy_prism --example water
cargo run --release -p bevy_prism --example grass
cargo run --release -p bevy_prism --example material_lab --features inspector   # .mat.ron, glTF e NaN no inspector
# teste de fumaça com verificação e screenshot
PRISM_SCREENSHOT=grass.png PRISM_EXIT_AFTER=300 cargo run --release -p bevy_prism --example grass
```

Com `PRISM_EXIT_AFTER`, cada exemplo verifica algo de verdade e imprime `PASS`/`FAIL`. O `rock` captura a janela com o musgo ligado e desligado e com a rocha molhada. O `water` mede as ondas, o depth fade e a boia vista através da água. O `grass` faz uma auditoria na GPU das lâminas visíveis, confere o eco do vento e compara capturas com e sem vento.

## 14. Troubleshooting

| Sintoma | Causa provável |
|---|---|
| `module not found: package::materials::x` | O `.wesl` do usuário não foi achado. Procure `Path not found` no log; fora do `cargo run`, defina `BEVY_ASSET_ROOT`. |
| `use of a reserved word` | O WGSL reserva muitas palavras (`patch`, `filter`, `target`, ...). Nomes de campo dos derives já são verificados em tempo de compilação; o erro restante vem de identificadores escritos no próprio `.wesl`. |
| `error[prism::binding]: binding incompatível ...` ou `` `prism_generated::x` não declara `y` `` | O módulo do usuário declara à mão um binding diferente do gerado, importa `bevy_prism::globals::x` sem `globals(X)` ou usa um item que o material não tem. A mensagem aponta arquivo:linha; prefira `import prism_generated::<nome>;` a declarar bindings. |
| `... storage buffers no estágio fragment, acima do limite` (ou storage textures, uniform buffers) | Ver "Limites por estágio" (§9). |
| `` `x::params` é um `XParams`, que não tem o campo `y` `` | O módulo usa um campo que o struct gerado não tem (os `#[param]` em snake_case); a mensagem aponta arquivo:linha e sugere o nome. |
| Material transmissivo preto ou escuro | Falta `ScreenSpaceTransmission` na câmera, ou `features(transmission)` no material. |
| Depth fade sempre "fundo" | Falta `DepthPrepass`, há MSAA, ou o material não tem `prepass = false`. |
| `scene::color(uv)` lê lixo ou preto | Falta `#[material(reads_scene_color)]` no material ou `ScreenSpaceTransmission` na câmera (§10). |
| As instâncias do `GpuInstances` não projetam sombra | `NotShadowCaster` na entidade, `shadows = false` no material, ou (com `per_view`) o job de culling sem `RunInShadowViews` e sem `ShadowSlots::Camera`. |
| Com `per_view`, uma câmera não desenha nada | O buffer de instâncias não cabe tantos slots (`slots × CAP`; aviso no log), ou a câmera tem `NoPrismViewJobs` (sem slot). |
| `.mat.ron`: `type: "x"`, mas o asset foi pedido como ... | O `type:` do arquivo não é o tipo do `Handle` pedido. Aceitos: o caminho Rust do tipo e o `#[material(name)]`. |
| `.mat.ron`: inteiro nu é ambíguo num material dinâmico | Num `DynamicSurfaceMaterial` escreva `8.0` (f32), `U32(8)` ou `I32(8)`. |
| Aviso "material lê ... antes de ... escrever" | O kernel que escreve o `#[storage]` está num estágio depois do consumidor; mova-o para antes ou aceite o atraso de um frame. |

## Próximos passos

- O desenho, as decisões e os desvios da Fase 3 estão em [`docs/phase-3-design.md`](../phase-3-design.md); os da Fase 4 (`.mat.ron`, material dinâmico, save-back), em [`docs/phase-4-design.md`](../phase-4-design.md).
- O contrato está em [`docs/surface-contract.md`](../surface-contract.md).
- Fase 5: [iluminação própria e modelos prontos](lighting.md), [pós-processamento](post-processing.md), [materiais 2D e sprites](2d.md) e [partículas](vfx.md); desenho e desvios em [`docs/phase-5-design.md`](../phase-5-design.md).
- Para ver os valores do `surface()` num pixel, os canais do `Surface` na tela e onde há NaN: [debug nos shaders](debug.md).
- A referência completa da API está no rustdoc: `cargo doc -p bevy_prism --open`.
