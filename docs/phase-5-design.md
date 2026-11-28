# Fase 5 — Desenho e plano (Expansão: luz, pós, 2D e VFX)

> Contrato de implementação da Fase 5. A implementação deve seguir estas APIs. Mudanças são permitidas desde que fiquem registradas aqui, numa seção **"Desvios (Leva N)"** por leva (como nas Fases 2–4).
> Base: v0.4.0 + a3b8e8d (Fase 4) e Bevy **0.20.1**. Visão: `docs/proposal.md` §5.4 (`bevy_prism::scene`), §9.3 (shading models), §9.9 (outros tipos de material), §9.10 (mesh shaders), §16 (`prism_vfx`), §19 (roadmap) e §20 (riscos). Contrato de superfície: `docs/phase-3-design.md` §2–§3 e `docs/surface-contract.md`. Achados de Bevy já registrados (B1–B15 e os "Desvios") em `docs/phase-4-design.md`; o loop de luz do spike D em `docs/spikes/spike-d-light.md`.
> Convenção: caminhos `bevy_pbr/…`, `bevy_core_pipeline/…`, `bevy_sprite_render/…` etc. são relativos a `~/.cargo/registry/src/index.crates.io-*/<crate>-0.20.1/src/`. Tudo o que não foi confirmado no código ou em execução está marcado **não verificado**.

## 0. Resumo e o que muda em relação à proposta

### 0.1 Achados no código do Bevy 0.20.1

| # | Achado | Evidência | Consequência |
|---|---|---|---|
| C1 | **`apply_pbr_lighting` é monolítico e sem hook por luz.** Numa função só: monta o `LightingInput`, roda os laços diretos (pontual, spot, direcional, rect), soma o indireto (lightmap, irradiance volume, env map com o desvio do SSR, ambiente), o emissivo, a transmissão e a exposição. Cada laço chama `lighting::{point_light, spot_light, directional_light, rect_light}` direto. | `bevy_pbr/render/pbr_functions.wesl:325-863` (laços `:462`, `:516`, `:583`, `:644`; indireto `:694-760`; emissivo `:821`; total `:848`); `render/pbr_lighting.wesl:633`, `:795`, `:842`, `:1042` | `light()` e `ambient()` do usuário exigem o loop **reimplementado no template** (como no spike D), não um def ou um import trocado. Não há como "desligar só o direto" do `apply_pbr_lighting`. |
| C2 | Desde o spike D (Fase 0) o loop ganhou **rect lights** (`AREA_LIGHT_LUTS`, LTC, `RectLight` em `bevy_light/rect_light.rs:21`) e o `point_light` ganhou o 4º argumento `enable_texture`. O `LightingInput` muda de forma com `STANDARD_MATERIAL_CLEARCOAT`/`_ANISOTROPY`. | `pbr_functions.wesl:643-681`; `pbr_lighting.wesl:633-638`, `:48-110` | O spike D precisa ser refeito contra a 0.20.1 com spot, rect e env map antes da leva de luz (spike P5b, prism-0cz.34). Clearcoat/anisotropia/transmissão ficam fora do modelo `Custom` na v0.5 (§2.3). |
| C3 | **`FullscreenMaterial` tem layout fixo:** grupo 0 = textura da tela + sampler + o próprio componente como uniform dinâmico. O specializer só troca o formato do alvo; não há shader defs, `view`, globals nem texturas do prepass. O componente é `Copy + ShaderType` (sem `Handle<Image>`). `schedule()`/`schedule_configs()` existem (padrão: `Core3dSystems::PostProcess`, antes do `tonemapping`). | `bevy_core_pipeline/fullscreen_material.rs:80-101`, `:118-135`, `:143-153`, `:310` | O `PostProcessMaterial` **não** pode ser construído sobre o `FullscreenMaterial` (o outline precisa de depth e normais). O Prism tem um executor próprio, com o mesmo padrão dos efeitos do Bevy (§3.3). Aproveita-se a ideia de `schedule_configs` e o `post_process_write()`. |
| C4 | Os efeitos do próprio Bevy leem o prepass no pós: o motion blur roda em `Core3dSystems::PostProcess` com `ViewQuery<(&ViewTarget, &ViewPrepassTextures, &ViewDepthStencilTexture, ..)>` e liga a textura numa bind group criada no próprio sistema; para ler a depth principal, acrescenta `TEXTURE_BINDING` em `Camera3d::depth_texture_usages`. | `bevy_post_process/motion_blur/mod.rs:179-260`, `:271-277`; `bevy_core_pipeline/prepass/mod.rs:126-151` | Caminho do executor do Prism (§3.3), validado no spike P5 (a). |
| C5 | **Ordem do pós:** `Core3d`/`Core2d` têm os conjuntos `Prepass → MainPass → EarlyPostProcess → PostProcess` (`chain_weak`); o `tonemapping` está em `PostProcess` e o `upscaling` depois dele. Bloom, DoF, motion blur e a pilha de efeitos (`ChromaticAberration`, `LensDistortion`, `Vignette`) estão em `PostProcess` antes do `tonemapping`. | `bevy_core_pipeline/schedule.rs:50-69`, `:89-108`; `core_3d/mod.rs:165-166`; `core_2d/mod.rs:87-88`; `bevy_post_process/effect_stack/mod.rs:170-172`, `effect_stack/vignette.rs:31` | Estágios do Prism: `Early` (em `EarlyPostProcess`), `BeforeTonemap` (depois da pilha de efeitos do Bevy, antes do `tonemapping`) e `AfterTonemap` (depois do `tonemapping`, antes do `upscaling`). A `Vignette` do Bevy vira referência diferencial para uma vinheta do usuário (§6). |
| C6 | **Cor da cena para materiais** = `view_transmission_texture` (binding 24 do grupo 0), que só existe com `ScreenSpaceTransmission` na câmera (o `VIEW_TRANSMISSION_TEXTURE` da chave) e só é lida por materiais com `reads_view_transmission_texture()`, desenhados na fase `Transmissive3d` (depois dos opacos). Depth/normal/motion do prepass são os bindings 20–22 (com variante multisampled); `prepass_utils::{prepass_depth, prepass_normal, prepass_motion_vector}` leem um texel. | `bevy_pbr/render/mesh_view_bindings.wesl:66-85`; `render/mesh.rs:501-503`; `material.rs:1744-1750`; `transmission/mod.rs:30-56`; `prepass/utils.wesl:3-28` | `bevy_prism::scene::color()` num material exige `#[material(reads_scene_color)]` (vai para a `Transmissive3d`) e a câmera com `ScreenSpaceTransmission`; sem isso, `has_scene_color() = false` e cai num fallback (§3.1). |
| C7 | **2D:** `Material2d` é um trait direto (vertex/fragment, `alpha_mode: AlphaMode2d`, `depth_bias`, `specialize`), material no `@group(2)` com o def `MATERIAL_BIND_GROUP`. As bindings de view do 2D são só `view`, `globals` e a LUT de tonemapping: **sem luzes e sem prepass**. `Mesh2d` tem `tag` (`mesh2d::functions::get_tag`). `ExtendedMaterial2d<B, E>` só soma as bindings de base e extensão. | `bevy_sprite_render/mesh2d/material.rs:148-187`, `:217`, `:326`, `:519`; `mesh2d/view_bindings.wesl:4-9`; `mesh2d/functions.wesl:46`; `mesh2d/extended_material.rs:21`, `:77-138` | O derive 2D gera `impl Material2d` direto (§4.1), como o 3D gera `impl Material`. O contrato `surface2d` não tem luz. `#[instance]` funciona pelo `MeshTag` como no 3D. |
| C8 | **Sprites com material:** o caminho da 0.20 é `SpriteMaterial<M>` (componente) + `SpriteMaterialPlugin<M>` com `M: Asset + MaterialExtension2d`; o Bevy embrulha em `ExtendedMaterial2d<SpriteMeshMaterial, SpriteMaterialExtension<M>>` (`SpriteExt<M>`), com cache por sprite. As bindings do `SpriteMeshMaterial` são 0–2 (não-bindless) e 10 (bindless): as do usuário começam mais alto (o exemplo do Bevy usa 20). As funções públicas são `bevy_sprite_render::sprite_mesh::functions::{sample_sprite_texture, get_final_color, sample_final_color}`. | `bevy_sprite_render/sprite_mesh/sprite_extended_material.rs:40-75`, `:160-221`, `:295-330`; `sprite_mesh/bindings.wesl`; `sprite_mesh/functions.wesl`; `sprite_mesh/mod.rs:37-80` | `SpriteSurface` = derive que gera `impl MaterialExtension2d` com bindings a partir de **100** e um template que chama `sprite()` do usuário (§4.3). Validado no spike P5 (b). |
| C9 | **Features de cargo:** o workspace usa `bevy = { default-features = false, features = ["3d"] }`. O 2D precisa de `bevy_sprite` + `bevy_sprite_render` (parte de `2d_api`/`2d_bevy_render`); os dois já estão no `Cargo.lock` (vêm pelo `ui` do Feathers). | `bevy/Cargo.toml:2706-2753`; `Cargo.toml` do workspace | Feature `2d` opt-in no `bevy_prism` (§1). Ligá-la recompila o `bevy_internal` e o que depende dele (spike P5: build frio do Bevy com 3d + 2d em 2 min 00 s, 1,7 GB, offline). |
| C10 | **Erros de criação de pipeline não são capturados:** o `PipelineCache` só abre um error scope em volta do `create_shader_module`; `create_render_pipeline`/`create_compute_pipeline` vão para o handler de erros não capturados (o `RenderErrorHandler`). O texto `<Enable the debug feature to see the name>` do R7 da Fase 4 é o `DebugName` do Bevy (feature `bevy/debug`), não do wgpu. | `bevy_render/render_resource/pipeline_cache.rs:152-166`, `:640-656`, `:700-716`; `bevy_utils/debug_info.rs:11` | A quarentena de material (prism-0cz.23) atribui pelo **label do descritor** do pipeline (`prism_material_<nome>_<pass>`), que o wgpu põe na mensagem de `create_render_pipeline` (**não verificado**: o teste provoca um erro real, §5.7). |
| C11 | **Mesh shaders, UI, decals e céu existem, mas nada os liga a materiais:** `PipelineDescriptor::MeshPipelineDescriptor` + `draw_mesh_tasks(_indirect)` sem integração com `Material`; `UiMaterial`; `ForwardDecal` (= `ExtendedMaterial<B, ForwardDecalMaterialExt>`) e `ClusteredDecal`; skybox e atmosfera com pipelines próprios. Nenhuma demo de aceitação da Fase 5 precisa deles. | `bevy_material/descriptor.rs:136-150`; `bevy_render/render_phase/draw_state.rs:288`, `:314`; `bevy_ui_render/ui_material.rs:103`; `bevy_pbr/decal/forward.rs:60-75`; `bevy_light/cluster/mod.rs:235`; `bevy_core_pipeline/skybox/`, `bevy_pbr/atmosphere/` | Vão para o marco v0.5.2 (§0.3, §7.1). |

### 0.2 Spikes (rodados em 2026-11-28, M4 Pro, Metal)

O código dos spikes **não está no repositório** (fica no scratchpad da sessão); §9 traz o essencial para refazê-los. Build: crate solta com o `Cargo.lock` do Prism, `--offline`, `CARGO_TARGET_DIR` próprio (frio: **2 min 00 s, 1,7 GB**), Bevy 0.20.1 com `features = ["3d", "bevy_sprite", "bevy_sprite_render"]`, headless (sem winit e sem pipelined rendering), alvo `Image` 128×128 `Rgba8UnormSrgb`, `Tonemapping::None`, `Msaa::Off`, captura por `Screenshot::image`.

| Spike | Pergunta | Resultado |
|---|---|---|
| **P5 (a)** `post` | Um pós-processamento próprio (não o `FullscreenMaterial`) em `Core3dSystems::PostProcess` `.before(tonemapping)` lê a depth e as normais do prepass (`ViewPrepassTextures::depth_only_view()` + `normal.texture.default_view`) e escreve por `post_process_write()`? | **PASS.** Cubo unlit cinza num fundo branco, `DepthPrepass` + `NormalPrepass`; outline por descontinuidade de depth (> 0,002) e de normal (dot < 0,8) em 4 vizinhos. Controle sem o efeito: preto 0, cinza 4531, branco 11 853; com o efeito: **preto 724**, cinza 4048, branco 11 612. Pipeline pelo `PipelineCache::queue_render_pipeline` com `FullscreenShader::to_vertex_state()`, layout `texture_2d` filtrável + sampler + `texture_depth_2d` + `texture_2d` não filtrável; bind group criada no sistema a cada frame (como o motion blur). |
| **P5 (b)** `sprite` | Com `bevy_sprite` + `bevy_sprite_render` (offline, lockfile do Prism), um `SpriteMaterial<M>` (`M: MaterialExtension2d`, `#[uniform(100)]`) com WESL que importa `bevy_sprite_render::sprite_mesh::functions::{sample_sprite_texture, get_final_color}` desenha e descarta? | **PASS.** Sprite branco 128×128 tingido por `(1, 0,5, 0,25)` cobrindo a câmera 2D; limiar 0: 16 384 pixels tingidos, 0 outros; limiar 0,5: **8192 pretos e 8192 tingidos**, primeiro tingido da linha do meio em x = 64, 0 pixels fora das duas classes. O caminho clássico do sprite não desenha por baixo (a metade descartada fica com a cor de fundo). O def `MATERIAL_BIND_GROUP` e o módulo `bevy_sprite_render::mesh2d::vertex_output` resolvem no WESL. |
| **P5b** `light` (prism-0cz.34, leva 1) | O loop do spike D portado para o `fragment.wesl.in` atual (`custom_lighting(pbr_input, s)` no lugar do `apply_pbr_lighting`), com `light = light_std::standard` e `ambient = light_std::standard_ambient`, = `StandardMaterial` ≤ 1/255 com direcional + pontual + spot com sombras, `RectLight` e `GeneratedEnvironmentMapLight`? | **PASS, exato (0/255) — plano B desnecessário.** Cena `SpheresRow` do `prism_test` (256×256; direcional + pontual com sombra do preview) mais, por caso, um `SpotLight` com sombra, uma `RectLight` 1,6×0,8 e um `GeneratedEnvironmentMapLight` (cubemap procedural 64×64×6 `Rgba8UnormSrgb`, intensidade 1500) na câmera. `Custom` vs `StandardMaterial`: **max 0/255, 0 px > 0** nos cinco casos (base, spot, rect, env, tudo junto). Controles: sombra ignorada difere em 0,85–1,55 % dos pixels > 8 (max 18–44/255; com rect/env a área de sombra fica mais clara, por isso o critério do controle de sombra é ≥ 0,5 %); `light()` devolvendo 0 só para `LIGHT_KIND_RECT` difere em 10,6–11,9 % (max 192–223); `ambient()` = 0 difere em 11,8–15,9 % (max 198–206). Ver o achado C12 abaixo e "Desvios (Leva 1)". |

**C12 (P5b).** `RectLight` só funciona com a feature de cargo **`area_light_luts`** do Bevy (`bevy_light/rect_light.rs:17`; sem ela o def `AREA_LIGHT_LUTS` falta e o Bevy loga "RectLight will not work properly…"), que o workspace do Prism não liga (`features = ["3d"]`). O P5b rodou com `cargo test -p prism_material --features bevy/area_light_luts`; sem a feature, o caso `rect` também dá 0/255 (nenhum dos dois desenha a luz). A leva 2 decide como expor isso (feature `area_lights` no `bevy_prism` que liga a do Bevy, e o teste `light_custom_equals_standard` com o caso rect sob ela).

### 0.3 Escopo do v0.5.0

O épico tinha 34 beads abertos. A barra de qualidade do Prism (golden diferencial, guia, demo com `PRISM_EXIT_AFTER`) torna isso grande demais para um marco. O critério foi **valor para as três demos de aceitação** (cena toon com outline, jogo 2D com sprites, partículas; proposta §19) e **risco**: tudo o que a demo exige entra, e também o que é correção de algo já publicado e barata. O resto vai para dois marcos de patch dentro do épico, como o v0.3.1/v0.3.2 da Fase 3.

| Marco | Beads | Por quê |
|---|---|---|
| **v0.5.0** (prism-0cz.13) | 0cz.1 luz, 0cz.2 Toon/Foliage/Cloth, 0cz.3 `scene` (absorve a 0cz.17), 0cz.4 pós, 0cz.5 `SurfaceMaterial2d`, 0cz.6 `SpriteSurface`, 0cz.10 `prism_vfx` v1, 0cz.12 demos; correções 0cz.31 (aviso no arranque), 0cz.28 (`*` depois do reload), 0cz.29 (Buffers lendo com outra aba), 0cz.23 (quarentena de material), 0cz.26 (labels do caminho instanciado); novos 0cz.34 (spike P5b) e 0cz.35 (preview 2D e com pós no `prism_test`) | As demos precisam de luz + pós + `scene` (toon), 2D + sprite (jogo 2D) e `prism_vfx` (partículas). A 0cz.31 afeta os templates novos (registro antes do load). A 0cz.26 entra porque o `prism_vfx` desenha pelo `InstancedMaterial` e a quarentena (0cz.23) e o contador de pipelines precisam dos labels dele. 0cz.28/0cz.29 são erros visíveis no inspector publicado. |
| **v0.5.1** (prism-0cz.32, novo) | 0cz.19, 0cz.20, 0cz.21, 0cz.22, 0cz.24, 0cz.25, 0cz.27, 0cz.30, 0cz.15, 0cz.16, prism-aov.43, prism-sjr.27, prism-sjr.28 | Refinam o que existe (inspector, debug, desempenho do `grass`, ruído 4D, anisotropia com a feature do Bevy). Nenhuma demo depende deles. |
| **v0.5.2** (prism-0cz.33, novo) | 0cz.7 UI, 0cz.8 decal, 0cz.9 céu, 0cz.11 mesh shaders, 0cz.14 `GpuMesh` direto no alocador | Prioridade P4 (ou experimento); C11: nada no Bevy os liga a materiais, cada um é um backend novo. A 0cz.14 vai junto do experimento de mesh shaders (os dois escrevem geometria a partir de compute). |
| **pré-v1** (prism-blr.6) | 0cz.18 (hold do pipeline em plataformas assíncronas), reparentado para o épico da Fase 7 | Já não bloqueava o 0cz.13 (decisão P5 da Fase 4); agora o pai também é o da validação Linux/Windows. |

Desafio à sugestão inicial: a sugestão tirava a 0cz.26 do v0.5.0 como "nicety do inspector". Ela fica, pelo motivo acima. O resto da sugestão foi mantido.

### 0.4 Desvios em relação à proposta

