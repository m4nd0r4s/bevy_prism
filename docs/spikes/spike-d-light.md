# Spike D: `light()` por luz com o light loop do Bevy 0.20

Bevy 0.20.1 · Apple M4 Pro / Metal · 2026-11-24

## Perguntas

1. Dá para ter uma função `light()` do usuário, chamada uma vez por luz direta, sem mudar o Bevy? Opções consideradas:
   - (a) o template gerado re-implementa o loop de luzes diretas do `apply_pbr_lighting` com funções públicas do `bevy_pbr`;
   - (b) um hook oficial no `apply_pbr_lighting` (PR upstream);
   - (c) shadow maps/clustering próprios do Prism.
2. Se (a): o loop re-implementado é **fiel** (clustering, atenuação, sombras, ambiente, exposição)?
3. Que dados a `light()` precisa receber, e como deixar o usuário reaproveitar a BRDF padrão?
4. Um material toon com sombras de uma luz direcional e de uma point light funciona?

## O que foi feito

- `spikes/spike_d_light/src/main.rs`: mesma cena do spike C (chão, caixa, luz direcional + point light, as duas com sombras), offscreen 640x400, MSAA off, sem prepass. Os 3 objetos (2 esferas e um toro) usam um `Material` próprio cujo fragment é o template gerado. Vertex, prepass e shadow são os defaults do Bevy (materiais opacos).
- Reaproveita do spike C, via `include_str!`, `bevy_prism::surface`, `bevy_prism::compat` e os params `prism_generated::ref_mat`.
- Shaders novos:
  - `src/gen/light.wesl` → `bevy_prism::light`: contrato `light@1` (`LightInput`, `LIGHT_KIND_*`). Não depende do `bevy_pbr`.
  - `src/gen/light_std.wesl` → `bevy_prism::light_std::standard(l, s)`: a BRDF do `StandardMaterial` para uma luz (lado "compat").
  - `src/gen/toon_fragment.wesl`: o template gerado. Monta o `PbrInput` com o `compat`, roda **o seu próprio** loop de luzes diretas chamando `toon::light(l, s)` por luz, e depois soma ambiente, emissivo e exposição e chama `main_pass_post_lighting_processing` (fog, tonemapping) como o Bevy.
  - `assets/materials/toon.wesl`: o módulo do usuário (`surface()` + `light()`). `params.mode` escolhe a `light()`: 0 = `standard(l, s)`, 1 = `standard` ignorando a sombra (controle), 2 = toon.
- Para rodar, a partir de `spikes/`: `CARGO_INCREMENTAL=0 cargo run -p spike_d_light -- check` (compara com o `StandardMaterial`) ou `-- toon` (gera `docs/spikes/img/spike_d_toon.png`).

Saída do `check`:

```
custom  vs std: max_diff=  1/255 mean=0.0000 px>2=0    (0.000%) px>8=0   (0.000%) -> PASS
control vs std: max_diff= 29/255 mean=0.0667 px>2=1779 (0.695%) px>8=685 (0.268%) -> difere, como esperado
```

![toon](img/spike_d_toon.png)

`std` para comparação:

![std](img/spike_d_std.png)

## Resultados

### Q1: `light()` sem mudar o Bevy ✅ viável pela opção (a)

- O Bevy não tem hook para trocar a função por luz: `apply_pbr_lighting` chama `lighting::point_light`/`spot_light`/`directional_light` diretamente (`pbr_functions.wesl:~478-640`).
- Mas o loop só usa coisas públicas, e o template as chama sem problemas:
  - `clustered_forward::{view_fragment_cluster_index, unpack_clusterable_object_index_ranges, get_clusterable_object_id}`;
  - `shadows::{fetch_point_shadow, fetch_spot_shadow, fetch_directional_shadow}`;
  - `pbr_lighting::getDistanceAttenuation`;
  - os dados `mesh_view_bindings::{clustered_lights, lights, view}` e as flags de `mesh_view_types` / `mesh_types::MESH_FLAGS_SHADOW_RECEIVER_BIT`.
- O template compilou na primeira tentativa. O loop re-implementado tem ~90 linhas WESL (point, spot e directional) e fica no template **gerado por material**: como o WESL não tem ponteiro de função, o loop tem de importar o módulo do usuário, então não pode viver numa biblioteca fixa `bevy_prism::*`.
- (b) continua desejável a longo prazo (menos código copiado), mas não é bloqueante. (c) é desnecessário.

### Q2: fidelidade do loop re-implementado ✅ bate com o `StandardMaterial`

- Com `light() = standard(l, s)`, o resultado bate com o `StandardMaterial` em 1/255 no máximo, em 0 pixels acima de 2/255. Isso cobre o clustering (a point light vem pelos clusters), as duas sombras, `directional_shadow_factor`, a atenuação, o ambiente (`pbr_ambient::ambient_light`), o emissivo e a exposição.
- O `control` (mesma `light()`, mas com `shadow = 1`) difere até 29/255 nas zonas de auto-sombra dos objetos. Logo, o PASS inclui o `shadow` que o loop passa à `light()`. (As sombras projetadas no chão vêm do shadow pass e não mudam no controle; por isso a diferença é menor que no spike C.)
- **Limite do teste:** `standard()` recalcula cor e atenuação a partir do índice da luz e não usa `l.radiance`. A `radiance` que o loop calcula (`color_inverse_square_range.rgb * getDistanceAttenuation`, cone de spot copiado de `spot_light`, `color.rgb` da direcional) só foi validada visualmente no toon. O spot loop compila mas não foi exercitado (a cena não tem spot light).
- O que o loop **não** cobre ainda: contact shadows (`CONTACT_SHADOWS && DEPTH_PREPASS`), `LIGHTMAP` (`enable_diffuse` por luz), rect lights (`AREA_LIGHT_LUTS`), light textures/decals, transmissão difusa, env map / irradiance volume / lightmap no indireto, clearcoat/anisotropia. Cada um é um bloco a copiar do `apply_pbr_lighting` quando o material precisar.

