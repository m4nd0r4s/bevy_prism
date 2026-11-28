# Changelog

Todas as mudanças relevantes do Prism. O formato segue o [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/), e o projeto usa [versionamento semântico](https://semver.org/lang/pt-BR/). Antes da 1.0, mudanças incompatíveis podem acontecer em versões menores.

## [Não lançado]

### Alterado

- **`sprite_game` com arte própria:** os inimigos (antes uma cópia quase fiel do alienígena "caranguejo" de um fliperama clássico) viraram uma água-viva de um olho só e a nave virou um planador em crescente, ambos desenhados por SDF no próprio exemplo, sem semelhança com personagens de jogos existentes. Mecânica e roteiro iguais (PASS); captura `docs/img/fase-5/sprite_game.png` refeita.

## [0.5.0] — Fase 5: Expansão (luz, pós, 2D e VFX)

Marco prism-0cz.13: luz própria (`light()`/`ambient()`) com modelos prontos, `bevy_prism::scene` completo, `PostProcessMaterial`, materiais 2D e sprites, partículas na GPU (`prism_vfx`) e quarentena de material, com três demos (`toon_scene`, `sprite_game`, `vfx`). Desenho, desvios de cada leva e números em [`docs/fase-5-design.md`](docs/fase-5-design.md); guias novos em [`docs/guia/iluminacao.md`](docs/guia/iluminacao.md), [`docs/guia/pos.md`](docs/guia/pos.md), [`docs/guia/2d.md`](docs/guia/2d.md) e [`docs/guia/vfx.md`](docs/guia/vfx.md); `bevy_prism::scene` em [`docs/guia/materiais.md`](docs/guia/materiais.md) §10.

### Adicionado

- **Luz própria** (`#[material(model = Custom)]`, contrato `bevy_prism::light@1`, [`docs/surface-contract.md`](docs/surface-contract.md) §7): o fragment gerado troca o `apply_pbr_lighting` do Bevy por um loop próprio que chama o `fn light(l: LightInput, s: Surface)` do módulo por luz (direcional, pontual, spot, rect) e o `fn ambient(a: AmbientInput, s: Surface)` opcional. Helpers `bevy_prism::light_std` (`standard`, `standard_diffuse`, `standard_ambient`, `lambert`, `half_lambert`, `specular_ggx`, `fresnel_schlick`): `standard` + `standard_ambient` = `StandardMaterial` em 0/255 com spot, rect e env map (`light_custom_equals_standard`). Assinatura errada: erro `prism::light` com arquivo:linha (log, `SurfaceDiagnostics`, portão do hot reload). Funciona no caminho instanciado; o inspector mostra o modelo.
- **Modelos prontos** `model = Toon | Foliage | Cloth` (`bevy_prism::shading::{toon, foliage, cloth, brdf}`), com parâmetros em `Surface.custom` (0 = padrão); BRDFs conferidas contra a CPU (≤ 5,8e-5) e um golden por modelo.
- Feature **`area_lights`** do `bevy_prism` (liga `bevy/area_light_luts` pela compat): `RectLight` no `StandardMaterial` e no loop próprio.
- **`bevy_prism::scene` completo** (material e pós, a mesma API): `has_depth`/`depth_raw`/`depth_linear`/`fragment_depth_linear`, `has_normal`/`normal`, `has_motion`/`motion`, `has_color`/`color`, `world_position`, `screen_uv`, `camera_position`/`camera_right`/`camera_up`/`camera_forward`; `#[material(reads_scene_color)]`; `bevy_prism::scene::math` (funções puras para kernels: `ndc_from_uv`, `uv_from_ndc`, `perspective_near`, `linear_depth`, `world_position`, `project`). Contra a CPU: depth 2,5e-5 m, posição 2,6e-5 m.
- **`PostProcessMaterial`** (`#[derive(PostProcessMaterial, Component)]`, `app.add_post_process_material::<T>()`): `fn post(in: PostInput) -> vec4<f32>` em WESL, executor próprio na compat com os estágios `Early`/`BeforeTonemap`/`AfterTonemap`, câmeras 3D e 2D (`core = "3d" | "2d" | "both"`), `reads(depth, normal, motion)` do prepass (sem o prepass ou com MSAA: um aviso e o efeito pulado), `#[param]`/`#[texture]`/`#[variant]`, `#[weight]`/`#[order]` por efeito e `PostWeight` por câmera; `PostPipelineCount`. A vinheta escrita pelo usuário = `Vignette` do Bevy em 0/255.
- **2D** (feature **`2d`** do `bevy_prism`): `SurfaceMaterial2d` (`impl Material2d` direto, contrato `bevy_prism::surface2d@1`, `fn surface2d()`, `vertex2d()` opcional, `blend = Opaque | Masked(c) | AlphaBlend`, `#[instance]` pelo `MeshTag` com um desenho, `#[storage(read)]`), igual ao `ColorMaterial` em 0/255; `SpriteSurface` sobre o `SpriteMaterial<M>` do Bevy (`fn sprite()`, `bevy_prism::sprite::{sprite_texture, sprite_texture_at, sprite_final}`: atlas, flip e tint do `Sprite` valem, 0/255 contra o Bevy).
- **`prism_vfx` v1** (feature `vfx`, padrão; só a API pública do Prism): `#[derive(VfxModule)]` com `spawn()`/`update()` em WESL, `ParticleEffect` (`spawn_rate`, `burst`, `on_death_of(pai, n)` no mesmo frame, `sort(VfxSort::BackToFront)`, `collision(VfxCollision)` com a depth do prepass, `with_stats()` → `ParticleEffectStats`), desenho por `VfxRender::billboard` com um `SurfaceMaterial` do usuário (`VfxMaterial`, `bevy_prism::vfx::draw::billboard`). O `particles` reescrito sobre ele: 166 linhas, GPU 3,68 ms contra 3,62–3,66 ms da v0.4.0.
- **Quarentena de material** (feature `debug`): um erro de GPU atribuído a `prism_material_<nome>_<pass>` troca as entidades pelo `ErrorMaterial` (xadrez magenta) até o material ou o módulo mudar, ou o botão **Voltar** do painel Errors (`InspectorCommand::RestoreMaterials`).
- **Demos de aceitação** com roteiro `PRISM_EXIT_AFTER`: `toon_scene` (Toon com sombras de direcional e pontual, `Outline` + vinheta), `sprite_game` (`--features 2d`: flash e dissolve por `SpriteSurface`, céu `SurfaceMaterial2d`, pós 2D) e `vfx` (fogos com sub-emissor e faíscas com colisão, com as verificações de contagem, ordem, colisão e sub-emissor). Também os exemplos `shading_models`, `post_effects` e `material2d`. Capturas em `docs/img/fase-5/`.
- **`prism_test`**: preview 2D (`render_preview_2d`, `PreviewScene2d`, feature `2d`), pós na câmera do preview (`PreviewSettings::post`), `PrepassSet::DEPTH_NORMAL_MOTION` e captura de avisos do log (`GpuTestContext::logs`).
- `prism_asset::MaterialReloaded` e `unsaved_fields` (o `*` do inspector some quando o arquivo recarregado iguala o valor em memória).

### Mudado

- A imagem offscreen dos exemplos (sob `PRISM_EXIT_AFTER`) tem o tamanho **pedido** pelo exemplo, não o da janela: os roteiros não dependem do gerenciador de janelas (prism-0cz.45).
- `InstancedMaterial`: labels `prism_material_<nome>_instanced_<main|prepass|deferred>` (o painel Materials, o contador de pipelines e a atribuição de erros acham o dono).
- Os templates gerados só entram no `Assets<Shader>` depois de o módulo do usuário (e os módulos do Bevy que importam) carregar (`PendingTemplates`).
- O painel Buffers do inspector só lê da GPU com a aba visível.
- `particles` usa o `prism_vfx`; os shaders `assets/shaders/particles/*` foram apagados.

### Corrigido

- "unresolved import" no arranque (tipado e dinâmico) quando um pipeline compilava antes de o `.wesl` do usuário carregar (prism-0cz.31).
- O `*` (não salvo) do inspector continuava depois de o `.mat.ron` ser recarregado do disco (prism-0cz.28).
- O painel Buffers lia da GPU com outro painel aberto (prism-0cz.29).
- **Inspector, painel Textures** (prism-sjr.32): a captura `inspector_textures.jpg` mostrava só o xadrez e glifos minúsculos num canto. O visualizador estava certo. A textura escolhida de início (`Image#10` no `grass`) é uma página do atlas de fonte do Bevy (`FontAtlasSet`, 512×512): glifos brancos com a cobertura no alfa, com 0,9% dos pixels com alfa > 0, e o resto transparente. Agora:
  - `TextureEntry::font_atlas` marca essas páginas. A lista mostra "(fonte)", o detalhe explica o conteúdo, e a escolha padrão (`default_texture`) pula os atlas.
  - Um alvo de render ou de storage não diz mais ter cópia na CPU (`cpu_data` falso), porque essa cópia é só o preenchimento inicial. O `ReadTexel` dele devolve "só GPU" em vez de zeros.
  - O roteiro do `grass` confere a escolha padrão e escolhe a imagem offscreen da cena para a captura, refeita com conteúdo visível.
  - Desmarcar o A já mostra o RGB opaco (ignorar o alfa). O guia agora diz isso.
- **Inspector, painel Materials**: com o resultado do último save ao lado, o botão "Salvar como <caminho>" encolhia e o texto dele vazava por cima das linhas vizinhas. A linha de ações agora quebra.
- **`material_lab`**: a captura 4 (glTF) era igual à 2, porque a cena já começa remapeada. Agora o passo do glTF escolhe o `Rock` derivado do `rock_a` no painel, que mostra o albedo `textures/moss.png`. Capturas 3 a 7 refeitas.

### Testes

- Suítes novas: `light_custom`, `shading_brdf`, `shading_models`, `surface_instances_custom`, `inspector_custom`, `scene_material`, `lib_scene_math`, `post_process`, `material2d`, `sprite_surface`, `golden_2d`, `startup_imports`, `buffers_hidden`, `material_quarantine`, `instanced_labels` (unitário da compat), `prism_vfx` (`vfx`, `boundary`). Nenhum golden anterior mudou.
- `widget_texture_view_color_alpha_and_checker`: textura 2×2 com cores conhecidas e alfa 255/0/128. Cada pixel dos dois visualizadores, com e sem o A, bate com a conta do shader (desvio máximo 0,5/255). O xadrez aparece só onde o alfa é menor que 1.
- `inspector_core_textures_atlas_and_render_target` (atlas marcado, alvo de render "só GPU", texel da CPU) e `default_texture_skips_3d_and_font_atlases`.

### Limitações conhecidas

- O `Toon` quantiza por luz: com duas luzes, mais degraus que as bandas (a `toon_scene` mede 5–6 picos de luminância com 3 bandas; 4 sob uma luz). `resolve()` depois da soma: prism-0cz.49.
- Rect lights no `light()` por um ponto no centro (erro médio 0,16/255; prism-0cz.37); o `.mat.ron` com `model: Custom` sem teste (prism-0cz.38) e sem `reads_scene_color` (prism-0cz.36).
- Pós: ordem contra os efeitos do Bevy não garantida (prism-0cz.40), sem MSAA com `reads` (prism-0cz.41), sem `#[storage]` (prism-0cz.39), sem inspector/`.mat.ron`.
- 2D: sem debug (prism-0cz.42), sem inspector/`.mat.ron` (prism-0cz.43), sem `Varyings`/`#[instance]` no sprite (prism-0cz.44).
- Quarentena só para `MeshMaterial3d<M>`; instanciado, 2D, sprite e pós ainda não trocam (prism-0cz.46).
- `prism_vfx`: uma câmera para a ordem e a colisão; sem material de billboard pronto (prism-0cz.47); `Particle` fixo.

## [0.4.0] — Fase 4: Assets e ferramentas

Marco prism-sjr.17: materiais e kernels como dados, hot reload com portão de validação, pre-warm, remapeamento de glTF, debug nos shaders (inspetores de pixel e de thread, modos de visualização, detector de NaN/Inf) e o inspector em Feathers. Desenho, desvios de cada leva e números em [`docs/fase-4-design.md`](docs/fase-4-design.md); guias em [`docs/guia/materiais.md`](docs/guia/materiais.md) §12, [`docs/guia/debug.md`](docs/guia/debug.md) e [`docs/guia/inspector.md`](docs/guia/inspector.md).

### Adicionado

- **`.mat.ron` tipado** (`prism_asset`, feature `assets` do `bevy_prism`, padrão): `type:` pelo nome curto ou pelo caminho Rust, `params`/`textures`/`variants`/`blend`, erros com arquivo:linha:coluna e "você quis dizer". `MatFields` gerado pelo `#[derive(SurfaceMaterial)]` (campos por nome com esquema). `add_surface_material_asset::<M>()`.
- **Herança** (`parent:`), com ciclos detectados (`AssetLoadFailedEvent` com a cadeia) e o mesmo pipeline quando as variantes são iguais.
- **`DynamicSurfaceMaterial`**: material sem tipo Rust (`.mat.ron` com `shader:` ou `DynamicSurfaceDef` em código), pelo caminho apagado do `prism_bevy_compat` (forward, prepass, sombras, deferred), igual ao tipado em 0/255. `set` por nome sem pipeline novo. `DynamicMaterial3d`, `DynamicSurfaceMaterialPlugin`.
- **Save-back** que preserva formatação (`save_material`, `save_material_as`, `MatDocEdit`): só o que difere do pai, uma edição muda uma linha, comentários e ordem ficam; escrita atômica por `MatStore`.
- **Hot reload completo** (feature `hot_reload` = watcher do Bevy): params, texturas (com o toque dos materiais quando o tamanho muda), variantes, corpo, layout, imports e `parent`; o reload do próprio save é ignorado. Harness em memória no `prism_test` (`GpuTestConfig::hot_reload`, `HotAssets`) e contador de pipelines (`prism_bevy_compat::pipelines::snapshot`).
- **Portão de shaders com rollback** (`prism_shader::ShaderGate`): um `.wesl` modificado é recomposto com os defs de cada variante vista e validado antes de chegar ao `PipelineCache`; inválido, a última versão boa volta no mesmo frame (nenhum frame sem desenho) e o erro sai com arquivo:linha; a fonte rejeitada é re-tentada quando outro shader do fechamento é aceito. `GatePreview` valida contra os shaders derivados regenerados (remover `vertex()`/`Varyings` funciona).
- **Pre-warm** (`PipelineRecord::file("prism_pipelines.ron")`, `commands.prewarm(..)`): especializações gravadas e reproduzidas antes do spawn, para tipados e dinâmicos (spawn de 18 pipelines: ~240 ms → ~5–6 ms, `+0`).
- **Remapeamento de glTF** (`GltfRemap`: por nome com `*`, por extras, por arquivo `gltf_material_map.ron` que recarrega), com texturas tiradas do `GltfMaterial`.
- **`.kernel.ron`**: presets de `ComputeJob` (`KernelPresetPlugin`, `GpuResourceNames`), bit a bit iguais ao job montado em código.
- **Debug nos shaders** (feature `debug`, opt-in): `bevy_prism::debug` no WESL (`watch_*`, `is_selected`, `select_thread`, `report_nan`), `DebugWatch`, binding 127 só no fragment e `@group(3)` só no job escolhido; sem a feature, nada muda no layout nem no shader.
- **Inspetor de pixel** (`SurfaceInput`, `Surface`, N/V, cor iluminada e final de cada fragmento no pixel, também instanciado, dinâmico e deferred) e **inspetor de thread** (`watch` e os elementos lidos, por campo de struct).
- **Modos de visualização** (F5): `BaseColor`, `Normal`, `Roughness`, `Metallic`, `Occlusion`, `Emissive`, `Alpha`, `MaterialId`, `VariantId`, `Overdraw`, `NanInf` e `Complexity` (cor pelo tamanho do WGSL composto da variante); depth, motion vectors e deferred pelo overlay do `bevy_dev_tools`. **Detector de NaN/Inf** (F6) e "primeiro NaN" (F7).
- **Inspector** (feature `inspector`, F12): `prism_inspector_core` (modelo e `InspectorCommand`, sem UI) e `prism_inspector` (Feathers): painéis Materials (edição ao vivo, Save/"salvar como", herança), Compute (timings, pausa, passo), Buffers (tabela virtualizada de 1M elementos), Textures, Graph e Errors, barra Debug com seleção de pixel por clique; widgets próprios (`virtual_table`, `plot`, `texture_view`, `graph_view`, `tabs`, `vec_input`, `tree`).
- **Erros de GPU atribuídos** (label ou, sem label no wgpu 30, pelos últimos dispatches) e quarentena do job culpado; **overlay de erros** no jogo.
- `RunInShadowViews` para `ComputeJob` (recursos por view reconhecidos pelo tipo no `@group(1)`); motion vectors do movimento da entidade no caminho instanciado.
- **Exemplo `material_lab`** (demo de aceitação, `--features inspector`): editar `moss_amount` no slider e salvar (1 linha), `rocks.glb` remapeado com `gltf_material_map.ron`, lava dinâmica com NaN plantado achada com F6/F7. Com `PRISM_EXIT_AFTER`, o roteiro roda sozinho com os eventos reais dos widgets e das teclas. Capturas em `docs/img/fase-4/material_lab_*.jpg`.
- `PRISM_INSPECTOR=<painel>` abre o inspector nos exemplos; tempo de CPU do main world na saída dos exemplos.

### Mudado

- Trocar o material de uma entidade (glTF, `AssignMaterial`) acontece no `Update` (`swap_mesh_material`, `MaterialSwaps`), antes do `check_entities_needing_specialization` do Bevy.
- `ComputeJob`: uma cópia do shader por layout (hot reload de layout sem derrubar o app); cópias e núcleos de pipelines sem job por `ComputeJobCache::keep_frames` (120) são soltos; a chave do pipeline não inclui mais o hash do WGSL (edição de corpo recompila no mesmo id).
- Com a feature `inspector`, a câmera de apresentação offscreen dos exemplos é `Camera2d` + `ImageNode` (também a câmera da UI).
- Labels `prism_material_<nome>_<main|prepass|deferred>` e `prism_kernel_*`/`prism_job_*` nos pipelines.
- `SurfaceMaterial: MatFields` (supertrait; o derive já gerava).

### Corrigido

- Kernel com binding novo num hot reload derrubava o app ("Error matching shader requirements against the pipeline").
- Trocar `MeshMaterial3d<StandardMaterial>` por um material Prism depois do `check_entities_needing_specialization` derrubava o app (prism-sjr.24).
- Dois `DynamicSurfaceMaterial` vivos com o mesmo nome e definições diferentes alternavam o módulo registrado a cada `Modified`; agora a primeira definição fica e há um aviso com os dois arquivos (`DynamicDefs::conflicts`).
- Inspector: o painel Buffers acusava "buffer não existe" para buffers de UUID (o de debug).

### Limitações conhecidas

- Só macOS validado: lá a compilação de pipelines é síncrona (um engasgo, nunca um frame vazio); o "antigo até o novo ficar pronto" de Linux/Windows fica para antes da v1 (prism-0cz.18, prism-blr.6).
- Os modos de visualização valem no forward; no deferred a cor sai iluminada (prism-0cz.19). O `Complexity` não foi conferido no caminho instanciado (prism-0cz.30).
- Dois dinâmicos com o mesmo nome e definições diferentes: o segundo desenha com o layout do primeiro (aviso; prism-c9z.11).
- Os pipelines das cópias soltas de um `ComputeJob` ficam na fila do `PipelineCache` (o Bevy 0.20.1 não remove pipelines; o pipeline do wgpu é solto) (prism-3xc.13).
- Inspector: sem preview do material (prism-0cz.22), sem quarentena de material (prism-0cz.23), enum/`blend` só como texto e "salvar como" com caminho fixo (prism-0cz.25), `*` que não sai num reload (prism-0cz.28).
- O `debug_id` dos materiais é por tipo, não por asset (prism-0cz.20).

## [0.3.2] — Grama com sombras e várias câmeras

Patch do marco prism-aov.34: o caminho instanciado entra no prepass e nas sombras, o culling por view vale para várias câmeras e para as sombras, e o limite por estágio conta storage textures e uniforms. Desvios e números em [`docs/fase-3-design.md`](docs/fase-3-design.md) ("Desvios (v0.3.2)").

### Adicionado

- **`GpuInstances` + `InstancedMaterial` no prepass, no G-buffer e nas sombras** (prism-aov.22): itens `NonMesh` nas fases binned `Shadow` (cascatas direcionais e faces de luzes pontuais/spot), `Opaque3dPrepass`/`AlphaMask3dPrepass` e `Opaque3dDeferred`/`AlphaMask3dDeferred`, com o pipeline do `PrepassPipelineSpecializer` do Bevy e os shaders instanciados. `NotShadowCaster` na entidade e `#[material(prepass, shadows)]` valem como numa mesh comum. N instâncias = N entidades comuns, **0/255**, com sombras (direcional + pontual), com depth + normal prepass + SSAO e no deferred. Shader gerado novo `prism_gen/<nome>_instanced_prepass.wesl` (`TemplatePass::InstancedPrepass`, `SurfaceShaders::instanced_prepass`).
- **Slots de view por frame** (`prism_compute::views`, `PrismViewSlots`): câmeras (por `Camera::order`), depois as cascatas de cada câmera, depois as faces de sombra pontuais/spot. `#[view(info)]` dá ao kernel um uniform `PrismViewInfo { slot, kind, camera_slot, view_count, camera_position }`.
- **Jobs `#[view]` nas views de sombra, opt-in** (prism-aov.41): `RunInShadowViews` no job o faz rodar também em cada cascata da câmera (na execução do `BeforePrepass` dela) e em cada face de sombra pontual/spot, antes dos shadow passes. `PrismRenderSystem::in_shadow_views()` faz o mesmo para um sistema de render do Prism.
- **`GpuInstances::per_view(&buffer, &counts, capacity)`** (prism-aov.26): uma lista e uma contagem por slot de view (`first_instance = slot × capacity` no desenho indireto; `VertexInput.instance_index` é o índice no buffer). `ShadowSlots::{Own, Camera}` escolhe a lista das views de sombra (`with_shadow_slots`). `InstanceCount::PerView`, `GpuInstances::consumer_at`, `count_buffer`, `instance_size`.
- **Limites por estágio para storage textures e uniform buffers** (prism-aov.38): `prism_gpu::capabilities::{StageResource, stage_limit, set_stage_limit_override, stage_limit_message, WEBGPU_MAX_STORAGE_TEXTURES_PER_STAGE, WEBGPU_MAX_UNIFORM_BUFFERS_PER_STAGE}`; `GpuCapabilities::{max_storage_textures_per_stage, max_uniform_buffers_per_stage}`; `prism_compute::{check_stage_limit, check_stage_limits}`; `prism_material::specialize::check_stage_limits` (o `specialize` gerado passa a chamá-la). Testes com 5 storage textures, com o limite de uniforms forçado e com OIT (a câmera com OIT tem 7 storage buffers do Bevy no fragment, contra 4 sem).
- **Validação de campos de struct no módulo do usuário** (prism-aov.39): `material::params.campo` e `material::buf[i].campo` com um campo que o struct gerado não tem viram `prism::binding` com arquivo:linha:coluna, "você quis dizer" e a lista dos campos.
- **Exemplo `grass`**: a grama projeta sombra (nela mesma e no terreno) e recebe a de sete árvores; culling por view com `GpuInstances::per_view` e `RunInShadowViews` (planos laterais nas cascatas, LOD de sombra pela distância à câmera, até 40 m); `PRISM_GRASS_CAMERAS=2` (tela dividida, uma lista por câmera) e `PRISM_GRASS_SHADOWS=cascades|camera|off`. A verificação audita cada câmera e cada cascata (0 lâminas fora do frustum), o excesso de lista e, numa quarta captura com `NotShadowCaster`, que a sombra da grama escurece a cena. Screenshot novo em `docs/img/fase-3/grass.jpg`.

### Corrigido

- **Exemplo `grass`, verificação do "eco do vento":** comparava o eco do kernel com os 8 últimos ventos da CPU em todo frame e reprovava leituras certas com mais de 7 frames de idade (comum nos primeiros frames sem o limite de 60 Hz da tela bloqueada) e as repetições do `CpuMirror`. Agora cada leitura nova é conferida uma vez, bit a bit, contra o vento do frame que o `CpuMirror::frame()` etiqueta. O `MaterialGlobals` já chegava no frame certo; teste novo `globals_changed_every_frame_arrive_on_their_frame` (`prism_material`) que muda o global todo frame e o exige.

### Mudado

- A cópia da contagem indireta de um `GpuInstances` com material que entra no prepass ou nas sombras roda no `BeforePrepass` (`prism_instances::count_depth`, também nas views de sombra pontuais/spot); o consumidor da entidade passa para o `BeforePrepass`. Os outros continuam no `AfterPrepass` (`prism_instances::count`).
- O main pass instanciado mantém o `LOAD_PREPASS_NORMALS` quando o material tem prepass (as instâncias estão no normal prepass).
- `RenderSystemDesc::shadow_views` (novo campo, padrão `false`).

### Limitações conhecidas

- A sombra da grama custa ≈ 4–7 ms de GPU por frame (≈ 1M instâncias de lâmina nas 4 cascatas), bem mais que o culling por cascata (≈ +0,9 ms). `grass` com `PRISM_CAPTURE=window`, 120 Hz, `PRISM_NO_VSYNC=1`: 108–112 fps a 1× e 85–89 a 2× (sem a sombra da grama, 158–162 e 120–122, como na v0.3.1). No macOS a janela composta quantiza o tempo de frame no intervalo da tela mesmo sem vsync, então o fps não é proporcional ao custo. Ver [`docs/perf/grass.md`](docs/perf/grass.md).
- `previous_world_from_local` do caminho instanciado é o transform atual (o movimento da entidade não entra nos motion vectors; o do `vertex()` entra).
- `RunInShadowViews` vale para kernels tipados; um `ComputeJob` (reflection) continua só nas câmeras.
- Os slots de view são por frame: o `GpuInstances::per_view` precisa de `slots × capacity` instâncias no buffer (os slots que não cabem não desenham, com aviso).

## [0.3.1] — Fase 3: fechamento

Patch que fecha as pendências pequenas da Fase 3 (marco prism-aov.33). Desvios e números em [`docs/fase-3-design.md`](docs/fase-3-design.md) ("Desvios (v0.3.1)").

### Adicionado

- **`#[storage_texture(read, format = "..")]` em surface materials** (`GpuTexture` ou `Handle<Image>`, `dim = "2d" | "3d"`): `texture_storage_*<formato, read>` no módulo gerado, lida com `textureLoad`; uma `GpuTexture` escrita por kernel é lida no mesmo frame (o material é consumidor no grafo). `MaterialBindingKind::StorageTexture` é uma variante nova.
- **Validação do módulo do usuário contra o layout gerado:** bindings escritos à mão com grupo, número, tipo de recurso, tipo WGSL, acesso ou nome diferentes, `import bevy_prism::globals::x` sem `globals(X)` e itens inexistentes de `prism_generated::<nome>` viram `ShaderDiagnostic` (`prism::binding`) com arquivo:linha, no log, em `SurfaceDiagnostics` e como `ShaderError` (`prism_material::codegen::validate`). `SurfaceMaterial::globals()` novo.
- **Limite de storage buffers por estágio (R5):** kernels (tipados e `ComputeJob`) e surface materials acima do `max_storage_buffers_per_shader_stage` falham com a lista dos bindings (os do Bevy e os do material, pelo nome), sem chegar ao wgpu. `prism_gpu::capabilities::{storage_buffer_limit, set_storage_buffer_limit_override, WEBGPU_MAX_STORAGE_BUFFERS_PER_STAGE}` (para validar no desktop o limite da web); `prism_compute::check_storage_buffer_limit`; `prism_material::specialize::{check_storage_buffer_limit, storage_limit_reports}`.
- **Palavras reservadas do WGSL/WESL** como nomes de campo (`GpuType`, `gpu_type`, `Kernel`, `MaterialGlobals`, `SurfaceMaterial`) ou de kernel/material/globals são erro de compilação, com a sugestão de renomear.
- **`prism_test`:** `PreviewSettings::transmission` (`ScreenSpaceTransmission` na câmera).
- **Exemplos:** `PRISM_SCALE_FACTOR` no `PrismExamplePlugin` (e o tamanho real da janela na saída); modo `nocompute` e `PRISM_BENCH_ROUNDS` no `bench_raw_vs_prism`.
- **Capturas offscreen nos exemplos** (prism-aov.35): sob `PRISM_EXIT_AFTER`, a câmera marcada com `bevy_prism::example::ExampleCaptureCamera` renderiza numa imagem (e uma câmera de apresentação a mostra na janela); `ExampleCaptures` e `PRISM_SCREENSHOT` leem a imagem, então `rock`, `grass` e `water` verificam com a tela bloqueada. `PRISM_CAPTURE=window` volta à captura da janela. Captura toda preta ou não recebida vira `SKIP (captura indisponível: <motivo>)` com o código de saída 77 (`SKIP_EXIT_CODE`), nunca `PASS`; `ExampleCheck::skip`.
- **Pasta de assets ausente** (prism-aov.36): o `PrismExamplePlugin` e o `bench_raw_vs_prism` dizem o caminho procurado e como corrigir (`BEVY_ASSET_ROOT`/`CARGO_MANIFEST_DIR`); a verificação falha com essa mensagem. `bevy_prism::example::asset_root_error`.
- **`prism_compute::NoPrismViewJobs`**: câmera em que os estágios por view do Prism não rodam nada.
- **Testes:** transmissão com `ScreenSpaceTransmission` e clearcoat no deferred contra o `StandardMaterial` (0/255), `#[storage_texture]` no mesmo frame, validação do módulo do usuário e R5 (material e kernel).

### Mudado

- **Os sistemas-base do `prism_compute` só rodam com trabalho** (jobs vivos, comandos de `GpuCommands`, sistemas de render do Prism habilitados), mais 8 frames de graça (`prism_compute::activity`). O custo do compute sem jobs caiu de ≈ 0,06 para ≈ 0,01 ms por frame ([`docs/perf/overhead.md`](docs/perf/overhead.md)); com jobs, nada muda.
- `#[instance]`: os campos do material não geram mais o aviso `field never read` num binário que não chama `default_instance()`. O exemplo `rock` cria o componente por literal.
- O `track_subgroups` do `prism_std` só roda quando o `GpuCapabilities` muda.

### Corrigido

- **Jobs sem `#[view]` nos estágios por câmera rodam uma vez por frame** (prism-aov.37), não mais uma vez por view raiz: antes, rodavam também em cada uma das 6 views de sombra de cada luz pontual (antes da câmera) e uma vez por câmera (3 luzes pontuais + 2 câmeras = 20× por frame). No `BeforePrepass` rodam na primeira view do frame (a sombra pontual, se houver, que continua alimentada no mesmo frame); nos outros, na primeira câmera. **Mudança de comportamento:** com várias câmeras, um job global num estágio por câmera roda 1×, não 1× por câmera; use `#[view]` para trabalho por câmera.
- **Jobs `#[view]` e sistemas de render do Prism não rodam mais nas views auxiliares** das sombras pontuais/spot (rodavam, com o uniform da face da sombra, apesar da documentação).
- Os exemplos devolvem o `AppExit` do `main`: `FAIL` sai com código 1 (antes saía 0).
- `water`: sob `PRISM_EXIT_AFTER` o tempo avança 1/120 s por frame (a fase das ondas nas capturas não depende mais da taxa de quadros da tela; a 60 Hz a amostra da boia caía na espuma).
- Nomes reservados que só quebrariam em runtime: o campo `target` num teste de CPU do `prism_compute` e na doc do `Kernel`, e o kernel `Pass` na doc do `GpuAlgorithm`.

### Documentação

- wgsl-analyzer **verificado** (servidor 0.11.538) com os módulos gerados: go to definition, autocomplete de membro e diagnósticos; setup e limitações em [`docs/guia/editor-wgsl-analyzer.md`](docs/guia/editor-wgsl-analyzer.md).
- `grass` medido a 1× e 2× ([`docs/perf/grass.md`](docs/perf/grass.md)): ≈ 160–166 fps a 1280×720 px e ≈ 122 fps a 2560×1440 px (M4 Pro).
- Guia de materiais: `#[storage_texture]`, limite de storage buffers, validação.

### Limitações conhecidas

- O custo residual do compute sem jobs (≈ 0,01–0,015 ms) fica no limite do critério (≤ 0,01 ms): os sistemas continuam no schedule.
- R5 não conta storage textures nem uniform buffers por estágio.
- O wgsl-analyzer não completa itens depois de `modulo::` nem mostra hover; só o servidor foi verificado (não a extensão do VS Code).
- Câmera com `RenderTarget::Image` e `scale_factor ≠ 1` sai toda preta no Bevy 0.20.1 (verificado com uma câmera mínima): a imagem offscreen dos exemplos usa escala 1.
- A câmera de apresentação offscreen é uma segunda câmera 3D: consultas `Single<&Camera>` num exemplo precisam filtrar por `ExampleCaptureCamera`. Ela não foi vista na janela (tela bloqueada durante o trabalho).

## [0.3.0] — Fase 3: Surface materials

Surface materials contra o **Bevy 0.20.1**: você escreve `fn surface(in) -> Surface` (e, se quiser, `fn vertex`) em WESL, e o Prism gera forward, deferred, prepass, sombras e OIT sobre o contrato estável `bevy_prism::surface@1`. Desenho, API e desvios de cada leva em [`docs/fase-3-design.md`](docs/fase-3-design.md). Guia novo em [`docs/guia/materiais.md`](docs/guia/materiais.md). Exemplos de aceitação: `rock`, `water` e `grass` (1M lâminas).

### Adicionado

- **Contrato `bevy_prism::surface@1`** (`SurfaceInput`, `Surface`, `VertexInput`, `VertexOut`, `default_surface`, `default_vertex`), documentado em [`docs/surface-contract.md`](docs/surface-contract.md). Templates por pass na `prism_bevy_compat` (forward, prepass/sombra, deferred, OIT), todos iguais bit a bit ao `StandardMaterial` equivalente nos testes diferenciais.
- **`#[derive(SurfaceMaterial)]`** (`prism_material`):
  - campos `#[param]`, `#[texture]` (`Option` → `HAS_<CAMPO>`), `#[storage(read)]`, `#[variant]` (`bool`/`u32`/enum → def + pipeline próprio), `#[instance]` (componente `<Tipo>Instance`, sem quebrar o batching) e `#[blend]`;
  - atributos `model` (`Lit`/`Unlit`), `blend`, `cull`, `double_sided`, `depth_*`, `prepass`, `shadows`, `oit`, `render_method`, `features(clearcoat, anisotropy, transmission, subsurface)` e `globals(..)`;
  - registro com `app.add_surface_material::<M>()`.
- **Hook `vertex()` e `Varyings`** (até 6 campos), em todos os passes, inclusive sombras e motion vectors.
- **`MaterialGlobals`**: um recurso do Bevy visível em materiais e kernels (`bevy_prism::globals::<nome>`).
- **Biblioteca WESL** `bevy_prism::{math, random, color, noise, sdf, uv}`, testada contra a CPU.
- **Materiais no grafo da GPU:** um material com `#[storage(read)]`/`#[texture]` sobre `GpuTexture` é consumidor. Os kernels que escrevem esses recursos rodam antes, e um escritor atrasado gera um aviso (`MaterialGraphReport`).
- **`prism_instances`:**
  - `InstancedMaterial`: `GpuInstances` desenhadas com um surface material (main pass, PBR completo);
  - `GpuMesh`: geometria escrita por kernels, desenhada como `Mesh3d` comum, com prepass e sombras.
- **`bevy_prism::scene` (parte mínima):** `scene_depth_linear`, `fragment_depth_linear` e `has_scene_depth` (profundidade da cena pela depth do prepass).
- **`prism_test`:** harness de golden tests (`render_preview*`, `assert_golden`, `assert_images_match/differ`, `Tolerance`, goldens por adapter) e a matriz §6.4 de testes diferenciais contra o `StandardMaterial`.
- **`bevy_prism::example`:** `ExampleCaptures`, `mean_color` e `world_to_capture`, para verificações por pixel nos exemplos.
- **Exemplos:**
  - `surface_basic`;
  - `rock`: triplanar, musgo como `#[variant]`, umidade por `#[instance]`, texturas pintadas por um kernel;
  - `water`: ondas no `vertex()`, transmissão, depth fade e espuma;
  - `grass`: 1M lâminas, culling por câmera num kernel, `GpuInstances` indireto + `InstancedMaterial`, vento por `MaterialGlobals` no kernel e no material.
- **Documentação:** guia [materiais](docs/guia/materiais.md) e screenshots em `docs/img/fase-3/`.

### Corrigido

- O executor do Prism mandava os comandos de cada estágio por câmera para a GPU **antes** dos passes do Bevy daquela câmera (os passes do Bevy só entram na fila no fim do schedule). Agora cada estágio volta à sua posição topológica, e o `BeforePrepass` é ordenado antes dos shadow passes (leva 2–3).
- `prism_graph`: um leitor cujo escritor anterior não pode vir antes dele ficava sem aresta (leva 2–3).
- `GpuComponentArrayBufferPlugin` do Bevy 0.20.1 entra em pânico com várias entidades no mesmo frame; o Prism usa um porte próprio (`PrismComponentArrayPlugin`).
- Mapeamento `Surface` → PBR: anisotropia, espessura com escala do transform, `clearcoat_N` com normais do prepass e o def de transmissão (leva 3).

### Desempenho

- `grass` (M4 Pro, Metal, janela 1280×720 lógicos = 2560×1440 px, release, `PRISM_NO_VSYNC=1`, 900 frames, sem sombra da grama): **≈ 110–120 fps** de média em duas execuções (8,96 ms e 8,29 ms; p50 8,2 ms e 5,9 ms; p95 ≈ 17 ms), com ≈ 320–350 mil das 1M lâminas visíveis por frame. O compute do Prism (reset + culling + auditoria) custa **0,56 ms** de GPU por frame (`PRISM_GPU_TIMINGS=1`). O resto do frame é o desenho das lâminas e do terreno.

### Limitações conhecidas

- `GpuInstances` + surface material: só main pass. As instâncias não projetam sombra e não entram no prepass, no deferred, no SSAO nem no TAA (prism-aov.22).
- `ScreenSpaceTransmission` não é ligado sozinho. Sem ele, um material com `features(transmission)` só refrata o environment map. O teste de transmissão da matriz cobre esse caminho, e o caminho com a cena refratada só é exercitado pelo exemplo `water`.
- Anisotropia sem verificação de efeito (o Bevy do workspace não tem `pbr_anisotropy_texture`), clearcoat no deferred sem teste, `#[storage_texture]` em materiais, validação por reflection dos bindings do módulo do usuário e o limite de storage buffers por estágio (R5) ficam para depois.
- `bevy_prism::scene` tem só a profundidade (o módulo completo é o prism-0cz.3).

## [0.2.0] — Fase 2: Compute completo

Compute completo contra o **Bevy 0.20.1**. Desenho, API e desvios de cada leva em [`docs/fase-2-design.md`](docs/fase-2-design.md). Guia novo em [`docs/guia/compute-avancado.md`](docs/guia/compute-avancado.md). Demo de aceitação (proposta §19): `fluid` (fluido 2D) e `particles` (1M partículas com sort e colisão com depth).

### Adicionado

- **`prism_graph`** (crate nova, lógica pura): `PrismGraph` com as arestas por recurso (RAW/WAR/WAW), inferência de `GpuStage`, `GpuLabel`/`GpuOrder`, consumidores (`GpuConsumer`), lotes de compute pass, diagnósticos no estilo do rustc (`prism::gpu_cycle`, `gpu_ambiguity`, `gpu_unknown_label`, `gpu_stage`) e `to_dot()`.
- **`prism_compute`**:
  - executor por estágio que segue o grafo;
  - `add_prism_render_system` (sistemas de render do usuário no grafo, com `PrismResources`);
  - `#[view]`, `#[view(depth)]` e `#[view(normal)]` (kernels por câmera);
  - `Dispatch::indirect` e dobra 1D acima de 65 535 workgroups (`bevy_prism::dispatch::linear_index`);
  - `PrismTimings` (timestamps por nó);
  - `ComputeJob` (nível dinâmico, por nome, `KernelAssets::load("x.wesl#entry")`);
  - `GpuCommands` + `GpuAlgorithm` (comandos imperativos, algoritmos atômicos, adiados até o shader carregar) e `GpuCommands::pending()`;
  - `DoubleBuffer`/`DoubleTexture` com `#[storage(ping_pong)]`/`#[storage_texture(ping_pong)]`;
  - `ComputeSequence`;
  - `RunEvery::{FixedHz, Fixed}`, `RunOnChange`, `RunManual` (+ `GpuCommands::trigger`);
  - `RerunOnRecovery`.
- **`prism_gpu`**: readback próprio, tolerante a recovery e mais barato que o do Bevy (`CpuMirror`/`GpuRead` com `frame` e `frame_age` medidos); recovery (`recover_on_device_lost`, `always_recover`, `GpuStateLost`, `GpuDeviceGeneration`); `GpuCapabilities` e `ComputeFallback`.
- **`prism_instances`** (crate nova): `GpuInstances::{count, indirect, indirect_at}`, `InstanceTransform`, `GpuInstanceMaterial` (Lambert/unlit, shader próprio) e `InstanceBlend::{Opaque, Alpha, Additive}`.
- **`prism_std`** (crate nova): `ExclusiveSum`/`InclusiveSum`, `Sum`/`Min`/`Max`/`MinMax`, `RadixSort` (chave-valor, estável), `Compact`, `ArgsFromCount`, `Histogram`, `GaussianBlur`, `GenerateMips` e `JumpFlood`, com e sem subgroups.
- **`prism_test`** (crate nova): `GpuTestContext`, `#[prism_test]` (SKIP sem adapter) e `#[prism_test(shuffle_seeds = N)]`.
- **`bevy_prism`**: `PrismHeadlessPlugin`; `bevy_prism::std_algos`; `PRISM_GPU_TIMINGS=1` no `PrismExamplePlugin` (tempo de GPU médio por frame na saída).
- **Exemplos**: `instances` (100k cubos), `headless_sum` (100M números), `std_bench`, `fluid` (512², `ComputeSequence` com ≈ 50 dispatches, multigrid com 40 iterações de Jacobi, verificação da divergência e da massa de corante por `Sum<f32>`), `particles` (1M partículas, colisão pela depth/normal do prepass, `Compact` → `RadixSort` → `ArgsFromCount` → desenho indireto com mistura alfa, verificação da ordem e da colisão) e `bench_raw_vs_prism` (custo de CPU contra o mesmo compute escrito à mão).
- **Documentação**: guia [compute avançado](docs/guia/compute-avancado.md), [`docs/perf/prism_std.md`](docs/perf/prism_std.md) e [`docs/perf/overhead.md`](docs/perf/overhead.md).

### Mudado

- `GpuStage` sem componente agora é **inferido** pelo grafo (antes: sempre `FrameStart`). `JobOrder` virou preferência; as restrições duras são as do `GpuOrder`.
- `GpuStage` e `Access` moram no `prism_graph` (reexportados com o mesmo caminho em `prism_compute`).
- `RunEvery` perdeu `Eq` (tem `FixedHz(f32)`).
- `GpuInstanceMaterial` ganhou o campo `blend` (use `..default()` ou os construtores).

### Corrigido

- Um `GpuAlgorithm` gravado antes de o shader (ou uma variante nova) carregar rodava só em parte; agora é adiado inteiro (leva 3).
- O caminho de latência do readback era estimado; agora é medido por frame (leva 1).
- Uma `ComputeSequence`/comando com um kernel não registrado (`add_kernel` faltando) só aparecia no `JobStatus`; agora também é logado (uma vez).

### Desempenho

- Custo fixo de CPU menor: `extract_jobs::<K>` não faz nada para um kernel sem jobs (o `prism_std` registra cerca de 20), e o `PrismGraph` é reaproveitado quando a entrada não muda (−12% no frame do `bench_raw_vs_prism`). O Prism ainda custa **+0,19 ms** de CPU por frame contra o código à mão. É sobretudo custo fixo de sistemas por kernel. Detalhes e próximos passos em [`docs/perf/overhead.md`](docs/perf/overhead.md).

### Limitações conhecidas

- Colisão em espaço de tela: só vale para o que a câmera vê. O `particles` mata as partículas abaixo do chão onde a depth não sabe nada.
- A advecção semi-Lagrangiana do `fluid` não conserva massa (≈ −17% de corante em 450 frames sem forças).
- `GpuMesh` (geometria gerada na GPU), `Opaque3d`/prepass para `GpuInstances` e mips de uma única `Image` ficam para a Fase 3.

## [0.1.0] — Fase 1: Compute MVP

Primeira versão utilizável, contra o **Bevy 0.20.1**. Desenho e desvios em [`docs/fase-1-design.md`](docs/fase-1-design.md). Guia em [`docs/guia/primeiro-kernel.md`](docs/guia/primeiro-kernel.md).

### Adicionado

- **`bevy_prism`** (umbrella): `PrismPlugins` (shader + gpu + compute), `prelude` com a API de uso e o helper de exemplos `bevy_prism::example::PrismExamplePlugin`/`ExampleCheck` (`PRISM_EXIT_AFTER`, `PRISM_SCREENSHOT`, `PRISM_NO_VSYNC`).
- **`prism_macros`**: `#[derive(GpuType)]` e `#[gpu_type(module, auto_pad, uniform)]` (layout Rust idêntico ao WGSL, com erro de compilação que aponta o campo); `GpuType` em enums `#[repr(u32)]`; `#[derive(Kernel)]` com `#[storage]`, `#[uniform]`, `#[storage_texture]`, `#[texture(sampler)]`, `#[variant]` e `#[kernel(shader, entry, constants(..), name)]`.
- **`prism_shader`**: módulos WESL gerados em memória (`GeneratedModules`, `register_wesl_module`) com espelho em disco para o editor (`target/prism/wesl`); reflection com naga sobre a mesma composição do Bevy (`reflect`); `ShaderDiagnostic` no formato do rustc, com arquivo, linha e coluna originais e sugestões "você quis dizer"; `ShaderWatch` (import faltante vira erro depois de um período de carência); validação Rust↔shader (`validate_binding`).
- **`prism_gpu`**: `GpuBuffer<T>` tipado sobre `ShaderBuffer`, `GpuTexture`, o `SystemParam` `GpuAssets` (`buffer`, `buffer_uninit`, `buffer_desc`, `counter`, `read`, `write_range`, `resize`, `storage_texture_2d/3d`), readback tipado (`commands.readback(&buf).once()/.every_frame()` → `GpuRead<T>`, componente `CpuMirror<T>`) e reexport de `TextureFormat`.
- **`prism_compute`**: o trait `Kernel`, `add_kernel`, `Dispatch` (`per_element`, `per_pixel`, `threads`, `workgroups`), `RunEvery`/`RunOnce`/`Paused`, `GpuStage` (seis estágios, quatro deles por câmera), `JobOrder`, `PipelinePolicy` e `JobStatus`. Os pipelines por variante ficam em cache e os bind groups são reaproveitados. Um shader incompatível vira `ShaderError` + `JobStatus::Error` e nunca chega ao wgpu.
- **Exemplos** (`crates/bevy_prism/examples/`): `game_of_life` (1024², duas `GpuTexture` em ping-pong, 47 linhas), `boids` (100k boids, contagem lida via `CpuMirror`, 78 linhas) e `readback_bench` (bead RBPERF).
- **Documentação**: guia [primeiro kernel](docs/guia/primeiro-kernel.md), [setup do wgsl-analyzer](docs/guia/editor-wgsl-analyzer.md), [medição do readback](docs/perf/readback.md) e rustdoc em todos os itens públicos das crates da Fase 1 (`#![warn(missing_docs)]`), com exemplos compiláveis nos pontos de entrada.

### Corrigido durante os exemplos

- Erros de shader dentro de uma alternativa `@if` (várias declarações com o mesmo nome) apontavam para a primeira alternativa; agora apontam para a linha certa.
- Erros do WESL sem span (`cannot find declaration of X`) agora têm arquivo e linha, pela primeira ocorrência do identificador fora de comentários.
- O mesmo erro de shader em várias variantes de um kernel era emitido uma vez por variante; agora sai uma vez.
- `#[variant]` com enum define uma flag `CAMPO_VARIANTE` para **todas** as variantes (só a atual é `true`), então `@if(!CAMPO_X)` não depende de como o compositor trata flags indefinidas.
- `GpuAssets::storage_texture_2d/3d` aceitam `impl Into<UVec2/UVec3>` (por exemplo, `(1024, 1024)`), e `TextureFormat` está no prelude.

### Limitações conhecidas

- Sem `RunEvery::FixedHz/OnChange/Manual`, `ComputeSequence`, bindings por view nem dispatch indireto (Fase 2).
- Sem dobra 1D→2D acima de 65 535 workgroups por eixo.
- O readback (do Bevy) não sobrevive a um recover do device.
- wgsl-analyzer com os módulos gerados não verificado (bead WGSLA).