1. **`PostProcessMaterial` não é "sobre `FullscreenMaterial`"** (C3): é um executor próprio na compat. A API (`#[post(stage, ..)]`, `weight`) continua a da proposta §9.9.
2. **`SurfaceMaterial2d` não é "sobre `ExtendedMaterial2d<ColorMaterial>`"** (C7): é `impl Material2d` direto. Estender o `ColorMaterial` só traria as bindings 0–2 dele, que o `surface2d()` não usa.
3. **`SpriteSurface` é sobre `SpriteMaterial<M>`** (C8), o nome real da 0.20.1; a proposta falava em `SpriteMeshMaterial`, que é a **base** da extensão.
4. **Modelos prontos não vão para o `prism_std`** (crate de algoritmos de compute): moram no WESL do `prism_material` (`bevy_prism::shading::*`, §2.4) e são escolhidos por `#[material(model = Toon)]`.
5. **`bevy_prism::scene` em kernels** são funções puras (projeção, depth linear, posição no mundo) que recebem os bindings `#[view]`/`#[view(depth)]` do kernel como argumento; o WGSL aceita texturas como parâmetro. Os nomes dos bindings de kernel são do usuário (`prism_generated::<kernel>::depth`), então não dá para o módulo lê-los sozinho.
6. **UI, decal, céu e mesh shaders** saem da Fase 5 principal (v0.5.2, §0.3).

## 1. Regras gerais (as mesmas das Fases 1–4, mais estas)

- **Crates da Fase 5:** `prism_material` (modelo `Custom`, modelos prontos, `SurfaceMaterial2d`, `SpriteSurface`, `PostProcessMaterial` no lado do derive e do WESL), `prism_macros` (atributos novos), `prism_bevy_compat` (módulos novos `post` e `material2d`; templates `light.wesl.in`, `fragment2d.wesl.in`, `sprite.wesl.in`, `post.wesl.in`; `light_std.wesl`, `scene.wesl` completo), `prism_vfx` (crate nova de verdade), `prism_test` (preview 2D e com pós), `prism_asset` (0cz.31, 0cz.28), `prism_inspector_core`/`prism_inspector` (0cz.26, 0cz.28, 0cz.29), `prism_gpu` (0cz.23), `bevy_prism` (umbrella, features, exemplos).
- **Fronteira (`tests/boundary.rs`, prefixos novos só na compat):** `bevy::core_pipeline::{FullscreenShader, prepass::ViewPrepassTextures, tonemapping::tonemapping, Core3dSystems, Core2dSystems, schedule}`, `bevy::render::view::{ViewTarget, ViewUniforms, ViewUniformOffset, ViewDepthStencilTexture}`, `bevy::render::renderer::{RenderContext, ViewQuery}`, `bevy::sprite_render::{Material2d, Material2dKey, Material2dPipeline, MaterialExtension2d, AlphaMode2d, Material2dPlugin, SpriteMaterialPlugin}`. A API pública de componentes (`Sprite`, `SpriteMaterial`, `Mesh2d`, `MeshMaterial2d`, `Camera2d`, `ScreenSpaceTransmission`, `DepthPrepass`/`NormalPrepass`/`MotionVectorPrepass`) pode ser usada fora da compat. Todo WESL que importa `bevy_pbr::*`, `bevy_core_pipeline::*` ou `bevy_sprite_render::*` fica em `prism_bevy_compat/src/wesl/` (a verificação de `.wesl` da Fase 3 ganha o `bevy_sprite_render`).
- **`prism_vfx` é dogfooding:** só depende de crates públicas do Prism (`prism_compute`, `prism_gpu`, `prism_std`, `prism_instances`, `prism_material`), **nunca** da compat; um teste de fronteira próprio confere o `Cargo.toml` e os `use`.
- **Features (cargo) do `bevy_prism`:** `2d` (nova: `bevy/bevy_sprite` + `bevy/bevy_sprite_render` + as features `2d` de `prism_material`/`prism_bevy_compat`; sem ela, nada de 2D é compilado e o build 3D não muda); `vfx` (nova: o `prism_vfx`; padrão ligada, porque só usa compute + instâncias). O pós e a luz não têm feature (vêm com o `prism_material`).
- **Recovery:** como antes, nenhum handle de GPU entre frames. As bind groups do pós são recriadas por frame (spike P5) ou guardadas por `TextureViewId` (o `PostProcessBindGroupCache` do Bevy), nunca fora do render world.
- **Disco:** `CARGO_INCREMENTAL=0`, nunca `cargo clean`, parar com menos de 3 GB livres, sem commits de spikes. O `target/` do workspace passa de 58 GB: ligar a feature `2d` acrescenta uma segunda árvore do `bevy_internal`; se faltar espaço, apagar `target/debug` (com o aviso do hook), nunca o `target/spikes*` de uma leva em curso. Testes de GPU imprimem `SKIP` sem adapter.
- **Idioma:** rustdoc, WESL e UI em português; identificadores em inglês.
- **Arquivos do autor:** `crates/bevy_prism/examples/n_body*.rs`, `crates/bevy_prism/assets/shaders/n_body*.wesl`, `website/` e `.obsidian/` não são do Prism: nunca formatar, stagear nem commitar; o `check.sh` roda como nas levas 3–5 da Fase 4 (só o código versionado) enquanto eles não compilarem.
- `./scripts/check.sh` (ou os mesmos passos sobre o código versionado) verde no fim de cada leva, sem feature, com `debug`, com `inspector` e com `2d`.

## 2. Luz customizada (`light@1`) e modelos prontos

### 2.1 Contrato `bevy_prism::light@1`

Registrado como `embedded://bevy_prism/light.wesl` pelo `prism_material`. **Não** importa nada do Bevy (como o `surface@1`). Consolida o spike D (`docs/spikes/spike-d-light.md` Q3) com o ambiente.

```wesl
// bevy_prism::light — contrato light@1
const LIGHT_CONTRACT_VERSION: u32 = 1u;
const LIGHT_KIND_DIRECTIONAL: u32 = 0u;
const LIGHT_KIND_POINT: u32 = 1u;
const LIGHT_KIND_SPOT: u32 = 2u;
const LIGHT_KIND_RECT: u32 = 3u;

struct LightInput {
    kind: u32,
    index: u32,                 // opaco: índice nos buffers do Bevy (só para os helpers do light_std)
    L: vec3<f32>,               // direção para a luz (rect: para o centro do retângulo)
    radiance: vec3<f32>,        // cor × intensidade × atenuação (× cone no spot), antes da exposição
    shadow: f32,                // visibilidade [0,1] do shadow map (× contact shadows, × directional_shadow_factor)
    N: vec3<f32>, V: vec3<f32>, world_position: vec3<f32>,
}

struct AmbientInput {
    N: vec3<f32>, V: vec3<f32>, world_position: vec3<f32>,
    diffuse_occlusion: vec3<f32>, specular_occlusion: f32,   // occlusion do Surface × SSAO (já combinados como no Bevy)
    screen_uv: vec2<f32>,
}

// Funções do usuário (no mesmo módulo do surface()), com #[material(model = Custom)]:
fn light(l: LightInput, s: Surface) -> vec3<f32>;      // obrigatória: radiância refletida por esta luz
fn ambient(a: AmbientInput, s: Surface) -> vec3<f32>;  // opcional: sem ela, light_std::standard_ambient
```

- **A sombra vai crua para o usuário** (spike D, Q4: o toon binariza `l.shadow`).
- **Exposição, emissivo, neblina, tonemapping e OIT** continuam com o template: `cor = view.exposure × (Σ light + ambient) + emissive × mix(1, exposure, emissive.a)`, depois `main_pass_post_lighting_processing` (`pbr_functions.wesl:821-863`, `:978-1010`). As unidades são as do `StandardMaterial`.
- **Rect lights:** `kind = LIGHT_KIND_RECT`, `L`/`radiance` aproximados pelo centro do retângulo (o Bevy integra por LTC, `pbr_lighting.wesl:1042`); `light_std::standard` usa o LTC exato pelo `index`. A aproximação é **não verificada** e fica documentada.
- **Compatibilidade:** mesma política do `surface@1` (`docs/phase-3-design.md` §2.4): campos novos com default num v1.x; criar `LightInput` só pelo template. `docs/surface-contract.md` ganha a seção `light@1`.

### 2.2 Helpers `bevy_prism::light_std` (lado compat)

`prism_bevy_compat/src/wesl/light_std.wesl` (importa `bevy_pbr`; o usuário só o chama):

```wesl
fn standard(l: LightInput, s: Surface) -> vec3<f32>;            // BRDF do StandardMaterial para uma luz (com l.shadow); rect por LTC
fn standard_ambient(a: AmbientInput, s: Surface) -> vec3<f32>;  // o indireto do apply_pbr_lighting: irradiance volume, env map (+ SSR), ambiente
fn lambert(l: LightInput, s: Surface) -> vec3<f32>;             // difuso puro
fn half_lambert(l: LightInput, s: Surface) -> vec3<f32>;
fn specular_ggx(l: LightInput, s: Surface) -> vec3<f32>;        // só o lóbulo especular do standard
fn fresnel_schlick(f0: vec3<f32>, VdotH: f32) -> vec3<f32>;
```

`standard_ambient` é a cópia do bloco `pbr_functions.wesl:683-760` (lightmap fora, §2.3), com a mesma prioridade "lightmap > irradiance volume > env map". O critério da P5b (prism-0cz.34) é `light = standard` + `ambient = standard_ambient` = `StandardMaterial` em ≤ 1/255.

### 2.3 Codegen do modelo `Custom`

```rust
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/toon_rock.wesl", model = Custom)]
struct ToonRock { #[param] tint: LinearRgba, #[param(range = 1.0..=5.0)] bands: f32 }
```

- **Onde vive o loop:** no template gerado por material (o WESL não tem ponteiro de função; spike D Q1). `prism_bevy_compat/src/wesl/templates/light.wesl.in` gera `prism_gen/<nome>_light.wesl` com `fn custom_lighting(p: PbrInput, s: Surface) -> vec4<f32>`: os laços pontual/spot (clusters), direcional e rect, com sombras e contact shadows (`CONTACT_SHADOWS && DEPTH_PREPASS`, cópia de `pbr_functions.wesl:288-323`), chamando `{{LIGHT_FN}}(l, s)` por luz e `{{AMBIENT_FN}}(a, s)` uma vez. `{{LIGHT_FN}}` = `package::<módulo>::light` no `Custom`, `bevy_prism::shading::toon::light` no `Toon` etc.
- **Fragment:** o `fragment.wesl.in` troca `apply_pbr_lighting(pbr_input)` por `custom_lighting(pbr_input, s)` numa seção `{{#CUSTOM_LIGHT}}`. O resto (alpha discard, decals, OIT, debug) fica igual.
- **Reflection** (como o `vertex()`, `SurfaceHooks`): `light` obrigatória com a assinatura exata; `ambient` opcional; erros com arquivo:linha e "você quis dizer".
- **Restrições v0.5 (erro de compilação do derive):** `model = Custom` (e os prontos) **força `render_method = Forward`** (o pass de luz do deferred é do Bevy); com `features(clearcoat | anisotropy | transmission | subsurface)` é erro ("model = Custom não suporta …"); meshes com `Lightmap` usam o mesmo loop sem o `enable_diffuse` por luz (documentado). Prepass, sombras e o caminho instanciado (`GpuInstances`) não mudam: o template instanciado usa o mesmo `fragment.wesl.in`.
- **Custo:** o loop é o mesmo do Bevy; a variante `Custom` é um pipeline por material como hoje.
- **Quantização depois da soma** (`fn resolve(acc, s)`, ideia do spike D): fora do v1 (pergunta P3, §8.1).

### 2.4 Modelos prontos (`bevy_prism::shading`)

`model = Toon | Foliage | Cloth` = `Custom` com `light()`/`ambient()` do módulo `bevy_prism::shading::<modelo>` (WESL em `prism_material/src/wesl/shading/`, sem import do Bevy). Parâmetros por fragmento em `Surface.custom` (o campo do contrato já reservado para isso, `docs/phase-3-design.md` §2.1):

| Modelo | `light()` | `ambient()` | `Surface.custom` |
|---|---|---|---|
| `Toon` | difuso em `bands` degraus com aresta suavizada por `fwidth`, sombra binarizada (`step(0,5, l.shadow)`), highlight duro, rim na direcional | `standard_ambient` com a cor quantizada em 2 níveis | `x` = bandas (padrão 3), `y` = tamanho do highlight, `z` = força do rim, `w` = suavidade da aresta |
| `Foliage` | wrap lighting (`(N·L + w)/(1 + w)`) + translucidez por trás (`saturate(-N·L)` × `base_color` × `thickness`) com a sombra | `standard_ambient` | `x` = wrap, `y` = translucidez, `z` = força do especular |
| `Cloth` | Charlie sheen (Estevez & Kulla) + Lambert, visibilidade de Neubelt; o Bevy 0.20.1 não tem sheen (busca por `sheen` em `bevy_pbr`: nada) | `standard_ambient` + termo de sheen aproximado | `rgb` = cor do sheen, `w` = rugosidade do sheen |

Sem `Surface.custom` escrito (zero), cada modelo usa os padrões da tabela. **Critério (prism-0cz.2):** golden de cada um na `SpheresRow` (direcional + pontual com sombra), BRDFs avaliadas por um kernel de teste contra a mesma conta na CPU em 64 direções (≤ 1e-4), exemplo `shading_models`.

## 3. Cena e pós-processamento

### 3.1 `bevy_prism::scene` completo (prism-0cz.3, absorve a 0cz.17)

`prism_bevy_compat/src/wesl/scene.wesl` cresce a partir do módulo mínimo da água (`has_scene_depth`, `scene_depth_linear`, `fragment_depth_linear`). Três "backends" pelo def do pipeline; a mesma API para o usuário:

| Função | Material (main pass) | Pós (`PRISM_POST`) | Fallback |
|---|---|---|---|
| `has_depth()`, `depth_raw(frag)`, `depth_linear(frag)` | `prepass_utils::prepass_depth` (exige `DepthPrepass`, `prepass = false` no material, sem MSAA) | binding de depth do pós | `SCENE_DEPTH_NONE` (1e9) |
| `fragment_depth_linear(frag)` | `frag.z` → view z | — | 0 |
| `has_normal()`, `normal(frag)` (mundo) | `prepass_utils::prepass_normal` (`NormalPrepass`) | binding de normal do pós | `(0, 0, 0)` |
| `has_motion()`, `motion(frag)` (uv/frame) | `prepass_utils::prepass_motion_vector` | binding de motion do pós | `(0, 0)` |
| `has_color()`, `color(uv)` | `view_transmission_texture` (C6; `#[material(reads_scene_color)]` + `ScreenSpaceTransmission`) | a textura de origem do pós | `(0, 0, 0)` |
| `world_position(frag)` | `view.world_from_clip` × (ndc, depth) | `view` do pós | posição no plano distante |
| `screen_uv(frag)` | `(frag.xy − viewport.xy) / viewport.zw` | idem | — |

- `#[material(reads_scene_color)]` liga `reads_view_transmission_texture()` (o material vai para a `Transmissive3d`, `material.rs:1744-1750`) e, como a água, deve desligar o prepass do material (senão a depth lida é a dele). O derive avisa quando `reads_scene_color` e `prepass = true` estão juntos.
- **Kernels (funções puras, §0.4 item 5):** `scene::math::{ndc_from_uv, uv_from_ndc, linear_depth(ndc_z, near), world_position(world_from_clip, uv, ndc_z), project(clip_from_world, p) -> vec3}`. O `particles::collide` e o `prism_vfx` (§5.3) passam a usá-las com o `view` e a `depth` do `#[view]`.
- O guia `docs/guide/materials.md` §10 é reescrito para o módulo completo.

### 3.2 `PostProcessMaterial`: API

```rust
#[derive(PostProcessMaterial, Component, Clone)]
#[post(shader = "post/outline.wesl", stage = BeforeTonemap, reads(depth, normal))]
struct Outline {
    #[param] color: LinearRgba,
    #[param(range = 0.5..=4.0)] thickness: f32,
    #[param] depth_threshold: f32,
    #[texture] paper: Option<Handle<Image>>,      // None → @if(HAS_PAPER) = false
    #[variant] use_normals: bool,
}
app.add_post_process_material::<Outline>();
commands.spawn((Camera3d::default(), DepthPrepass, NormalPrepass, Msaa::Off,
                Outline { .. }, PostWeight(1.0), PostOrder(10)));
```

```wesl
// assets/post/outline.wesl
import bevy_prism::post::PostInput;
import bevy_prism::scene;
import prism_generated::outline;

fn post(in: PostInput) -> vec4<f32> {               // in.uv, in.frag_coord, in.color (= scene::color(in.uv)), in.time
    let d = scene::depth_linear(in.frag_coord);
    // ... 4 vizinhos, scene::normal(..) se USE_NORMALS
    return select(in.color, outline::params.color, edge);
}
```

- **Por câmera, como componente** (como o `Bloom` e o `FullscreenMaterial`), não asset: os parâmetros mudam por câmera. `Handle<Image>` é permitido (o componente é `Clone`, não `Copy`).
- **`stage`:** `Early` (`EarlyPostProcess`), `BeforeTonemap` (padrão; depois da pilha de efeitos do Bevy, `.after(post_processing).before(tonemapping)`), `AfterTonemap` (`.after(tonemapping).before(upscaling)`; a cor já está no espaço de saída). Vale para `Core3d` e `Core2d` (`#[post(core = 2d)]` ou os dois).
- **`reads(depth, normal, motion)`** põe os defs `PRISM_POST_DEPTH`/`_NORMAL`/`_MOTION` e as bindings; a câmera sem o prepass correspondente: o efeito é pulado com um aviso por câmera (não quebra o frame). `reads(..)` com `Msaa` ≠ `Off`: aviso e pulado na v0.5 (a variante multisampled fica para depois; pergunta P4).
- **`PostWeight(f32)`** (componente opcional, padrão 1): o template devolve `mix(in.color, post(in), weight)`; 0 = sem efeito (e o sistema nem desenha). **`PostOrder(i32)`**: a ordem entre efeitos Prism do mesmo estágio na mesma câmera (empate: nome do tipo).
- **Inspector e `.mat.ron`:** fora da v0.5 (pergunta P5).

### 3.3 Executor (compat, `prism_bevy_compat::post`)