### Q3: o que a `light()` recebe ✅ desenho validado

```wesl
struct LightInput {
    kind: u32,            // LIGHT_KIND_DIRECTIONAL | POINT | SPOT
    index: u32,           // índice opaco nos buffers do Bevy (para helpers)
    L: vec3<f32>,         // direção para a luz
    radiance: vec3<f32>,  // cor * intensidade * atenuação, antes da exposição
    shadow: f32,          // visibilidade [0,1] do shadow map
    N: vec3<f32>, V: vec3<f32>, world_position: vec3<f32>,
}
fn light(l: LightInput, s: Surface) -> vec3<f32>;   // radiância refletida, antes da exposição
```

- A `light()` recebe o `Surface` que o próprio `surface()` devolveu, então pode usar `base_color`, `roughness`, `custom`, etc.
- **A sombra vai para o usuário**, não é multiplicada pelo loop: o toon precisa dela para decidir a banda.
- `bevy_prism::light_std::standard(l, s)` devolve a contribuição PBR padrão. É o que permite um `light()` que faz "PBR + rim" ou só estiliza uma luz. Ele precisa do `index` e reconstrói o `LightingInput` do Bevy; é o único ponto deste contrato que conhece internals do `bevy_pbr`.
- A exposição fica fora da `light()` (o template a aplica, como o Bevy faz), então as unidades são as mesmas do `StandardMaterial`.
- A proposta (§9.3) fala também em `fn ambient(s, ctx) -> vec3`. Não foi implementado: o template usa o ambiente do Bevy. Encaixa no mesmo template sem dificuldade.

### Q4: demo toon com sombras ✅

- `light()` toon: 2 bandas de difuso por luz com aresta curta anti-aliased, highlight duro, rim só para a direcional (`assets/materials/toon.wesl`). Sombras das duas luzes aparecem nos objetos e no chão.
- **Lição:** o PCF devolve `shadow` com valores intermédios. Multiplicar `NdotL * shadow` antes de quantizar gera facetas. O toon binariza a sombra (`step(0.5, l.shadow)`). Vale documentar no guia do `light()`.
- Cada luz é quantizada separadamente e as contribuições somam, então duas luzes dão até 4 tons. Um toon "de verdade" que quantize a soma precisaria de um passo depois do loop (por exemplo um `fn resolve(acc, s)` opcional). Fica como ideia para o contrato, não como bloqueio.

## Implicações para a proposta

- §9.3 (modelo `Custom`) é viável **sem upstream**: o risco "depende de conseguir chamar o loop de luzes da 0.20 com um callback" sai de risco principal para custo de manutenção. O loop copiado (~90 linhas) vai para o `compat` / template e tem de ser revisto a cada versão do Bevy, coberto por um golden test igual ao `check` deste spike (`light = standard` vs `StandardMaterial`).
- Na tabela de riscos ("Custom lighting precisa de um hook no light loop"), a mitigação passa a ser: re-implementação do loop no template + golden test; PR upstream de um hook é opcional.
- O loop vive no template gerado por material (não em `bevy_prism::*`), porque precisa importar o `light()` do usuário.
- Contrato: adicionar `LightInput.shadow` explícito, `light_std::standard()` como helper, e decidir se a quantização pós-soma (`resolve`) entra no `light@1`.

## Notas de API para a implementação real

- `view_z` para o cluster e as sombras direcionais: `dot(vec4(view.view_from_world[0].z, [1].z, [2].z, [3].z), world_position)`.
- Ranges dos clusters: point lights em `[first_point_light_index_offset, first_spot_light_index_offset)`, spots até `first_rect_light_index_offset`; directional lights em `lights.directional_lights[0..n_directional_lights]` (fora dos clusters).
- Shadows só se `PbrInput.flags & MESH_FLAGS_SHADOW_RECEIVER_BIT` e a flag `*_SHADOWS_ENABLED_BIT` da luz; a direcional multiplica por `PbrInput.directional_shadow_factor`.
- `fetch_spot_shadow` precisa de `clustered_lights.data[id].shadow_map_near_z`.
- Ambiente sem env map: `pbr_ambient::ambient_light(world_position, N, V, NdotV, diffuse_color, F0, perceptual_roughness, diffuse_occlusion)`; emissivo `* mix(1, view.exposure, emissive.a)`; total `view.exposure * (direct + indirect) + emissive`.
- `LightingInput` muda de forma com `STANDARD_MATERIAL_CLEARCOAT` / `_ANISOTROPY` (campos sob `@if`). O `light_std::standard` só preenche a camada base; se o Prism ligar esses defs, tem de preencher o resto.
