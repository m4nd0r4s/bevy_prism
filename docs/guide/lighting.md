# Iluminação própria: `light()`, `ambient()` e os modelos prontos

Este guia continua o de [surface materials](materials.md). Com `model = Custom`, o seu módulo WESL escreve, além do `surface()`, a resposta a **cada luz** (`light()`) e ao **indireto** (`ambient()`). O Prism gera o loop de luz (direcionais, pontuais, spots, rect lights, sombras, clusters, env map) e chama as suas funções. Os modelos prontos `Toon`, `Foliage` e `Cloth` são a mesma coisa com o `light()` já escrito. Os exemplos são o [`shading_models.rs`](../../crates/bevy_prism/examples/shading_models.rs) (os cinco modelos com o mesmo `surface()`) e a demo [`toon_scene.rs`](../../crates/bevy_prism/examples/toon_scene.rs).

| `shading_models`: Lit, Custom, Toon, Foliage, Cloth | `toon_scene`: Toon + `Outline` + vinheta |
|---|---|
| ![shading_models](../img/phase-5/shading_models.png) | ![toon_scene](../img/phase-5/toon_scene.png) |

> Base: Bevy **0.20.1** e Prism 0.5.0 (Fase 5). O contrato `bevy_prism::light@1` está em [`docs/surface-contract.md`](../surface-contract.md) §7; os desvios e os números, em [`docs/phase-5-design.md`](../phase-5-design.md) ("Desvios (Leva 2)").

## 1. Um modelo `Custom`

```rust
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/toon_rock.wesl", model = Custom)]
struct ToonRock {
    #[param] tint: LinearRgba,
}
app.add_surface_material::<ToonRock>();
```

```wesl
// assets/materials/toon_rock.wesl
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::light_std::{lambert, standard_ambient};
import prism_generated::toon_rock;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = toon_rock::params.tint.rgb;
    return s;
}

// Chamada uma vez por luz: a radiância que esta luz reflete para a câmera.
fn light(l: LightInput, s: Surface) -> vec3<f32> {
    var l2 = l;
    l2.shadow = step(0.5, l.shadow);                     // sombra binarizada
    let bands = floor(saturate(dot(l.N, l.L)) * 3.0 + 0.5) / 3.0;
    return lambert(l2, s) * bands / max(dot(l.N, l.L), 1e-4);
}

// Opcional: o indireto (sem ela, `standard_ambient`).
fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return standard_ambient(a, s) * 0.5;
}
```

A cor final é a do `StandardMaterial`: `exposição × (Σ light + ambient) + emissivo`, depois neblina, tonemapping e OIT. Uma assinatura errada (ou um `light()` ausente) é um erro `prism::light` com `arquivo:linha` quando o módulo carrega, no log, no `SurfaceDiagnostics` e no portão do hot reload (a última versão boa continua desenhando).

## 2. O que chega em `light()` e `ambient()`

| `LightInput` | |
|---|---|
| `kind` | `LIGHT_KIND_DIRECTIONAL`, `LIGHT_KIND_POINT`, `LIGHT_KIND_SPOT`, `LIGHT_KIND_RECT` |
| `L`, `N`, `V`, `world_position` | direção para a luz, normal de shading (com o normal map), direção para a câmera, posição |
| `radiance` | cor × intensidade × atenuação (× cone no spot), antes da exposição. Na convenção do Bevy, `light()` multiplica pela BRDF e por `N·L` |
| `shadow` | visibilidade do shadow map em `[0, 1]`, **crua**: você decide (`step(0.5, shadow)` dá a sombra dura do toon) |
| `index` | opaco, só para os helpers do `light_std` |

O `AmbientInput` traz `N`, `V`, `world_position`, `diffuse_occlusion` (oclusão do material × SSAO), `specular_occlusion` e `screen_uv`.

Os helpers `bevy_prism::light_std` fazem o trabalho pesado quando você quer partir do PBR:

| Função | |
|---|---|
| `standard(l, s)`, `standard_ambient(a, s)` | a luz e o indireto do `StandardMaterial`. `light = standard` + `ambient = standard_ambient` = `StandardMaterial` em 0/255 (teste `light_custom_equals_standard`, com spot, rect e env map) |
| `standard_diffuse(l, s)`, `specular_ggx(l, s)` | só o difuso, só o lóbulo especular |
| `lambert(l, s)`, `half_lambert(l, s)`, `fresnel_schlick(f0, VdotH)` | termos simples |

Os termos puros dos modelos prontos (GGX, Charlie, Neubelt, os degraus do toon) ficam em `bevy_prism::shading::brdf`, sem nada do Bevy.

## 3. Modelos prontos: `Toon`, `Foliage`, `Cloth`

`#[material(model = Toon)]` (ou `Foliage`, `Cloth`): o módulo só escreve o `surface()`, e os parâmetros vão em `Surface.custom` (**0 = padrão**; para desligar um termo, use um valor ínfimo como `1e-6`):

| Modelo | O que faz | `Surface.custom` (padrão) |
|---|---|---|
| `Toon` | difuso em degraus, sombra binarizada, highlight duro, rim na direcional; o ambiente em 2 níveis | `x` bandas (3), `y` tamanho do highlight (0,04), `z` rim (0,5), `w` suavidade da aresta (0,08) |
| `Foliage` | wrap lighting + translucidez por trás (dividida por `Surface.thickness`) + especular | `x` wrap (0,5), `y` translucidez (0,6), `z` especular (0,3) |
| `Cloth` | Lambert + sheen de Charlie com a visibilidade de Neubelt | `rgb` cor do sheen (√base), `w` rugosidade do sheen (0,5) |

```wesl
fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = toon_paint::params.tint.rgb;
    s.custom = vec4<f32>(3.0, 0.03, 0.5, 0.08);   // Toon: 3 bandas, highlight pequeno
    return s;
}
```

Cada BRDF é conferida contra a mesma conta na CPU (erro ≤ 6e-5) e tem um golden.

**Bandas e várias luzes.** O `Toon` quantiza **por luz** (o `light()` vê uma luz de cada vez). Sob uma luz, o histograma da luminância de uma esfera tem os degraus esperados (a demo `toon_scene` mede 4 picos com 3 bandas); com uma direcional e uma pontual, as faixas das duas se somam e aparecem mais degraus (5–6 picos na mesma esfera). Um `resolve()` que quantize depois da soma das luzes está previsto para um `light@1.x` (prism-0cz.49). Até lá, para um toon "limpo", deixe uma luz dominante e as outras fracas.

## 4. Restrições

- `model = Custom | Toon | Foliage | Cloth` **força o forward**: `render_method = Deferred` é erro do derive (numa cena deferred, esses materiais vão pelo forward, como a transmissão no Bevy). `features(clearcoat | anisotropy | transmission | subsurface)` também é erro.
- Prepass, sombras e o caminho instanciado (`GpuInstances` + `InstancedMaterial`) funcionam como no `Lit`; o loop de luz vem junto.
- **Rect lights** (`RectLight`) precisam da feature `area_lights` do `bevy_prism` (liga as LUTs do LTC do Bevy; sem ela, nem o `StandardMaterial` desenha a rect). No `light()`, a rect chega como uma fonte pequena no centro do retângulo (erro médio 0,16/255 contra o LTC; o `light_std::standard` usa o LTC exato). Um ponto representativo melhor é o prism-0cz.37.
- O `.mat.ron` aceita `model: Custom` e os prontos (sem teste ainda: prism-0cz.38).
- O inspector mostra o modelo do material no painel Materials, e o inspetor de pixel registra a cor iluminada do loop próprio (feature `debug`).

## 5. Rodando

```sh
cargo run -p bevy_prism --example shading_models
cargo run -p bevy_prism --example toon_scene      # Espaço liga e desliga o pós
cargo run -p bevy_prism --example shading_models --features area_lights
PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example toon_scene   # PASS/FAIL
```

O roteiro do `toon_scene` captura a cena só com a direcional, com as duas luzes sem o pós e com o pós: confere o contorno na silhueta de cada corpo e cabeça (e nenhum pixel preto sem o pós) e os picos do histograma de cada corpo (de 2 a `bandas + 2` sob uma luz; com as duas, só informa).