- **Um sistema por estágio** (`Core3d`/`Core2d`), não um por tipo: `post_executor::<Stage>` com `ViewQuery<(&ViewTarget, Option<&ViewPrepassTextures>, &ViewUniformOffset, &PrismPostStack)>`; o `PrismPostStack` (extraído) lista os efeitos da câmera em ordem (`PostOrder`), cada um com o pipeline especializado, a bind group do material e o peso. Os efeitos rodam em sequência, cada um com `post_process_write()` (ping-pong do `ViewTarget`, C3/C4).
- **Grupos:** `@group(0)` = do Prism para a view: textura de origem, sampler linear, `view` (uniform dinâmico do `ViewUniforms`), `globals`, e as texturas do prepass pedidas (depth `texture_depth_2d`, normal/motion `texture_2d` não filtrável), como no spike P5 (a). `@group(1)` = o material (o `AsBindGroup` gerado pelo derive, mesma geração do surface: uniform `params` + texturas + `#[storage]` + globals).
- **Pipeline:** um `SpecializedRenderPipelines` por tipo, chave = (formato do alvo, defs de `reads`, HDR, variantes). Label `prism_post_<nome>` (atribuição de erros, contador de pipelines, inspector).
- **Template:** `post.wesl.in` → `prism_gen/<nome>_post.wesl` com o `@fragment` que monta o `PostInput`, chama `{{USER_MODULE}}::post(in)` e aplica o peso; `fullscreen_vertex_shader` do Bevy no vertex.
- **Profundidade principal × prepass:** o pós lê a depth **do prepass** (`ViewPrepassTextures`), não a `ViewDepthStencilTexture` (que exigiria `TEXTURE_BINDING` nos usos da depth da câmera, C4). Documentado: `reads(depth)` exige `DepthPrepass`.
- **Grafo do Prism:** um `PostProcessMaterial` com `#[storage]` (ex.: histograma de um job) é um `GpuConsumer` no estágio `AfterMainPass`, como um material (Fase 3 §3.7).

### 3.4 Exemplos de pós da v0.5

- `outline` (depth + normal, para a demo toon) e `vignette` (escrita pelo usuário, com a mesma fórmula da `Vignette` do Bevy em `bevy_post_process/effect_stack/vignette.wesl`, para o teste diferencial).
- Um efeito 2D (`pixelate` ou `crt`) no `sprite_game` (§4.4), para provar o `Core2d`.

### 3.5 Critérios (prism-0cz.3, prism-0cz.4)

- `post_vignette_matches_bevy`: vinheta Prism (`AfterTonemap` desligado; `BeforeTonemap` sobre a cena do preview) = `Vignette` do Bevy com os mesmos parâmetros, ≤ 1/255 (a ordem dentro do `PostProcess` difere só no que o Bevy faz depois dela).
- `post_outline_edges`: a contagem e a posição das bordas sobre a cena `SpheresRow` com `DepthPrepass` + `NormalPrepass` (golden) e controle sem o efeito (0 pixels de borda), como no spike P5 (a).
- `post_weight_zero` = sem efeito, 0/255; `post_order` (dois efeitos não comutativos: ordem A,B ≠ B,A, e cada uma igual ao golden).
- `post_core2d`: um efeito numa `Camera2d` (feature `2d`).
- `scene_*`: cada função contra a CPU (depth linear e `world_position` de uma esfera ≤ 1e-4 em m; normal ≤ 1e-3; motion de um quad movido conhecido), em material **e** em pós; `scene_color_water`: água com `reads_scene_color` + `ScreenSpaceTransmission` mostra a boia distorcida (golden) e o controle sem o componente difere (é o diferencial que a Fase 3 deixou pendente).

## 4. 2D: `SurfaceMaterial2d` e `SpriteSurface` (feature `2d`)

### 4.1 Contrato `bevy_prism::surface2d@1`

```wesl
struct Surface2dInput {
    world_position: vec2<f32>, uv: vec2<f32>, color: vec4<f32>,   // cor de vértice (1,1,1,1 sem)
    screen_uv: vec2<f32>, frag_coord: vec4<f32>,
    instance_index: u32, tag: u32, time: f32,
}
struct Surface2d { color: vec3<f32>, alpha: f32, emissive: vec3<f32>, custom: vec4<f32> }
fn default_surface2d() -> Surface2d;           // branco opaco
fn surface2d(in: Surface2dInput) -> Surface2d; // do usuário
// opcional, como no 3D: fn vertex2d(in: Vertex2dInput) -> Vertex2dOut (mundo 2D), Varyings
```

Sem luz (C7: o 2D do Bevy não tem luzes); `emissive` só soma (útil com bloom 2D). Saída = `vec4(color + emissive, alpha)`, com o tonemapping/sRGB do `mesh2d` quando o def pede (`TONEMAP_IN_SHADER`, como no `sprite_material.wesl`).

### 4.2 `SurfaceMaterial2d`

```rust
#[derive(SurfaceMaterial2d, Asset, TypePath, Clone)]
#[material2d(shader = "materials/water2d.wesl", blend = AlphaBlend)]
struct Water2d { #[param] tint: LinearRgba, #[texture] noise: Handle<Image>, #[variant] foam: bool }
app.add_surface_material_2d::<Water2d>();
commands.spawn((Mesh2d(quad), MeshMaterial2d(mats.add(Water2d { .. }))));
```

- O derive gera `impl Material2d` (C7) + o struct-sombra `AsBindGroup` no `@group(2)` (mesma geração do 3D, com `MATERIAL_BIND_GROUP`), `bind_group_data` com as variantes e o `specialize` (defs, `cull`, blend → `AlphaMode2d`: `Opaque`, `Mask(c)`, `Blend`).
- `#[instance]` pelo `MeshTag` (`mesh2d::functions::get_tag`), `MaterialGlobals`, `#[storage]` (grafo da GPU) e `MatFields` (inspector, `.mat.ron`) como no 3D. **Fora da v0.5:** `DynamicSurfaceMaterial` 2D, debug/inspetor de pixel no 2D (o template não tem o bloco `PRISM_DEBUG`; pergunta P6).
- Templates: `vertex2d.wesl.in` (ou o vertex do `mesh2d` sem hook) e `fragment2d.wesl.in` em `prism_bevy_compat/src/wesl/templates/`.

### 4.3 `SpriteSurface`

```rust
#[derive(SpriteSurface, Asset, TypePath, Clone)]
#[sprite(shader = "sprites/dissolve.wesl")]
struct Dissolve { #[param] amount: f32, #[param] edge: LinearRgba, #[texture] noise: Handle<Image> }
app.add_sprite_surface::<Dissolve>();         // = SpriteMaterialPlugin::<Dissolve> (C8) + registro do Prism
commands.spawn((Sprite::from_image(img), SpriteMaterial(dissolves.add(Dissolve { .. }))));
```

```wesl
import bevy_prism::sprite::{SpriteInput, sprite_texture, sprite_final};   // envolve sample_sprite_texture/get_final_color
import prism_generated::dissolve;
fn sprite(in: SpriteInput) -> vec4<f32> {
    let n = textureSample(dissolve::noise, dissolve::noise_sampler, in.uv).r;
    if n < dissolve::params.amount { discard; }
    return sprite_final(in, sprite_texture(in));       // atlas, flip, slicing, tint e alpha do Sprite
}
```

- O derive gera `impl MaterialExtension2d` com **todas** as bindings a partir de 100 (C8; o Bevy usa 0–2 e 10). `bevy_prism::sprite` (compat) reexporta as funções do `bevy_sprite_render::sprite_mesh::functions` com o `instance_index` embutido no `SpriteInput`.
- O cache do Bevy cria um `SpriteExt<M>` por combinação (imagem, atlas, cor, flip, tamanho…) × material: muitos sprites diferentes com o mesmo `SpriteSurface` são muitos assets de material (comportamento do Bevy; documentado).
- `#[variant]` passa pelo `bind_group_data` da extensão (`SpriteMaterialExtension::data`, `sprite_extended_material.rs:295-330`).

### 4.4 Critérios (prism-0cz.5, prism-0cz.6)

- `material2d_golden` (variante ligada/desligada, textura, `#[instance]` com 3 entidades e um draw), `material2d_blend` (opaco/máscara/alfa) contra a cena 2D do preview (prism-0cz.35).
- `sprite_dissolve`: como o spike P5 (b) com textura de ruído: limiar 0 = sprite inteiro, limiar 1 = nada, golden no meio; `sprite_atlas_flip`: um atlas 2×2 com `flip_x` dá o quadro esperado (as funções do Bevy continuam valendo).
- Sem a feature `2d`: `cargo tree -e features` do `bevy_prism` não tem `bevy_sprite_render` vindo do Prism, e os goldens 3D não mudam.

## 5. `prism_vfx` v1 e robustez

### 5.1 O que o `prism_vfx` reaproveita

O exemplo `particles` da Fase 2 (`crates/bevy_prism/examples/particles.rs`, 357 linhas) já faz o pipeline inteiro em código de usuário: `Simulate` (job global) → `Collide` (job `#[view]` com `#[view(depth)]` e `#[view(normal)]`, `AfterPrepass`) → `GpuCommands` com `Compact` → `Split` → `RadixSort` → `ArgsFromCount` → `Gather` indireto → `GpuInstances::indirect_at(&draw, &count, 0)` com `InstanceBlend::Alpha`. O `prism_vfx` empacota isso:

| Peça | Do Prism (API pública) |
|---|---|
| spawn/update/colisão | kernels tipados (`derive(Kernel)`), `#[view]`/`#[view(depth)]` (Fase 2), `scene::math` (§3.1) |
| vivas, sort, args | `prism_std::{Compact, RadixSort + SortScratch, ArgsFromCount, ExclusiveSum}` (`prism_std/src/{compact,sort,indirect,scan}.rs`) |
| ordem na GPU | `ComputeSequence`/`GpuCommands` + o grafo por recurso (estágios inferidos) |
| desenho | `GpuInstances::indirect_at` + **`InstancedMaterial`** com um `SurfaceMaterial` (`prism_instances/src/surface.rs:113`), não o shader próprio do exemplo: o `vertex()` faz o billboard e o `surface()` a cor (dogfooding do caminho instanciado; fase `Transparent3d`, ordenada pela GPU) |
| leitura na CPU | `CpuMirror` (contagens para os testes e o inspector) |

### 5.2 API

```rust
#[derive(VfxModule, Asset, TypePath, Clone)]
#[vfx(shader = "vfx/sparks.wesl", capacity = 65_536, collide = Depth)]
struct Sparks { #[param] gravity: Vec3, #[param] drag: f32, #[param] bounce: f32 }

commands.spawn((
    ParticleEffect::new(effects.add(Sparks { .. }))
        .spawn_rate(2_000.0)                                  // ou .burst(500) / .on_death_of(parent, n)
        .render(VfxRender::Billboard { material: spark_mat }) // um SurfaceMaterial (Unlit, Additive/AlphaBlend)
        .sort(VfxSort::BackToFront),                          // None para aditivo
    Transform::from_xyz(0.0, 1.0, 0.0),
));
```

```wesl
// assets/vfx/sparks.wesl
import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, random3};
import prism_generated::sparks;
fn spawn(in: SpawnInput) -> Particle { var p = in.particle; p.vel = random3(in.seed) * 4.0; p.life = 1.5; return p; }
fn update(in: UpdateInput, p: Particle) -> Particle { var q = p; q.vel += sparks::params.gravity * in.dt; return q; }
```

- `Particle` fixo na v1 (`pos`, `age`, `vel`, `life`, `color: vec4`, `size`, `custom: vec4`), um `GpuType` do `prism_vfx`; atributos do usuário em `custom`.
- **Pipeline por efeito** (uma `ComputeSequence` gerada por tipo): `spawn` (indireto, a partir do contador de nascimentos) → `update` (+ colisão por view se `collide = Depth`: o mesmo kernel `#[view]` do `particles`) → marca vivas e eventos → `Compact` → (`RadixSort` por profundidade se `BackToFront`) → `ArgsFromCount` → desenho.
- **Sub-emissores (fogos):** `on_death_of(parent, n)`: o `update` do pai faz `append` (contador atômico) da posição/velocidade de cada morte num buffer de eventos; o `spawn` do filho lê `n` partículas por evento por dispatch indireto (`ArgsFromCount` sobre o contador). Tudo no mesmo frame, ordenado pelo grafo (o filho lê o buffer que o pai escreve).
- **Escopo:** sem trilhas/ribbons, sem malhas por partícula, sem LOD por distância, sem física entre partículas na v1.

### 5.3 Critérios (prism-0cz.10)

- `vfx_spawn_count`: taxa × tempo = vivas (CpuMirror, ±1 frame); `vfx_burst_death`: um burst de N morre em `life` e o contador volta a 0.
- `vfx_sub_emitter`: cada morte do pai gera `n` filhos no frame seguinte (contagem exata).
- `vfx_sort`: nenhuma inversão de profundidade na lista desenhada (como a verificação do `particles`).
- `vfx_collide_depth`: 0 partículas atravessando o chão visto (a `tunnel` do `particles`).
- `particles` reescrito sobre o `prism_vfx`: mesmas verificações PASS e linhas de Rust do exemplo ≤ metade das 357 atuais.
- Fronteira: `prism_vfx` sem `prism_bevy_compat` no `Cargo.toml` nem nos `use`.

### 5.4 Labels do caminho instanciado (prism-0cz.26)

O `InstancedMaterial` passa a pôr `prism_material_<nome>_instanced_<main|prepass|deferred>` nos descritores (`prism_bevy_compat/src/instanced_material.rs`). Assim o painel Materials do `grass` lista os passes, o contador `+N/+0` vale para o `prism_vfx` e a quarentena (§5.6) acha o dono. **Critério:** o roteiro do `grass` (`PRISM_INSPECTOR_CHECK=1`) exige os passes do `Grass` com estado `Ok`.

### 5.5 Inspector: `*` depois do reload e Buffers com outra aba (prism-0cz.28, prism-0cz.29)

- **0cz.28:** o `InspectorState.unsaved` é limpo quando um `AssetEvent::Modified` de um material vem de um load (o `LoadLog` do hot reload, Fase 4 leva 2) e o valor em memória volta a ser o do arquivo (mesma comparação do save, `MatSnapshot`). Teste `inspector_core_unsaved_cleared_on_reload`.
- **0cz.29:** `panels::buffers::update` só pede `ReadBuffer` com a aba Buffers visível; a troca de aba manda `StopReadBuffer`. Teste: com a aba Materials, zero leituras por 30 frames; o roteiro do `grass` continua PASS.

### 5.6 Quarentena de material (prism-0cz.23)

- **Fontes atribuíveis:** (1) erro de `create_render_pipeline` (C10) com o label `prism_material_<nome>_<pass>` ou `prism_post_<nome>` na descrição; (2) pipeline Prism em `CachedPipelineState::Err` (já lido pelo tap de pipelines). Erros de passe sem label continuam "sem dono" (política da Fase 2).
- **Ação (só com a feature `debug`, como a de job):** o handler devolve `Ignore`; as entidades com o material trocam para o `ErrorMaterial` (xadrez magenta, Unlit, `prism_material`) pela `MaterialSwaps` (troca no `Update`, Fase 4 sjr.24); o próximo `Modified` do material ou do módulo do usuário desfaz a troca. Pós em quarentena = efeito desligado na câmera. O painel Errors mostra "quarentena" e o botão "voltar".
- **Teste `material_quarantine`:** um material de teste cujo `specialize` (hook do usuário) declara um alvo de cor a mais que o fragment não escreve — o naga aceita, o wgpu recusa na criação do pipeline; espera-se o `ErrorEntry` com dono `prism_material_<nome>`, as entidades em xadrez, app vivo por 30 frames, e a correção (hot reload do módulo) devolvendo o material. **Não verificado:** que a descrição traga o label; se não trouxer, o plano B é o estado `Err` do pipeline do mesmo label (fonte 2), que já é determinístico.

### 5.7 Aviso de import no arranque (prism-0cz.31)

`prism_asset::dynamic::register_def` (`crates/prism_asset/src/dynamic.rs:791-850`) insere os templates no `Assets<Shader>` mesmo quando o `.wesl` do usuário ainda não carregou; o `ShaderCache` do Bevy loga "unresolved import" até ele chegar. Correção: guardar a spec num `PendingTemplates` e inserir os templates quando o módulo do usuário estiver em `Assets<Shader>` (o `sync_vertex_hooks` já reage a esse load). O mesmo vale para os templates novos (luz, 2D, sprite, pós): todos passam por esse caminho. **Teste:** captura do log (`tracing` com um layer de teste) no `material_lab` reduzido e nos testes do dinâmico e de um tipado: nenhum "unresolved import" nos 60 primeiros frames.

## 6. Testes

### 6.1 Preview 2D e com pós (prism-0cz.35)

- `GpuTestContext::render_preview_2d(scene: PreviewScene2d, spawn)` com `PreviewScene2d::{Quad, SpriteRow, Atlas}` numa `Camera2d` offscreen (128×128 ou 256×256, `Tonemapping::None`, `Msaa::Off`), feature `2d` do `prism_test`.
- `PreviewSettings::post(..)`: insere componentes de pós na câmera do preview; `PreviewSettings::prepass` ganha `motion`.
- Goldens em `crates/<crate>/tests/golden/apple_m4_pro_metal/`, `PRISM_UPDATE_GOLDEN=1` como antes.

### 6.2 Tolerâncias

| Teste | Tolerância |
|---|---|
| `Custom(standard)` vs `StandardMaterial` (P5b, §2.2) | ≤ 1/255, 0 px > 2 (a do spike D) |
| vinheta Prism vs `Vignette` do Bevy | ≤ 1/255 |
| goldens novos (modelos, pós, 2D, sprite, vfx) | `Exact` em reexecução |
| `scene` contra a CPU | 1e-4 (depth, posição), 1e-3 (normal 10 bits do prepass) |
| BRDFs dos modelos prontos contra a CPU | 1e-4 |

### 6.3 Exemplos e roteiros

Exemplos novos com `PRISM_EXIT_AFTER` → PASS/FAIL e capturas offscreen (`docs/img/phase-5/`): `shading_models`, `post_effects`, `material2d`, `vfx` e as demos (§7, leva 6). O `particles` passa a usar o `prism_vfx` (§5.3).

## 7. Levas de implementação

Princípio (o mesmo das Fases 3–4): donos por **crate/arquivo**; arquivos partilhados (`lib.rs`, `plugin.rs`, `Cargo.toml`) recebem uma linha por dono, combinada no fim da leva. **Um agente por vez** (pedido do autor): a coluna "Agente" é a ordem dentro da leva, não paralelismo. A ordem segue risco: o spike de luz e a infraestrutura de teste primeiro; 2D e pós não dependem da luz.

| Leva | Agente | Beads | Arquivos (dono) | Depende de |
|---|---|---|---|---|
| **1** | Spike P5b | prism-0cz.34 | `spikes/` local (não versionado) → resultado nesta doc | — |
| 1 | Harness | prism-0cz.35 | `prism_test/src/{preview.rs, preview2d.rs}` | — |
| 1 | Correções | prism-0cz.31, prism-0cz.28, prism-0cz.29, prism-0cz.26 | `prism_asset/src/dynamic.rs`, `prism_material/src/codegen/mod.rs`; `prism_inspector_core/src/{model.rs, refresh.rs}`; `prism_inspector/src/panels/buffers.rs`; `prism_bevy_compat/src/instanced_material.rs` | — |
| 1 | `scene` | prism-0cz.3 (backend de material + `scene::math`) | `prism_bevy_compat/src/wesl/scene.wesl`; `prism_macros` (`reads_scene_color`); testes `prism_material/tests/scene_*.rs` | Harness |
| **2** | Luz | prism-0cz.1 | `prism_material/src/wesl/light.wesl`; `prism_bevy_compat/src/wesl/{light_std.wesl, templates/light.wesl.in, templates/fragment.wesl.in}`; `prism_material/src/{codegen, material.rs, specialize.rs}`; `prism_macros/src/surface_material.rs`; `docs/surface-contract.md` | P5b |
| 2 | Modelos | prism-0cz.2 | `prism_material/src/wesl/shading/{toon,foliage,cloth}.wesl`; exemplo `shading_models` | Luz |
| **3** | Pós | prism-0cz.4 (+ backend de pós da 0cz.3) | `prism_bevy_compat/src/post.rs` + `wesl/templates/post.wesl.in`; `prism_material/src/post.rs`; `prism_macros/src/post_material.rs`; exemplo `post_effects` | Leva 1 (`scene`, harness) |
| **4** | 2D | prism-0cz.5 | `prism_bevy_compat/src/material2d.rs` + `wesl/templates/{vertex2d,fragment2d}.wesl.in`; `prism_material/src/{material2d.rs, wesl/surface2d.wesl}`; `prism_macros/src/surface_material_2d.rs`; feature `2d`; exemplo `material2d` | Harness |
| 4 | Sprite | prism-0cz.6 | `prism_bevy_compat/src/wesl/{sprite.wesl, templates/sprite.wesl.in}`; `prism_material/src/sprite.rs`; `prism_macros/src/sprite_surface.rs` | 2D |
| **5** | VFX | prism-0cz.10 | `prism_vfx/src/*` + `wesl/vfx.wesl`; `prism_macros/src/vfx_module.rs`; exemplos `vfx`, `particles` (reescrito) | `scene::math`, labels (0cz.26) |
| 5 | Quarentena | prism-0cz.23 | `prism_gpu/src/recovery.rs`; `prism_material/src/error_material.rs`; `prism_inspector_core/src/errors.rs` | labels (0cz.26) |
| **6** | Demos | prism-0cz.12 | `bevy_prism/examples/{toon_scene, sprite_game, vfx}.rs` + assets | Levas 1–5 |
| 6 | Marco | prism-0cz.13 | `CHANGELOG`, README, `docs/guide/{lighting.md, post-processing.md, 2d.md, vfx.md}` e `materials.md` §10; tag local `v0.5.0` pelo autor | tudo |

### Critérios de aceite por leva

**Leva 1 — Fundações.**
- *P5b (spike, primeiro dia):* o loop do spike D portado para os templates atuais, com `light = light_std::standard` e `ambient = light_std::standard_ambient`, = `StandardMaterial` ≤ 1/255 (0 px > 2) numa cena com direcional + pontual + spot com sombras, uma `RectLight` e `GeneratedEnvironmentMapLight` (cubemap procedural em código, `bevy_light/probe.rs:269`); controle (sombra ignorada) difere. **Plano B** se o rect ou o env map não baterem: rect lights e o indireto saem do `light()`/`ambient()` e entram pelo caminho exato do Bevy (`light_std` chamado pelo template, não pelo usuário), registrado nesta doc.
- `render_preview_2d` e o preview com pós (0cz.35): goldens novos 0/255 em reexecução; nenhum golden existente muda.
- 0cz.31: nenhum "unresolved import" nos 60 primeiros frames (dinâmico e tipado). 0cz.28 e 0cz.29 com os testes da §5.5. 0cz.26: roteiro do `grass` com os passes do `Grass`.
- `scene_*` de material (§3.5), inclusive `scene_color_water` com e sem `ScreenSpaceTransmission`.
- Os 12 exemplos PASS como na v0.4.0.

**Leva 2 — Luz.**
- `light_custom_equals_standard` (o teste da P5b, agora na suíte) e `light_ambient_user` (um `ambient()` constante muda só o indireto: com todas as luzes desligadas, cor = ambiente × exposição).
- Erros do derive: `Custom` + `features(transmission)`; `light` com assinatura errada (arquivo:linha).
- `Custom` no caminho instanciado (`GpuInstances`) = N entidades (0/255).
- Modelos: um golden por modelo + BRDF contra a CPU; `shading_models` PASS.
- Inspector: um material `Custom` aparece com o modelo e o inspetor de pixel registra o `lit` do loop próprio.

**Leva 3 — Pós.**
- Os testes da §3.5 de pós (`post_vignette_matches_bevy`, `post_outline_edges`, `post_weight_zero`, `post_order`) e `scene_*` no backend de pós.
- `post_missing_prepass`: câmera sem `NormalPrepass` com `reads(normal)`: um aviso, efeito pulado, frame normal.
- `post_effects` PASS; contador de pipelines `prism_post_*` `+0` ao mudar só parâmetros.

**Leva 4 — 2D.**
- §4.4 inteira, com e sem a feature `2d` (sem ela, os goldens 3D iguais e `bevy_sprite_render` ausente do `cargo tree` vindo do Prism).
- `material2d` PASS.

**Leva 5 — VFX e quarentena.**
- §5.3 inteira; `vfx` e `particles` PASS; o custo de GPU do `particles` (`PRISM_GPU_TIMINGS=1`) não piora mais de 10 % contra a v0.4.0.
- `material_quarantine` (§5.6) e o `gpu_error_attribution` da Fase 4 continuam PASS.

**Leva 6 — Demos e marco.**
- `toon_scene` (prism-0cz.12): personagens/objetos `model = Toon` com sombras de direcional + pontual, `Outline` + vinheta do usuário; roteiro `PRISM_EXIT_AFTER`: bordas presentes (contagem > limiar nas silhuetas conhecidas), bandas (histograma da luminância com ≤ bandas+2 picos nos objetos toon), controle sem o pós sem bordas.
- `sprite_game` (prism-0cz.12): `Camera2d`, sprites com `SpriteSurface` (dissolve ao morrer, flash ao levar dano), fundo com `SurfaceMaterial2d` animado e um pós 2D; roteiro: um inimigo dissolve em N frames (pixels do sprite → 0), o fundo muda entre capturas, o pós 2D aplicado.
- `vfx` (prism-0cz.12): fogos (sub-emissor) + faíscas com colisão; roteiro: as verificações da §5.3 num exemplo com janela.
- Marco (prism-0cz.13): regra de marcos (Desvios viram beads com marco; v0.5.1/v0.5.2 revisados), guias, CHANGELOG `[0.5.0]`, README, capturas; tag local `v0.5.0` pelo autor.

**Grafo de beads (conferido com `bd dep list`, depois das mudanças da §7.1):** 0cz.34 → 0cz.1 → 0cz.2 → 0cz.12; 0cz.35 → {0cz.4, 0cz.5}; 0cz.3 → {0cz.4, 0cz.10}; 0cz.5 → 0cz.6 → 0cz.12; 0cz.4 → 0cz.12; 0cz.10 → 0cz.12; 0cz.26 → 0cz.23; {0cz.1, .2, .3, .4, .5, .6, .10, .12, .23, .26, .28, .29, .31, .34, .35} → 0cz.13 → 0cz.32 (v0.5.1) → 0cz.33 (v0.5.2). As levas respeitam essas arestas.

### 7.1 Mudanças nos beads feitas com este desenho

- **Fechado como duplicado:** prism-0cz.17 (→ prism-0cz.3, que recebeu o critério de água/vidro com cor e normal da cena).
- **Novos (filhos de prism-0cz):** prism-0cz.32 (marco v0.5.1), prism-0cz.33 (marco v0.5.2), prism-0cz.34 (spike P5b, v0.5.0), prism-0cz.35 (preview 2D e com pós, v0.5.0).
- **Marco v0.5.0 (`bd dep list prism-0cz.13`):** 0cz.1, .2, .3, .4, .5, .6, .10, .12, .23, .26, .28, .29, .31, .34, .35. Saíram dele: 0cz.7, .8, .9, .11 (→ v0.5.2).
- **Marco v0.5.1 (depende do 0cz.13):** 0cz.15, .16, .19, .20, .21, .22, .24, .25, .27, .30, prism-aov.43, prism-sjr.27, prism-sjr.28.
- **Marco v0.5.2 (depende do 0cz.32):** 0cz.7, .8, .9, .11, .14.
- **Reparentado:** prism-0cz.18 → prism-blr (bloqueia o prism-blr.6; não bloqueia o 0cz.13).
- **Arestas novas:** 0cz.1 ← 0cz.34; 0cz.4 ← 0cz.35; 0cz.5 ← 0cz.35; 0cz.23 ← 0cz.26; 0cz.10 ← 0cz.3.
- **Atualizados (título/descrição/aceite apontando para esta doc):** 0cz.1, .2, .3, .4 (título: executor próprio), .5 (título: `impl Material2d` direto), .6 (título: `SpriteMaterial<M>`), .10, .12, .13, .23, .31.

## 8. Riscos e perguntas em aberto

| # | Risco / pergunta | Impacto | Recomendação |
|---|---|---|---|
| R1 | **Loop de luz copiado** (~250 linhas com o indireto) fica fora de sincronia com o `apply_pbr_lighting` a cada Bevy (C1, C2). | Alto | Golden `light_custom_equals_standard` com spot, rect e env map como rede de segurança (prism-0cz.34); toda atualização do Bevy roda esse teste primeiro. O hook oficial continua no RFC prism-blr.4. |
| R2 | Rect lights no `light()` por aproximação no centro (§2.1). | Médio | Plano B da P5b: rect pelo caminho exato, fora do `light()`. |
| R3 | **Executor de pós próprio** (bind groups do `ViewTarget`, ping-pong, MSAA, HDR) é mais código na compat que um `FullscreenMaterial`. | Médio | Spike P5 (a) provou o caminho; usar o `PostProcessBindGroupCache` do Bevy; MSAA fora da v0.5. |
| R4 | **Feature `2d`** recompila o `bevy_internal` e dobra parte do `target/` (58 GB hoje, 19 GB livres). | Médio | Feature opt-in; testes 2D só com `--features 2d`; apagar `target/debug` antes da leva 4 se faltar disco. |
| R5 | `SpriteMaterial<M>` cria um asset de material por combinação de sprite (C8); muitos sprites distintos = muitos bind groups. | Baixo | Comportamento do Bevy; documentar e medir no `sprite_game` (contagem de `SpriteExt<M>`). |
| R6 | `prism_vfx` só com API pública pode expor lacunas (o objetivo do dogfooding). | Médio | Cada lacuna vira bead no épico certo, não um atalho pela compat; o teste de fronteira impede o atalho. |
| R7 | A descrição do erro de `create_render_pipeline` pode não trazer o label (C10, não verificado). | Baixo | Plano B: estado `Err` do pipeline (§5.6). |
| R8 | `Custom` força `Forward`: uma cena deferred com materiais toon mistura caminhos. | Baixo | Igual ao que o Bevy faz com transmissão; documentado no guia. |
| R9 | Escopo da Fase 5 ainda grande (15 beads, 6 levas). | Médio | Cortes possíveis sem perder as demos, nesta ordem: `Cloth` e `Foliage` (só o `Toon` é da demo) → `Core2d` no pós → sub-emissores (fogos viram dois emissores independentes). Qualquer corte vira desvio com bead no v0.5.1. |

### 8.1 Perguntas para o autor (com a resposta sugerida)

**Decidido (2026-11-28):** o autor aceitou as respostas sugeridas das oito perguntas (P1–P8); elas valem como decisão da Fase 5.

| # | Pergunta | Sugestão |
|---|---|---|
| P1 | Os dois marcos de patch (v0.5.1 ferramentas, v0.5.2 expansão II) estão certos, ou UI/decal/céu/mesh shaders deveriam ir para depois da Fase 6? | **v0.5.1 logo depois do v0.5.0; v0.5.2 decidido no fechamento do v0.5.1.** Se o shader graph for prioridade, o v0.5.2 roda depois da Fase 6 sem mudar o grafo (o 0cz.33 não bloqueia o épico da Fase 6). *Decidido (2026-11-28): resposta sugerida aceita.* |
| P2 | Os modelos prontos (`Toon`, `Foliage`, `Cloth`) entram todos no v0.5.0? | **Sim**, são ~40 linhas de WESL cada depois do `light()` e validam o contrato em três BRDFs diferentes; são o primeiro corte se a fase apertar (R9). *Decidido (2026-11-28): resposta sugerida aceita.* |
| P3 | `fn resolve(acc, s)` (quantizar depois da soma das luzes) entra no `light@1`? | **Não** no v1: o `Toon` quantiza por luz, como no spike D. Entra num v1.x se a demo mostrar faixas demais. *Decidido (2026-11-28): resposta sugerida aceita.* |
| P4 | Pós com MSAA (`reads(depth)` com prepass multisampled)? | **Não na v0.5:** aviso e efeito pulado. As demos usam `Msaa::Off` (o SSAO e o OIT já exigem). *Decidido (2026-11-28): resposta sugerida aceita.* |
| P5 | `PostProcessMaterial` no inspector e em `.mat.ron`? | **Não na v0.5.** Bead no v0.5.1 se for útil para a demo toon. *Decidido (2026-11-28): resposta sugerida aceita.* |
| P6 | Debug (inspetor de pixel, modos) no 2D? | **Não na v0.5**; bead no v0.5.1. *Decidido (2026-11-28): resposta sugerida aceita.* |
| P7 | `prism_vfx` com `Particle` fixo (atributos extras em `custom`) ou layout do usuário (`GpuType` próprio)? | **Fixo na v1:** o sort, a compactação e o desenho ficam com um tipo conhecido; layout do usuário num v2. *Decidido (2026-11-28): resposta sugerida aceita.* |
| P8 | A feature `vfx` ligada por padrão no `bevy_prism`? | **Sim:** não puxa nada do Bevy além do que o compute já usa. *Decidido (2026-11-28): resposta sugerida aceita.* |

## 9. Como reproduzir os spikes

O código não foi versionado (regra da tarefa). Para refazer (≥ 4 GB livres):

- **Crate:** `[package] spike_p5`, `[workspace]` vazio, `bevy = { version = "0.20.1", default-features = false, features = ["3d", "bevy_sprite", "bevy_sprite_render"] }`, `[profile.dev] debug = false` e `[profile.dev.package."*"] opt-level = 2`; copiar o `Cargo.lock` do Prism; `CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=<scratch>/target cargo build --offline`.
- **App headless:** `DefaultPlugins` com `WindowPlugin { primary_window: None, exit_condition: DontExit, close_when_requested: false }`, `AssetPlugin { file_path: <crate>/assets }`, `.disable::<WinitPlugin>().disable::<PipelinedRenderingPlugin>()`; esperar `plugins_state()` sair de `Adding`, `finish()`, `cleanup()`, 30 `update()`; capturar com `Screenshot::image(target)` + observer `On<ScreenshotCaptured>`.
- **(a) `post`:** `Image::new_target_texture(128, 128, Rgba8UnormSrgb)`; cubo unitário `StandardMaterial { unlit: true, base_color: 0,5 }` girado (`EulerRot::YXZ, 0,6, 0,5, 0`); `Camera3d` a z = 3, `clear_color` branco, `Tonemapping::None`, `Msaa::Off`, `DepthPrepass`, `NormalPrepass` e um componente marcador extraído (`ExtractComponent`). No render app: `RenderStartup` cria o layout (`texture_2d(Float{filterable:true})`, `sampler(Filtering)`, `texture_depth_2d()`, `texture_2d(Float{filterable:false})`) e `queue_render_pipeline` com `FullscreenShader::to_vertex_state()`; sistema em `Core3d` `.in_set(Core3dSystems::PostProcess).before(tonemapping)` com `ViewQuery<(&ViewTarget, &ViewPrepassTextures), With<Marcador>>`, bind group (`post_process_write().source`, sampler, `depth_only_view()`, `normal.texture.default_view`) e `draw(0..3)`. WESL: `import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput`; borda se |Δdepth| > 0,002 ou dot das normais < 0,8 nos 4 vizinhos. Conta pixels pretos/cinza/brancos com e sem o marcador.
- **(b) `sprite`:** `SpriteMaterialPlugin::<Dissolve>`, `#[derive(AsBindGroup, Asset, Reflect, Clone)] struct Dissolve { #[uniform(100)] params: Vec4 }`, `impl MaterialExtension2d` com `fragment_shader() = "shaders/dissolve.wesl"`; `Camera2d` no alvo 128×128, fundo preto, `Tonemapping::None`; `Sprite { image: <branco 4×4>, custom_size: 128×128 }` + `SpriteMaterial(handle)`. WESL: `import bevy_sprite_render::mesh2d::vertex_output::VertexOutput; import bevy_sprite_render::sprite_mesh::functions::{sample_sprite_texture, get_final_color};` binding `@group(constants::MATERIAL_BIND_GROUP) @binding(100)`, `discard` se `uv.x < params.x`, cor × `(1, 0,5, 0,25)`. Limiar 0 e 0,5; conta pretos/tingidos e o primeiro tingido da linha do meio.
- Imprime `PASS spike_p5 post` e `PASS spike_p5 sprite`.

## Desvios (Leva 1)

Feito em 2026-11-28 (commits c97929b..HEAD): perguntas da §8.1 decididas (respostas sugeridas aceitas), prism-0cz.34 (spike P5b, PASS exato, sem plano B), prism-0cz.35 (harness), prism-0cz.31, prism-0cz.28, prism-0cz.29, prism-0cz.26 (correções) e o backend de material + `scene::math` da prism-0cz.3 (o bead continua aberto pelo backend de pós, leva 3). Bead novo: prism-0cz.36 (`reads_scene_color` no `.mat.ron`, marco v0.5.1).

**Portão** (só o código versionado, como nas levas 3–5 da Fase 4; os `n_body*` do autor não compilam):
- fmt: `rustfmt --edition 2024 --check` nos `crates/*.rs` versionados (sem os exemplos) e nos exemplos versionados com o `rustfmt.toml` deles: limpo.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <cada exemplo versionado> -- -D warnings`, sem feature, com `bevy_prism/debug` e com `bevy_prism/inspector` (+ `material_lab`); `cargo clippy -p prism_test --all-targets --features 2d`: limpo.
- testes (`cargo test --workspace --lib --tests`): sem feature **71 suítes, 348 testes**; com `bevy_prism/debug` **76 suítes, 359**; com `bevy_prism/inspector` **76 suítes, 359**; `--doc` **75**; `prism_test --features 2d` **5 suítes, 21**. Nenhum SKIP, nenhuma falha; nenhum golden existente mudou. Novos: `golden_2d` (4), `std_row_post_vignette_golden`, `std_row_prepass_motion_golden`, `startup_imports` (3), `inspector_core_unsaved_cleared_on_reload`, `buffers_panel_reads_only_when_visible`, `instanced_labels`, `scene_material` (3), `lib_scene_math` (2).
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, sem feature e com `inspector`: limpo.
- Exemplos (build debug, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; 600 no `rock`, `grass` e `material_lab`; 640 no `grass` com `PRISM_INSPECTOR_CHECK=1`; captura offscreen): com `--features inspector` os **12 que verificam imprimem PASS** (o `grass` com o roteiro do inspector); sem feature, os 11 (o `material_lab` exige `inspector`); `bench_raw_vs_prism` e `std_bench` saem 0. Nenhum "unresolved import" em nenhum log.
- Disco: o `target/debug` (71 GB) foi apagado no meio da leva (livre caiu para 5 GB); o rebuild deixou ~66 GB livres.

### Spike P5b (prism-0cz.34)

- **Resultado:** PASS exato (0/255 em todos os casos, §0.2); o **plano B não foi aplicado**: rect lights e o indireto (env map gerado, ambiente) passam pelo `light()`/`ambient()` do usuário como no §2.1, com `light_std::standard` usando o LTC exato pelo `index` (`unpack_clustered_rect_light` + `rect_light`) e `light_std::standard_ambient` chamando `environment_map::environment_map_light` e `irradiance_volume::irradiance_volume_light` do Bevy.
- **Código:** `spikes/p5b_light/` (não versionado, como os spikes P5): `light.wesl` (`light@1` com `LIGHT_KIND_RECT` e `AmbientInput`), `light_std.wesl` (`standard`, `standard_ambient`), `loop.wesl.in` (o `custom_lighting`), `fragment_light.wesl.in` (= `fragment.wesl.in` com o loop e a troca de `apply_pbr_lighting`), `user.wesl` (modos 0–3) e `spike_p5b.rs`, um teste do `prism_material` montado como o `surface_reference.rs` (material escrito à mão + `codegen::fill` sobre o template novo). Para rodar: `ln -s ../../../spikes/p5b_light/spike_p5b.rs crates/prism_material/tests/` e `cargo test -p prism_material --features bevy/area_light_luts --test spike_p5b -- --nocapture` (o symlink foi apagado depois).
- **`AmbientInput` não tem `frag_coord`:** o `standard_ambient` precisa do índice do cluster (env map e irradiance volume vêm por cluster) e o reconstrói a partir de `screen_uv × viewport.zw + viewport.xy` (centro do pixel; nunca cai numa fronteira de cluster). Deu 0/255; a leva 2 pode manter assim ou acrescentar um campo opaco.
- **Radiância da rect no `LightInput`:** aproximação de fonte pequena pelo centro, `cor × largura × altura × cos θ_luz / d² × getRangeFalloff` (na convenção da pontual, em que `light()` multiplica por `N·L`/π). Continua **não verificada** (o P5b só exercita o `standard`, que ignora `l.radiance`); fica para a leva 2 (§2.1).
- **Controle de sombra:** o critério do `assert_images_differ` (≥ 1 % dos pixels > 8) não é atingido com rect/env ligados (a área de sombra fica mais clara: 0,85–0,94 %); o spike usa ≥ 0,5 % para a sombra e acrescenta dois controles que exigem ≥ 1 %: sem a rect no `light()` e sem o `ambient()` (≥ 10 %). O `light_custom_equals_standard` da leva 2 deve herdar os três controles.
- **`area_light_luts`:** achado C12 (§0.2). Sem a feature do Bevy, `RectLight` não desenha nem no `StandardMaterial`.

### Harness (prism-0cz.35)

- **API:** `GpuTestContext::render_preview_2d(scene, spawn)` e `render_preview_2d_with(scene, &PreviewSettings2d, spawn)` em `prism_test::preview2d` (feature `2d` do `prism_test` = `bevy/bevy_sprite` + `bevy/bevy_sprite_render`). `PreviewSettings2d` é um struct próprio (tamanho padrão **128×128**, fundo `srgb(0.1, 0.1, 0.12)`, `Tonemapping::None`, `Msaa::Off`, `DebandDither::Disabled`), não o `PreviewSettings` 3D (luz, prepass e deferred não fazem sentido no 2D). Câmera ortográfica com 1 unidade = 1 pixel, origem no centro. `PreviewAnchors2d` traz as âncoras, `quad_size` (¼ do alvo), um `Rectangle` para `Mesh2d`, uma imagem branca 4×4 e o atlas 2×2 de 16×16 (vermelho, verde, azul, amarelo, com o texel do canto superior esquerdo branco para o `flip` aparecer) com o `TextureAtlasLayout`.
- **Pós:** `PreviewSettings::post(bundle)` / `PreviewSettings2d::post(bundle)` guardam um `PreviewPost` (lista de inserções clonáveis) aplicado na câmera depois dela ser montada; vale para qualquer componente (`Vignette`, `Bloom`, o `PostProcessMaterial` da leva 3).
- **`PrepassSet` "ganha motion":** o campo `motion_vector` já existia (Fase 3); a leva só acrescentou a constante `PrepassSet::DEPTH_NORMAL_MOTION` (depth + normal + motion, sem SSAO) para os testes do `scene`.
- **Goldens novos** (`crates/prism_test/tests/golden/apple_m4_pro_metal/`): `std_row_post_vignette` e `std_row_prepass_motion` (`golden_harness.rs`), `preview2d_quad`, `preview2d_sprite_row`, `preview2d_atlas_1_flip`, `preview2d_post_vignette` (`golden_2d.rs`, `required-features = ["2d"]`), todos com `Tolerance::Exact` e 0/255 na reexecução; os seis goldens existentes do `prism_test` continuam 0/255. Achado: o preview com `NormalPrepass` difere do forward sem prepass em 4 pixels (max 3/255), pela normal quantizada que o main pass relê (`LOAD_PREPASS_NORMALS`); o teste usa `Outliers(2, 0,1 %)` nessa comparação.
- **A `Vignette` do Bevy também roda no `Core2d`** (`effect_stack/mod.rs:170`, `.after(bloom).before(tonemapping)`): o `preview2d_post_vignette` já a usa como pós 2D de referência.

### Aviso de import no arranque (prism-0cz.31)

- **Causa:** além do `register_def` do dinâmico (§5.7), o **tipado** também inseria os templates no `add_surface_material`, antes de o `.wesl` do usuário carregar. O aviso só aparece quando um pipeline compila nesse intervalo (corrida: no `material_lab` com janela acontecia na lava; nos testes headless, não).
- **Correção (no `prism_material`, não no `prism_asset`):** `plugin::register_templates(world, spec, user)` põe a entrada no `SurfaceHooks` e insere os templates só quando `user_module_ready` (estado recursivo `Loaded` ou `Failed` no `AssetServer`; um shader posto direto no `Assets<Shader>` conta como pronto); até lá o nome fica no recurso `PendingTemplates`, que o sistema `flush_pending_templates` (`PostUpdate`, depois do `ShaderGateSystems` e antes do `sync_vertex_hooks`) esvazia, já com os hooks (`vertex()`, `Varyings`) lidos da fonte. O tipado e o dinâmico (`register_def`) passam por ela; os templates novos da Fase 5 devem passar também. O `sync_vertex_hooks` ignora os pendentes. O `codegen::generate` ainda roda no registro, para um erro de template falhar cedo. O `SurfaceTemplatesAppExt::add_surface_templates` (só testes, material escrito à mão) continua inserindo na hora.
- **Teste:** `prism_asset/tests/startup_imports.rs` (dinâmico por `.mat.ron`, dinâmico em código, tipado): a cada um dos 60 primeiros frames, nenhum material com o fragment gerado no `Assets<Shader>` sem o módulo do usuário carregado (invariante determinística: falhava no frame 0 antes da correção) e, no fim, nenhum "unresolved import" no log. Para o log, o `prism_test` ganhou `GpuTestContext::logs()`/`logs_containing()` (módulo `logs`: um `Layer` de `tracing` instalado no `LogPlugin` pelo `custom_layer`, que guarda `WARN`/`ERROR` do processo; cada contexto lê o que veio depois dele). O "`material_lab` reduzido" da §5.7 virou a execução do próprio exemplo: antes 1 aviso (`prism_gen/lava_fragment.wesl … package::materials::lab::lava`), depois 0, e PASS.

### `*` depois do reload (prism-0cz.28)

- **"Vem de um load":** o `LoadLog` era drenado pelo `ignore_own_saves` e só guardava os arquivos salvos. O `MatHotReloadPlugin` ganhou um `ReloadTracker` (caminhos já carregados uma vez; um segundo load do mesmo caminho é reload) e a mensagem pública **`prism_asset::MaterialReloaded(UntypedAssetId)`**, escrita quando chega o `Modified` desse material (também no eco do próprio save, que o plugin desfaz).
- **Comparação:** `prism_asset::unsaved_fields(world, id)` = os campos que o `save_material` escreveria agora, sem gravar (o `save_material` passou a ser `plan_save` + `finish`). O sistema `clear_unsaved_on_reload` do `prism_inspector_core` (`Last`, antes do `Refresh`, roda com o inspector fechado também) tira o material do `unsaved` quando a lista sai vazia. Não usa o `MatSnapshot` direto: a comparação do save já resolve herança e caminhos de textura.
- **Teste:** `inspector_core_unsaved_cleared_on_reload` (editar, recarregar outro arquivo: `*` fica; recarregar o próprio: valor do disco e `*` some). Sem o `remove`, o teste falha (conferido).

### Buffers com outra aba (prism-0cz.29)

- O `buffers::update` só pede `ReadBuffer` com `ui.panel == Panel::Buffers` (a lista continua preenchida). O buffer com leitura passou do `Local` do sistema para `InspectorUi::buffer_read` (`pub(crate)`), e um sistema novo, `buffers::stop_when_hidden`, roda **sempre** (também com o inspector fechado, quando os painéis não rodam) e manda `StopReadBuffer` quando a aba é escondida ou o inspector fecha; ao voltar para a aba, o detalhe é remontado com um `ReadBuffer` novo.
- **Teste:** `prism_inspector/tests/buffers_hidden.rs` (aba Materials: 0 `GpuBytesMirror` por 30 frames; aba Buffers: 1; de volta a Materials: 0 por 30 frames; fechar: 0). Falha sem a correção (conferido). O roteiro do `grass` (`PRISM_INSPECTOR_CHECK=1`, `PRISM_EXIT_AFTER=640`) continua PASS, com a leitura da aba Buffers (512 bytes lidos).

### Labels do caminho instanciado (prism-0cz.26)

- `prism_bevy_compat::instanced_material::instanced_label`: depois do `specialize` do material (que põe `prism_material_<nome>_<pass>`), o `InstancedMaterialSpecializer` e o `InstancedPrepassSpecializer` trocam o label por `prism_material_<nome>_instanced_<pass>` (`main`, `prepass` — que inclui as sombras — ou `deferred`); um material sem label do Prism fica com os nomes antigos (`prism_instanced_material_pipeline`/`_prepass_pipeline`). O prefixo `prism_material_<nome>_` não muda, então o painel Materials, o contador de pipelines e a atribuição de erros do `prism_gpu` já acham o dono; o `owner_of_label` sem os tipos registrados tira o `_instanced`.
- **Roteiro do `grass`:** o passo dos Materials exige um `*_instanced_main` e todos os passes do `Grass` com `PipelineStatus::Ok`. Resultado: `["prism_material_grass_instanced_prepass", "prism_material_grass_instanced_main"] (todos Ok)`, PASS.

### `scene` — backend de material e `scene::math` (prism-0cz.3, parcial)

- **API (`prism_bevy_compat/src/wesl/scene.wesl`):** a da §3.1 (`has_depth`, `depth_raw`, `depth_linear`, `fragment_depth_linear`, `has_normal`, `normal`, `has_motion`, `motion`, `has_color`, `color`, `world_position`, `screen_uv`, `SCENE_DEPTH_NONE`); `has_scene_depth`/`scene_depth_linear` da Fase 3 ficam como apelidos (o `water` continua PASS). `depth_raw` (NDC, 0 sem prepass) não estava na tabela e entrou porque o `world_position` e o pós precisam dele. O fallback do `world_position` é o ponto do raio do pixel a `SCENE_DEPTH_NONE` m ao longo da view (o "plano distante" de uma perspectiva infinita é o infinito).
- **`has_color()` vem da câmera, não do material:** o Bevy põe o def `VIEW_TRANSMISSION_TEXTURE` em **todo** pipeline de mesh de uma câmera com `ScreenSpaceTransmission` (`mesh.rs:501`, chave da view). Sem `#[material(reads_scene_color)]` o material desenha antes da cópia (fase opaca) e lê lixo; documentado no `scene.wesl`.
- **`scene::math` mora no `prism_shader`** (biblioteca `bevy_prism::*`, registrada pelo `PrismShaderPlugin`), não na compat: é puro (sem `bevy_pbr`) e precisa existir num app só de compute (`particles`, `prism_vfx`). Funções: `ndc_from_uv`, `uv_from_ndc`, `perspective_near(clip_from_view)` (a mais: o `near` sai do `view` do kernel), `linear_depth(ndc_z, near)`, `world_position(world_from_clip, uv, ndc_z)`, `project(clip_from_world, p) -> (uv.x, uv.y, ndc_z)` e `DEPTH_NONE`. O `scene.wesl` usa o `world_position` dela.
- **`#[material(reads_scene_color)]`:** argumento booleano novo do derive (`SurfaceMaterialInfo::reads_scene_color`; `reads_view_transmission_texture()` = transmissão **ou** ele, também no `DynamicSurfaceMaterial`). O "aviso do derive" com `prepass = true` virou um `warn!` no `add_surface_material` (um proc-macro não emite aviso no Rust estável). O `.mat.ron` dinâmico não tem a opção (nenhuma demo precisa).
- **Testes (`prism_material/tests/scene_material.rs`):** uma sonda escrita à mão (o derive não deixa material escrever `storage`) grava o `scene` no centro de cada célula 16×16 de 256×256; a CPU refaz o raio contra os triângulos das meshes da cena. Resultado com depth + normal + motion: 256 células, **depth 2,5e-5 m, posição 2,6e-5 m, distância ao plano tangente 4,1e-5 m, normal 1,15e-3, motion 6e-7 uv, `screen_uv` 0, `fragment_depth_linear` 3e-7**. Desvios de tolerância: (1) depth/posição ≤ 1e-4 só em células com |n·v| ≥ 0,5 (76 rasantes ficam fora): no chão e no topo da parede, a ~8 m e |n·v| ≈ 0,17, o snapping de vértices do rasterizador (1/512 px ≈ 4,5e-5 m) vira ~1,2e-4 m ao longo do raio; em todas as células vale a distância ao plano tangente ≤ 1e-4. (2) Normal ≤ **2/1023** (um passo do `Rgb10a2` do prepass), não 1e-3: o 0 nem é representável (512/1023 decodifica para 9,78e-4). Motion: um plano de fundo que desliza no próprio plano (x += 0,01 por frame) mantém os pixels cobertos e dá o esperado `uv(P) − uv(P − Δ)`. Sem prepass: flags 0 e todos os fallbacks. `scene_color_water`: água `Unlit` com `reads_scene_color` mostra as esferas distorcidas (golden exato, 0/255 na repetição); sem `ScreenSpaceTransmission`, só o tom de fallback (difere em 13 % dos pixels). Kernel: `prism_shader/tests/lib_scene_math.rs` contra o glam, erro relativo 9,7e-6.
- **O que fica no 0cz.3:** o backend de pós (leva 3, com o `PostProcessMaterial`), o `particles::collide`/`prism_vfx` usando o `scene::math` (leva 5) e o guia `materials.md` §10 (leva 6). O bead continua aberto.

## Desvios (Leva 2)

Feito em 2026-11-28 (commits ef42835..HEAD): prism-0cz.1 (luz, `light@1`) e prism-0cz.2 (Toon, Foliage, Cloth), os dois fechados. Beads novos (marco v0.5.1, dependências do prism-0cz.32): prism-0cz.37 (rect por ponto representativo), prism-0cz.38 (modelos de luz pelo `.mat.ron`, sem teste).

**Portão** (só o código versionado, como na leva 1; os `n_body*` do autor não compilam):
- fmt: `rustfmt --edition 2024 --check` nos `crates/*.rs` versionados (sem os exemplos) e nos exemplos versionados com o `rustfmt.toml` deles: limpo.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <cada exemplo versionado> -- -D warnings`, sem feature, com `bevy_prism/debug` e com `bevy_prism/inspector` (+ `material_lab`); `cargo clippy -p prism_material --lib --tests --features area_lights`: limpo.
- testes (`cargo test --workspace --lib --tests`): sem feature **75 suítes, 360 testes**; com `bevy_prism/debug` **80, 371**; com `bevy_prism/inspector` **81, 372**; `--doc` **79**; `prism_material --features area_lights` **18 suítes, 89** (com o caso `rect`/`full` e o `rect_radiance_approximation`). Nenhum SKIP, nenhuma falha; nenhum golden existente mudou. Novos: `light_custom` (2; 3 com `area_lights`), `surface_validation::custom_light_wrong_signature_is_reported`, `contract` (+2), `surface_instances_custom`, `inspector_custom` (feature `debug`), `shading_brdf`, `shading_models`, unitários do codegen/validação/modelos (+4) e dois `compile_fail` do derive.
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, sem feature e com `inspector`: limpo.
- Exemplos (build debug, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; 600 no `rock`, `grass` e `material_lab`; 640 no `grass` com `PRISM_INSPECTOR_CHECK=1`): com `--features inspector` os **12 da leva 1 + `shading_models` imprimem PASS**; sem feature, os 11 + `shading_models`; `bench_raw_vs_prism` e `std_bench` saem 0. Nenhum "unresolved import". Captura: `docs/img/phase-5/shading_models.png`.
- Disco: 35 GB livres no início, 20 GB no fim (a árvore com `area_light_luts` já existia do P5b).

### Luz (prism-0cz.1)

- **Onde vive o loop:** não há um `prism_gen/<nome>_light.wesl` separado (§2.3). O `templates/light.wesl.in` (a `custom_lighting` do P5b) é inserido **dentro** do fragment gerado, pelo marcador `{{CUSTOM_LIGHTING}}` numa seção `{{#CUSTOM_LIGHT}}` do `fragment.wesl.in` (com os imports do loop), e as chamadas por `{{LIGHT_FN}}`/`{{AMBIENT_FN}}` (caminhos WESL completos). Um módulo a mais por material seria mais um handle, mais um asset na espera do `PendingTemplates` (0cz.31) e mais um ponto de "unresolved import"; inline, o caminho instanciado ganhou o loop sem mudança (mesmo template). O `SurfaceTemplateSpec` ganhou `model: ShadingModel` e `ambient_hook` (detectado pela AST como o `vertex()`, e regerado no hot reload quando muda).
- **`ShadingModel`** ganhou `Custom`, `Toon`, `Foliage`, `Cloth` (`custom_light()`, `builtin_module()`, `from_name()`); `opaque_render_method()` devolve `Forward` para os quatro. O `.mat.ron` dinâmico aceita os nomes (sem teste: prism-0cz.38).
- **Erros:** o derive recusa `features(..)` e também `render_method = Deferred` com os modelos de luz própria (a doc só pedia o primeiro; o segundo evita um `Deferred` silenciosamente ignorado). A assinatura do `light()`/`ambient()` é conferida por `codegen::validate::validate_light_functions` (código `prism::light`, `arquivo:linha` no `fn`, "você quis dizer" se `light` faltar) pelo mesmo caminho dos bindings: `SurfaceDiagnostics`, log, `ShaderError` e o portão do hot reload (`UserModuleLayout::validate`, que ganhou o campo `model`).
- **`light_std`** ganhou `standard_diffuse` (não estava na §2.2): o difuso do `standard` (rect: `rect_light` com e sem difuso), necessário para medir a aproximação da rect contra o LTC. Os modelos prontos não usam o `light_std` no `light()` (só no `ambient()`): os termos puros ficam em `bevy_prism::shading::brdf`.
- **C12 — decisão:** feature **`area_lights`** opt-in no `bevy_prism` → `prism_material/area_lights` → `prism_bevy_compat/area_lights` → `bevy/area_light_luts` (a compat continua a única que fala com a feature do Bevy). Não é padrão: liga as LUTs do LTC no binário e recompila o `bevy_internal`. Sem ela, o loop pula as rect (`@if(AREA_LIGHT_LUTS)`), como o `StandardMaterial`; os casos `rect` e `full` do `light_custom_equals_standard` só rodam com ela (sem ela entra um caso `spot_env`). Com ela: **0/255 em base, spot, env, rect e full**; controles como no P5b (sombra ignorada 0,85–1,76 % > 8; sem `ambient()` 11,8–15,9 %; sem rect 10,6–11,9 %).
- **Aproximação da rect (medida, §2.1 e R2):** `light()` com o difuso de Lambert sobre o `l.radiance` pelo centro vs o difuso exato do Bevy (Lambert por LTC), só a rect diferindo, na `SpheresRow` com a `RectLight` 1,6×0,8 a ~2,2 m: **max 24/255, média 0,16/255, 1,26 % dos pixels > 2, 0,26 % > 8** (a rect sozinha muda 9,5 % dos pixels > 8). O erro se concentra no chão perto da luz, onde a fonte deixa de ser pequena. Fica como está na v0.5.0 (documentado em `surface-contract.md` §7.1); o ponto representativo vai para a prism-0cz.37. O teste `rect_radiance_approximation` exige média < 1/255 e < 1 % > 8.
- **`AmbientInput` sem `frag_coord` — decisão: mantido.** O `standard_ambient` reconstrói o centro do pixel a partir do `screen_uv` (0/255 no env e no full); um campo a mais no contrato só serviria ao helper, e o usuário já tem o `screen_uv`.
- **`light_ambient_user`:** sem luzes (direcional e pontual despachadas), as esferas com `ambient()` constante = ambiente × exposição no pior canal a 0,45/255 (11 444 pixels); com luzes, a diferença para `ambient() = 0` é o ambiente × exposição em 22 042 canais (0 fora de ±2/255) e nada fora das esferas muda.
- **Caminho instanciado:** `surface_instances_custom` (prism_instances): um `GpuInstances` de 5 esferas com `model = Custom` = 5 entidades com `MeshTag`, **0/255** (sombras de direcional e pontual); controle `Lit` difere.
- **Inspector:** `SurfaceMaterialType::model` e `MaterialEntry::model` (`None` no `StandardMaterial`), linha "modelo" no painel Materials. Teste `inspector_custom` (`prism_inspector_core`, feature `debug`): luz direta nula + ambiente constante → o `lit` do inspetor de pixel = ambiente × exposição em ≤ 1e-4 (veio do loop próprio), e o modelo aparece como `Custom`.
- **Sem mudança:** o `debug` já gravava o `lit` depois do `custom_lighting` (o `prism_lit = out.color` do template).

### Modelos (prism-0cz.2)

- **Módulos:** `bevy_prism::shading::{brdf, toon, foliage, cloth}` (`prism_material/src/shading.rs`, registrados pelo `PrismMaterialPlugin`). Parâmetros em `Surface.custom` por componente, **0 = padrão** (tabela em `surface-contract.md` §7.5).
- **Toon sem `fwidth`:** a aresta das bandas é um `smoothstep` em fração do degrau (`w`, padrão 0,08), não `fwidth` (§2.4): o `light()` roda dentro dos laços por cluster, controle de fluxo não uniforme, onde derivadas não são permitidas pelo WGSL. O highlight usa a cor F0 e o rim é um limiar em `1 − N·V ≥ 0,7` só na direcional. O `ambient()` "em 2 níveis" é a cor do ambiente visto de cima, inteira ou pela metade conforme a luminância do ambiente do fragmento passa da metade dela (o ambiente não tem escala absoluta sem a exposição, que o contrato não expõe).
- **Foliage:** wrap + translucidez × `1/thickness` (`Surface.thickness`, 0 → 1) + GGX × força; **Cloth:** sheen de Charlie + Neubelt + Lambert, sheen padrão √base; o termo de sheen do `ambient()` é uma aproximação (irradiância de um material branco × cor do sheen × 0,15 × (1 − rugosidade/2)), não uma integral.
- **BRDF contra a CPU** (`shading_brdf`): kernel com 64 direções (¼ com a luz por trás) × 2 superfícies (padrões e parâmetros explícitos); erro relativo máximo **toon 6e-8, foliage 5,8e-5, cloth 1e-7** (≤ 1e-4); nenhuma amostra caiu a < 1e-3 de um degrau do Toon. O kernel compõe com o `bevy_prism::light_std` no grafo de imports (via o `ambient()`) sem problema.
- **Goldens** (`prism_material/tests/golden/apple_m4_pro_metal/`): `shading_toon`, `shading_foliage`, `shading_cloth` (`SpheresRow`, direcional + pontual com sombra) e `shading_toon_spot` (+ `SpotLight` com sombra, o aceite "Toon com sombras de direcional, pontual e spot" da 0cz.1), todos `Tolerance::Exact` e 0/255 na reexecução; cada um difere do `StandardMaterial` em 14,8–15,8 % dos pixels > 8.
- **Exemplo `shading_models`:** cinco esferas com o mesmo `surface()` (`assets/materials/shading/*.wesl`) e os modelos `Lit`, `Custom` (half-Lambert + `specular_ggx`), `Toon`, `Foliage`, `Cloth`. Roteiro: módulos carregados, os cinco modelos com cores diferentes (menor diferença 0,086, Custom × Toon) e o Toon com bem menos tons numa coluna da esfera que o Lit (58 vs 171). PASS com e sem `inspector`.

### Para a leva 3 (pós)

Nada da leva 2 bloqueia o pós. O `toon_scene` (leva 6) usa `model = Toon` com o `Outline` da leva 3; se as bandas por luz ficarem demais com várias luzes, a pergunta P3 (`resolve()`) volta como v1.x.

## Desvios (Leva 3)

Feito em 2026-11-28 (commits 4a0f17c..HEAD): prism-0cz.4 (`PostProcessMaterial`, fechado) e o backend de pós da prism-0cz.3 (o bead continua aberto: `particles::collide`/`prism_vfx` sobre o `scene::math` é da leva 5 e o guia `materials.md` §10 da leva 6, sem bead próprio). Beads novos (marco v0.5.1, dependências do prism-0cz.32): prism-0cz.39 (`#[storage]`/GpuConsumer e validação do módulo do usuário no pós), prism-0cz.40 (ordem contra a pilha de efeitos/DoF/AA do Bevy), prism-0cz.41 (variante MSAA, decisão P4).

**Portão** (só o código versionado, como nas levas 1–2; os `n_body*` do autor não compilam):
- fmt: `rustfmt --edition 2024 --check` nos `crates/*.rs` versionados (sem os exemplos) e nos exemplos versionados com o `rustfmt.toml` deles: limpo.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <cada exemplo versionado> -- -D warnings`, sem feature, com `bevy_prism/debug` e com `bevy_prism/inspector` (+ `material_lab`); `cargo clippy -p prism_test --all-targets --features 2d`: limpo.
- testes (`cargo test --workspace --lib --tests`): sem feature **76 suítes, 372 testes**; com `bevy_prism/debug` **81, 383**; com `bevy_prism/inspector` **82, 384**; `--doc` **80**. Nenhum SKIP, nenhuma falha; nenhum golden existente mudou. Novos: `post_process` (8), `scene_material` (+2: `scene_post_probe_matches_cpu`, `scene_post_probe_fallbacks_without_reads`), unitários do `prism_material::post` (2) e um doctest.
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, sem feature e com `inspector`: limpo.
- Exemplos (build debug, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; 600 no `rock`, `grass` e `material_lab`; 640 no `grass` com `PRISM_INSPECTOR_CHECK=1`): com `--features inspector` os 13 da leva 2 + `post_effects` imprimem PASS; sem feature, os 12 + `post_effects`; `bench_raw_vs_prism` e `std_bench` saem 0. Nenhum "unresolved import". Captura: `docs/img/phase-5/post_effects.png`.
- Disco: 20 GB livres no início, 25 GB no fim (nada apagado).

### Executor (prism-0cz.4, `prism_bevy_compat::post`)

- **Como no §3.3**, com estas diferenças: o `PrismPostStack` virou um recurso do render world (`PostStacks`: view → efeitos do frame), montado no `PrepareBindGroups` por um sistema por tipo (`prepare_post::<T>`) e ordenado no executor; os executores são seis instâncias de `post_executor::<CORE, STAGE>` (Core3d/Core2d × três estágios). O `@group(0)` é recriado por efeito e por frame (como o motion blur, sem o `PostProcessBindGroupCache`); o `@group(1)` fica no render world (`PreparedPost<T>`) e só é recriado quando o componente (ou o `PostWeight`) muda — ou a cada frame se o efeito tem texturas (a imagem pode ter sido trocada). `AsBindGroupError::RetryNextUpdate` (imagem ainda carregando) pula o efeito naquele frame.
- **Estágios:** `Early` = `in_set(EarlyPostProcess)`; `BeforeTonemap` = `in_set(PostProcess).after(bloom).before(tonemapping)`; `AfterTonemap` = `in_set(PostProcess).after(tonemapping)` (o `upscaling` já roda depois do set). A ordem contra a pilha de efeitos do Bevy (`post_processing`: vinheta, aberração, distorção) e o `depth_of_field` **não** é garantida: os dois sistemas são `pub(crate)` na 0.20.1 e não dá para nomeá-los (prism-0cz.40). O mesmo vale para FXAA/SMAA/CAS no `AfterTonemap`.
- **`core`:** `#[post(core = "3d" | "2d" | "both")]` (`PostCore`; o `3d` sem aspas também é aceito, que o Rust lê como o inteiro 3 com sufixo `d`). O `Core2d` sempre existe no `bevy_core_pipeline`, então o `post_core2d` (uma `Camera2d` só com a cor de fundo e um efeito `both`) roda sem a feature `2d`; o efeito 2D no `sprite_game` fica para a leva 4/6.
- **Peso e ordem — desvio da API do §3.2:** `PostWeight`/`PostOrder` como componentes da câmera não distinguem dois efeitos na mesma câmera (o `post_order` precisa de ordens diferentes). Ficou: campos `#[weight]` (`f32`) e `#[order]` (`i32`) no próprio efeito, `#[post(order = N)]` como padrão do tipo, e o `PostWeight(f32)` da câmera como multiplicador de todos os efeitos Prism dela. Não há `PostOrder`. O peso vai no uniform (`params.post_weight`, reservado no derive); peso ≤ 0 = o efeito nem entra na pilha (sem `post_process_write`, sem pipeline).
- **`reads(..)` sem o prepass, ou com MSAA (P4):** o efeito é pulado no `prepare`, com **um** `warn!` por (câmera, efeito, motivo) — a mensagem diz o que falta (`NormalPrepass`, `Msaa ≠ Off`). Efeitos sem `reads` rodam com MSAA (o `post_process_write` lê a textura resolvida).
- **Contador de pipelines:** `PostPipelineCount` (main world, `Arc<AtomicUsize>` atualizado no `Cleanup` do render world contando os labels `prism_post_*` no `PipelineCache`): o exemplo lê sem acesso ao render world.
- **Fronteira:** prefixos novos no `tests/boundary.rs`: `FullscreenShader`, `ViewPrepassTextures`, `tonemapping`, `ViewTarget`, `ViewUniforms`, `ViewUniformOffset`, `ViewDepthStencilTexture`, `bevy::render::globals` e `bevy::post_process::bloom::bloom`.

### Derive e registro (`prism_material::post`, `prism_macros::post_material`)

- **API:** `#[derive(PostProcessMaterial, Component, Clone)]` + `#[post(shader, name, stage, core, reads(..), order)]`, campos `#[param]`, `#[texture]` (com `Option` e `HAS_*`), `#[variant]`, `#[weight]`, `#[order]`; `app.add_post_process_material::<T>()`. O derive gera o struct-sombra `AsBindGroup` (uniform `params` no binding 0, texturas/samplers depois) e implementa dois traits: `prism_bevy_compat::post::PostEffect` (o que o executor usa; dá para implementar à mão, como a sonda do `scene`) e `prism_material::post::PostProcessMaterial` (nome, info, bindings do módulo gerado). O `@group(1)` usa o `constants::MATERIAL_BIND_GROUP` = 1 (def do pipeline), então `generate_material_module` serve sem mudança.
- **Fora da v0.5:** `#[storage]`/`#[storage_texture]` (erro do derive com o motivo; GpuConsumer no grafo, §3.3) e a validação do módulo do usuário contra o layout gerado — prism-0cz.39. Inspector e `.mat.ron` (P5) como decidido.
- **`PostInput` ganhou `size`** (tamanho do alvo em pixels; a vinheta do Bevy usa `textureDimensions` da origem). O módulo `bevy_prism::post` também expõe `sample_source(uv)` e `load_source(p)` (os nomes `sample`/`load` foram evitados por precaução com palavras reservadas do WGSL).
- **Template:** `post.wesl.in` → `prism_gen/<nome>_post.wesl` (handle estável pelo nome); vertex = `FullscreenShader::to_vertex_state()`. Com peso ≥ 1 devolve `post(in)` direto (sem o `mix`, para a vinheta bater exata); senão `mix(in.color, post(in), peso)`. A inserção espera o módulo do usuário carregar (`PendingPostTemplates`, o mesmo critério do prism-0cz.31).

### `scene` no backend de pós (prism-0cz.3)

- `scene.wesl` ganhou o def `PRISM_POST`: com ele os imports do `bevy_pbr` somem e as funções leem os bindings do `bevy_prism::post` (`textureLoad` da depth/normal/motion no pixel; `color(uv)` = a origem do efeito, `has_color()` sempre verdadeiro; `fragment_depth_linear` = 0). A depth linear usa a conta do `depth_ndc_to_view_z` do Bevy com a `view` do pós (perspectiva `−near/ndc`, ortográfica pela matriz).
- **Teste:** a sonda do Leva 1 como pós escrito à mão (`PostProbe<const READS: bool>` com `storage` de escrita; `add_post_templates` para o fragment), contra a mesma CPU: **depth 2,5e-5 m, posição 2,6e-5 m, plano 4,1e-5 m, normal 1,15e-3, motion 6e-7, `screen_uv` 0** — idêntico ao backend de material. Sem `reads`, os fallbacks (flags = só cor, `color(in.uv)` = `in.color`).

### Testes e números

- `post_vignette_matches_bevy`: **0/255** (max 0, nenhum pixel diferente) contra a `Vignette` do Bevy (intensidade 0,8, raio 0,6, suavidade 3, centro (0,45, 0,55), cor sRGB (0,1, 0, 0,2)). **Achado:** o Bevy 0.20.1 manda os componentes **sRGB** da cor da vinheta para o shader (`color.to_srgba().to_vec4()` em `effect_stack/mod.rs`), não os lineares; o teste converte igual.
- `post_outline_edges`: golden exato (0/255 na repetição), 2328 pixels de borda na `SpheresRow` (depth + normal), 0 no controle, nenhum pixel mudado fora das bordas; a variante sem normais (`#[variant] use_normals`) dá menos bordas.
- `post_weight_zero`: `#[weight] = 0` e `PostWeight(0)` = sem efeito, 0/255; peso 0,5 fica entre os dois (max 54 e 80 contra 131 entre 0 e 1).
- `post_order`: escala × 0,5 e soma de 0,25 em ordens trocadas diferem em 100 % dos pixels (max 38); cada ordem tem golden exato; empate de ordem = pelo nome.
- `post_missing_prepass` e `post_msaa_skipped`: 0/255 contra a câmera sem o efeito e exatamente um aviso; `post_core2d`: escala 0,5 numa `Camera2d`; `post_params_no_new_pipeline`: `prism_post_vignette_user` continua com 1 pipeline depois de mudar parâmetros (no `PipelineSnapshot` e no `PostPipelineCount`).
- **Exemplo `post_effects`:** três objetos `model = Toon` com `Outline` (`reads(depth, normal)`, `BeforeTonemap`) e uma vinheta do usuário no `AfterTonemap`; o roteiro captura sem efeitos (`PostWeight(0)`) e com eles, e anima espessura/intensidade/raio por 50 frames. PASS: 2508 pixels pretos com os efeitos e 0 sem, canto 0,23× e centro 0,86× da luminância sem efeitos, `prism_post_*` = 2 antes e depois da animação (+0).

### Para a leva 4 (2D)

Nada bloqueia. O executor já roda no `Core2d` (`core = "2d" | "both"`); o efeito 2D do `sprite_game` (§3.4) só precisa de um `PostProcessMaterial` sem `reads` (a câmera 2D não tem prepass: com `reads`, aviso e efeito pulado). A Leva 4 pode trocar o `post_core2d` por um teste sobre o `render_preview_2d`.

## Desvios (Leva 4)

Feito em 2026-11-28 (commits afcaef4..HEAD): prism-0cz.5 (`SurfaceMaterial2d`) e prism-0cz.6 (`SpriteSurface`), os dois fechados. Beads novos (marco v0.5.1, dependências do prism-0cz.32): prism-0cz.45 (roteiros dos exemplos independentes do tamanho real da janela; o `shading_models` falhou no portão por isso), prism-0cz.42 (debug no 2D, decisão P6), prism-0cz.43 (inspector e `.mat.ron`/dinâmico 2D), prism-0cz.44 (`Varyings` no `vertex2d()`, `#[storage]`/`#[instance]`/globals no sprite, prévia do portão para o hook 2D, `@group(2)` nas mensagens da validação).

**Portão** (só o código versionado, como nas levas 1–3; os `n_body*` do autor não compilam):
- fmt: `rustfmt --edition 2024 --check` nos `crates/*.rs` versionados (sem os exemplos) e nos exemplos versionados com o `rustfmt.toml` deles: limpo.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <cada exemplo versionado> -- -D warnings`, sem feature, com `bevy_prism/debug`, com `bevy_prism/inspector` (+ `material_lab`) e com `bevy_prism/2d,prism_test/2d` (+ `material2d`): limpo.
- testes (`cargo test --workspace --lib --tests`): sem feature **76 suítes, 372 testes** (iguais aos da leva 3: tudo o que é novo é `cfg(feature = "2d")`); com `bevy_prism/debug` **81 suítes, 383**; com `bevy_prism/inspector` **82, 384**; com `bevy_prism/2d,prism_test/2d` **79, 387**; `--doc` **80** (com `bevy_prism/2d`: **83**). Nenhum SKIP, nenhuma falha; nenhum golden existente mudou (os 3D rodam também com a feature `2d` ligada). Novos: `material2d` (5), `sprite_surface` (2), unitários do `prism_material::material2d` (3) e do `prism_bevy_compat::material2d` (1), dois doctests.
- `cargo tree -p bevy_prism -e normal,features`: `bevy_sprite_render` ausente sem feature e com `debug`; presente com `2d` e com `inspector` (este pelo `bevy_ui`/Feathers, como já era: C9).
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, sem feature, com `inspector` e com `2d`: limpo.
- Exemplos (build debug, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; 600 no `rock`, `grass` e `material_lab`; 640 no `grass` com `PRISM_INSPECTOR_CHECK=1`): no meio do portão o gerenciador de janelas do Mac passou a abrir as janelas com **864×957** lógicos em vez dos 1200×640 pedidos (a imagem offscreen segue a janela). Com `--features inspector`: os 14 da leva 3 imprimem PASS **menos o `shading_models`** (FAIL: a câmera perspectiva corta as esferas das pontas e o roteiro compara duas esferas fora da imagem; ambiental, sem mudança no código 3D — prism-0cz.45, v0.5.1), mais o `material_lab` e o `grass` com o roteiro do inspector; sem feature, os 13 da leva 3 menos o `shading_models`; `bench_raw_vs_prism` e `std_bench` saem 0. `material2d` PASS com `--features 2d` e com `2d,inspector` (o primeiro PASS foi com 1200×640; depois da mudança de janela o roteiro falhou porque a amostra da água caía fora da vista, e a câmera passou a `ScalingMode::AutoMin` 1200×640: PASS também a 864×957). Nenhum "unresolved import" em nenhum log. Captura: `docs/img/phase-5/material2d.png`.
- Disco: 25 GB livres no início; a árvore do `bevy_internal` com `bevy_sprite_render` (testes e exemplos com `2d`) levou o livre a 9,1 GB, e o `target/debug/examples` foi apagado duas vezes no portão (voltou a 16 GB).

### Features e fronteira

- **`2d`** no `bevy_prism` → `prism_material/2d` → `prism_bevy_compat/2d` → `bevy/bevy_sprite` + `bevy/bevy_sprite_render` (a compat continua a única que liga features do Bevy). Os testes 2D do `prism_material` pedem também o preview do `prism_test` (`--features 2d,prism_test/2d`): uma feature não pode ligar a de uma dev-dependency.
- **Fronteira:** `bevy::sprite_render::{Material2d, Material2dKey, Material2dPipeline, Material2dPlugin, MaterialExtension2d, AlphaMode2d, SpriteMaterialPlugin}` e `bevy::core_pipeline::core_2d::Opaque2d` só na compat; `bevy_sprite_render::` entrou no `FORBIDDEN_WESL` (o WESL que o importa — `templates/{vertex2d,fragment2d,sprite}.wesl.in` e `sprite.wesl` — mora na compat). `Sprite`, `SpriteMaterial`, `Mesh2d`, `MeshMaterial2d` e `Camera2d` continuam livres.

### `SurfaceMaterial2d` (prism-0cz.5)

- **Como no §4.1–4.2**, com `impl Material2d` direto. Módulos: `prism_bevy_compat::material2d` (reexports, `templates2d`, `alpha_mode_flags`, `opaque_2d_batches`) e `prism_material::material2d` (contrato `bevy_prism::surface2d@1`, `SurfaceMaterial2dInfo`, `Template2dSpec`, registro). Shaders gerados: `prism_gen/<nome>_vertex2d.wesl` e `_fragment2d.wesl` (handles estáveis próprios, distintos dos do 3D).
- **`#[material2d(..)]`:** `shader`, `name`, `blend = Opaque | Masked(c) | AlphaBlend` (outro modo é erro do derive; um `#[blend]` com outro modo vira `AlphaMode2d::Blend` em tempo de execução), `depth_bias` (= `Material2d::depth_bias`), `globals(..)`, `specialize`, `contract = 1`. `model`, `cull`, `features`, `prepass` etc. são erro com o motivo (sem luz, prepass nem sombras).
- **Alfa:** o uniform leva `flags` (modo nos bits 0–1: opaco, máscara, blend) e `alpha_cutoff`; o template põe `alpha = 1` no opaco e descarta abaixo do corte com `MAY_DISCARD` (o def que o Bevy liga para `Mask`), como o `color_material.wesl`.
- **Vertex sempre gerado:** o `vertex2d.wesl.in` é o vertex do `mesh2d.wesl` do Bevy com o hook opcional `fn vertex2d(in: Vertex2dInput) -> Vertex2dOut` (detectado por varredura de texto, regerado no hot reload por `sync_2d_hooks`). `Vertex2dOut` tem `world_position: vec3` (z = ordem) e `uv`; a cor de vértice não passa pelo hook. **Sem `Varyings`** na v0.5 (prism-0cz.44).
- **`Surface2dInput.instance_index` = 0** (o índice da instância do usuário, como no 3D sem `GpuInstances`); o `tag` vem do `mesh2d::functions::get_tag`, então `#[instance]` funciona pelo `MeshTag` sem mudança no `instance_array`.
- **`#[storage(read)]` e `#[texture]` sobre `GpuTexture`** viram consumidores no grafo (estágio `AfterPrepass`: o 2D não tem prepass): o corpo do `sync_material_consumers` virou `consumer::sync_consumers`, partilhado. `#[storage_texture]` no 2D é erro (fica para quando alguém pedir).
- **MatFields:** gerado (como no 3D), mas os tipos 2D não entram no `SurfaceMaterialTypes` nem no `prism_asset` (prism-0cz.43). Validação dos bindings do módulo do usuário: a mesma do 3D (`SurfaceValidation`); a mensagem de binding escrito à mão fala em `@group(3)` (prism-0cz.44).
- **Labels:** `prism_material_<nome>_2d` (o `owner_of_label` do inspector já tira o sufixo).
- **"unresolved import" no arranque:** além do módulo do usuário (prism-0cz.31), os templates 2D esperam os módulos do Bevy que importam (`REQUIRED_2D_MODULES`/`REQUIRED_SPRITE_MODULES` na compat): o `bevy_sprite_render::mesh2d::bindings` só é carregado pelo `AssetServer` no `RenderStartup` (`load_mesh2d_bindings`), e inserir o template antes logava o aviso. Os testes conferem o log (nenhum aviso).
- **Testes (`prism_material/tests/material2d.rs`, preview 2D):** `material2d_matches_color_material` — um `surface2d()` de cor fixa = `ColorMaterial` com a mesma cor, **0/255** (o critério "golden" do §4.4 virou também diferencial contra o Bevy); `material2d_golden` — fileira liso/variante `STRIPES`/textura `HAS_PATTERN`, golden exato e repetição 0/255, cada variação muda ≥ 400 pixels e a lisa nenhum; `material2d_instance` — 3 quads, um asset, `#[instance]` = 3 assets com as cores (0/255), **1 desenho** na `Opaque2d` contra 3 com três assets; `material2d_blend` — alfa = uv.x: opaco cheio, `Masked(0.5)` corta exatamente no meio, `AlphaBlend` em gradiente (golden exato); `material2d_vertex_hook` — `vertex2d()` deslocando (16, −8) = o quad movido pelo `Transform`, 0/255.
- **`render_preview_2d_probe`** entrou no `prism_test::preview2d` (como o `render_preview_probe` 3D) para ler o render world com a cena montada.

### `SpriteSurface` (prism-0cz.6)

- **Como no §4.3:** `impl MaterialExtension2d` com o uniform no binding **100** e as texturas a partir do 101; `add_sprite_surface::<M>()` = `SpriteMaterialPlugin::<M>` + o registro do Prism; `bevy_prism::sprite` (`SpriteInput { uv, world_position, frag_coord, screen_uv, instance_index, time }`, `sprite_texture`, `sprite_texture_at(in, uv)` — a mais —, `sprite_final`). O vertex é o do sprite do Bevy; o fragment gerado é `prism_gen/<nome>_sprite.wesl`; label `prism_material_<nome>_sprite`.
- **A chave (`AsBindGroup::Data`) tem de ser `Copy` e `Reflect`:** o `CombinedBindGroupData` do `ExtendedMaterial2d` é `repr(C, packed)` (derives de `Clone`/`Hash`/`Eq` de struct packed exigem `Copy`), e o `SpriteMaterialExtension<M>` do Bevy deriva `Reflect` com o `M::Data` como campo. O derive gera `#[derive(Clone, Copy, .., Reflect)] #[reflect(opaque, Clone)]`; os `#[variant]` de um sprite têm de ser `Copy`. O `add_sprite_surface` pede `SpriteMaterialPlugin<M>: Plugin` no `where` (o bound do Bevy cita o tipo privado `SpriteExt<M>`). O spike P5 (b) não viu isso porque a chave dele era `()`.
- **Campos:** só `#[param]`, `#[texture]` e `#[variant]` (sem nenhum `#[param]`, o uniform ganha um `_prism_pad: u32`); `#[instance]`, `#[storage]`, `#[blend]` e globals são erro do derive (prism-0cz.44). Sem `MatFields` (prism-0cz.43).
- **Testes (`prism_material/tests/sprite_surface.rs`):** `sprite_dissolve` (ruído = gradiente horizontal 16×1): limiar 0 = o `Sprite` sem material (**0/255**), limiar 1,01 = só o fundo (0/255), 0,5 = golden exato com exatamente a metade esquerda cortada (2048 pixels, os outros iguais ao sprite), a variante `GLOW` (outro pipeline) pinta a faixa do corte; `sprite_atlas_flip`: `sprite_final(in, sprite_texture(in))` com o atlas 2×2, `flip_x` e tint = o `Sprite` do Bevy, **0/255**.

### Exemplo `material2d`

Fundo `Water2d` (ruído procedural 128×128 repetível, `in.time`, variante `FOAM`), cinco ladrilhos `Tile2d` (**um** asset, cores por `Tile2dInstance`, cantos por `Masked(0.5)`), um vidro `Glass2d` (`AlphaBlend`, `vertex2d()` balançando; parado sob o roteiro) e três gemas `Sprite` + `SpriteMaterial<Dissolve>` (uma com `flip_x`). Câmera com `ScalingMode::AutoMin` 1200×640 (o alvo offscreen tem o tamanho físico da janela, que o gerenciador de janelas pode mudar). Roteiro: captura no frame 60, o sprite 0 dissolve até 0,5 no 70, captura no 130. PASS: água muda 0,12 entre as capturas (0,03 a 864×957); ladrilhos fora do vidro com erro 0,004 contra o `#[instance]` (1 asset de material); 69 % da caixa do sprite 0 mudou; o centro do sprite 2 mudou 0.

### Para a leva 5 (VFX e quarentena)

Nada da leva 4 bloqueia. O `sprite_game` (leva 6) usa `SurfaceMaterial2d` + `SpriteSurface` como estão; se quiser `#[instance]` ou um flash por sprite sem um asset por sprite, é a prism-0cz.44. A quarentena (prism-0cz.23) atribui pelo label: os pipelines 2D já têm `prism_material_<nome>_2d`/`_sprite`.

## Desvios (Leva 5)

Feito em 2026-11-28 (commits 66f46ca..HEAD): prism-0cz.45 (roteiros independentes da janela), prism-0cz.10 (`prism_vfx` v1) com o resto da prism-0cz.3 (`particles`/`prism_vfx` sobre o `scene::math`) e prism-0cz.23 (quarentena de material). Beads novos: ver "O que fica" abaixo.

**Portão** (só o código versionado, como nas levas 1–4; os `n_body*` do autor não compilam):
- fmt: `rustfmt --edition 2024 --check` nos `crates/*.rs` versionados (sem os exemplos) e nos exemplos versionados com o `rustfmt.toml` deles: limpo.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <cada exemplo versionado> -- -D warnings`, sem feature, com `bevy_prism/debug`, com `bevy_prism/inspector` (+ `material_lab`) e com `bevy_prism/2d,prism_test/2d` (+ `material2d`): limpo.
- testes (`cargo test --workspace --lib --tests`): sem feature **79 suítes, 383 testes** (leva 4: 76, 372); com `bevy_prism/debug` **84, 394**; com `bevy_prism/inspector` **85, 395**; com `bevy_prism/2d,prism_test/2d` **82, 398**; `--doc` **81**. Nenhum SKIP, nenhuma falha; nenhum golden existente mudou. Novos: `prism_vfx` `vfx` (6: `vfx_spawn_count`, `vfx_burst_death`, `vfx_sub_emitter`, `vfx_sort`, `vfx_collide_depth`, `vfx_collide_control`) e `boundary` (3), `material_quarantine`, `error_material::tests::label_owner`.
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, sem feature, com `inspector` e com `2d`: limpo.
- Exemplos (build debug, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; 600 no `rock`, `grass` e `material_lab`; 640 no `grass` com `PRISM_INSPECTOR_CHECK=1`), com a janela aberta a **864×957** pelo gerenciador: com `--features inspector` os **15 da leva 4 + `vfx` imprimem PASS** (o `shading_models` voltou a passar; o `grass` com o roteiro do inspector, o `material_lab`), sem feature os 14 + `vfx`, `material2d` PASS com `--features 2d`; `bench_raw_vs_prism` e `std_bench` saem 0. Nenhum "unresolved import". Captura: `docs/img/phase-5/vfx.png`.
- Disco: 16 GB livres no início; o `target/debug/examples` foi apagado uma vez (7,5 GB → 15 GB).

### Roteiros independentes da janela (prism-0cz.45)

- **Causa:** a imagem offscreen das capturas seguia o tamanho físico da **janela**; com o Mac só no ecrã interno o gerenciador abre 864×957 no lugar de 1200×640, a câmera perspectiva (fov vertical) corta as esferas das pontas do `shading_models` e o roteiro compara duas esferas fora da imagem.
- **Correção no `PrismExamplePlugin`, não nos roteiros:** a imagem offscreen tem o tamanho **pedido** pelo exemplo (`WindowPlugin::primary_window.resolution`, lido no `finish`) × o fator de escala da janela (`offscreen_size`); sem pedido, o da janela como antes. Os roteiros veem sempre a cena que foram escritos para ver (por pixel ou por `world_to_capture`), em qualquer tela. A apresentação na janela mostra a imagem inteira com a proporção dela (quad `aspect × 1` e `ScalingMode::AutoMin`, faixas pretas; com o inspector o `ImageNode` estica, só cosmético). O `PRISM_SCREENSHOT` sai do tamanho pedido (com `PRISM_SCALE_FACTOR=1`, 1200×640). A saída imprime `capturas: imagem offscreen WxH px`.
- **`grass`:** a tela dividida usava o tamanho da janela para os viewports; agora cada câmera divide o próprio alvo (`physical_target_size`). O `material2d` mantém o `ScalingMode::AutoMin` da leva 4 (sem efeito agora sob o roteiro).

### `prism_vfx` v1 (prism-0cz.10)

- **API como no §5.2**, com estas diferenças:
  - `VfxRender::billboard(material)` no lugar de `VfxRender::Billboard { material }` (o material é genérico: um `SurfaceMaterial` que implementa **`VfxMaterial`** — `set_instances(GpuBuffer<InstanceTransform>)`, chamado quando o efeito cria os buffers — e lê as instâncias de um `#[storage(read)]`). Um asset de material **por efeito**. O `vertex()` usa `bevy_prism::vfx::draw::billboard(in, inst)`; a cor da partícula é lida no `surface()` pela instância (`<material>::instances[in.instance_index].color`): o quad não tem atributo de cor e a cor de vértice do `VertexOut` não chega ao fragmento.
  - Para o billboard, o `bevy_prism::scene` (compat, prism-0cz.3) ganhou `camera_position()`, `camera_right()`, `camera_up()`, `camera_forward()` (os dois backends): o `VertexInput` não tem a view.
  - A colisão não chama código do usuário: `collide = Depth` no `#[vfx]` escolhe o kernel; a resposta é do efeito, `ParticleEffect::collision(VfxCollision { bounce, friction, thickness, floor })` (o `bounce` não é `#[param]`). `floor: Some(y)` reproduz a política do `particles` da Fase 2: abaixo do chão onde a depth não vê nada, morre; `ParticleEffectStats::tunnel` conta as que ficaram abaixo do chão visto.
  - `ParticleEffect` é um componente só (o tipo do efeito vem do `Handle<M>`; `add_vfx_module::<M>()` registra os sistemas do tipo); `.burst(n)`, `.spawn_rate(r)`, `.on_death_of(pai, n)`, `.sort(..)`, `.with_stats()` (contadores para a CPU: `ParticleEffectStats { alive, inversions, tunnel, born, deaths }`), `.seed(..)`; `VfxRuntime::spawned_until(frame)` (nascimentos pedidos, para conferir contagens).
  - `bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, random, random3, random_direction, random_in_sphere, hash_seed, life01}`; `Particle` é um `alias` do `bevy_prism::vfx::types::Particle` (o `GpuType` registra o módulo `types`). `SpawnInput` tem `particle` (padrão), `index`, `seed`, `time`, `dt`, `origin`, `world_from_local`, `from_event`, `parent`. O `prism_vfx` integra `pos += vel * dt`, envelhece e mata (`age >= life`) **depois** do `update()`.
- **Por frame** (gravado por um sistema só no `PreUpdate`, todas as fases de todos os efeitos em ordem): `vfx_begin` (uma thread: contadores) → nascimentos (`frame.spawn_n` da taxa × dt + burst, nos slots de uma **lista de mortos na GPU**) → `update` (reconstrói a lista com um `atomicAdd` global por workgroup; grava os eventos de morte se o efeito tem filhos) → nascimentos por evento dos filhos (`ArgsFromCount` sobre o contador do pai + dispatch indireto; **no mesmo frame**, não no seguinte) → por câmera (`AfterPrepass`) colisão/chave → `Compact` → `vfx_split` → `RadixSort` → `ArgsFromCount` → `vfx_gather` → `GpuInstances::indirect_at` + `InstancedMaterial`. A simulação é **um** kernel por tipo (`VfxSim<M>`, `Kernel` implementado à mão, fase num uniform), com o módulo de bindings `prism_generated::<efeito>` (o que o módulo do usuário importa para `params`); o shader gerado (`prism_gen/vfx_<efeito>.wesl`) entra no `Assets<Shader>` com handle estável como os templates de material (no `embedded://` o `package::` do módulo do usuário resolve no pacote errado). Sem câmera que precise (sem colisão e sem ordem), o `Compact` junta os índices das vivas direto (sem chaves) e tudo roda no `FrameStart`.
- **Desempenho (critério ≤ +10 %):** a partícula fica em **dois buffers** (`ParticleCore` 32 B: pos/idade/vel/vida, o que a colisão e a ordenação leem; `ParticleLook`: cor, tamanho, custom, que o `update` só grava se o usuário mudou — comparação de bits). Com o `Particle` de 80 B num buffer só, o `particles` gastava 4,25 ms. `PRISM_GPU_TIMINGS=1`, `PRISM_EXIT_AFTER=600`, mesma máquina e janela: **v0.4.0 3,62–3,66 ms, Leva 5 3,68 ms** (+0,5–1,7 %), com vivas 526k..1045k (v0.4.0: 545k..1046k; taxa 400 000/s). Por nó: o `update` 0,65 ms vs o `simulate` 0,63; a colisão 0,37 vs 0,34; o `gather` 0,87 vs 0,49 (lê dois buffers); o `sort/scatter` 1,29 vs 1,29; as três `Sum` + `stats` da v0.4.0 viraram um `vfx_stats` de 0,06 ms.
- **`particles` reescrito:** 166 linhas (≤ 178). Mesmas verificações, menos uma: "vivas abaixo do chão ≤ N/1000" (informativa na Fase 2, contava também as fora da tela) saiu; ficaram 0 inversões, `tunnel ≤ 10` por frame (medido 0) e as vivas plausíveis. Ganhou `ExampleCaptureCamera` (captura offscreen). Os shaders antigos (`assets/shaders/particles/*`) foram apagados; o guia `advanced-compute.md` ainda os cita (leva 6).
- **Exemplo `vfx`:** foguetes (`Rocket`) com sub-emissor de 160 faíscas (`Burst`, `collide = Depth`) e um esmeril de faíscas (`Sparks`) contra três blocos. Roteiro: 0 inversões, 0 túnel, faíscas vivas até ~9400, **nascimentos da explosão = 160 × mortes de foguetes** (contadores acumulados `born`/`deaths`, lidos do mesmo frame). Captura: `docs/img/phase-5/vfx.png` (1200×640).
- **Testes (`crates/prism_vfx/tests/vfx.rs`, dt fixo 1/60):** `vfx_spawn_count` (600/s: vivas = pedidas até o frame lido, ±10, em 120 leituras); `vfx_burst_death` (500 → 0 no frame em que `age ≥ life`; um segundo burst da capacidade inteira cabe: os slots voltaram à lista); `vfx_sub_emitter` (100 mortes → exatamente 300 filhos, no frame da morte ou no seguinte; `deaths = 100`, `born = 300`); `vfx_sort` (0 inversões em ~80 leituras e a lista desenhada lida de volta em profundidade não crescente); `vfx_collide_depth` (chuva sobre o chão com `DepthPrepass` + `NormalPrepass`: 0 túnel, 0 vivas abaixo do chão) e o controle `vfx_collide_control` (sem colisão, 79 % abaixo).
- **Fronteira:** `prism_vfx/tests/boundary.rs` — nem o `Cargo.toml` nem o código citam o `prism_bevy_compat`, e o WESL da crate não importa `bevy_pbr`/`bevy_core_pipeline`/`bevy_sprite_render`. Nenhuma lacuna de API pública precisou de atalho (R6).
- **Feature `vfx`** no `bevy_prism`, padrão (P8): `bevy_prism::vfx`, o `PrismVfxPlugin` no `PrismPlugins` e o prelude.
- **Limites da v1:** a simulação usa 8 storage buffers (o limite padrão do WebGPU); a ordem e a colisão supõem uma câmera (os passos depois do kernel por câmera rodam uma vez); os filhos nascidos por evento entram no desenho do frame seguinte quando o efeito não tem kernel por câmera.

### `scene::math` no `particles` e no `prism_vfx` (prism-0cz.3)

A colisão do `prism_vfx` (`collide.wesl`) usa `bevy_prism::scene::math::{uv_from_ndc, linear_depth, perspective_near}` com o `view` e a `depth` do `#[view]`; o `particles` usa o `prism_vfx`. Com isso só o guia `materials.md` §10 resta do bead (leva 6, junto do prism-0cz.13).

### Quarentena de material (prism-0cz.23)

- **Onde:** `prism_material::error_material` (o handler do `prism_gpu` já atribuía e devolvia `Ignore` desde a Fase 4; não mudou). Por tipo (`add_surface_material::<M>()`), um sistema lê os erros novos do `GpuErrorLog` marcados `quarantined` cujo dono é um label de `M` (`prism_material_<nome>_{main,prepass,deferred,instanced_*,2d,sprite}`, `owns_label`) e troca o `MeshMaterial3d<M>` das entidades pelo **`ErrorMaterial`** (um `StandardMaterial` sem luz com xadrez 8×8 magenta/preto, nearest) + `MaterialQuarantine { owner, material }`. A troca é direta no `Update` (não pela `MaterialSwaps` do `prism_asset`, que o `prism_material` não conhece). Volta no `Modified` do asset do material ou do módulo WESL do usuário, ou com a mensagem `RestoreQuarantined` (`InspectorCommand::RestoreMaterials`, botão **Voltar** no painel Errors de um erro de material em quarentena). Se o erro continuar, a quarentena volta.
- **C10 medido:** o pipeline com um alvo de cor a mais que o fragment não escreve é **aceito** na criação; o erro vem no `set_pipeline` do desenho ("Render pipeline targets are incompatible with render pass … RenderPipeline with 'prism_material_broken_target_main' label …") — com o label, então a fonte (1) da §5.6 basta e o plano B (estado `Err`) não foi preciso.
- **Teste `material_quarantine`** (`prism_inspector_core`): duas entidades no xadrez, `ErrorEntry` de GPU com dono `material broken_target` em quarentena, 30 frames sem sair e sem erros novos; **a correção é a edição do material** (`#[variant] broken = false`, que muda a chave e re-especializa), não o módulo: o erro está no `specialize` do Rust, que um hot reload do WESL não muda. Depois, quebrado de novo → quarentena de novo → o "Voltar" do inspector devolve o material. O `gpu_error_attribution` da Fase 4 continua PASS.
- **Fora:** o caminho instanciado (`InstancedMaterial`), 2D, sprite e pós ainda não trocam de material (os labels são reconhecidos, mas não há troca) — bead no v0.5.1. O caminho do `Modified` do módulo do usuário não tem teste.

### O que fica (beads)

- **prism-0cz.46** (v0.5.1): quarentena no caminho instanciado, 2D, sprite e pós; teste do caminho "módulo do usuário modificado".
- **prism-0cz.47** (v0.5.1): `prism_vfx` com várias câmeras (ordem por view) e um material de billboard pronto / cor da instância sem passar pelo `surface()`; layout de partícula do usuário (P7) fica para a v2.
- **prism-0cz.48** (v0.5.0, bloqueia o prism-0cz.13): guias — `advanced-compute.md` cita os shaders apagados do `particles`; `vfx.md`; `materials.md` §10 (o resto do prism-0cz.3, fechado).

### Para a leva 6 (demos e marco)

Nada bloqueia. A demo `vfx` (prism-0cz.12) já existe como exemplo com roteiro (fogos com sub-emissor + faíscas com colisão); a leva 6 pode polir a cena e reaproveitar o roteiro. O `toon_scene` e o `sprite_game` usam o que as levas 2–4 entregaram; os roteiros devem usar o tamanho pedido da janela (o `PrismExamplePlugin` cuida da imagem offscreen).

## Desvios (Leva 6 e v0.5.0)

Feito em 2026-11-28 (commits b520d2e..HEAD): prism-0cz.12 (as três demos) e prism-0cz.48 (guias, com o `materials.md` §10 que restava do prism-0cz.3), os dois fechados; CHANGELOG `[0.5.0]`, README e capturas. O marco prism-0cz.13 fica pronto (todas as dependências fechadas); a tag local `v0.5.0` é do autor. Bead novo: prism-0cz.49 (`resolve()` no `light@1.x`, marco v0.5.1).

**Portão** (só o código versionado, como nas levas 1–5; os `n_body*` do autor não compilam):
- fmt: `rustfmt --edition 2024 --check` nos `crates/*.rs` versionados (sem os exemplos) e nos exemplos versionados com o `rustfmt.toml` deles: limpo.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <cada exemplo versionado> -- -D warnings`, sem feature, com `bevy_prism/debug`, com `bevy_prism/inspector` (+ `material_lab`) e com `bevy_prism/2d,prism_test/2d` (+ `material2d`, `sprite_game`): limpo.
- testes (`cargo test --workspace --lib --tests`): sem feature **79 suítes, 383 testes**; com `bevy_prism/debug` **84, 394**; com `bevy_prism/inspector` **85, 395**; com `bevy_prism/2d,prism_test/2d` **82, 398** (iguais aos da leva 5: a leva 6 não mexeu nas crates); `--doc` **81** (com `bevy_prism/2d`: **84**). Nenhum SKIP, nenhuma falha; nenhum golden mudou. (Atenção ao rodar o portão: `BEVY_ASSET_ROOT` exportado para os exemplos quebra os testes do `prism_asset`, que leem os próprios assets; só nos exemplos.)
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, sem feature, com `inspector` e com `2d`: limpo.
- Exemplos (build debug, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; 600 no `rock`, `grass` e `material_lab`; 640 no `grass` com `PRISM_INSPECTOR_CHECK=1`): com `--features inspector` os **15 que verificam desde a leva 5 + `toon_scene` (16) imprimem PASS** (`boids`, `fluid`, `game_of_life`, `grass` e o roteiro do inspector, `headless_sum`, `instances`, `particles`, `post_effects`, `readback_bench`, `rock`, `shading_models`, `surface_basic`, `vfx`, `water`, `material_lab`); sem feature, os mesmos menos o `material_lab`; com `--features 2d`, `material2d` e `sprite_game` PASS; `bench_raw_vs_prism` e `std_bench` saem 0. Nenhum "unresolved import" em nenhum log.
- Disco: 10 GB livres no início (`target/debug` com 69 GB); o `target/debug/examples` foi apagado três vezes no portão (6/6/5 GB → 9 GB); 9,5 GB no fim.

### Demo `toon_scene` (prism-0cz.12)

- **Cena:** três personagens (corpo e cabeça esféricos, chapéu listrado, nariz) e dois objetos (toro, cubo), todos `model = Toon` (`ToonPaint`, `assets/materials/toon_scene.wesl`, 3 bandas em `Surface.custom.x`); chão `StandardMaterial`; direcional e pontual com sombra; o `Outline` e a vinheta do usuário com os mesmos `assets/post/{outline,vignette}.wesl` do `post_effects`. Fora do roteiro os personagens balançam e a pontual dá a volta na cena; Espaço liga e desliga o pós (`PostWeight`).
- **Vinheta preta**, não a cor do `post_effects`: no `AfterTonemap` a cor da vinheta é misturada na saída, e (0,05, 0,02, 0,08) linear clareava o contorno perto das bordas até ~0,1 em sRGB, o que confundia a contagem de pixels pretos.
- **Roteiro:** captura só com a direcional, sem o pós (frame 50; a pontual começa apagada sob o roteiro); liga a pontual; captura sem o pós (90, o controle); liga o pós; captura com ele (140). As silhuetas são as das seis esferas (corpos e cabeças) projetadas com `world_to_capture`. PASS: **menor razão pixels pretos no anel da silhueta / perímetro 2,7** com o pós e **0 pixels pretos** sem ele; picos do histograma da luminância dentro de 0,8 r de cada corpo: **[4, 4, 4] só com a direcional** (critério: 2 ≤ picos ≤ bandas + 2 = 5) e **[5, 6, 6] com as duas luzes** (só informado).
- **Bandas por luz (P3) — desvio do critério:** o §7 pede ≤ bandas + 2 picos "nos objetos toon"; com a direcional e a pontual dá 5–6, porque o `Toon` quantiza por luz e as faixas das duas se somam (com a atenuação da pontual variando dentro de uma faixa). Como decidido na P3, o `light@1` não mudou: o roteiro exige o limite sob uma luz (o que o contrato garante) e informa o caso de duas; o `resolve()` depois da soma virou o **prism-0cz.49** (v0.5.1). O guia `lighting.md` documenta o efeito.
- Captura: `docs/img/phase-5/toon_scene.png` (1200×640, frame 200, as duas luzes e o pós).

### Demo `sprite_game` (prism-0cz.12, feature `2d`)

- **Cena:** `Camera2d` (`ScalingMode::AutoMin` 1200×640, `Msaa::Off`); cinco inimigos com arte própria — uma água-viva de um olho só (sino em cúpula, olho com pupila, três tentáculos ondulados), desenhada por SDF numa textura 96×72 com o alfa suavizado (`Sprite` tingido + `SpriteMaterial<EnemySkin>`, um asset por inimigo: flash e dissolve independentes); o jogador (um planador em crescente, também por SDF, 88×48) e os tiros são `Sprite` comuns; céu `Sky2d` (`SurfaceMaterial2d` sem textura: gradiente, faixas que descem e três camadas de estrelas por hash, animado pelo `in.time`); pós 2D `Crt` (`core = "2d"`, `AfterTonemap`, **sem `reads`**: linhas de varredura de 2 px a 0,7 e um tom). Fora do roteiro o jogador atira, cada inimigo morre com três golpes e renasce.
- **Roteiro sem tiros** (determinístico): o roteiro dá os golpes no inimigo 0 nos frames 70, 80 e 90; sob o roteiro o flash e o dissolve contam em frames (dissolve de 0 a 1,05 em 40 frames). Capturas: 60 (antes), 71 (flash), 140 (dissolve terminado), 152 (`PostWeight(0)`). PASS: **19 013 pixels do inimigo 0 (tom magenta) → 0** em 40 frames, o vizinho 19 013 → 19 163; **18 275 pixels brancos** na caixa no golpe; o céu muda 0,019 numa região sem sprites; razão de luminância linhas escuras/claras **0,83–0,84 com o pós e 1,00 sem**.
- **R5 (custo de `SpriteExt<M>`):** o tipo do Bevy é privado e não foi contado; o roteiro informa os assets do usuário (5 `EnemySkin`). O comportamento está documentado no `2d.md`; um asset só por tipo, com `#[instance]` no sprite, continua no prism-0cz.44.
- **Arte própria (depois da v0.5.0):** os inimigos eram uma cópia quase fiel do alienígena "caranguejo" de um jogo de fliperama clássico, e a nave seguia o mesmo estilo; trocados pela água-viva e pelo planador acima, sem semelhança com personagens de jogos existentes. A mecânica e os limiares do roteiro não mudaram.
- Captura: `docs/img/phase-5/sprite_game.png` (1200×640, reduzida da imagem offscreen 2400×1280; `PRISM_EXIT_AFTER=112`: o inimigo 0 no meio do dissolve, com a borda acesa; o roteiro ainda não terminou nesse frame, então essa execução imprime FAIL "esperando as capturas" — só serve para a imagem).

### Demo `vfx` (prism-0cz.12)

- O exemplo da leva 5 já tinha a cena pedida (foguetes com sub-emissor e faíscas com colisão). O roteiro passou a cobrir a §5.3 inteira: além de ordem (0 inversões), colisão (0 túnel) e sub-emissor (nascimentos = 160 × mortes), **nascidos = pedidos** nos dois emissores por taxa (`ParticleEffectStats::born` contra `VfxRuntime::spawned_until(frame)`, o "taxa × tempo" do `vfx_spawn_count`) e **foguetes vivos = nascidos − mortos** (cada foguete morre no fim da vida, o `vfx_burst_death` num emissor contínuo). PASS: 196 leituras, erro 0 em 392 conferências, conservação sempre exata. A captura `vfx.png` da leva 5 continua valendo.

### Guias (prism-0cz.48)

- Novos: `docs/guide/lighting.md` (`model = Custom`, `LightInput`/`AmbientInput`, `light_std`, modelos prontos, bandas por luz, restrições), `post-processing.md` (`PostProcessMaterial`, atributos, `reads` e MSAA, pós 2D), `2d.md` (`SurfaceMaterial2d`, `#[instance]`, `vertex2d()`, `SpriteSurface`) e `vfx.md` (`prism_vfx`: módulo, nascimentos e sub-emissores, colisão, desenho com `VfxMaterial`, contadores, custo, limites).
- `materials.md` §10 reescrito para o `bevy_prism::scene` completo (tabela das funções, requisitos, `reads_scene_color`, `scene::math`); §5 lista os modelos novos; links para os guias da Fase 5.
- `advanced-compute.md`: os exemplos de código não citam mais `shaders/particles/{collide.wesl,draw.wgsl}` (apagados na leva 5); a colisão aponta para `crates/prism_vfx/src/wesl/collide.wesl` e o guia de partículas.

### Regra de marcos

- **Desvios das levas 1–6 → beads** (todos com marco): leva 1 prism-0cz.36; leva 2 prism-0cz.37, .38; leva 3 prism-0cz.39, .40, .41; leva 4 prism-0cz.42, .43, .44 (e a .45, fechada na leva 5); leva 5 prism-0cz.46, .47 (e a .48, fechada aqui); leva 6 prism-0cz.49. Todos dependências do prism-0cz.32 (v0.5.1).
- **Marco v0.5.1 (prism-0cz.32), revisado:** 0cz.15, .16, .19, .20, .21, .22, .24, .25, .27, .30, .36, .37, .38, .39, .40, .41, .42, .43, .44, .46, .47, .49, prism-aov.43, prism-sjr.27, prism-sjr.28.
- **Marco v0.5.2 (prism-0cz.33), revisado sem mudança:** 0cz.7, .8, .9, .11, .14 (e depende do 0cz.32).
- Todo bead aberto do épico prism-0cz está num dos três marcos. O épico Transversal (prism-3xc: .4, .5, .9, .10, .11, .13, prism-aov.46) foi revisado e nada muda.
