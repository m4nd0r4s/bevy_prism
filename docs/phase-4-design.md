# Fase 4 — Desenho e plano (Assets e ferramentas)

> Contrato de implementação da Fase 4. A implementação deve seguir estas APIs. Mudanças são permitidas desde que fiquem registradas aqui, numa seção **"Desvios (Leva N)"** por leva (como nas Fases 2 e 3).
> Base: v0.3.2 (Fase 3) e Bevy **0.20.1**. Visão: `docs/proposal.md` §10 (`prism_asset`), §12 (`prism_debug`), §13 (inspector). API real das fases anteriores: `docs/phase-2-design.md` e `docs/phase-3-design.md` (com os "Desvios"). Decisões D3 (Feathers) e D6 (`.mat.ron` agora, BSN depois) em `docs/decisions.md`.
> Convenção: caminhos `bevy_pbr/…`, `bevy_render/…` etc. são relativos a `~/.cargo/registry/src/index.crates.io-*/<crate>-0.20.1/src/`; `ron/…` é `ron-0.12.3/src/` e `wgpu/…` é `wgpu-30.0.2/src/`. Tudo o que não foi confirmado no código ou em execução está marcado **não verificado**.

## 0. Resumo e o que muda em relação à proposta

### 0.1 Achados no código do Bevy 0.20.1 (e do `ron`)

| # | Achado | Evidência | Consequência |
|---|---|---|---|
| B1 | **No macOS o `PipelineCache` compila pipelines de forma síncrona**: o `create_pipeline_task` faz `block_on` sempre em `target_os = "macos"`, `wasm32` ou sem `multi_threaded`. Nas outras plataformas a criação é uma task e o desenho é pulado (`RenderCommandResult::Skip`) enquanto o estado não é `Ok`. | `bevy_render/render_resource/pipeline_cache.rs:1063-1090`; `bevy_render/render_phase/mod.rs:2272-2277` | No Mac (a máquina do projeto), trocar um shader não faz o material sumir: custa um **engasgo** no frame (spike S3). O "antigo fica até o novo estar pronto" da proposta §10.4 só é um problema em Linux/Windows. O pre-warm mede engasgo, não frames vazios. |
| B2 | Quando um `Shader` muda, o `ShaderCache` limpa o shader e **todos os dependentes** (imports), e os pipelines afetados voltam a `Queued` **no mesmo id**: o pipeline antigo é descartado. Se a nova fonte não compila, o estado vira `Err` e o material some até a próxima mudança (o erro só é logado; não há crash, porque o módulo é criado dentro de um error scope). | `bevy_render/render_resource/pipeline_cache.rs:517-534`, `:152-178`, `:913-935`; `bevy_shader/shader_cache.rs:356-374`, `:378-435` | Um WESL inválido salvo no editor apaga o material (medido no spike S3). O Prism precisa de um **portão de validação com rollback** (§3.2) antes do extract. "Import alterado → recompila só os dependentes" já é do Bevy. |
| B3 | O `PipelineCache` **não deduplica** descritores (`queue_render_pipeline` sempre empurra um pipeline novo), mas expõe `pipelines()`, `get_render_pipeline_state` e `get_render_pipeline_descriptor`. | `pipeline_cache.rs:237-243`, `:294-374`, `:432-447` | O inspector lista estados/erros por label sem hooks. O pre-warm tem de passar pelo **mesmo cache de especialização** do Bevy (`SpecializedMeshPipelines`, chave = layout de vértice + `ErasedMaterialPipelineKey`), senão compila duas vezes (§3.4). |
| B4 | **Material apagado com layout e shaders por asset:** `PreparedMaterial.properties: Arc<MaterialProperties>` carrega `material_layout`, `shaders`, `draw_functions` e as funções de specialize **por asset**; o specializer lê os shaders e o layout das propriedades; o alocador não-bindless recebe o layout em cada alocação. O exemplo oficial `manual_material` faz isso sem `impl Material`. | `bevy_material/lib.rs:53-113`; `bevy_pbr/material.rs:509-540`, `:1545-1563`, `:1740-1790`; `bevy_render/material_bind_groups.rs:2411-2438`; `bevy/examples/shader_advanced/manual_material.rs` | `DynamicSurfaceMaterial` pode ter um layout **exato** por asset (sem "uniform de tamanho máximo"). A chave de cache inclui `type_id` + `material_key`, então a chave do dinâmico precisa do id da definição (§2.4). |
| B5 | Os caches de pipeline por entidade (`SpecializedMaterialPipelineCache`, `SpecializedPrepassMaterialPipelineCache`, `SpecializedShadowMaterialPipelineCache`) e o `DirtySpecializations` (campos `pub`) são recursos públicos do render world. As fases binned são **retidas**: o id do pipeline fica no bin até a entidade ser marcada suja. | `bevy_pbr/material.rs:895-908`, `:1189-1290`; `bevy_pbr/prepass/mod.rs:898`; `bevy_pbr/render/light.rs:2358`; `bevy_render/camera.rs:838-855` | Um "hold" do pipeline antigo nas plataformas assíncronas é possível pela compat (§3.3), mas não dá para testar num Mac (B1): fica para depois, com bead próprio. |
| B6 | **Dependências de loader:** `LoadContext::read_asset_bytes` (e `load_builder().load_value`) registra `loader_dependencies`; com o watcher ligado, mudar a dependência **recarrega o dependente** (`queue_ancestors`). `AssetServer::reload(path)` **não** propaga para os dependentes. Um `load()` comum só cria uma dependência de handle (sem recarga). | `bevy_asset/loader.rs:578-617`, `:681-695`; `bevy_asset/server/mod.rs:776-800`, `:1950-1996` | O `parent` do `.mat.ron` é lido com `read_asset_bytes` dentro do mesmo loader: a cadeia inteira é resolvida de uma vez, o ciclo é detectado localmente e editar o pai recarrega os filhos (§2.3). |
| B7 | **Teste de hot reload sem `notify`:** a feature `file_watcher` puxa `notify-debouncer-full`, que **não está** no lockfile nem no registry local. Os testes do próprio Bevy usam uma fonte em memória (`MemoryAssetReader` + `Dir`) com um watcher falso que entrega o `Sender<AssetSourceEvent>`, e `watch_for_changes_override: Some(true)`. | `bevy_asset/Cargo.toml:40-41`; `bevy_asset/lib.rs:2590-2625`, `:246`, `:368` | O harness de hot reload do Prism (§6.1) usa esse padrão. A feature `file_watcher` fica opt-in nos exemplos (`bevy_prism/hot_reload`), e ligá-la exige rede uma vez. |
| B8 | A escolha de loader é **primeiro pelo tipo** do asset pedido e só depois pela extensão (a última registrada vence). | `bevy_asset/server/loaders.rs:155-235` | Um loader tipado por material **sem extensão** (`MatLoader<Rock>`) + um loader não tipado com a extensão `mat.ron` (`MatFile`) convivem sem ambiguidade (§2.2). |
| B9 | `Assets::get_mut` devolve `AssetMut`; `into_inner()` força o `Modified`, `bypass_change_detection()` evita. | `bevy_asset/assets.rs:440-460`, `:628-668` | Ligar/desligar a variante de debug ou religar uma textura = tocar os assets de material com `into_inner()` (§3.1, §4.1). |
| B10 | **Nenhum caminho do Bevy 0.20.1 refaz o bind group de um material quando uma `Image` muda** (só `ShaderBuffer` tem isso: `RenderChangedShaderBuffers`). **Corrigido na leva 2:** com o mesmo descritor (tamanho/formato), o `GpuImage::prepare_asset` reaproveita a textura anterior e faz `write_texture` nela, então o material já mostra o conteúdo novo; só quando o descritor muda nasce uma textura nova e o bind group fica com a antiga. | busca por `AssetEvent<Image>` em `bevy_pbr`/`bevy_render`; `bevy_render/texture/gpu_image.rs:70-101, 149-162`; testes `hot_texture_content_same_size` e `hot_texture_content_control` | O toque nos materiais (§3.1) só é necessário quando o tamanho/formato muda; o Prism toca sempre (custo: um re-prepare por material que usa a imagem). |
| B11 | **glTF:** o `StandardMaterial` do glTF é criado por um `GltfExtensionHandler` do `bevy_pbr` (label `<material>/std` + `MeshMaterial3d` no `on_spawn_mesh_and_material`). O loader também põe `GltfMaterialName` e `GltfMaterialExtras` na entidade. Os hooks `on_material`/`on_spawn_*` são **síncronos**. | `bevy_pbr/gltf.rs:95-155`; `bevy_gltf/loader/extensions/mod.rs:62-230`; `bevy_gltf/loader/mod.rs:1729-1762`; `bevy_gltf/assets.rs:336-346`; `bevy_pbr/lib.rs:140`, `:250-252` | O remapeamento não precisa de hook no loader: pós-processa as entidades com `MeshMaterial3d<StandardMaterial>` cujo handle tem label `…/std` (só API pública). O `/std` vira o fallback e aparece enquanto o material Prism carrega (§2.7). |
| B12 | **Erros de GPU:** o Bevy instala `on_uncaptured_error` e guarda **só o primeiro** erro até o próximo `poll`; o `RenderErrorHandler` recebe `RenderError { ty, description, source }`. Os error scopes do wgpu 30 são **por thread**. | `bevy_render/error_handler.rs:47-48`, `:120-194`; `wgpu/api/device.rs:506-545` | A atribuição a job/material é **por label** na descrição do erro (o Prism já rotula `prism_kernel_*`, `prism_compute/src/render.rs:771`) e pelo estado `Err` de cada pipeline conhecido (B3). Error scopes próprios não pegam erros de encoder, porque o Prism grava no encoder do Bevy (§4.6). |
| B13 | **Feathers 0.20.1** tem: button, checkbox, radio, toggle_switch, slider (`f32`, `min`/`max`), number_input (`f64`, unidades, limites, precisão), text_input (`EditableText`), color_input/color_plane/color_slider/color_wheel/swatches, select, menu, dialog, disclosure_toggle, listview, scrollbar, e containers pane/subpane/group. Os widgets são cenas `bsn!`. O `listview` instancia **todas** as linhas. Abas existem só sem estilo (`bevy_ui_widgets::tabs`). Não há tabela, árvore, gráfico, visualizador de textura nem editor de grafo. | `bevy_feathers/controls/mod.rs:1-74`; `controls/slider.rs:56-70`; `controls/listview.rs:38-60`; `controls/number_input.rs:100-620`; `bevy_ui_widgets/tabs.rs:34-93`; `bevy_ui/widget/viewport.rs:43` (`ViewportNode`) | §5.2: o Prism constrói tabela virtualizada, gráfico, visualizador de textura, grafo somente leitura e abas estilizadas por cima dos tokens do Feathers. |
| B14 | O `bevy_dev_tools` 0.20.1 já tem um overlay de buffers do renderer (`RenderDebugMode`: `Depth`, `Normal`, `MotionVectors`, `Deferred*`, `DepthPyramid`) e um gráfico de frame time. | `bevy_dev_tools/render_debug.rs:48-80`, `:373-387`; `bevy_dev_tools/frame_time_graph/` | Os modos de visualização do Prism (§4.5) cobrem o que só o `surface()` sabe (canais do `Surface`, id de material/variante, NaN) e delegam profundidade, normal e motion vectors a esse overlay. |
| B15 | **RON:** no `ron 0.12.3`, `{ moss_amount: 0.3 }` **não** é um mapa de strings. Num `HashMap<&str, _>` dá `ExpectedString`; num `ron::Value` a chave vira `Unit`, de modo que todas as chaves colapsam numa só, sem erro. A sintaxe de struct anônimo `( moss_amount: 0.3 )` lida com `deserialize_struct` entrega chaves e `&RawValue` **emprestados da entrada**, com posição exata. | spike S1; `ron/value/raw.rs:93-160` | A sintaxe da proposta §10.1 muda para `params: ( … )` (§2.1). O save-back edita só o trecho do valor e preserva o resto byte a byte (§2.5). |

### 0.2 Spikes (rodados em 2026-11-26, M4 Pro, Metal)

O código dos spikes **não está no repositório** (fica no scratchpad da sessão); §9 traz os trechos essenciais para refazê-los. Build: `CARGO_TARGET_DIR=target/spikes4` (2,7 GB; build frio do Bevy 3 min 35 s, Feathers incremental 1 min 40 s).

| Spike | Pergunta | Resultado |
|---|---|---|
| **S1** `spike_ron` (só `ron 0.12.3` + `serde`) | Dá para editar um `.mat.ron` preservando comentários e formatação? | **PASS.** `Fields<'a>(Vec<(&'a str, &'a RawValue)>)` via `deserialize_struct`; offset = ponteiro do `RawValue::trim().get_ron()` − ponteiro da entrada. Trocar `moss_amount` muda **uma** linha; inserir `roughness` acrescenta uma linha com a indentação do vizinho; `// cor`, `/* musgo */` e o comentário de topo ficam; o mesmo valor reescrito dá saída idêntica; o reparse confere. Achado B15. |
| **S2** `spike_wesl` (`wesl 0.6.0` + `naga 30.0.2`, só CPU) | `var<private>` declarada no módulo de debug, atribuída pelo template e lida pelo módulo do usuário; `import … as`; binding `read_write` só com `@if(PRISM_DEBUG)`. | **PASS** com e sem `PRISM_DEBUG` (compõe e valida no naga). Isso resolve o R4 da Fase 3 no nível do wesl: `debug::is_selected()` sem argumento é possível. `import package::gen as material;` também compõe. A **descoberta de imports do Bevy** (`Shader::imports`) com `as` continua **não verificada**. |
| **S3** `spike_pixel` (Bevy 0.20.1, headless, imagem 64×64) | (a) Material com `#[storage(0, visibility(fragment))]` `read_write` no grupo 3 grava só no pixel selecionado? (b) Quantos frames o material some ao trocar o shader ou a chave? (c) E com shader inválido? | (a) **PASS**: dois quads sobrepostos, os **dois** fragmentos do pixel (32, 32) são gravados (lista com `atomicAdd`), `frag = (32.5, 32.5, z)` com z = 0,0333 (perto) e 0,025 (longe, Z invertido). Sem early-Z cortando o fragmento oculto. (b) **0 frames sem desenho** em 40, tanto trocando o `Shader` quanto mudando o `bind_group_data` (B1: compilação síncrona no Mac); o frame da troca custa **+1,1 ms** (2,7 ms contra a mediana de 1,6 ms) com um shader trivial; o primeiro frame do app, que compila tudo, custa 96 ms. (c) Shader inválido: o Bevy loga `failed to create shader module` e o material **some em todos os frames seguintes** (2 leituras com desenho, depois 0). |
| **S4** `spike_feathers` (Bevy 0.20.1 + `ui` + `bevy_feathers`, headless) | O Feathers compila offline com o lockfile do Prism? Os widgets do painel Materials montam sem janela? | **PASS.** Compila offline. `FeathersSlider{min,max}`, `FeathersNumberInput`, `FeathersColorInput`, `FeathersCheckbox`, `FeathersTextInput` e `FeathersButton` spawnam por `bsn!` e são consultáveis por query (o number e o color input contêm um text input/botão próprios: contagens 2 e 2). |

### 0.3 Desvios em relação à proposta

1. **Sintaxe do `.mat.ron`:** `params: ( nome: valor )` (struct anônimo), não `{ nome: valor }` (B15). Idem `textures` e `variants`.
2. **`debug::watch` tem uma função por tipo** (`watch_f32`, `watch_vec2`, `watch_vec3`, `watch_vec4`, `watch_u32`, `watch_i32`): WGSL/WESL não tem sobrecarga. `debug::watch(0u, x)` genérico, como na §12.1, não existe.
3. **"Pipeline antigo até o novo ficar pronto"** vira (a) **portão de validação com rollback**: fonte inválida nunca chega ao `PipelineCache`, em todas as plataformas; (b) no Mac, a troca válida é síncrona (B1) e custa um engasgo; (c) o "hold" nas plataformas assíncronas fica num bead da Fase 5, porque não dá para testar aqui (B1, B5).
4. **Layout/bindings em runtime** só existem no `DynamicSurfaceMaterial` e nos kernels dinâmicos (`ComputeJob`). Num material tipado, o layout vem do derive e muda só recompilando o Rust.
5. **glTF:** sem `add_gltf_material_mapper` dentro do loader (os hooks são síncronos, B11). O mapeador roda no main world sobre as entidades já spawnadas e tem acesso ao `World`.
6. **`.mat.ron` e `#[storage]`:** os campos de GPU (`#[storage]`, `#[storage_texture]`) não vêm do arquivo; vêm do `Default` do tipo. O caminho recomendado para dados de compute em materiais de arquivo é `MaterialGlobals`.

## 1. Regras gerais (as mesmas das Fases 1–3, mais estas)

- **Crates da Fase 4:** `prism_asset` (`.mat.ron`, herança, registro, `DynamicSurfaceMaterial`, save-back, `.kernel.ron`, glTF, hot reload), `prism_debug` (módulo WESL `bevy_prism::debug`, buffer de debug, inspetores de pixel/thread, modos, NaN), `prism_inspector_core` (modelo e comandos, sem UI), `prism_inspector` (Feathers), `prism_bevy_compat` (módulos novos `dynamic_material`, `prewarm`, `pipeline_hold` (só o esqueleto), `gltf`, `debug_overlay`), `prism_material`/`prism_macros` (campos ocultos de debug, `MatFields`), `prism_compute` (variante de debug dos kernels, `RunInShadowViews` para `ComputeJob`), `prism_test` (harness de hot reload, contador de pipelines, roteiro de UI), `bevy_prism` (umbrella, features, exemplos).
- **Fronteira (`tests/boundary.rs`, prefixos novos):** `bevy::pbr::{SpecializedMaterialPipelineCache, SpecializedPrepassMaterialPipelineCache, SpecializedShadowMaterialPipelineCache, PreparedMaterial, base_specialize, prepass_specialize, MaterialFragmentShader, MaterialVertexShader, DrawMaterial, ViewKeyCache}`, `bevy::material::MaterialProperties`, `bevy::render::{erased_render_asset, material_bind_groups}`, `bevy::render::camera::DirtySpecializations`, `bevy::gltf::extensions` e `bevy::dev_tools::render_debug`. A API pública estável de glTF (`GltfMaterial`, `GltfMaterialName`, `GltfMaterialExtras`, `GltfAssetLabel`) e do asset server (`AssetServer`, `LoadContext`, `AssetEvent`) pode ser usada fora da compat.
- **Features (cargo) do `bevy_prism`:** `assets` (padrão), `debug` (liga o binding de debug nos materiais e kernels; padrão só nos exemplos), `inspector` (puxa `bevy/ui` + `bevy/bevy_feathers`; implica `debug`), `hot_reload` (`bevy/file_watcher`; precisa de rede uma vez para baixar o `notify`). Sem `debug`, nada desta fase custa GPU: sem binding, sem def, sem variante.
- **Recovery:** o buffer de debug e os buffers do inspector são `ShaderBuffer`/`GpuBuffer` (assets), como na Fase 2; nenhum handle de GPU guardado entre frames.
- **Disco:** `CARGO_INCREMENTAL=0`, nunca `cargo clean`, parar com menos de 3 GB livres, sem commits de spikes. Testes de GPU imprimem `SKIP` sem adapter.
- **Idioma:** rustdoc, WESL e UI em português; identificadores em inglês.
- `./scripts/check.sh` verde no fim de cada leva.

## 2. Materiais como dados (`prism_asset`)

### 2.1 Formato `.mat.ron`

```ron
// assets/materials/rock.mat.ron
(
    type: "game::Rock",                     // TypePath ou o #[material(name)] ("rock"); opcional com load::<Rock>
    params: (
        tint: Rgba(0.6, 0.55, 0.5, 1.0),    // LinearRgba; Srgba(..) e Hex("#99928a") também
        moss_amount: 0.3,
    ),
    textures: ( albedo: "textures/rock_a.ktx2", moss: "textures/moss.ktx2" ),   // None para Option sem textura
    variants: ( triplanar: true, quality: High ),
    blend: Masked(0.5),                     // só se o tipo tiver um campo #[blend]
)

// assets/materials/rock_mossy.mat.ron
( parent: "materials/rock.mat.ron", params: ( moss_amount: 0.9 ) )
```

Gramática dos valores (`prism_asset::value::MatValue`, um trait implementado para cada tipo aceito em `#[param]`, `#[variant]` e `#[blend]`):

| Tipo Rust | RON aceito | Escrito pelo save-back |
|---|---|---|
| `f32` | `0.3`, `1` | `0.3` (`ron::to_string`) |
| `u32`, `i32` | `3`, `-2` | `3` |
| `Vec2`/`Vec3`/`Vec4` | `(x, y)`, `(x, y, z)`, `(x, y, z, w)` | idem |
| `LinearRgba` | `Rgba(r, g, b, a)` (linear), `Srgba(r, g, b, a)`, `Srgb(r, g, b)`, `Hex("#rrggbb[aa]")` | `Rgba(..)` com 4 casas |
| `Mat4` | `((..),(..),(..),(..))` por colunas | idem |
| `bool` (variante) | `true`/`false` | idem |
| enum `GpuEnum` (variante) | nome da variante: `High` | idem |
| `Handle<Image>` / `Option<Handle<Image>>` | `"caminho"` / `None` | idem |
| `Blend` | `Opaque`, `Masked(0.5)`, `AlphaBlend`, … | idem |

Campos desconhecidos são erro com "você quis dizer" (mesmo `suggest` dos diagnósticos de shader). Campos ausentes vêm do pai e, por último, do `Default` do tipo.

### 2.2 Loader tipado e registro

```rust
// gerado pelo derive (#[derive(SurfaceMaterial)]) quando o tipo é Default:
impl prism_asset::MatFields for Rock {
    fn apply(&mut self, f: &MatDoc<'_>, ctx: &mut MatLoadCtx<'_, '_>) -> Result<(), MatError>;  // params/textures/variants/blend
    fn read(&self) -> MatSnapshot;                 // valores atuais, por nome (inspector e save-back)
    fn set(&mut self, name: &str, v: &MatValue) -> Result<Changed, MatError>;   // compara antes de escrever
    fn schema() -> &'static MatSchema;             // nomes, tipos, range/ui de #[param(range, ui)], variantes
}

pub trait SurfaceMaterialAssetExt {
    fn add_surface_material_asset<M: SurfaceMaterial + MatFields + Default>(&mut self) -> &mut Self;
}
app.add_surface_material::<Rock>().add_surface_material_asset::<Rock>();
let rock: Handle<Rock> = asset_server.load("materials/rock.mat.ron");          // loader tipado (B8)
let any: Handle<MatFile> = asset_server.load("materials/rock.mat.ron");        // loader não tipado
```

- **`MatLoader<M>`** (um por tipo, `extensions() = &[]`, B8): lê a cadeia (§2.3), parte de `M::default()`, aplica do ancestral mais antigo para o arquivo e devolve `M`. Texturas por `load_context.load` (dependência de handle). Se `type` existir e não for `M`, é erro.
- **`MatFileLoader`** (extensão `mat.ron`): devolve `MatFile { type_name, chain: Vec<AssetPath>, doc: Arc<str> }` sem construir o material. Serve ao inspector ("abrir arquivo"), ao glTF (§2.7) e ao save-back.
- **`SurfaceMaterialRegistry`** (recurso, preenchido pelo `add_surface_material_asset`): por nome de tipo, funções monomorfizadas `load(&AssetServer, path) -> UntypedHandle`, `insert_mesh_material(&mut EntityWorldMut, UntypedHandle)`, `snapshot(&World, UntypedAssetId) -> MatSnapshot`, `set(&mut World, id, name, MatValue)`. É a interface apagada que o inspector, o glTF e o `DynamicSurfaceMaterial` usam igualmente.
- **Critério do prism-sjr.1 ("idêntico ao criado em código"):** `Rock` de `rock.mat.ron` e o mesmo `Rock` montado em Rust têm `bind_group_data()` igual, bytes do uniform `params` iguais (`__prism_bindings().params`), os mesmos `AssetPath` de textura e o **golden diferencial `Exact`** igual (`assert_images_match(.., Tolerance::Exact)`).

### 2.3 Herança (`parent`) e ciclos

- O loader lê o pai com `load_context.read_asset_bytes(parent)`, faz o parse do mesmo formato e sobe até a raiz, guardando um `Vec<AssetPath>` da cadeia. Um caminho repetido é `MatError::Cycle { chain: "a.mat.ron → b.mat.ron → a.mat.ron" }` (o asset falha com `AssetLoadFailedEvent`; o inspector e o overlay mostram). Profundidade máxima: 16.
- Cada `read_asset_bytes` vira `loader_dependency` (B6): editar `rock.mat.ron` com o watcher ligado recarrega `rock_mossy.mat.ron`.
- O `type` vem do primeiro arquivo da cadeia que o declara; filhos e pais com `type` diferente é erro.
- **Instâncias partilham pipeline quando as variantes batem:** é o comportamento natural (a chave = `bind_group_data`). Teste: `rock_mossy` não cria pipeline novo (contador de pipelines, §6.2).

### 2.4 `DynamicSurfaceMaterial`

Material sem tipo Rust, para materiais definidos só por arquivo, pelo inspector e, na Fase 6, pelo shader graph.

```ron
// assets/materials/lava.mat.ron
(
    shader: "materials/lava.wesl",       // em vez de `type`
    model: Lit, blend: Opaque, cull: Back,
    params: ( flow_speed: 2.0, tint: Rgba(1.0, 0.3, 0.05, 1.0), uv_scale: (4.0, 4.0), steps: U32(8) ),
    textures: ( noise: "textures/noise.ktx2" ),
    variants: ( hot: true ),
    ui: ( flow_speed: Range(0.0, 8.0) ),  // opcional: metadados do inspector
)
```

```rust
pub struct DynamicSurfaceDef {           // a "definição": vira o layout e o módulo gerado
    pub name: String, pub shader: Handle<Shader>, pub info: SurfaceMaterialInfo,
    pub params: Vec<ParamDecl>, pub textures: Vec<TextureDecl>, pub variants: Vec<VariantDecl>,
}
#[derive(Asset, TypePath, Clone)]
pub struct DynamicSurfaceMaterial { def: Arc<DynamicSurfaceDef>, values: ParamValues, textures: Vec<Option<Handle<Image>>>, variants: VariantValues }
impl DynamicSurfaceMaterial {
    pub fn set(&mut self, name: &str, v: impl Into<MatValue>) -> Result<Changed, MatError>;   // tipo checado contra o def
    pub fn get(&self, name: &str) -> Option<MatValue>;
    pub fn set_texture(&mut self, name: &str, h: Option<Handle<Image>>) -> Result<(), MatError>;
    pub fn set_variant(&mut self, name: &str, v: impl Into<MatValue>) -> Result<Changed, MatError>;
}
#[derive(Component)] pub struct DynamicMaterial3d(pub Handle<DynamicSurfaceMaterial>);
```

- **Tipos dos params:** inferidos do literal (`2.0` → `f32`, tupla de 2–4 → `vecN<f32>`, `Rgba/Srgba/Hex` → cor `vec4<f32>` linear); inteiros explícitos `U32(..)`/`I32(..)` (um `8` nu seria ambíguo). O pai pode declarar e o filho só sobrescrever valores; mudar o tipo de um param no filho é erro.
- **Codegen:** a mesma geração do derive (`prism_material::codegen`) a partir do `DynamicSurfaceDef`: módulo `prism_generated::<name>` com `struct <Name>Params`, bindings `@binding(0)` uniform, texturas/samplers consecutivos e os templates de `forward`/`prepass`/`vertex` com o módulo do usuário. O módulo do usuário importa `prism_generated::lava` como no tipado.
- **Backend (B4):** caminho apagado, como o `manual_material`, em `prism_bevy_compat::dynamic_material`: `impl ErasedRenderAsset for DynamicSurfaceMaterial` monta `MaterialProperties` **por asset** (layout do def, shaders do def, draw functions de main/prepass/sombra/deferred copiadas do `prepare_asset` do `MaterialPlugin<M>` em `bevy_pbr/material.rs:1673-1790`, `base_specialize`/`prepass_specialize` do Bevy e `user_specialize` do Prism, que aplica §3.6 da Fase 3). Chave: `ErasedMaterialKey::new(DynKey { def_id: u64 /* hash do def */, variants: u64, state })`. Extração para `RenderMaterialInstances` e as specializations sujas como no exemplo (`DirtySpecializationSystems::{CheckForChanges, CheckForRemovals}`).
- **Limites v0.4:** sem `#[storage]`, `#[storage_texture]`, `#[instance]` nem `globals(..)` no dinâmico (aparecem num v1.x). Não-bindless.
- **Mudança de layout** (param/textura acrescentado ou removido no arquivo) = def novo (outro `def_id`): módulo regenerado, layout novo, bind group novo, re-specialize. É a linha "layout" do hot reload (§3.1).
- **Riscos:** porte do `prepare_asset` do `MaterialPlugin<M>` (~200 linhas na compat, frágil a mudanças do Bevy; R2). O spike **P4a** abre a leva 1 (§7).
- **Critério:** o mesmo `rock.wesl` como `DynamicSurfaceMaterial` (def com os mesmos params) = `Rock` tipado, golden `Exact`, em forward, prepass, sombra e deferred; `set("moss_amount", 0.9)` em runtime muda os pixels sem criar pipeline; dois dinâmicos com layouts diferentes no mesmo frame.

### 2.5 Save-back (preservando formatação)

`prism_asset::ron_doc` (spike S1, sem dependência nova além do `ron 0.12.3` que o Bevy já usa):

```rust
pub struct MatDocEdit { src: String }
impl MatDocEdit {
    pub fn parse(src: &str) -> Result<Self, MatError>;
    pub fn set(&mut self, section: Section /* Params|Textures|Variants|Root */, name: &str, value_ron: &str) -> Result<(), MatError>;
    pub fn remove(&mut self, section: Section, name: &str) -> Result<(), MatError>;   // "voltar a herdar do pai"
    pub fn text(&self) -> &str;
}
pub fn save_material(world: &mut World, id: UntypedAssetId) -> Result<SaveReport, MatError>;
```

- `set` troca **só** o trecho `RawValue::trim()` do valor; se a chave não existe, insere `nome: valor,` depois do último campo da seção, com a indentação dele; se a seção não existe, insere `seção: ( nome: valor ),` antes do `)` final. Depois de cada edição, reparse obrigatório (falha = nada é gravado).
- **O que salva:** só os campos cujo valor difere do valor efetivo do **pai** (ou do `Default`, sem pai). Um campo igual ao herdado que já está no arquivo continua lá (não apaga intenção do usuário); `remove` é explícito no inspector.
- **Escrita:** caminho resolvido pelo `AssetServer` (fonte `Default` de arquivo); grava em `<arquivo>.tmp` e renomeia. Com hot reload ligado, o próprio save dispara um reload: o Prism guarda o hash do texto salvo e ignora o `Modified` que o traz de volta, para não perder edições feitas no meio.
- **Critério do prism-sjr.6:** (a) round-trip sem edição = bytes idênticos; (b) editar um valor muda exatamente uma linha; (c) comentários (`//`, `/* */`) e a ordem dos campos preservados; (d) inserir um campo novo acrescenta uma linha; (e) o arquivo salvo recarregado = o material editado (golden `Exact`).

### 2.6 `.kernel.ron` (presets de `ComputeJob`)

```ron
// assets/jobs/erosion.kernel.ron
(
    kernel: "shaders/erosion.wesl#erode",
    set: ( rate: 0.3, iterations: U32(50), rain: (0.01, 0.0) ),
    bind: ( heights: "terrain.heights", water: "terrain.water" ),   // nomes de recursos registrados em código
    defs: ( HIGH_QUALITY: true ),
    dispatch: PerElement("terrain.heights"),    // ou Threads(1024, 1024, 1), PerPixel("img")
    run: Every(Frame),                          // Once, Manual, OnChange
    stage: FrameStart, scope: Global,
)
```

- `KernelPresetLoader` produz `KernelPreset` (asset); `commands.spawn(KernelPresetJob(asset_server.load("jobs/erosion.kernel.ron")))` cria e atualiza o `ComputeJob` (nível 1, `prism_compute/src/dynamic.rs:338-450`) com `.set`/`.bind`/`.shader_def` por nome. Os nomes de `bind` vêm de um `GpuResourceNames` (recurso novo: `names.insert("terrain.heights", &buffer)`).
- Hot reload: mudar `set` = só valores (sem pipeline); mudar `defs` = pipeline novo; mudar `kernel` = outro shader. Erros de nome viram `ShaderError` com "você quis dizer", como no `ComputeJob`.
- **Critério do prism-sjr.7:** um kernel de erosão de teste (`prism_asset/tests/assets/erosion.wesl`, 1 passo de erosão hidráulica simplificada num heightmap 64×64) configurado pelo `.kernel.ron` = o mesmo job montado em código (buffer final bit a bit), e editar `rate` no arquivo muda o resultado no frame seguinte ao reload. O bead citava uma "§10.5" que não existe na proposta; a referência passa a ser esta seção.

### 2.7 Remapeamento de glTF

```rust
app.add_gltf_material_remap(GltfRemap::new()
    .by_name("rock*", MaterialRef::of::<Rock>("materials/rock.mat.ron").texture_from_gltf("albedo", GltfTex::BaseColor))
    .by_extras("prism_material", |value| MaterialRef::path(value))       // extras: { "prism_material": "materials/x.mat.ron" }
    .file("gltf_material_map.ron"));                                       // regras em arquivo (hot reload)
```

```ron
// gltf_material_map.ron
( rules: [
    ( name: "rock*", material: "materials/rock.mat.ron", textures: ( albedo: BaseColor ) ),
    ( extras_key: "prism_material" ),
] )
```

- **Como funciona (B11, só API pública):** um sistema no `PostUpdate` (depois do spawn de cenas) consulta `(Entity, &MeshMaterial3d<StandardMaterial>, Option<&GltfMaterialName>, Option<&GltfMaterialExtras>)` com `Added<MeshMaterial3d<StandardMaterial>>`; o caminho do handle (`AssetServer::get_path`) com label terminando em `/std` identifica o material glTF (`GltfAssetLabel::Material`) e dá o `Handle<GltfMaterial>` (o label sem `/std`). A primeira regra que casa produz um `MaterialRef` (tipo + caminho + texturas tiradas do `GltfMaterial`: `base_color_texture`, `normal_map_texture`, `metallic_roughness_texture`, `occlusion_texture`, `emissive_texture`).
- **Material derivado:** com texturas do glTF, o Prism cria um asset novo = material do `.mat.ron` + as texturas, um por par `(AssetId<GltfMaterial>, regra)`, em cache (todas as instâncias da cena partilham). Sem texturas do glTF, usa o handle do `.mat.ron` direto.
- **Troca:** a entidade continua com o `/std` (fallback visível) até o material Prism estar `LoadedWithDependencies`; então `insert_mesh_material` (registro, §2.2) e remove o `MeshMaterial3d<StandardMaterial>`. Sem regra que case: fica o `/std` (é o fallback da proposta). Exige `PbrPlugin { gltf_enable_standard_materials: true }` (padrão); com `false`, o Prism avisa uma vez.
- O `gltf_material_map.ron` é um asset: com hot reload, reaplica as regras a todas as entidades marcadas `GltfRemapped`.
- **Por que não um `GltfExtensionHandler`:** os hooks são síncronos (não dá para ler o `type` do `.mat.ron` nem esperar o asset), o `/std` é criado de qualquer jeito pelo handler do `bevy_pbr`, e o pós-processamento tem o `World` para as closures do usuário. O handler fica como opção futura na compat (`prism_bevy_compat::gltf`) se for preciso trocar o material **antes** do primeiro frame.
- **Critério do prism-sjr.4:** `assets/models/rocks.glb` de teste (3 primitivas, materiais `rock_a`, `rock_b`, `grass`) carregado: `rock_*` viram `Rock` (com o albedo do glTF), `grass` continua `StandardMaterial`; golden contra a mesma cena montada em código com `Rock`; o controle sem a regra tem de diferir.

## 3. Workflow: hot reload e pre-warm

### 3.1 Tabela da proposta §10.4, com o mecanismo real

| Mudança | Detecção | Caminho | Custo (Mac, B1) | Teste (leva 2, harness §6.1) |
|---|---|---|---|---|
| **Parâmetro** (`.mat.ron` ou `set` no inspector) | reload do `.mat.ron` → `AssetEvent<M>::Modified`; ou `AssetMut` com comparação antes de escrever | o Bevy re-prepara o material (bind group novo, uniform reenviado); a chave não muda | sem pipeline novo | `hot_param`: pixels mudam; contador de pipelines `+0`; `set` com o mesmo valor não emite `Modified` |
| **Textura** (caminho no `.mat.ron`) | idem | handle novo → re-prepare → rebind | sem pipeline novo | `hot_texture_path`: pixels = golden da textura nova; `+0` pipelines |
| **Textura** (conteúdo do arquivo de imagem) | `AssetEvent<Image>::Modified` | o Prism toca (`into_inner`, B9) os materiais do índice imagem → materiais (montado pelo `MatLoader` e pelo registro) para refazer o bind group (B10) | sem pipeline novo | `hot_texture_content` + **controle** sem o toque (tem de mostrar a imagem antiga; se não mostrar, o toque sai e B10 é corrigido nesta doc) |
| **Variante** | idem (`variants` no arquivo ou `set_variant`) | `bind_group_data` novo → specialize → pipeline em cache se já visto | 1ª vez: compilação síncrona; depois: `+0` | `hot_variant`: 1ª troca `+N` (N = passes do material), volta `+0` |
| **Corpo do `.wesl`** (módulo do usuário) | watcher → `AssetEvent<Shader>::Modified` | **portão** (§3.2) valida a composição de todo pipeline Prism que inclui o módulo; válido → o Bevy recompila no lugar; inválido → rollback, erro no inspector/overlay | engasgo = compilação dos pipelines afetados | `hot_body_valid` (pixels mudam), `hot_body_invalid` (pixels **não** mudam, 1 erro com arquivo:linha, nenhum frame sem desenho) |
| **Layout / bindings** | dinâmico: `.mat.ron` com param/textura novo; kernel dinâmico: reflection nova do `.wesl` | dinâmico: def novo (§2.4) → `prism_generated::<name>` regenerado, layout, bind groups, re-specialize, revalidação; kernel: o `ComputeJob` re-resolve (layout pela reflection) | pipelines novos | `hot_layout_dynamic` (param acrescentado aparece no `schema()` e nos pixels), `hot_layout_kernel` (binding novo resolvido por nome) |
| **Import alterado** | `AssetEvent<Shader>::Modified` do módulo importado | o `ShaderCache` re-enfileira só os dependentes (B2); o portão valida os dependentes Prism | engasgo só dos dependentes | `hot_import`: material A (importa `common`) muda, material B (não importa) mantém o mesmo id de pipeline e estado `Ok` |

Notas:
- **Typed vs. dinâmico:** num material tipado, "layout" só muda recompilando o Rust; a linha acima vale para o dinâmico e para `ComputeJob`.
- **`parent`:** editar o pai recarrega os filhos (B6); teste `hot_parent`.
- **Kernels tipados:** o shader do kernel é um `Shader` do Bevy; o portão vale igual e o `PipelineCache` re-enfileira o compute pipeline (`queue_compute_pipeline` do Prism, B2).

### 3.2 Portão de validação com rollback

- `prism_shader::watch::ShaderWatch` (que já compõe e reflete por `(shader, defs)`, `prism_shader/src/watch.rs`) ganha `ShaderGate`: para cada `Shader` que pertence ao fechamento de imports de algum material/kernel Prism, guarda a **última fonte boa**.
- Sistema `gate_shader_changes` no `PostUpdate`, depois de `AssetEventSystems` e antes do extract: para cada `AssetEvent<Shader>::Modified { id }` no fechamento, recompõe na CPU (`prism_bevy_compat::shader::compose`, a mesma composição do `ShaderCache`) **todos** os pipelines Prism dependentes, com os defs de cada variante já vista, e valida no naga + `validate_user_module` (bindings e campos, Fase 3 v0.3.2). Custo: milissegundos por variante, só quando um shader muda.
- **Inválido:** `Assets<Shader>::insert(id, última_boa)` no mesmo frame. O extract do Bevy vê dois `Modified` e lê o valor final, que é o bom (`pipeline_cache.rs:947-990` clona do `Assets` no evento). O erro vai para `ShaderError` com arquivo:linha (diagnósticos da Fase 1). Custo: um recompile do antigo (no Mac, engasgo; nenhum frame sem desenho).
- **Válido:** vira a nova "última boa".
- O spike S3(c) mostra o que o portão evita: sem ele, o material some em todos os frames.

### 3.3 Plataformas com compilação assíncrona (fora da v0.4)

Em Linux/Windows o pipeline novo fica `Creating` e o desenho é pulado (B1). Um "hold" é viável pela compat (B5): shaders versionados (asset novo por versão, em vez de mudar o mesmo id, para o pipeline antigo continuar `Ok`) + um campo de época na chave + um sistema entre `RenderSystems::Specialize` e `QueueMeshes` que mantém o id antigo nos três caches de specialization e marca a entidade em `DirtySpecializations.changed_renderables` até o novo ficar `Ok`. Não dá para testar numa máquina macOS (o `cfg` força síncrono), por isso vai para um bead na Fase 5. A v0.4 documenta o comportamento.

### 3.4 Pre-warm e `prism_pipelines.ron`

```rust
app.insert_resource(PipelineRecord::file("prism_pipelines.ron"));       // gravar e reler
commands.prewarm(&[rock.untyped(), lava.untyped()]);                    // sob demanda (tela de carregamento)
```

```ron
// prism_pipelines.ron (gerado; versionado pelo jogo)
( bevy: "0.20.1", prism: "0.4.0", adapter: "apple-m4-pro-metal",
  entries: [ ( material: "game::Rock", key: "…hash…", variants: ( triplanar: true, quality: High ),
               mesh_key: 0x0000_0402_0000_1003, vertex_layout: [Position, Normal, Uv0, Tangent], pass: Main ) ] )
```

- **Gravação:** o `specialize` gerado (que recebe `MaterialPipelineKey { mesh_key, bind_group_data }` e o layout de vértice) registra a tupla num `Mutex` global; passes inferidos pelos bits de prepass/sombra/deferred do `mesh_key`. No `AppExit`, ou com `PipelineRecord::save()`, grava o arquivo. Entradas de outra versão do Bevy/Prism ou de outro adapter são descartadas na leitura.
- **Reprodução (B3):** `prism_bevy_compat::prewarm` reconstrói `ErasedMaterialPipelineKey { type_id, mesh_key, material_key }` (o `material_key` do `PreparedMaterial` do asset) e o `MeshVertexBufferLayoutRef` (via `MeshVertexBufferLayouts` com os atributos gravados) e chama o `base_specialize`/`prepass_specialize` do Bevy (`bevy_pbr/material.rs:1545-1600`). Como o resultado entra no **mesmo** `SpecializedMeshPipelines`, a primeira aparição real acha o id pronto. `commands.prewarm(handles)` faz o mesmo para todas as entradas cujo material é um dos handles (ou, sem arquivo, para as views atuais × layouts das meshes já vistas com aquele material).
- **Métrica (B1):** no Mac, "sem engasgo" = o frame da primeira aparição de um material pré-aquecido ≤ 1,5 × a mediana dos 30 frames anteriores; sem pre-warm, o mesmo frame passa disso (controle). Em plataformas assíncronas: 0 frames sem desenho (não testável aqui).
- **Critério do prism-sjr.8:** teste `prewarm_no_hitch` (headless): 3 materiais × 2 variantes gravados numa execução; na segunda execução, com o arquivo, spawnar os materiais depois de 60 frames não cria pipeline novo (contador `+0`) e não passa a métrica de engasgo.

## 4. Debug nos shaders (`prism_debug`)

### 4.1 Feature `debug`, binding e defs

- Com a feature `debug`, o derive acrescenta ao struct-sombra `#[storage(127, visibility(fragment))] __prism_debug: Handle<ShaderBuffer>` (handle fixo, `prism_debug::debug_buffer_handle()`) e um `debug_id: u32` oculto no uniform `params` (id estável por asset de material, atribuído pelo `prism_debug`). Visibilidade **só fragment**: escrita em storage no vertex exige `VERTEX_WRITABLE_STORAGE`. O R5 (`check_stage_limits`) conta esse storage buffer no fragment e, se estourar, diz "desligue a feature `debug` ou reduza os `#[storage]`".
- **Variante de debug:** a chave do material ganha `debug: DebugKey { on: bool, view_mode: u8 }`, lida no `bind_group_data()` de um `AtomicU32` global (`prism_debug::DEBUG_STATE`). Ligar o inspector ou trocar de modo atualiza o atômico e toca os assets de todos os materiais Prism (`into_inner`, B9): o Bevy re-especializa uma vez (engasgo no Mac; o pre-warm pode cobrir).
- O `specialize` põe `PRISM_DEBUG`, `PRISM_DEBUG_GROUP = 3`, `PRISM_DEBUG_BINDING = 127` e `PRISM_DEBUG_VIEW = n` **só nos defs do fragment** do main pass. No vertex, prepass e sombra, `bevy_prism::debug` compila como no-op.
- **Kernels:** com o debug ligado para o job, o layout do pipeline ganha `@group(3) @binding(0)` (os grupos 0 e 1 são do kernel e das views, `prism_compute/src/kernel.rs:33-39`), com os mesmos defs (`PRISM_DEBUG_GROUP = 3`, `PRISM_DEBUG_BINDING = 0`). Uma chave de pipeline nova por job em debug.
- Sem a feature: nenhum binding, nenhum def, o módulo `bevy_prism::debug` continua importável e tudo é no-op (o código do usuário não muda entre debug e release).

### 4.2 API WESL `bevy_prism::debug`

```wesl
import bevy_prism::debug;

// fragment (dentro de surface()): o template chama debug::begin_fragment(frag_coord, viewport) antes
if debug::is_selected() {                     // pixel do inspector (var<private> posta pelo template; spike S2)
    debug::watch_vec3(0u, n);
    debug::watch_f32(1u, roughness);
}

// compute: o kernel marca a própria thread
@compute @workgroup_size(64) fn step(@builtin(global_invocation_id) gid: vec3<u32>) {
    if debug::select_thread(gid) {            // compara com a thread escolhida e guarda numa var<private>
        debug::watch_vec4(0u, b.velocity);
    }
    debug::watch_f32(1u, d);                  // também funciona fora do if: só grava na thread escolhida
}
```

```rust
commands.entity(job).insert(DebugWatch::labels(["velocity", "dist"]));        // nomes dos slots no inspector/log
commands.insert_resource(DebugSelection::Thread { job, gid: UVec3::new(10, 0, 0) });
commands.insert_resource(DebugSelection::Pixel { camera, pos: UVec2::new(640, 360) });
```

`DebugBuffer` (WGSL, um por app, 8 KB): `header { selected: vec2<u32>, viewport: vec4<f32>, thread: vec3<u32>, job: u32, enabled: u32, frame: u32, nan_count: atomic<u32>, nan_first: atomic<u32>, count: atomic<u32> }`, `watch: array<WatchSlot, 16>` (`{ kind: u32, value: vec4<f32> }`) e `records: array<PixelRecord, 16>`. A CPU reescreve o cabeçalho e zera os atômicos a cada frame (como no spike S3) e lê o buffer pelo readback do Prism (`prism_gpu::readback`, tolerante a recovery). Os valores aparecem no inspector e, com `DebugWatch::log()`, no log a cada leitura nova.

### 4.3 Inspetor de pixel (o item mais arriscado)

- **Onde grava:** no template `fragment.wesl.in` (Fase 3, §3.2), sob `@if(PRISM_DEBUG)`, depois do `apply_pbr_lighting` e do `main_pass_post_lighting_processing`: `debug::record_pixel(in.position, sin, s, pbr_input, lit, out.color)`. Lá estão `SurfaceInput` (`sin`), `Surface` (`s`), o `PbrInput` já montado (`N`, `V`, oclusões) e a cor antes/depois do pós-processamento.
- **Seleção:** `begin_fragment` compara `vec2<u32>(in.position.xy)` com `header.selected` **e** o viewport da view (`mesh_view_bindings::view.viewport`) com `header.viewport`, para não misturar câmeras em tela dividida. O cursor vira pixel físico do alvo da câmera (`Camera::viewport_to_*`, escala da janela).
- **Vários fragmentos (spike S3):** cada fragmento selecionado faz `atomicAdd(count)` e grava um `PixelRecord` (até 16): `debug_id`, `pass`, `frag_coord`, `is_front`, `SurfaceInput` (13 campos), `Surface` (19 campos), `N`, `V`, `diffuse_occlusion`, `lit`, `out`. A CPU ordena por `frag_coord.z` e marca como **visível** o opaco de maior z (Z invertido); transparentes e OIT aparecem em lista, com a ordem de profundidade. O spike mostrou que o fragmento oculto também é gravado (sem early-Z com side effects): isso vira informação de overdraw, não erro.
- **Deferred:** o fragment do G-buffer (mesmo template com `PREPASS_PIPELINE`) grava `SurfaceInput`/`Surface`; a iluminação sai no pass de luz do Bevy, que o Prism não instrumenta → `lit = n/d (deferred)`. Para ver a luz de um material deferred, o inspector oferece forçar `Forward` naquela câmera (`DefaultOpaqueRendererMethod`).
- **Caminho instanciado (`GpuInstances`):** o mesmo template com `PRISM_GPU_INSTANCES`; `SurfaceInput.instance_index` identifica a lâmina.
- **Não cobre:** materiais que não são do Prism (`StandardMaterial`: aparecem como "fragmento sem registro"; o picking de CPU do `bevy_picking` dá a entidade).
- **Critério do prism-sjr.10:** teste de GPU `pixel_inspector_fields`: esfera com `Rock` conhecido; o registro do pixel central tem `base_color`/`roughness`/`normal` iguais aos valores postos (erro ≤ 1e-5), `world_position` igual à interseção raio-esfera na CPU (≤ 1e-3), dois quads sobrepostos dão 2 registros e o visível é o de maior z; com a feature desligada, o shader do material não tem o binding 127 (reflection).

### 4.4 Inspetor de thread de compute

- **Seleção:** `DebugSelection::Thread { job, gid }`; só o job escolhido roda a variante de debug (§4.1). Para jobs `#[view]`/`PerView`, a seleção também guarda o slot de view.
- **"Bindings lidos" sem instrumentar o shader:** pela reflection do kernel (Fase 1), o inspector conhece cada `var<storage>` e o tipo do elemento (`GpuLayout`). Para o `gid` escolhido, lê o elemento `linear(gid)` de cada array (readback de faixa, `Readback::buffer_range`) **antes** (frame anterior) e **depois** do dispatch, e mostra struct-aware (campos do `GpuType`). Funciona com qualquer kernel; o "linear" padrão é `gid.x + gid.y * dispatch.x * wg.x + …`, sobrescrevível por `DebugWatch::index(|gid| ..)`.
- **Valores internos:** `debug::watch_*` como na §4.2.
- **Critério do prism-sjr.11:** teste `thread_inspector_boids`: boids 1k; escolher a thread 10 mostra `boids[10]` antes e depois igual ao readback completo, e os dois `watch` batem com o cálculo da mesma thread na CPU (≤ 1e-5).

### 4.5 Modos de visualização e detector de NaN/Inf

| Modo (`PRISM_DEBUG_VIEW`) | Saída (só materiais Prism; o resto desenha normal) |
|---|---|
| 0 `Lit` | normal |
| 1 `BaseColor`, 2 `Normal` (mundo, `N*0.5+0.5`), 3 `Roughness`, 4 `Metallic`, 5 `Occlusion`, 6 `Emissive`, 7 `Alpha` | o canal do `Surface`, sem luz |
| 8 `MaterialId`, 9 `VariantId` | cor por hash do `debug_id` / da chave de variante |
| 10 `Overdraw` | o `specialize` troca o blend do main pass para aditivo (0,1 por fragmento) e o depth compare para `Always` |
| 11 `NanInf` | magenta onde algum campo do `Surface`, a cor iluminada ou a saída tem NaN/Inf; o resto em cinza |
| 12 `Complexity` | cor pelo tamanho do WGSL composto da variante (estático, da reflection), não por tempo de GPU |
| `Depth`, `MotionVectors`, `Deferred*` | delegados ao `RenderDebugOverlay` do `bevy_dev_tools` (B14), ligado pela compat |

- **NaN/Inf confiável:** `(bitcast<u32>(x) & 0x7f800000u) == 0x7f800000u` por componente (não depende de `x != x`, que o compilador pode dobrar). No modo 11, além da cor: `atomicAdd(nan_count)` e `atomicMin(nan_first, (y << 16) | x)`. A CPU mostra "N pixels com NaN, primeiro em (x, y), material `debug_id`" e o inspector pode selecionar esse pixel direto no inspetor de pixel (é o roteiro da demo, §7, leva 5).
- **Buffers:** o painel Buffers procura NaN/Inf nos `f32` do readback (CPU).
- Teclas padrão: `F5` cicla os modos, `F6` liga o detector, `F7` seleciona o primeiro NaN; tudo também por `InspectorCommand`.
- **Critério do prism-sjr.12:** goldens por modo na cena `SpheresRow` (os modos 1–9 e 11); `NanInf` com um material que gera NaN num quadrante conhecido: `nan_count` = número de pixels do quadrante (±1 linha de borda) e `nan_first` no canto esperado; sem NaN, `nan_count = 0`.

### 4.6 Erros de GPU e atribuição

- **Fontes:** (1) `ShaderError` do Prism (portão, reflection, validação de bindings: arquivo:linha:coluna); (2) pipelines em `CachedPipelineState::Err` (varrendo `PipelineCache::pipelines()` só quando o `ShaderWatch` muda de geração; label → dono); (3) `RenderError` do `RenderErrorHandler` (B12).
- **Labels:** todo pipeline Prism leva `prism_material_<nome>_<pass>` (o `specialize` gerado põe `descriptor.label`) ou `prism_kernel_<nome>` (já existe); os passes de compute e os dispatches já têm debug groups (`prism_compute/src/render.rs:12`). O wrapper `prism_error_handler` (`prism_gpu/src/recovery.rs:190`) procura `prism_(material|kernel|job)_[a-z0-9_]+` na `description` e atribui; o que não casa vira "erro do Bevy/sem dono".
- **Quarentena (só com `debug`):** um `Validation` atribuído a um job põe `Paused` + `JobStatus::Error("quarentena: …")` no job e o handler devolve `Ignore`; um atribuído a um material troca o material das entidades por um material de erro (xadrez magenta, Unlit) até o próximo hot reload dele. Sem atribuição, a política continua a da Fase 2 (recover). Evita o "strobing" que o próprio Bevy alerta (`error_handler.rs:20-40`).
- **Por que não error scopes:** são por thread (wgpu 30) e os erros de encoder só aparecem no `finish` do encoder do Bevy (B12). Ficam só onde o Prism cria e valida na mesma thread (já é o que o `PipelineCache` faz com o shader module).
- **Não verificado:** o formato exato da `description` do wgpu 30 com os labels. O teste da leva 4 provoca um `Validation` real (dispatch com `workgroups.x > max_compute_workgroups_per_dimension` num kernel de teste) e confere a atribuição.

## 5. Inspector

### 5.1 `prism_inspector_core` (sem UI, consultável por testes)

```rust
pub struct InspectorCorePlugin;          // registra o modelo; sem UI, sem Feathers
#[derive(SystemParam)]
pub struct Inspector<'w, 's> { /* leitura do modelo */ }
impl Inspector<'_, '_> {
    pub fn materials(&self) -> impl Iterator<Item = MaterialEntry> + '_;    // tipados (registro §2.2) e dinâmicos
    pub fn jobs(&self) -> impl Iterator<Item = JobEntry> + '_;              // estado, escopo, estágio, timings, pausa, erro
    pub fn buffers(&self) -> impl Iterator<Item = BufferEntry> + '_;        // nome, GpuLayout, len, consumidores
    pub fn textures(&self) -> impl Iterator<Item = TextureEntry> + '_;
    pub fn graph(&self) -> &GraphSnapshot;                                   // nós, arestas, sistemas gerados, ordem final
    pub fn errors(&self) -> impl Iterator<Item = ErrorEntry> + '_;          // origem (material/job/kernel/asset), arquivo:linha, contagem
    pub fn pixel(&self) -> Option<&PixelReport>;  pub fn thread(&self) -> Option<&ThreadReport>;
    pub fn nan(&self) -> Option<&NanReport>;
}
#[derive(Message, Clone)]
pub enum InspectorCommand {              // a UI e os testes usam o mesmo caminho
    SetParam { material: UntypedAssetId, name: String, value: MatValue },
    SetVariant { .. }, SetTexture { .. }, ResetParam { .. }, Save { material: UntypedAssetId },
    PauseJob(Entity), ResumeJob(Entity), StepFrame, SelectPixel { camera: Entity, pos: UVec2 },
    SelectThread { job: Entity, gid: UVec3 }, ViewMode(DebugView), NanDetector(bool), SelectFirstNan,
    ReadBuffer { buffer: BufferId, range: Range<u64> }, ReadTexel { image: AssetId<Image>, pos: UVec2, mip: u32, layer: u32 },
    OpenInEditor { file: PathBuf, line: u32, col: u32 },
}
pub struct MaterialEntry { pub id: UntypedAssetId, pub type_name: &'static str, pub name: String, pub path: Option<AssetPath<'static>>,
    pub params: Vec<ParamInfo>, pub textures: Vec<TextureInfo>, pub variants: Vec<VariantInfo>, pub pipelines: Vec<PipelineInfo>, pub unsaved: bool }
pub struct ParamInfo { pub name: String, pub ty: MatType, pub value: MatValue, pub range: Option<(f64, f64)>, pub ui: UiHint, pub source: ValueSource /* Arquivo | Herdado(path) | Padrão */ }
```

- `PauseJob`/`StepFrame`: usam o componente `Paused` que já existe (`prism_compute/src/job.rs`; o grafo filtra `Without<Paused>`, `graph.rs:59`); `StepFrame` tira o `Paused` por um frame dos jobs pausados pelo inspector.
- `OpenInEditor`: `$PRISM_EDITOR` (padrão: `code -g {file}:{line}:{col}`), por `std::process::Command`.
- O modelo é atualizado no `Last` só quando o inspector está ligado (`InspectorEnabled`) ou um teste pede (`Inspector::refresh_now`).
- **Critério do prism-sjr.13:** testes `inspector_core_*` sem UI e sem janela: materials/jobs/buffers/graph/errors do cenário `grass` reduzido; `SetParam` muda os pixels; `Save` grava o arquivo (§2.5); um erro de shader injetado aparece com arquivo:linha.

### 5.2 Feathers: o que existe e o que o Prism constrói

| Necessidade | Feathers 0.20.1 (B13) | O Prism constrói (`prism_inspector::widgets`) |
|---|---|---|
| Parâmetro `f32` com faixa | `FeathersSlider { min, max }` | — |
| `f32`/`u32`/`i32` sem faixa | `FeathersNumberInput` (+ `HardLimit`, `NumberInputPrecision`) | — |
| `vec2/3/4` | — | `vec_input`: linha de N `FeathersNumberInput` com rótulos x/y/z/w |
| Cor | `FeathersColorInput` (+ plane/slider/wheel) | — |
| Variante bool / enum | `FeathersCheckbox`, `FeathersToggleSwitch` / `FeathersSelect` | — |
| Textura (caminho) | `FeathersTextInput` | miniatura (`ImageNode`) |
| Listas de materiais/jobs/erros | `FeathersListView` (instancia todas as linhas) | ok até ~500 linhas; acima, `virtual_list` |
| Tabela de buffer (100k+ elementos) | — | `virtual_table`: altura de linha fixa, só as linhas visíveis spawnadas, colunas pelos campos do `GpuLayout` |
| Árvore (structs aninhados) | `FeathersDisclosureToggle` + `group` | `tree` por composição |
| Abas dos painéis | `bevy_ui_widgets::{TabList, Tab}` sem estilo | `tabs` com os tokens do tema |
| Gráfico (timings, histograma) | — (`frame_time_graph` do dev_tools é específico) | `plot`: `UiMaterial` com amostras num storage buffer (linhas e barras) |
| Visualizador de textura | `ImageNode` (bevy_ui) | `texture_view`: `UiMaterial` com canal, mip (`textureSampleLevel`), camada/fatia 3D e exposição; valor sob o cursor por `ReadTexel` |
| Preview de material | `ViewportNode` (bevy_ui) | câmera própria em `RenderLayers` dedicado + `PreviewScene::Sphere` (a cena do golden) |
| Grafo (DAG) | — | `graph_view` somente leitura: camadas pelo ordenamento topológico, caixas = nós, linhas por `UiMaterial`; pan/zoom simples. Base para o editor da Fase 6 (prism-c9z.7) |
| Texto monoespaçado (erros) | fonte `FiraMono` embutida | — |
| Overlay de erros | — | §5.4 |

### 5.3 Painéis (`prism_inspector`)

| Painel | Conteúdo | Comandos |
|---|---|---|
| Materials | lista (tipados + dinâmicos, com caminho e "não salvo"); params com widget pelo `MatType`/`UiHint` e origem (arquivo/herdado/padrão, com "voltar a herdar"); texturas; variantes; pipelines (passes, estado); preview; **Save** | `SetParam`, `SetVariant`, `SetTexture`, `ResetParam`, `Save` |
| Compute | jobs e sequências: estado, escopo (global/por view), estágio, timings (média e gráfico), pausa, step de frame, erros | `PauseJob`, `ResumeJob`, `StepFrame`, `SelectThread` |
| Buffers | tabela struct-aware (`GpuLayout`), histograma de um campo, NaN/Inf, faixa | `ReadBuffer` |
| Textures | canais, mip, fatia/camada, exposição, valor sob o cursor | `ReadTexel` |
| Graph | DAG do `prism_graph` → sistemas gerados e ordem final (o `GraphSnapshot`) | — |
| Errors | erros de shader (arquivo:linha clicável) e de GPU, com dono e contagem; botão "quarentena" | `OpenInEditor` |
| Debug (barra) | modos de visualização, NaN, seleção de pixel por clique (ignora cliques sobre a UI), relatório do pixel/thread | `ViewMode`, `NanDetector`, `SelectFirstNan`, `SelectPixel` |

`F12` mostra/esconde. A UI é uma árvore de entidades atualizada a partir do modelo (§5.1) com `Changed` e não lê o render world.

### 5.4 Overlay de erros no jogo

Sem o inspector aberto: uma pilha de até 5 avisos no canto superior esquerdo (tokens do Feathers, sem foco de teclado), com dono ("material `rock`", "job `grass_cull`"), mensagem curta e contagem; some 10 s depois do último. Clique abre o painel Errors. Vive em `prism_inspector` (feature `inspector`); com só `debug`, os mesmos erros vão para o log. **Critério do prism-sjr.15:** salvar um `.wesl` inválido com o `grass` rodando mostra o aviso com arquivo:linha, a grama continua visível (portão, §3.2) e o app não fecha.

## 6. Testes

### 6.1 Harness de hot reload (`prism_test`)

```rust
let mut gpu = GpuTestContext::with_config(GpuTestConfig { hot_reload: true, ..default() })?;
let fs = gpu.hot_assets();                     // HotAssets { dir: Dir, sender: Sender<AssetSourceEvent> }
fs.write("materials/rock.mat.ron", SRC);       // insere no Dir em memória
fs.modify("materials/rock.wesl", NEW_SRC);     // grava e manda AssetSourceEvent::ModifiedAsset (B7)
gpu.update_until(|w| ..);
```

Fonte `Default` = `MemoryAssetReader` + watcher falso, como em `bevy_asset/lib.rs:2590-2625`; os módulos embutidos (`embedded://`) continuam na fonte `embedded`. É o mesmo caminho do watcher real (`queue_ancestors` incluído), sem `notify`.

### 6.2 Contador de pipelines e estados

`prism_bevy_compat::pipelines::snapshot(render_world) -> PipelineSnapshot { by_label: Vec<(String, State)> }` sobre `PipelineCache::pipelines()` (B3). Asserções `+N`/`+0` por prefixo de label (`prism_material_rock_`), e "mesmo id, estado `Ok`" para o teste de import.

### 6.3 Roteiro de UI (exemplos)

Os exemplos com `PRISM_EXIT_AFTER` ganham `PRISM_INSPECTOR_CHECK=1`: o roteiro abre cada painel, confere que foi populado (contagens > 0 a partir de queries dos widgets, como no spike S4), envia `InspectorCommand`s e eventos `ValueChange` de widgets reais, e imprime PASS/FAIL. Sem janela, a parte de UI roda headless (S4).

## 7. Levas de implementação

Princípio (o mesmo da Fase 3): cada leva tem donos por **crate/arquivo**, para agentes paralelos sem conflito; arquivos partilhados (`lib.rs`, `plugin.rs`, `Cargo.toml`) recebem só uma linha por dono, combinada no fim da leva. A ordem segue dependência e risco: o que o código mostrou ser barato e partilhado (parser RON, save-back) vem cedo; o glTF e o `.kernel.ron` só dependem do loader e rodam em paralelo com o hot reload.

| Leva | Agente | Beads | Arquivos (dono) | Depende de |
|---|---|---|---|---|
| **1** | Spike P4a | prism-sjr.18 | `spikes/` local (não versionado) → resultado nesta doc | — |
| 1 | Formato e loader | prism-sjr.1, prism-sjr.2 | `prism_asset/src/{value.rs, doc.rs, loader.rs, registry.rs, chain.rs}`; `prism_macros/src/mat_fields.rs` (+1 linha no `surface_material.rs`) | — |
| 1 | Save-back | prism-sjr.6 | `prism_asset/src/{ron_doc.rs, save.rs}` | Formato (só `doc.rs`) |
| 1 | Harness | prism-sjr.19 | `prism_test/src/hot.rs`, `prism_bevy_compat/src/pipelines.rs` | — |
| 1 | Dinâmico | prism-sjr.3 | `prism_asset/src/dynamic.rs`; `prism_bevy_compat/src/dynamic_material.rs`; `prism_material/src/codegen/` (entrada por `DynamicSurfaceDef`) | P4a, Formato |
| **2** | Hot reload | prism-sjr.5, prism-sjr.20 | `prism_shader/src/{watch.rs, gate.rs}`; `prism_asset/src/hot.rs` (índice imagem → materiais, ignorar o próprio save); testes `prism_asset/tests/hot_*.rs` | Leva 1 (Harness, Formato) |
| 2 | Pre-warm | prism-sjr.8 | `prism_material/src/record.rs` (+ chamada no `specialize` gerado); `prism_bevy_compat/src/prewarm.rs`; `prism_asset/src/pipelines_file.rs` | Leva 1 (Formato) |
| 2 | glTF | prism-sjr.4 | `prism_asset/src/gltf.rs`; `prism_asset/tests/assets/models/rocks.glb` | Leva 1 (Formato, registro) |
| 2 | Kernel presets | prism-sjr.7 | `prism_asset/src/kernel_preset.rs`; `prism_compute/src/names.rs` (`GpuResourceNames`) | Leva 1 (Formato) |
| **3** | Debug WESL + buffer | prism-sjr.9 | `prism_debug/src/{lib.rs, buffer.rs, wesl/debug.wesl}`; `prism_macros` (binding 127, `debug_id`); `prism_material/src/specialize.rs` (defs só no fragment, R5) | Leva 2 (portão) |
| 3 | Pixel | prism-sjr.10 | `prism_bevy_compat/src/wesl/templates/fragment.wesl.in` (bloco `@if(PRISM_DEBUG)`); `prism_debug/src/pixel.rs` | Debug WESL |
| 3 | Thread | prism-sjr.11, prism-aov.44 | `prism_debug/src/thread.rs`; `prism_compute/src/{render.rs, dynamic.rs}` (grupo 3 de debug; `RunInShadowViews` para `ComputeJob`) | Debug WESL |
| 3 | Modos e NaN | prism-sjr.12, prism-aov.45 | `prism_debug/src/view_modes.rs`; `prism_bevy_compat/src/debug_overlay.rs` (`RenderDebugOverlay`); `prism_instances/src/surface.rs` + `prism_bevy_compat/src/instanced_material.rs:550` (motion vectors) | Pixel |
| **4** | Core | prism-sjr.13 | `prism_inspector_core/src/*` | Leva 3 |
| 4 | Widgets | prism-sjr.21 | `prism_inspector/src/widgets/*` | — (só Feathers) |
| 4 | Painéis | prism-sjr.14, prism-aov.47 | `prism_inspector/src/panels/*`; `bevy_prism/src/example.rs` (câmera de apresentação → `Camera2d` + `ImageNode`, que também é a câmera da UI) | Core, Widgets |
| 4 | Erros | prism-sjr.15 | `prism_gpu/src/recovery.rs` (atribuição, quarentena); `prism_inspector/src/overlay.rs`; `prism_material` (labels `prism_material_*`) | Core |
| **5** | Demo | prism-sjr.16 | `bevy_prism/examples/material_lab.rs` + `assets/{materials, models}/` | Levas 1–4 |
| 5 | Marco | prism-sjr.17 | `CHANGELOG`, README, `docs/guide/{assets.md, debug.md, inspector.md}`, tag local `v0.4.0` | tudo |

### Critérios de aceite por leva

**Leva 1 — Assets core.**
- *P4a (spike, primeiro dia):* dois `DynamicSurfaceMaterial` com layouts diferentes (1 param vs 3 params + textura) no mesmo frame, pelo caminho apagado, em forward, prepass (normal + SSAO) e sombra; PASS = golden `Exact` contra os equivalentes tipados. Se falhar, plano B registrado nesta doc: dinâmico como `Material` tipado com layout máximo fixo (uniform de 512 B, 4 texturas; shaders trocados no `specialize` pelo `def_id`).
- `mat_typed_equals_code` (sjr.1, §2.2): Key, bytes do `params` e golden `Exact` iguais. `mat_unknown_field` com "você quis dizer".
- `mat_parent_chain` + `mat_parent_cycle` (sjr.2): `rock_mossy` herda e sobrescreve; `+0` pipelines contra `rock` (mesmas variantes); ciclo `a → b → a` dá `AssetLoadFailedEvent` com a cadeia no texto.
- `ron_doc_*` (sjr.6, §2.5 a–e), inclusive o arquivo salvo recarregado = material editado.
- `dynamic_*` (sjr.3, §2.4): `set` em runtime muda pixels sem pipeline novo; dinâmico = tipado `Exact` nos 4 passes.
- Harness (sjr.19): `hot_smoke` (um `.mat.ron` modificado pela fonte em memória chega como `Modified` e o pai recarrega o filho).
- `./scripts/check.sh` verde; os 10 exemplos PASS como na v0.3.2.

**Leva 2 — Workflow.**
- Os 8 testes da tabela §3.1 (`hot_param`, `hot_texture_path`, `hot_texture_content` + controle, `hot_variant`, `hot_body_valid`, `hot_body_invalid`, `hot_layout_dynamic`, `hot_layout_kernel`, `hot_import`) + `hot_parent` (sjr.5, sjr.20).
- `prewarm_no_hitch` com controle (sjr.8, §3.4).
- `gltf_remap_by_name` com golden e controle; `gltf_remap_extras`; `gltf_map_file_reload` (sjr.4, §2.7).
- `kernel_preset_equals_code` + `kernel_preset_reload` (sjr.7, §2.6).
- O exemplo `rock` ganha `--features hot_reload` documentado (manual, precisa de rede uma vez); fora isso nada muda nos exemplos.

**Leva 3 — Debug nos shaders.**
- `debug_watch_material` e `debug_watch_kernel` (sjr.9): valores de `watch_*` de um pixel/thread escolhido aparecem no `Inspector` e no log (`DebugWatch::log()`); **sem a feature `debug`**, a reflection do material não tem o binding 127 e a do kernel não tem `@group(3)`.
- `pixel_inspector_fields` (sjr.10, §4.3), inclusive o caso instanciado (`grass` reduzido) e o deferred (`lit = n/d`).
- `thread_inspector_boids` (sjr.11, §4.4).
- Goldens dos modos e `nan_detector_quadrant` (sjr.12, §4.5).
- `compute_job_shadow_views` (aov.44): um `ComputeJob` (reflection) com `#[view]` e `RunInShadowViews` = as mesmas execuções `[câmera, cascata, face pontual, spot]` do teste `shadow_views` da v0.3.2.
- `instanced_motion_vectors` (aov.45): `GpuInstances` em movimento = N entidades com `MotionVectorPrepass`, diferencial no `RenderDebugMode::MotionVectors` (≤ 1/255), com controle parado.
- R5: `storage_limit` atualizado com o binding de debug.

**Leva 4 — Inspector.**
- `inspector_core_*` (sjr.13, §5.1).
- `grass` com `PRISM_EXIT_AFTER=300 PRISM_INSPECTOR_CHECK=1` (sjr.14): os seis painéis abrem e são populados (Materials ≥ 2 materiais; Compute ≥ 2 jobs com timings; Buffers com a lista de lâminas em tabela virtualizada; Textures com uma textura; Graph com os nós `grass_cull` e o material; Errors vazio); um `ValueChange` no slider do vento/cor da grama muda os pixels da captura; `SelectPixel` sobre a grama devolve um registro com `instance_index`. PASS/FAIL impresso.
- `gpu_error_attribution` (sjr.15, §4.6): dispatch inválido num kernel de teste → `ErrorEntry` com dono `prism_kernel_<nome>`, job em quarentena, app vivo; `.wesl` inválido no `grass` → overlay + grama visível.
- `presentation_camera_no_shadow_views` (aov.47): no render world, a câmera de apresentação não tem `ViewLightEntities` com cascatas (contagem de views de sombra = só as da câmera da cena); os 10 exemplos PASS com e sem `PRISM_CAPTURE=window`.

**Leva 5 — Demo e marco.**
- `material_lab` (sjr.16), roteiro gravável, também como checagem automática com `PRISM_EXIT_AFTER`: (1) abre o inspector, seleciona `rock`, muda `moss_amount` no slider e **salva**; o `.mat.ron` em disco tem uma linha alterada e os comentários intactos; recarregar dá o mesmo frame (golden `Exact`). (2) Importa `rocks.glb` com o `gltf_material_map.ron`: as rochas usam `Rock` com o albedo do glTF, o resto `/std`. (3) Um material `lava` (dinâmico) com NaN plantado (`sqrt(-x)` num ramo controlado por `variants: ( broken: true )`): `F6` acusa N pixels, `F7` seleciona o primeiro, o inspetor de pixel mostra qual campo do `Surface` é NaN; corrigir a variante no inspector zera o detector.
- Marco (sjr.17): todos os beads da fase fechados ou com marco (regra de marcos); "Desvios" de cada leva viram beads; tag local `v0.4.0` pelo autor.

**Grafo de beads (conferido com `bd show`, depois das mudanças da §7.1):** sjr.1 → {sjr.2, sjr.3, sjr.4, sjr.5, sjr.6}; sjr.18 → sjr.3; sjr.19 → sjr.5; sjr.20 → sjr.5; sjr.9 → {sjr.10, sjr.11, sjr.12}; sjr.13 → {sjr.14, sjr.15}; sjr.3 → sjr.14; sjr.21 → sjr.14; {sjr.4, sjr.5, sjr.6, sjr.10, sjr.12, sjr.14} → sjr.16; {sjr.2, sjr.7, sjr.8, sjr.11, sjr.15, sjr.16, aov.44, aov.45, aov.47} → sjr.17. As levas respeitam essas arestas.

### 7.1 Mudanças nos beads feitas com este desenho

- **Novos (filhos de prism-sjr, marco v0.4.0 = bloqueiam o sjr.17 pela cadeia):** prism-sjr.18 (spike P4a), prism-sjr.19 (harness de hot reload + contador de pipelines), prism-sjr.20 (portão de validação com rollback), prism-sjr.21 (widgets próprios sobre o Feathers).
- **Novo no épico da Fase 5 (prism-0cz):** prism-0cz.18, "hold" do pipeline antigo em plataformas com compilação assíncrona (§3.3). **Atualizado na leva 1 (decisão 5 da §8):** não está mais no marco v0.5.0; bloqueia o prism-blr.6 (validação em Linux e Windows antes do release v1, épico da Fase 7).
- **Arestas novas:** sjr.3 ← sjr.18; sjr.5 ← {sjr.19, sjr.20}; sjr.14 ← sjr.21; sjr.12 ← sjr.9.
- **Notas:** prism-aov.44 e prism-aov.45 na leva 3, prism-aov.47 na leva 4.
- **Atualizados (descrição/aceite apontando para esta doc):** sjr.1, sjr.3, sjr.4, sjr.5, sjr.6, sjr.7 (a referência "§10.5" não existia), sjr.8, sjr.9, sjr.10, sjr.12, sjr.14, sjr.15, sjr.16.

## 8. Riscos e perguntas em aberto

| # | Risco / pergunta | Impacto | Recomendação |
|---|---|---|---|
| R1 | **Inspetor de pixel:** custo da variante de debug (um storage `read_write` no fragment de todo material Prism, R5) e a re-especialização ao ligar. | Médio | S3 provou o mecanismo. Só com a feature `debug`; ligar o inspector re-especializa uma vez (engasgo; o pre-warm cobre); o R5 avisa materiais no limite. |
| R2 | **`DynamicSurfaceMaterial` pelo caminho apagado** copia ~200 linhas do `MaterialPlugin<M>` para a compat (draw functions de todos os passes, extração, specializations sujas). | Alto | Spike P4a no primeiro dia da leva 1, com plano B (layout máximo fixo) descrito. Golden diferencial dinâmico = tipado em todos os passes como rede de segurança a cada Bevy. |
| R3 | "Antigo até o novo ficar pronto" não testável fora do Mac (B1). | Médio | Portão + rollback vale em todas as plataformas; o hold fica no prism-0cz.18, validado em Linux/Windows só antes do v1 (prism-blr.6, decisão 5 da §8). Documentar o comportamento no guia. |
| R4 | B10 (imagem modificada não refaz bind group) foi deduzido por busca no código. | Baixo | O teste `hot_texture_content` tem controle: se o Bevy já refaz, o toque sai. |
| R5 | **Feathers é novo** (cenas `bsn!`, `SceneComponent`) e pode mudar na 0.21; a doc do próprio crate diz que o visual é para ferramentas, não para jogos. | Médio | Widgets do Prism só em `prism_inspector::widgets`, sobre os tokens do tema; o núcleo (`prism_inspector_core`) não depende de UI e é o que os testes usam. |
| R6 | Tabela/listas grandes no `bevy_ui` (o `listview` instancia tudo). | Médio | `virtual_table`/`virtual_list` próprios; meta: 1M elementos de `GpuBuffer` navegáveis a 60 fps no `grass`. |
| R7 | O formato da `description` dos erros do wgpu 30 pode não trazer os labels em todo caso (não verificado). | Médio | Teste com erro real na leva 4; sem label, cai em "sem dono" sem quebrar nada. |
| R8 | `prism_pipelines.ron` depende dos bits do `MeshPipelineKey` (instáveis entre versões do Bevy). | Baixo | Arquivo carimbado com versões e adapter; entradas inválidas são descartadas, nunca causam erro. |
| R9 | Save-back durante hot reload (corrida editor externo × inspector). | Baixo | Escrita atômica (`.tmp` + rename), hash do texto salvo para ignorar o próprio reload; se o arquivo mudou desde a carga, o inspector pergunta antes de sobrescrever. |
| R10 | `import … as` e a descoberta de imports do Bevy (S2 provou só o wesl). | Baixo | Usar `import prism_generated::rock;` nos exemplos; testar `as` na leva 3 junto com o módulo de debug. |

### 8.1 Perguntas decididas (pelo autor, 2026-11-26, antes da leva 1)

| # | Pergunta | Decisão |
|---|---|---|
| P1 | O nome em `type:` deve ser o `TypePath` (`game::Rock`) ou o `#[material(name)]` (`rock`)? | **Os dois.** O loader aceita o caminho Rust do tipo e o nome curto do material; o save-back mantém o que já estava escrito e o "salvar como" escreve o `TypePath`. Implementado na leva 1 (`chain::type_matches`, testes `mat_type_wrong_type_is_an_error` e `save_as_new_file_for_code_material`). |
| P2 | O inspector deve editar materiais tipados criados em código (sem arquivo)? | **Sim, ao vivo.** O "Save" de um material sem arquivo oferece "salvar como um `.mat.ron` novo" (todos os campos). A API é da leva 1 (`prism_asset::save_material_as`); a UI vem na leva 4 (prism-sjr.14). |
| P3 | Feature `debug` ligada por padrão em `cfg(debug_assertions)`? | **Não:** opt-in explícito (custo R1); os exemplos ligam a feature. |
| P4 | Overlay de erros também sem a feature `inspector` (só `bevy_ui`, sem Feathers)? | **Não:** o overlay exige o Feathers; não há fallback sem Feathers na v0.4. Com só `debug`, os erros vão para o log. |
| P5 | Quando validar em Linux/Windows (hold do pipeline antigo, compilação assíncrona, B1)? | **Só antes do release v1.** O prism-0cz.18 bloqueia o prism-blr.6 (validação em adapters reais de Linux e Windows, épico da Fase 7), não o marco v0.5.0 (§7.1). |

## 9. Como reproduzir os spikes

O código não foi versionado (regra da tarefa). Para refazer (≥ 6 GB livres; `CARGO_TARGET_DIR=target/spikes4`, `--offline`, `Cargo.lock` copiado do Prism):

- **S1 (`ron = "=0.12.3"`, `serde`):** `Fields<'a>(Vec<(&'a str, &'a RawValue)>)` com `Deserialize` manual chamando `d.deserialize_struct("Fields", &[], V)` e `visit_map` lendo `next_key::<&str>()`/`next_value::<&RawValue>()`; `Options::default().with_default_extension(Extensions::IMPLICIT_SOME)`; offset = `v.trim().get_ron().as_ptr() - src.as_ptr()`. Imprime `PASS spike_ron`.
- **S2 (`wesl = "=0.6.0"`, `naga = "=30.0.2"`):** `wesl::resolver::VirtualResolver` com os módulos `debug` (binding `@if(PRISM_DEBUG)` + `var<private> selected_here`), `user` (`import package::gen as material;`, lê `debug::is_selected()`), `gen` e `template` (chama `debug::begin(p)` antes de `user::surface`); `wesl::compile` com e sem a flag; `naga::front::wgsl::parse_str` + `Validator::new(all, all)`.
- **S3 (Bevy 0.20.1, `features = ["3d"]`, perfil do workspace):** material `#[derive(AsBindGroup)] #[bind_group_data(Key)]` com `#[storage(0, visibility(fragment))] dbg: Handle<ShaderBuffer>` e `#[uniform(1)] color`; fragment em `@group(constants::MATERIAL_BIND_GROUP)` com `atomicAdd` no pixel `all(vec2<u32>(in.position.xy) == dbg.selected)`; app sem janela e sem pipelined rendering, câmera num `Image` 64×64; CPU zera o cabeçalho todo frame; `Readback::buffer`; troca o `Shader` com `Assets<Shader>::insert` e o `epoch` da chave; mede `app.update()`. Imprime `PASS spike_pixel`.
- **S4 (Bevy 0.20.1, `features = ["3d", "ui", "bevy_feathers"]`):** `FeathersPlugins` + `UiTheme(create_dark_theme())`, uma cena `bsn!` com os seis widgets, `app.update()` ×3 e contagem por query.

## Desvios (Leva 1)

Feito em 2026-11-26: prism-sjr.18 (spike P4a), prism-sjr.19 (harness), prism-sjr.1 (`.mat.ron` tipado), prism-sjr.2 (herança), prism-sjr.3 (`DynamicSurfaceMaterial`), prism-sjr.6 (save-back). `./scripts/check.sh` verde. Os 10 exemplos imprimem PASS (build debug, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; no build debug o `rock` e o `grass` ainda estão verificando aos 200 frames e passam com `PRISM_EXIT_AFTER=600`).

### Spike P4a: PASS, caminho principal (o plano B não foi usado)

- `Pebble` (1 param) e `Rock` (3 params + textura + variante) **dinâmicos no mesmo frame** = os mesmos materiais tipados, **0/255** (`Tolerance::Exact`) em forward com as duas sombras do preview (direcional e pontual), prepass depth + normal + SSAO e deferred. Goldens `dynamic_forward`, `dynamic_prepass_ssao` e `dynamic_deferred` em `crates/prism_asset/tests/golden/apple_m4_pro_metal/`.
- O código do spike não ficou em `spikes/`: virou direto o `prism_bevy_compat::dynamic_material` (versionado), porque o backend provado é o mesmo que a sjr.3 precisa. A evidência é a suíte `crates/prism_asset/tests/dynamic_material.rs`.
- **Regra do órfão:** o desenho dizia `impl ErasedRenderAsset for DynamicSurfaceMaterial` na compat, mas o tipo mora no `prism_asset` e o trait no Bevy. A compat ficou genérica: trait `ErasedSurfaceSource` (descrição por asset: bindings, layout exato via `layout_for`, shaders, estado de render e a chave; e a especialização) + marcador `ErasedSurface<T>` (como o `MeshMaterial3d<M>` do Bevy) + `ErasedSurfacePlugin<T, C>` (extração para `RenderMaterialInstances`, sweeps, `DirtySpecializations`, `mark_meshes_changed`).
- O `prepass_specialize` do `bevy_pbr` é **privado**: a compat tem uma cópia (20 linhas, `PrepassPipelineSpecializer` tem campos públicos). O campo do `DefaultOpaqueRendererMethod` é privado: lido pela reflection. `RenderMaterialBindings::unload_material` exige `AsBindGroup`: a compat libera o binding direto.
- O `user_specialize` do Bevy é um ponteiro de função sem contexto: a chave (`DynKey`) carrega um `Arc` com o `def_id`, o `SurfaceMaterialInfo` e os nomes dos defs; `Eq`/`Hash` só pelo `def_id`, estado, bits `HAS_*` e valores das variantes.
- Bind group: alocador não-bindless por `TypeId`, com o layout do asset em cada alocação; cada `prepare` libera e realoca (sem o atalho `try_update_data` do `MaterialPlugin`). `set` em runtime: pixels mudam e os pipelines `prism_material_rock_*` ficam em 3 → 3.
- Tamanho: `dynamic_material.rs` tem ~650 linhas (com rustdoc), mais que as ~200 estimadas no R2; a parte frágil continua sendo o porte do `prepare_asset` e das extrações.

### `.mat.ron` tipado (prism-sjr.1)

- **`MatFields` mora no `prism_material::fields`**, não no `prism_asset`: o derive gera o impl para **todo** surface material (não dá para saber num derive se o tipo é `Default`; o `Default` só é exigido pelo `MatLoader<M>`). O `prism_asset` reexporta. Métodos: `mat_schema`, `mat_get`, `mat_set` (compara antes de escrever), `mat_read`; o `apply` do desenho virou genérico (`chain::apply_file`, por cima do `mat_set`). Tipos reconhecidos pelo último segmento do caminho; o que não está na tabela da §2.1 (param struct `GpuType`, textura `GpuTexture`) fica fora do esquema, sem erro de compilação (prism-c9z.10). `range`/`ui` de `#[param]` entram no esquema.
- `GpuEnum::from_gpu` acrescentado (gerado pelo derive) para ler variantes enum pelo nome.
- **Valores:** parser próprio (`value::Lit`) em vez do `ron::Value`, que descarta o nome dos structs-tupla (`Rgba(..)` = `Srgba(..)`). As chaves e os trechos continuam vindo do `deserialize_struct` com `&RawValue` emprestado (spike S1).
- Erros: `MatError::{At { file, line, col }, Cycle, TooDeep, Io, Field, Other}`; a mensagem começa com `arquivo:linha:coluna` (ex.: `materials/bad_field.mat.ron:3:15: params: campo desconhecido mos_amount (você quis dizer moss_amount?)`).
- `type:` aceita o caminho Rust (`TypePath`) e o nome do material (decisão P1). `shader`, `model`, `cull` e `name` num arquivo tipado são erro; `ui` é ignorado.
- Caminhos (`parent`, texturas, `shader`) são a partir da raiz da fonte de assets, como `asset_server.load`; `./` e `../` são relativos ao arquivo.
- `SurfaceMaterialRegistry`: `RegistryEntry` com `load`, `insert_mesh_material`, `snapshot`, `set` (valor igual → `Changed::No` sem `get_mut`, logo sem `Modified`), `defaults` e `effective` (valores de uma cadeia, usado pelo save-back). `add_surface_material_asset` chama o `add_surface_material` se faltar.
- `mat_typed_equals_code`: `bind_group_data()`, bytes do uniform, `AssetPath` da textura e golden `mat_typed_rock` **0/255**; o `lava.mat.ron` dinâmico dá o mesmo golden.

### Herança (prism-sjr.2)

- `rock_mossy` herda e sobrescreve; com `rock` e `rock_mossy` na cena, `prism_material_rock_*` fica em 3 → 3. Ciclo: `AssetLoadFailedEvent` com `ciclo na herança de materiais: materials/cycle_a.mat.ron → materials/cycle_b.mat.ron → materials/cycle_a.mat.ron`. `type` diferente entre filho e pai é erro posicionado.

### `DynamicSurfaceMaterial` (prism-sjr.3)

- **Nome** (`prism_generated::<nome>`): o `name:` do arquivo ou o nome do arquivo do shader (a §2.4 não dizia). Um tipado e um dinâmico com o mesmo nome e o mesmo layout partilham módulo e templates (o texto gerado é idêntico, teste `dynamic_module_equals_derived_module`). Dois dinâmicos com o mesmo nome e definições diferentes ao mesmo tempo: hoje a última vence (prism-sjr.22).
- Toda textura do dinâmico é opcional no shader (def `HAS_<NOME>` sempre presente); no tipado só os `Option`. O def a mais não muda os pixels (0/255). Só `texture_2d`; variantes `bool`/`U32`/`I32` (sem enum); `blend` é da instância e não entra no `def_id` (prism-c9z.10 para o resto).
- Uniform montado com `prism_gpu::layout::struct_layout_dyn` (gêmeo em runtime do `struct_layout` const); bytes iguais aos do tipado (`dynamic_uniform_bytes_equal_typed`).
- Registro do módulo e dos templates no `PostUpdate` (`sync_defs`, nos `AssetEvent` `Added`/`Modified`), pelo `GeneratedModules` e `insert_templates`; o hook `vertex()` e a validação do módulo do usuário entram no `SurfaceHooks`/`SurfaceValidation` do `prism_material`.
- `ui: ( x: Range(a, b) )` fica em `DynamicSurfaceDef::ui`.

### Save-back (prism-sjr.6)

- `MatDocEdit` como na §2.5, mais `get`. Inserção: numa seção multilinha, linha nova com a indentação do último campo (acrescenta a vírgula que faltar); numa seção de uma linha, `, nome: valor`; seção ausente vira entrada nova do topo.
- **Floats** saem no formato mais curto que relê igual, sempre com ponto (`0.85`, `1.0`), e não com "4 casas": com 4 casas o critério (e), recarregar = editado com golden `Exact`, falharia para cores.
- `save_material(world, id)`: só o que difere do pai (ou do `Default`); um campo já no arquivo é atualizado no lugar (mesmo se igualar o herdado) e só é reescrito se o valor mudou (compara o valor relido, não o texto), por isso o round-trip sem edição dá bytes idênticos. Funciona também para o dinâmico (inteiros como `U32(..)`).
- `save_material_as(world, id, path)`: arquivo novo com todos os campos e `type:` = `TypePath` (decisão P2).
- Escrita por um trait `MatStore` (recurso `MatSaveStore`; padrão `FileStore` na pasta `assets/`, grava `.tmp` e renomeia); os testes usam a `Dir` do harness. O hash do texto salvo fica em `SavedHashes`; quem ignora o `Modified` do próprio save é a leva 2 (`prism_asset/src/hot.rs`, prism-sjr.5).
- Testes: `ron_doc_*` (unitários) e `tests/mat_save.rs` (a–e, herança, salvar como, dinâmico); golden `save_reload` 0/255.

### Harness (prism-sjr.19)

- `GpuTestConfig::hot_reload` + `GpuTestContext::hot_assets() -> Option<&HotAssets>` (`write`, `modify`, `read`, `remove`, `*_bytes`). Os arquivos de `<crate>/assets/` são copiados para a memória. O `Sender` do Bevy fica guardado numa closure (sem dependência direta do `async_channel`).
- `prism_bevy_compat::pipelines::snapshot` devolve `PipelineSnapshot { entries: [id, label, state] }` com `count`/`with_prefix`/`by_label`.
- **Labels `prism_material_<nome>_<main|prepass|deferred>`** antecipados da leva 4 (prism-sjr.15) para o contador: postos no `specialize_surface_material` (as sombras usam o label `prepass`, o mesmo pipeline de prepass do Bevy). Os goldens existentes não mudaram.
- `hot_smoke`: o próprio arquivo modificado chega como `Modified`; o pai modificado recarrega o filho, que mantém o próprio valor.

### Outros

- Fronteira: os prefixos da §1 entraram no `tests/boundary.rs` (allowlist continua vazia).
- `bevy_prism` ganhou a feature `assets` (padrão): `bevy_prism::asset` e o prelude do `prism_asset`. As features `debug`, `inspector` e `hot_reload` ficam para as levas 2–4.
- Decisões P1–P5 registradas na §8.1; prism-0cz.18 agora bloqueia o prism-blr.6 (§7.1).
- Guia: seção "Materiais em arquivo: `.mat.ron`" em `docs/guide/materials.md`.

### O que fica (beads)

- prism-sjr.22 (marco v0.4.0): dois dinâmicos com o mesmo nome e definições diferentes.
- prism-c9z.10 (Fase 6): tipos que faltam no `.mat.ron` e no dinâmico.

## Desvios (Leva 2)

Feito em 2026-11-26/28: prism-sjr.20 (portão), prism-sjr.5 (hot reload), prism-sjr.8 (pre-warm), prism-sjr.4 (glTF), prism-sjr.7 (`.kernel.ron`). `./scripts/check.sh` verde (com a ressalva dos arquivos não versionados do autor, abaixo).

### Portão de validação (prism-sjr.20)

- Mora em `prism_shader/src/gate.rs` (`ShaderGate`, sistema exclusivo no `PostUpdate`, conjunto `ShaderGateSystems` depois de `AssetEventSystems`); o `check_watched_shaders`, o `validate_user_modules` e o `sync_vertex_hooks` rodam depois dele.
- **Variantes vistas:** vêm do render world, não de um registro no `specialize`. `prism_bevy_compat::pipelines::PipelineShaders` (um tap no `Render`, `RenderSystems::Cleanup`) lê os estágios (vertex/fragment/compute) e os `shader_defs` dos pipelines `prism_*` do `PipelineCache`, mais os defs globais que o cache acrescenta a todo shader (réplica do `PipelineCache::new`: `AVAILABLE_STORAGE_BUFFER_BINDINGS*`). Cobre materiais, dinâmicos e kernels igual.
- **Fechamento de imports pela composição:** os templates chamam o módulo do usuário por caminho qualificado (`package::materials::rock::surface`), que a varredura de imports do Bevy não vê. `prism_bevy_compat::shader::import_closure` devolve o fechamento da composição real (inclusive quando ela falha).
- **Re-tentativa:** a fonte rejeitada fica guardada e é reinserida quando outro shader do mesmo fechamento é aceito (caso `hot_layout_dynamic`: o `.wesl` usa um param antes de o `.mat.ron` declarar). A §3.2 não previa isso.
- O validador de bindings (`validate_user_module`) entra como `GateValidator` registrado pelo `prism_material`.
- Os `Modified` são lidos com um `MessageCursor` próprio: no app de teste o `iter_current_update_messages` devolvia o mesmo evento em dois frames.
- **Limite:** remover o hook `vertex()`/`Varyings` num hot reload é validado contra os templates antigos e rejeitado (prism-sjr.23).

### Hot reload (prism-sjr.5)

Resultados (tabela §3.1, `crates/prism_asset/tests/hot_reload.rs`, 13 testes):

| Teste | Resultado |
|---|---|
| `hot_param` | pixels mudam; `prism_material_rock_*` 3 → 3; `set` com o mesmo valor não emite `Modified` |
| `hot_texture_path` | 0/255 contra o `Rock` montado com a textura nova; +0 |
| `hot_texture_content` (16×16 → 32×32, com toque) | = o material com a imagem nova; +0 |
| `hot_texture_content_control` (tamanho muda, sem toque) | fica a imagem antiga (B10 vale) |
| `hot_texture_content_same_size` (mesmo tamanho, sem toque) | mostra a imagem nova (B10 não vale; ver a tabela da §0.1) |
| `hot_variant` | 1ª troca 3 → 6 (+3 = passes do material), volta +0, mesmos pixels |
| `hot_body_valid` | pixels mudam; mesmos ids, `Ok` |
| `hot_body_invalid` | uma captura por frame do modify até 8 frames depois do rollback: todas iguais; 1 `ShaderError` em `materials/rock.wesl:18`; mesmos ids, `Ok`; a correção aplica |
| `hot_layout_dynamic` | `.wesl` com `boost` rejeitado (pixels iguais), `.mat.ron` com `boost` aceito e o `.wesl` re-tentado; esquema `["tint", "boost"]`; `glow` 3 → 6 |
| `hot_layout_kernel` | o job acusa `extra` não ligado; ligar por nome resolve (2 e 7 lidos); 1 → 2 pipelines |
| `hot_import` | só `prism_material_rock_main` recomposto; o `pebble` mantém ids e `Ok` |
| `hot_parent` | o filho herda a cor nova; +0 |
| `hot_save_ignored` | o reload do próprio save é ignorado (a edição feita depois do save fica); um texto diferente recarrega normal |

- **Kernel com binding novo derrubava o app:** o pipeline antigo do `ComputeJob` era re-enfileirado (B2) com a fonte nova e o layout antigo → "Error matching shader requirements against the pipeline" (erro de validação não capturado, o Bevy fecha). Agora o `ComputeJob` usa uma **cópia do shader por layout** (`prism_compute::dynamic::KernelShaderCopies`, caminho de módulo irmão `.../x__prism_l<layout>`): corpo novo atualiza a cópia do mesmo layout, layout novo cria outra e o pipeline antigo continua válido. O portão valida o original com os defs da cópia (`ShaderGate::alias`). As cópias não são liberadas (prism-3xc.12).
- **Ignorar o próprio save:** um `Modified` não diz se veio de um reload ou de um `set` em memória. Os loaders de `.mat.ron` anotam o hash de cada texto carregado (`LoadLog`); só um `Modified` precedido de um load com o hash salvo é o eco do save. O material volta ao valor copiado no `First` daquele frame (edições no `Update` do mesmo frame se perdem; raro).
- **Índice imagem → materiais:** não há índice; num `AssetEvent<Image>::Modified` (raro) o Prism percorre os materiais de arquivo registrados e os dinâmicos.
- Harness: `prism_test` ganhou a sessão de preview (`preview_begin`/`preview_capture`/`preview_capture_until`/`preview_end`) e `HotAssets::notify`; o preview não despawna mais entidades de recurso (no Bevy 0.20 recursos são entidades).
- Feature `hot_reload` do `bevy_prism` = `bevy/file_watcher`; acrescentou ao `Cargo.lock` o `notify-debouncer-full` e afins (baixados uma vez). Verificado à mão com o `rock`: um `.wesl` quebrado é rejeitado com arquivo:linha e a rocha continua; o exemplo imprime PASS. O `BEVY_ASSET_ROOT` precisa ser **absoluto** com o watcher (relativo, o Bevy procura `crates/bevy_prism/crates/bevy_prism/assets` e entra em pânico).

### Pre-warm (prism-sjr.8)

- Gravação em `prism_material::record` (registro global), chamada pelo `specialize` gerado e pelo do dinâmico. A chave é o hash (`FixedHasher`) da `ErasedMaterialKey` do `bind_group_data`, o mesmo que o replay calcula do `PreparedMaterial`; não há "variants" legível no arquivo.
- Layout de vértice: o id do atributo é privado no `MeshVertexAttributeId`; a compat o lê pelo `Debug` e o reconstrói por `MeshVertexAttribute::new`. O layout volta pelo `MeshVertexBufferLayouts` (mesmo `Arc`, então o cache do `SpecializedMeshPipelines` acerta).
- Replay em `prism_bevy_compat::prewarm` (render world, entre `PrepareAssets` e `Specialize`), chamando o `base_specialize`/`prepass_specialize` das `MaterialProperties`.
- Automático: com `PipelineRecord::file`, cada material que aparece como asset (`Added`) é pré-aquecido com as entradas da mesma chave. `commands.prewarm(handles)` usa as do arquivo e as desta execução; sem a chave exata, usa as do tipo com a chave do material.
- **Medido** (`tests/prewarm.rs`, 3 tipos × 2 variantes, 18 pipelines; build de teste): controle sem arquivo 0 → 18 pipelines e frame do spawn ~240-255 ms (~60× a mediana de ~4 ms); com o arquivo 18 → 18 (+0) e ~5,0-6,0 ms (1,16-1,45× a mediana). A margem para 1,5× é pequena (trabalho do spawn que não é de pipeline): o teste aquece o caminho de spawn com 6 esferas `StandardMaterial` e dá até 3 tentativas à métrica de tempo; o `+0` é determinístico e não tem tentativa.
- O caminho do arquivo é do sistema de arquivos (não é asset). O pre-warm do dinâmico grava e reproduz, mas não tem teste (prism-sjr.25).

### glTF (prism-sjr.4)

- Como na §2.7, com: `MaterialRef::path(&str)` (fn pointer para `by_extras`); `.mat.ron` sem tipo na regra é resolvido pelo `MatFile` (`type:` do registro ou `shader:` → dinâmico).
- **A troca roda no `Update`**, não no `PostUpdate`: trocar `MeshMaterial3d<StandardMaterial>` por `MeshMaterial3d<Rock>` depois do `check_entities_needing_specialization` do Bevy deixa um frame com o pipeline do `StandardMaterial` e o bind group do `Rock` (erro de validação; o app fecha). A detecção das entidades continua no `PostUpdate`. O mesmo risco vale para qualquer troca de tipo (prism-sjr.24).
- O `rocks.glb` é gerado no próprio teste (3 esferas; imagens externas `../textures/moss*.png`; extras no `grass`) e gravado na fonte em memória; não há arquivo versionado (prism-sjr.26, para a demo).
- `gltf_remap_by_name`: 0/255 contra a cena montada em código (meshes do glTF, `Rock` com a textura do `GltfMaterial`) e golden `gltf_remap_by_name`; o controle sem a regra difere. No Bevy 0.20 o `SceneRoot` virou `WorldAssetRoot`.
- Registro ganhou `remove_mesh_material` e `add_asset`; o arquivo de regras usa `IMPLICIT_SOME` e as texturas `( campo: BaseColor )` são lidas como struct anônimo (B15).

### `.kernel.ron` (prism-sjr.7)

- `prism_asset::kernel_preset` (`KernelPreset`, `KernelPresetLoader`, `KernelPresetJob`, `KernelPresetPlugin`, este **não** é adicionado sozinho) e `prism_compute::GpuResourceNames` (com `NamedGpuResource`, que também dá o dispatch "por elemento/pixel" para `PerElement("nome")`/`PerPixel("nome")`).
- O parse reaproveita o leitor posicionado do `.mat.ron` (`doc::fields`, struct anônimo) e o `value::infer`; erros com arquivo:linha e "você quis dizer" (chaves, estágios). `scope` é conferido contra o `stage` (o `ComputeJob` deriva o escopo do estágio).
- O kernel de teste é `crates/prism_asset/assets/shaders/erosion.wesl` (não `tests/assets/`, porque o harness copia `assets/`); lê `heights` e `water` e escreve `eroded` (sem estado entre frames, para o resultado ser determinístico).
- Resultados: `kernel_preset_equals_code` bit a bit (2960 de 4096 células mudam); `kernel_preset_reload` acompanha o `rate` novo em 2 frames com `prism_kernel_erode` 1 → 1, e `defs` novo 1 → 2; `kernel_preset_unknown_name` com "você quis dizer `terrain.water`?".

### Outros

- `docs/guide/materials.md`: `type:` curto (portável) × caminho Rust; seções de hot reload, pre-warm e glTF. `docs/guide/advanced-compute.md` §10: `.kernel.ron`.
- O `check.sh` desta leva rodou só com os arquivos versionados: o `n_body*.rs`/`.wesl` não versionados do autor (criados durante a leva) não compilam com o Bevy 0.20 (`PointLight::shadows_enabled`) e quebram o `cargo clippy --all-targets`/`cargo test` do workspace.

### O que fica (beads)

- prism-sjr.23 (v0.4.0): remover `vertex()`/`Varyings` num hot reload.
- prism-sjr.24 (v0.4.0): troca de tipo de material numa entidade (ordem do `check_entities_needing_specialization`).
- prism-sjr.25 (v0.4.0): teste do pre-warm do dinâmico.
- prism-sjr.26 (bloqueia a sjr.16): `rocks.glb` versionado para a demo.
- prism-3xc.12 (transversal, revisado no v0.4.0): cópias de shader por layout do `ComputeJob` nunca liberadas.
- Atribuição de erros de pipeline (um layout incompatível ainda fecha o app em outros caminhos): já é a prism-sjr.15 (leva 4).


## Desvios (Leva 3)

Feito em 2026-11-28: prism-sjr.9 (`debug::watch_*`), prism-sjr.10 (inspetor de pixel), prism-sjr.11 (inspetor de thread), prism-sjr.12 (modos e NaN/Inf), prism-aov.44 (`RunInShadowViews` no `ComputeJob`) e prism-aov.45 (motion vectors no caminho instanciado). Commits 305ceab..74b5413.

O `./scripts/check.sh` inteiro não roda: os `n_body*` não versionados do autor não compilam (§ "Outros" da leva 2). Os mesmos passos rodaram só no código versionado:

- fmt: `git ls-files 'crates/*.rs' | xargs rustfmt --edition 2024 --check`;
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` (com e sem `--features bevy_prism/debug`);
- clippy: `cargo clippy --workspace --lib --tests --benches --example <cada exemplo versionado> -- -D warnings` (com e sem a feature);
- testes:
  - `cargo test --workspace --lib --tests`: 61 suítes, 305 testes;
  - o mesmo com `--features bevy_prism/debug`: 66 suítes, 315 testes;
  - `cargo test --workspace --doc`: 72 testes.

Os 10 exemplos imprimem PASS com e sem `--features debug`: build debug, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200` (600 no `rock` e no `grass`).

### Estrutura (`prism_debug` e quem depende dele)

- **Camadas:** o `prism_material`, o `prism_compute`, o `prism_asset` e o `prism_instances` dependem do `prism_debug`, e não o contrário.
  - A parte do inspetor de thread que conhece os jobs (os buffers do `@group(0)`, o índice linear) mora em `prism_compute/src/debug.rs`, não em `prism_debug/src/thread.rs` como dizia a §7. O `prism_debug` guarda os tipos do relatório (`ThreadReport`, `ThreadBinding`).
  - O `prism_debug` não tem `pixel.rs` de sistema: o registro é gravado pelo template e decodificado em `buffer.rs`/`pixel.rs`.
- **Dois módulos WESL:**
  - `bevy_prism::debug` é o do usuário: `begin_fragment`, `is_selected`, `select_thread`, `is_selected_thread`, `watch_*`, `is_bad_*` e `report_nan`. Ele não importa nada, então um kernel o importa sem o contrato `surface@1`.
  - `bevy_prism::debug_surface` é o dos templates: `record_pixel`, `view_color` e `surface_is_bad`. Ele importa `bevy_prism::surface` e é registrado pelo `prism_material`.
- **API extra:**
  - `select_thread(gid)` marca a thread e `is_selected_thread()` devolve a marca.
  - `DebugSelection`, `DebugSettings` (`view`, `nan_detector`, `keep_variant`, `camera`), `DebugReports` (`pixel`, `thread`, `nan`) e `DebugCommand` (o `InspectorCommand` da leva 4 vai repassar para ele).
- **Feature:** a feature `debug` do `bevy_prism` liga a `debug` de `prism_debug`, `prism_material`, `prism_compute`, `prism_instances` e `prism_asset`. Sem ela, o `prism_debug` só registra o módulo WESL e os recursos; nenhum sistema roda.
- **Binding 127 só com a feature:** o derive não enxerga as features do `prism_material`. Por isso ele gera **dois** structs-sombra, `Bindings` e `BindingsDebug` (este com `#[storage(127, visibility(fragment))]`), e o `AsBindGroup` usa `prism_debug::Pick<Bindings, BindingsDebug>`, um alias resolvido pela feature. A `Key` ganha `debug: DebugKey`, que sem a feature é um tipo vazio.
- **`debug_id` por tipo, não por asset:** o id é o `name_id` (FNV-1a) do nome do material, posto no def `PRISM_DEBUG_MATERIAL`. Não vai no uniform `params`, porque o `AsBindGroup::build_bind_group` não recebe o `AssetId` e o uniform mudaria também sem a feature. O id de variante é o hash da chave, no def `PRISM_DEBUG_VARIANT`. Fica no prism-0cz.20.
- **Buffer de 11 392 bytes, não 8 KB:**
  - Cada registro de fragmento tem os próprios 16 slots de `watch` (172 palavras por registro). Assim, fragmentos sobrepostos não sobrescrevem os `watch` uns dos outros: o `begin_fragment` reserva o registro antes do `surface()`.
  - O layout é em palavras de 32 bits, com `bitcast` (sem alinhamento de struct). Um teste confere `layout.rs` contra os dois `.wesl`.
  - Os espelhos internos são `CpuMirror<DebugWord>`. Achado no `boids`: um `CpuMirror<u32>` interno quebrava o `Single<&CpuMirror<u32>>` do exemplo.

### Inspetor de pixel (prism-sjr.10)

- O template de fragment chama `debug::begin_fragment(in.position, view.viewport, material, variante, pass)` antes do `surface()` e `debug_surface::record_pixel(..)` depois da luz. O registro tem `estado = 1` no começo e `2` no fim: um fragmento descartado depois do `surface()` aparece como incompleto.
- Os resultados (`crates/prism_material/tests/debug_inspector.rs`):
  - os campos do `Surface` são iguais aos postos (0 de erro; o limite era 1e-5);
  - `world_position` fica a **1,7e-4** da interseção raio-esfera na CPU (limite 1e-3; a diferença é da malha UV 64×40);
  - dois quads sobrepostos dão `fragments = 2`, 2 registros, e o visível é o de maior z (0,0186 contra 0,0158). O fragmento escondido também é gravado, como no spike S3;
  - no deferred, o registro vem do G-buffer com `lit = None`.
- **Instanciado:** o teste usa o `InstancedMat` de 5 instâncias do `prism_instances`, não a "grama reduzida" (`tests/debug_instanced.rs`). O pixel da instância 1 dá `instance_index = 1` e a cor dela.
- **Dinâmico** (não estava na §4.3; a demo `lava` da leva 5 precisa): a compat ganhou `ErasedBinding::FragmentStorage` (storage `read_write` só no fragment), e a `DynKey` ganhou a `DebugKey` (`tests/debug_dynamic.rs`).
- **Viewport:** vem de `Camera::physical_viewport_rect`. O cursor → pixel físico fica para o painel da leva 4.

### Inspetor de thread (prism-sjr.11)

- **Pipeline do job escolhido:** ganha `@group(3) @binding(0)` com o buffer de debug e os defs `PRISM_DEBUG*`. Os grupos 1 e 2 entram vazios quando faltam (um bind group vazio é posto em cada um). A chave do pipeline ganha `debug: bool`. Os outros jobs não mudam.
- **"Bindings lidos":**
  - cada `var<storage>` do `@group(0)` do job ganha um espelho (`CpuMirror`) do buffer **inteiro** enquanto a thread está escolhida;
  - `before` é a leitura do frame anterior e `after` a do frame. É o buffer no fim do frame: se outro job escreve o mesmo buffer depois, o `after` inclui isso;
  - a §4.4 pedia uma leitura de faixa em volta do dispatch (prism-0cz.21);
  - os campos por struct (`fields`) ficam vazios, porque o `StructDef` só tem a fonte (prism-sjr.29).
- **Resultado** (`crates/bevy_prism/tests/thread_inspector_boids.rs`, o kernel e o shader do exemplo `boids`, 1024 boids, thread 10 do `Simulate`):
  - `boids[10]` antes e depois = o mesmo elemento de um readback completo independente, nos mesmos frames;
  - os dois `watch` (vizinhos 3×3 e o vetor para o centro) = o cálculo na CPU, exatos (o limite era 1e-5);
  - `hits = 1`.
- **`ComputeJob`:** `tests/debug_thread.rs` com `debug_watch_kernel`, e sem a feature, sem `@group(3)`.
- O exemplo `boids` com `--features debug` acompanha a thread 10 e exige o relatório para o PASS. O `boids.wesl` ganhou `select_thread`/`watch_*`, que sem a feature são no-op.

### Modos de visualização e NaN/Inf (prism-sjr.12)

- **Modos 1–11** no fragment do **main pass** (forward). No deferred, o template grava o registro e conta NaN, mas a cor sai do pass de luz do Bevy (prism-0cz.19). O modo `Overdraw` troca o blend do main pass para aditivo e a profundidade para `Always`, sem escrita.
- **Fora desta leva:**
  - o modo 12 (`Complexity`): prism-sjr.30;
  - `Depth`/`MotionVectors`/`Deferred*` pelo `RenderDebugOverlay`: o plugin exige a feature `bevy_dev_tools`, que puxa UI e texto (achado da aov.45), e entra com a feature `inspector` na leva 4 (prism-sjr.31).
- **Goldens** `debug_view_*` (modos 1–11) na `SpheresRow`: 0/255 em reexecução. O `Lit` com a variante ligada = o render sem debug, **0/255**.
- **`nan_detector_quadrant`** (um quad com `sqrt(-x)` em `u, v < 0,5`):
  - `nan_count` = **4356**, que é também o número de pixels do quadrante projetado na CPU e o de pixels magenta do modo `NanInf`;
  - `nan_first` = (62, 65), que é o primeiro pixel magenta e o canto de cima do quadrante;
  - sem NaN, `nan_count = 0`.
- **Achado:** um `roughness = NaN` no `Surface` não chega à cor, porque o PBR do Bevy limita a rugosidade (`lit` sai finito). O detector pega o NaN pelos campos do `Surface`.
- O detector conta **fragmentos**: com sobreposição, um pixel pode contar mais de uma vez.
- **Teclas** `F5`/`F6`/`F7` via `DebugCommand` (`debug_keys`). O `F7` leva o inspetor de pixel ao primeiro NaN, e o registro acusa `["roughness"]` em `surface.bad_fields()`.

### R5 e custo

- **R5:** o binding de debug entra na conta de storage buffers do fragment como "`debug (feature `debug`)`", com a dica "desligue a feature `debug` ou reduza os `#[storage]`". `tests/storage_limit.rs` roda com e sem a feature: com ela, o material de 4 `#[storage]` já passa do limite de 8 sem OIT.
- **Sem a feature:**
  - não há binding 127 no layout nem `@group(3)` nos kernels (`debug_binding`, `kernel_debug_group_only_with_feature`);
  - não há defs, e a chave do pipeline tem um campo vazio;
  - nenhum sistema por frame roda;
  - o WGSL composto do fragment com o template novo tem as mesmas declarações e os mesmos bytes (74 481 no main pass e 24 244 no deferred) que com o template da leva 2. **Achado:** a ordem das declarações no WGSL composto pelo `wesl` muda entre duas composições da mesma fonte, então a comparação foi por conteúdo, não byte a byte.
  - Custo em release: zero (nada novo chega à GPU).
- **Com a feature e nada escolhido:**
  - o layout do material tem o binding 127 (um storage buffer a mais no fragment, ver R5);
  - os shaders e os pipelines são os mesmos;
  - os goldens existentes não mudaram (as suítes inteiras de `prism_material`, `prism_instances` e `prism_asset` passam com a feature).

### `RunInShadowViews` para `ComputeJob` (prism-aov.44)

- O `ComputeJob` (reflection) ganhou recursos por view no `@group(1)`, reconhecidos pelo tipo, sem `.bind`:
  - `var<uniform> x: View`;
  - `var<uniform> x: PrismViewInfo` (32 bytes, declarado no próprio shader);
  - `texture_depth_2d` (depth do prepass);
  - `texture_2d<f32>` (normais do prepass).

  Um `.bind` num nome do `@group(1)`, outro tipo ali ou um grupo ≥ 2 viram `ShaderError`.
- **Desvio:** o desenho dizia "um `ComputeJob` com `#[view]`". Não há atributo num job de reflection: o "`#[view]`" é o binding no `@group(1)`.
- **Escopo:** com algum desses bindings, o job spawnado como entidade tem escopo por câmera. Sem `GpuStage`, vai para o `BeforePrepass` (ou o `AfterPrepass` se lê o prepass). Num estágio global, dá erro, como no tipado. Em `ComputeSequence`/`GpuCommands` continua não suportado (igual ao tipado).
- **Resultado** (`crates/prism_compute/tests/compute_job_shadow_views.rs`, cenário do `shadow_views`):
  - `[câmera, cascata, face pontual, spot] = [44, 176, 396, 0]` (2 : 8 : 18 por frame), igual ao kernel tipado que roda junto, com os mesmos slots;
  - sem `RunInShadowViews`: `[44, 0, 0, 0]`.

### Motion vectors no caminho instanciado (prism-aov.45)

- O `MeshUniform` do `mesh[]` próprio do `GpuInstances` usa o `PreviousGlobalTransform` como `previous_world_from_local`. A mudança está em `prism_bevy_compat::instanced_material::instance_mesh_uniform`.
- **Desvio:** o diferencial não usa o overlay `RenderDebugMode::MotionVectors`, porque o plugin exige a feature `bevy_dev_tools`. O teste lê a textura de motion vectors com um compute próprio no render world (a textura não tem `COPY_SRC`). Depois aplica o mesmo mapeamento do overlay (`sign(v)·|v|^0,2·0,5 + 0,5`, 8 bits).
- **Resultado** (`crates/prism_instances/tests/instanced_motion_vectors.rs`):
  - instanciado = 5 entidades movidas igual: max 1/255, 0 pixels > 1;
  - parados: 0/255;
  - controle (em movimento contra parado): 60/255;
  - sem a correção: 60/255 em 26,7 % dos pixels.
- **Achado:** a cena parada tem motion vectors de até 1,8e-7, que o `|v|^0,2` amplia. Por isso o critério "parado" usa |v| < 1e-5.

### O que fica (beads)

- Marco v0.4.0 (bloqueiam a prism-sjr.17):
  - prism-sjr.29: campos por struct nos bindings do inspetor de thread;
  - prism-sjr.30: modo `Complexity`;
  - prism-sjr.31: overlay de depth, motion vectors e deferred do `bevy_dev_tools` (também bloqueia a prism-sjr.14).
- Fase 5 (prism-0cz):
  - prism-0cz.19: modos no deferred;
  - prism-0cz.20: `debug_id` por asset;
  - prism-0cz.21: leitura de faixa antes e depois do dispatch, passos de sequência e slot de view no inspetor de thread;
  - prism-sjr.27: motion vectors por instância movida no buffer;
  - prism-sjr.28: módulo WESL com o `PrismViewInfo`.
- prism-sjr.23 e prism-sjr.24 (leva 2, v0.4.0) não bloquearam esta leva e continuam abertas.

## Desvios (Leva 4)

Feito em 2026-11-28: prism-sjr.13 (`prism_inspector_core`), prism-sjr.21 (widgets), prism-sjr.31 (overlay do `bevy_dev_tools`), prism-aov.47 (câmera de apresentação), prism-sjr.14 (painéis), prism-sjr.15 (atribuição de erros e overlay), prism-sjr.24 (troca de material no `Update`) e prism-sjr.29 (inspetor de thread por campo). Commits c10aa06..2b1acd5. A prism-sjr.30 (modo `Complexity`) fica para a leva 5, ainda no marco v0.4.0.

O `./scripts/check.sh` inteiro ainda não roda por causa dos `n_body*` não versionados do autor. Os mesmos passos da leva 3 rodaram só no código versionado:

- fmt: `git ls-files 'crates/*.rs'` com `rustfmt --edition 2024 --check`; os exemplos com o `rustfmt.toml` deles.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <cada exemplo versionado> -- -D warnings`, sem feature, com `bevy_prism/debug` e com `bevy_prism/inspector`.
- testes:
  - `cargo test --workspace --lib --tests`: 67 suítes, 327 testes;
  - com `bevy_prism/debug`: 72 suítes, 337 testes;
  - com `bevy_prism/inspector`: 72 suítes, 337 testes;
  - `cargo test --workspace --doc`: 74 testes.
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, sem feature e com `inspector`.

Os 10 exemplos (build debug, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`, 600 no `rock` e no `grass`):
- PASS no modo offscreen, sem feature e com `--features inspector`;
- com `PRISM_CAPTURE=window`: 7 PASS e 3 SKIP (`grass`, `rock`, `water`: a tela estava bloqueada e a captura da janela volta preta).

### Estrutura

- **`prism_inspector_core`** (sem UI) e **`prism_inspector`** (Feathers). A feature `inspector` do `bevy_prism` puxa `bevy/ui`, `bevy/bevy_feathers` e o `render_dev_tools` (pela compat) e implica `debug` e `assets`. Com ela, o `PrismPlugins` inclui o `InspectorPlugin`, que não precisa ser registrado à parte.
- **`SurfaceMaterial: MatFields`** (supertrait novo). O derive já gerava `MatFields` para todo tipo. O `add_surface_material` registra cada tipo em `prism_material::SurfaceMaterialTypes` (esquema, ids, leitura e escrita por nome, módulo do usuário).
  - Motivo: o `SurfaceMaterialRegistry` do `prism_asset` só tem os tipos com `.mat.ron`, que exigem `Default`. O `Grass` do exemplo tem `#[storage]` e não é `Default`.
  - O `save_material_as` também cai nesse registro, então um material de código sem `.mat.ron` pode ser "salvo como".
- **`StandardMaterial` no modelo.** O painel lista e edita sete campos (cor, rugosidade, metálico, refletância, emissivo, textura base, `unlit`), sem save. Não estava no desenho; entrou porque o critério "Materials ≥ 2" no `grass` só tinha um material Prism.
- **Tipos do modelo.** Params, texturas e variantes usam um tipo só, `ParamInfo`, com `section`, em vez de `ParamInfo`/`TextureInfo`/`VariantInfo`.
  - `ValueSource` ganhou `Code`, para material sem arquivo.
  - O `blend` aparece entre as variantes.
- **`InspectorCommand`:**
  - Acrescentados: `SaveAs`, `AssignMaterial` (troca o material de uma entidade no `Update`), `StopReadBuffer`, `ClearSelection` e `ClearErrors`.
  - `ReadBuffer` usa `rows` (índices de elemento), não bytes.
  - Os comandos de debug repassam ao `DebugCommand` (decisão da leva 3).
- **Leitura de faixa:** `prism_gpu::GpuBytesMirror`, um espelho sem tipo de uma faixa de bytes. O ring de readback do Prism ganhou `range`. O tipo do elemento vem de `prism_gpu::buffer_element(id)`, um registro global preenchido pelo `GpuAssets`; buffers criados fora dele aparecem sem campos.
- **Campos por struct:** `prism_shader::struct_members_wgsl` parseia a declaração WGSL do `GpuType` com o naga. A tabela do painel Buffers e o inspetor de thread (prism-sjr.29) usam essa função.
- **Pipelines:** um sistema no render world (`RenderSystems::Cleanup`) copia os pipelines `prism_*` do `PipelineCache` para o main world: todo frame com o inspector aberto, a cada 30 frames fechado (para os erros). A UI não lê o render world.
- **Jobs:** o `JobSchedule` do `prism_compute` virou público. É o nome do nó, o mesmo dos timings, e o estágio.

### Widgets (prism-sjr.21)

- Como na tabela da §5.2: `tabs`, `vec_input` (N `FeathersNumberInput`), `virtual_table`/`virtual_list`, `tree`, `plot` e `texture_view`, os dois últimos com `UiMaterial` e WESL embutido, e `graph_view`. Mais `controls` (atalhos para spawnar `FeathersButton/Checkbox/Slider/NumberInput` como filhos de uma entidade a partir de `Commands`).
- **O painel monta a árvore em Rust e só os controles do Feathers em `bsn!`** (`commands.spawn_scene(..).insert(ChildOf(..))`). As linhas da tabela virtual são nós comuns com `bevy_ui_widgets::Button`.
- O `plot` guarda até 128 amostras num uniform, não num storage buffer como dizia a §5.2.
- O `texture_view` aceita só 2D filtrável. Camada/fatia 3D e o valor do texel lido da GPU ficam no prism-0cz.24.
- O `graph_view` empilha as camadas de cima para baixo, porque o painel é estreito. As arestas são nós finos girados com `UiTransform`, não um `UiMaterial`.
- **Fontes:** as do Feathers (FiraSans/FiraMono) não têm `▸ ▾ ↺ ✓`. Os marcadores viraram ASCII (`+`/`-`, "herdar", "ok:").
- **Achado (Feathers 0.20.1):** o `FeathersCorePlugin` faz `init_resource::<UiTheme>()` com um tema vazio, e a UI sai toda magenta. O `UiTheme(create_dark_theme())` tem de entrar **antes** do `FeathersPlugins`.
- **Testes** (`crates/prism_inspector/tests/widgets.rs`): seis testes headless, um por widget. O `plot` e o `texture_view` também são renderizados numa imagem e conferidos por pixel. A tabela virtual com 1M linhas spawna 20 linhas e 40 células, rola até 500 000 e corta em `max_first`.
- **1M lâminas a 60 fps:** no `grass` em release, rolar a tabela das 1M lâminas uma posição nova por frame dá 16,69 ms/frame, igual à tabela parada (60 fps, vsync). Cada frame só lê as 16 linhas visíveis (512 bytes).

### Painéis (prism-sjr.14)

- Os seis painéis e a barra Debug, como na §5.3, com estes desvios:
  - **sem preview do material** (prism-0cz.22);
  - variantes enum e `blend` só como texto, e o "salvar como" com caminho fixo `materials/<nome>_inspector.mat.ron`, sem diálogo (prism-0cz.25);
  - os passes do `Grass` instanciado não aparecem em "pipelines" (prism-0cz.26).
- **Seleção de pixel por clique:** um clique esquerdo fora da UI (pelo `HoverMap` do picking) manda `SelectPixel` à `Camera3d` ativa de menor `order` cujo viewport contém o cursor.
  - `cursor_to_pixel` converte a posição lógica na janela para pixel físico do **alvo** da câmera, pela razão alvo/janela.
  - Vale para a janela Retina e para a imagem offscreen; o teste unitário cobre a tela dividida.
- `PRISM_INSPECTOR=1` (ou `=<painel>`) abre o inspector no começo.
- **Roteiro (`PRISM_INSPECTOR_CHECK=1`, §6.3):** vive em `crates/bevy_prism/examples/support/grass_inspector.rs`, não numa crate. Roda depois das capturas do `grass` (frames 240–600) e por isso pede `PRISM_EXIT_AFTER=640` no build debug, não 300. Resultado (PASS):
  - Materials: 5 materiais (o `Grass` e 4 `StandardMaterial`);
  - Compute: 4 jobs, 3 com tempo de GPU (o `SeedGrass` é `RunOnce` e fica pausado);
  - Buffers: as 1M lâminas com 6 campos;
  - Textures: 20 texturas;
  - Graph: `cull_grass` e o consumidor `material:grass`;
  - Errors: 0;
  - um `ValueChange` real no slider R da cor `tip` muda a metade de baixo da captura em 0,27 (controle 0);
  - `SelectPixel` em (1280, 1224) devolve 12–16 fragmentos, com o visível sendo a grama, `instance_index` ≈ 190 000.
- **Capturas:** `docs/img/phase-4/inspector_{materials,compute,buffers,textures,graph,errors,pixel,error_overlay}.jpg`, conferidas a olho.
  - Com a feature `inspector` e o modo offscreen, a apresentação (cena + UI) vai para uma segunda imagem, que o `PRISM_SCREENSHOT`/`PRISM_INSPECTOR_SHOTS` lê, e uma `Camera2d` mínima a mostra na janela.
  - Assim as capturas da UI funcionam com a tela bloqueada. As verificações por pixel continuam lendo a imagem só da cena.

### Erros e overlay (prism-sjr.15)

- **Achado (R7 confirmado):** a mensagem de validação do wgpu 30 para um dispatch inválido **não traz o label**: `In a CommandEncoder, label = '<Enable the debug feature to see the name>'` / `In a dispatch command … ([70000, 2, 1]) must be less or equal to 65535`.
  - **Plano B:** o render world grava os últimos 512 dispatches diretos (`prism_gpu::RecentDispatches`, nome do nó + workgroups), e o handler acha o dono pelos workgroups citados na mensagem (`prism_job_<nó>`).
  - O label (`prism_kernel_*`/`prism_material_*`) continua sendo a primeira tentativa.
- **Quarentena:** `GpuErrorQuarantine { enabled }` vem ligada pelo `InspectorCorePlugin` com a feature `debug`.
  - Um erro de validação com dono vira `RenderErrorPolicy::Ignore`.
  - O `prism_compute` põe `Paused` + `Quarantined` + `JobStatus::Error("quarentena: …")` no job; o "Continuar" do painel tira.
  - A quarentena de **material** não entrou (prism-0cz.23).
- `gpu_error_attribution` (`crates/prism_inspector_core/tests/`): dispatch `70000×2×1` → dono `prism_job_boom_kernel#…`, job em quarentena, 30 frames depois o outro job continua certo e não há erro novo, e o modelo tem o `ErrorEntry` de GPU com `quarantined`.
- **Overlay:** como na §5.4. Não aparece com o inspector aberto, porque o painel Errors já mostra tudo.
  - No `grass`, o roteiro injeta um `grass.wesl` com uma variável inexistente. O efeito é o mesmo `AssetEvent::Modified` do watcher, por `Assets<Shader>::insert`.
  - O portão rejeita, o aviso mostra `material grass · materials/grass.wesl:46:19`, a grama fica igual (diferença 0,00000) e o app termina com PASS.
- O `ErrorLog` agrupa por (origem, dono, mensagem). O dono de um `ShaderError` é o material cujo módulo do usuário é o arquivo.

### Overlay do `bevy_dev_tools` (prism-sjr.31)

- `prism_bevy_compat::debug_overlay` (feature `dev_tools` da compat = `bevy/bevy_dev_tools` + `bevy/render_dev_tools`; sem o `render_dev_tools` o módulo `render_debug` não existe). O tipo `OverlayMode` é do Prism. O overlay é posto por câmera, só nas que têm o prepass do modo.
- O `F5` com o inspector é do `prism_inspector::view`: os 12 modos do Prism, depois os modos do overlay suportados, e volta ao `Lit`. O `prism_debug` ganhou o recurso `ExternalViewCycle`, para não tratar o `F5` duas vezes.
- Teste `debug_overlay_in_view_cycle` com golden `debug_overlay_depth` (novo, em `crates/prism_inspector/tests/golden/apple_m4_pro_metal/`). Nenhum golden existente mudou.

### Câmera de apresentação (prism-aov.47)

- **Com a feature `inspector`:** `Camera2d` + `ImageNode` de tela cheia (`IsDefaultUiCamera`), como na §7.
- **Sem ela** (sem `bevy_ui`): a `Camera3d` com o quad numa camada própria continua.
- `example::spawn_presentation_camera` é público, para o teste.
- **Achado:** `presentation_camera_no_shadow_views` dá 4 cascatas para a câmera da cena e **0** views de sombra para a apresentação **nas duas versões**.
  - A 3D já não tinha: o `prepare_lights` só cria views de cascata quando as camadas da luz e da view se cruzam (`light.rs:1460`), e a apresentação está na camada 31.
  - O "achado" da v0.3.2 não se repete no render world. O `build_directional_light_cascades` ainda calcula cascatas para toda câmera ativa, no main world e só na CPU.
  - De onde vinham os ~17 % medidos na v0.3.2 fica no prism-0cz.27.

### Troca de material (prism-sjr.24)

- `prism_asset::swap_mesh_material(world, entity, handle)` tira os `MeshMaterial3d` conhecidos (tipos do registro, `StandardMaterial`, `DynamicMaterial3d`) e põe o novo.
- `MaterialSwaps::queue` aplica no `Update` seguinte, de qualquer schedule.
- A ordem está documentada no `RegistryEntry::insert_mesh_material`. O `AssignMaterial` do inspector usa a troca.
- Teste `material_swap_rock_standard_round_trip`: pedido do `PostUpdate`, aplicado no `Update`; `Rock` ↔ `StandardMaterial` cinco vezes, 0/255 contra a captura de antes.

### Custo do inspector

O `grass` em release, com a tela bloqueada, fica preso a 60 Hz (16,67 ms em todos os casos). Por isso a medida foi o tempo de CPU do main world, do `First` ao fim do `Last`, que a saída dos exemplos agora imprime:

| Estado | CPU do main world por frame |
|---|---|
| inspector fechado | 1,52 ms |
| aberto no painel Materials | 2,22 ms |
| aberto no painel Buffers | 2,42 ms |
| aberto no painel Graph | 2,22 ms |

Aberto, os timings de GPU por job ficam ligados, o que custa um compute pass por dispatch. O frame de render ficou nos 16,67 ms em todos os casos.

### O que fica (beads)

- Marco v0.4.0: prism-sjr.30 (modo `Complexity`, leva 5).
- Fase 5 (prism-0cz):
  - prism-0cz.22: preview do material;
  - prism-0cz.23: quarentena de material;
  - prism-0cz.24: texel de texturas só de GPU, arrays/3D;
  - prism-0cz.25: widgets de enum/blend, diálogo do "salvar como", grafo largo;
  - prism-0cz.26: pipelines do caminho instanciado no painel;
  - prism-0cz.27: custo do modo offscreen nos exemplos.
- Teste do `ComputeJob` por campo: a sjr.29 tem o teste no kernel tipado (boids). O `ComputeJob` usa o mesmo caminho pelo `buffer_element` do buffer, mas sem teste próprio de struct (o teste existente usa `f32`). Coberto pelo teste unitário de `struct_members_wgsl`.

### Para decidir antes da leva 5

- O roteiro da demo (`material_lab`, §7) usa o "Save" do painel Materials. Hoje o "salvar como" grava num caminho fixo, sem diálogo. Decidir se a demo precisa do diálogo (prism-0cz.25) ou se o caminho fixo basta.
- O critério da demo pede `F7` → inspetor de pixel → "qual campo do `Surface` é NaN". A barra Debug já lista os `bad_fields()` do fragmento visível. Falta decidir se a demo precisa também da árvore completa do registro (o widget `tree` existe, mas o painel ainda não o usa).

## Desvios (Leva 5 e v0.4.0)

Feito em 2026-11-28: prism-sjr.26 (`rocks.glb` versionado), prism-sjr.25 (pre-warm do dinâmico), prism-sjr.23 (remover `vertex()`/`Varyings`), prism-sjr.22 (dinâmicos com o mesmo nome), prism-3xc.12 (cópias de shader do `ComputeJob`), prism-sjr.30 (modo `Complexity`) e prism-sjr.16 (demo `material_lab`). Commits 144e4ae..HEAD. Todos os bloqueadores do prism-sjr.17 fechados; o marco fica aberto para o autor conferir, taguear `v0.4.0` e fechar.

**Decisões das perguntas da leva 4 (pelo autor):** o "salvar como" com caminho fixo (`materials/<nome>_inspector.mat.ron`) basta, o diálogo fica na prism-0cz.25; o resumo do registro na barra Debug (`NaN/Inf no Surface: <campos>`) basta, a árvore é opcional e não entrou.

O `./scripts/check.sh` inteiro ainda não roda por causa dos `n_body*` não versionados do autor. Os mesmos passos das levas 3 e 4 rodaram só no código versionado:

- fmt: `git ls-files 'crates/*.rs'` (sem os exemplos) com `rustfmt --edition 2024 --check`; os exemplos versionados com o `rustfmt.toml` deles.
- clippy: `cargo clippy --workspace --lib --tests --benches --example <cada exemplo versionado> -- -D warnings`, sem feature, com `bevy_prism/debug` e com `bevy_prism/inspector` (o `material_lab` só com `inspector`).
- testes:
  - `cargo test --workspace --lib --tests`: 67 suítes, 332 testes;
  - com `bevy_prism/debug`: 72 suítes, 343 testes;
  - com `bevy_prism/inspector`: 72 suítes, 343 testes;
  - `cargo test --workspace --doc`: 74 testes;
  - nenhum SKIP; novos nesta leva: `rocks_glb_versioned`, `prewarm_dynamic`, `hot_vertex_hook_removed`, `dynamic_same_name_conflict`, `hot_kernel_edits_free_copies` e (com `debug`) `view_complexity`.
- doc: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`, sem feature e com `inspector`.

Os exemplos versionados (build debug, `BEVY_ASSET_ROOT=crates/bevy_prism`, `PRISM_EXIT_AFTER=200`; 600 no `rock`, no `grass` e no `material_lab`; captura offscreen, tela bloqueada):
- sem feature: os 11 que verificam imprimem PASS (o `material_lab` exige `inspector`); os benchmarks `bench_raw_vs_prism` e `std_bench` saem 0 com as tabelas (não imprimem PASS, como antes);
- com `--features inspector`: os 12 que verificam imprimem PASS, inclusive o `material_lab` e o `grass` com `PRISM_INSPECTOR_CHECK=1` (`PRISM_EXIT_AFTER=640`); os dois benchmarks saem 0;
- `PRISM_CAPTURE=window` não foi rodado: a tela estava bloqueada (a captura da janela volta preta e vira SKIP, como na leva 4).

### `rocks.glb` (prism-sjr.26)

- O gerador continua no `crates/prism_asset/tests/gltf_remap.rs` (3 esferas UV de raio 0,6, materiais `rock_a`, `rock_b` e `grass`). O teste novo `rocks_glb_versioned` (sem GPU) exige que `crates/bevy_prism/assets/models/rocks.glb` seja a saída dele, byte a byte, e que as texturas citadas (`textures/moss.png`, `moss_b.png`, copiadas para `crates/bevy_prism/assets/textures/`) sejam as do `prism_asset`. `PRISM_UPDATE_GOLDEN=1` regrava. Tudo gerado por nós.
- Por ser o mesmo gerador, as "rochas" do glTF são esferas; a rocha deformada da demo é a do `.mat.ron` (icosfera deformada na CPU).

### Pre-warm do dinâmico (prism-sjr.25)

- `prewarm_dynamic` (`tests/prewarm.rs`): os 6 materiais do `prewarm_no_hitch` como `DynamicSurfaceMaterial` (as mesmas definições e `.wesl`). Controle 0 → 18 pipelines, frame do spawn 240,9 ms (54× a mediana); gravação: 18 entradas `DynamicSurfaceMaterial` no arquivo; com o arquivo 18 → 18 (**+0**), 6,0 ms (1,29×), mesma imagem.
- Achado: o registro de especializações (`prism_material::record`) é global ao processo e os testes do mesmo binário rodam em paralelo entre contextos; os três testes que o limpam ou ligam passaram a rodar um de cada vez (`RECORD_LOCK`).

### Remover `vertex()`/`Varyings` (prism-sjr.23)

- **Mecanismo:** `prism_shader::GatePreview` (`ShaderGate::add_preview`). Antes de validar uma fonte nova, o portão pede às prévias registradas os shaders derivados que mudariam com ela; troca-os no `Assets<Shader>` **sem evento** (`get_mut_untracked`), valida e devolve os antigos. O `prism_material` registra a prévia dos templates (a spec com os hooks novos, `generate`); quem aplica os templates de verdade continua sendo o `sync_vertex_hooks`, depois do aceite.
- `hot_vertex_hook_removed`: sem a correção, rejeitado com ``module `package::materials::rock` has no declaration `Varyings` `` em `prism_gen/rock_vertex.wesl`; com ela, aceito, pixels = o `rock.wesl` sem hook (Exact), e o hook de volta = o começo (Exact), 0 rejeições. Com os templates novos, a remoção só recompõe o `main` (o prepass sem hook não depende mais do módulo do usuário).

### Dinâmicos com o mesmo nome (prism-sjr.22)

- O critério aceitava "aviso claro com os dois arquivos **ou** os dois desenham certo"; entrou o aviso. Desenhar os dois exigiria um módulo `prism_generated` por definição e uma cópia do módulo do usuário por definição (o `.wesl` importa `prism_generated::<nome>`): prism-c9z.11 (Fase 6).
- **Achado:** com dois vivos, o "último vence" alternava o módulo registrado a cada `Modified` (o teste viu os dois avisos invertidos em frames seguidos). Agora a definição registrada antes continua valendo e a nova é ignorada (`DynamicDefs::conflicts`, `DefConflict { name, active, ignored }`, aviso uma vez por par). Só é conflito se **outro** asset vivo usa a definição antiga; a troca de layout do mesmo asset (hot reload) continua sem aviso (`hot_layout_dynamic` confere).
- Teste `dynamic_same_name_conflict` (`glow.mat.ron` × `glow_boost.mat.ron`).

### Cópias de shader do `ComputeJob` (prism-3xc.12)

- `KernelShaderCopies` marca o último frame de uso de cada cópia; um sistema no `PostUpdate`, **fora** dos conjuntos com `run_if` (para soltar também depois que o último job sumiu), solta as cópias sem uso por `ComputeJobCache::keep_frames` (recurso opcional, padrão 120): sai do `Assets<Shader>` **explicitamente** (os descritores do `PipelineCache` guardam handles fortes da cópia, então soltar o handle do Prism não bastava; achado do teste), o portão esquece o alias (`ShaderGate::forget`) e o render world solta o núcleo de pipelines do layout (`sync_dynamic_cores`, no extract).
- O `PipelineCache` do Bevy 0.20.1 não remove pipelines. Com o shader removido, o `remove_shader` devolve os pipelines da cópia à fila (`pipeline_cache.rs:527-534`), o que solta o pipeline do wgpu; a entrada fica esperando o shader (`ShaderNotLoaded` → retry, `pipeline_cache.rs:911-917`). Resto na prism-3xc.13 (transversal).
- **Mudança além do bead:** a chave do pipeline do `ComputeJob` não inclui mais o hash do WGSL. Com o hash, cada edição de corpo criava um pipeline a mais, e cada edição seguinte recompilava todos os anteriores (usam a mesma cópia, B2). Sem o hash, a edição de corpo recompila no mesmo id, como num kernel tipado.
- `hot_kernel_edits_free_copies` (50 edições): 25 de corpo, 1 → 1 pipeline; 25 de layout, no fim 1 cópia, 1 núcleo, 1 pipeline `Ok` (26 entradas no cache, 25 na fila sem wgpu). Controle com `keep_frames` infinito: 26 cópias, 26 núcleos, 26 pipelines `Ok`. `compute_job_shader_copies`/`compute_job_pipeline_cores` para diagnóstico.

### Modo `Complexity` (prism-sjr.30)

- **Caminho:** o `specialize` não compõe shaders, então a medida é no main world. Com o modo ligado, `prism_material::complexity` lê os pipelines `prism_material_*_main` novos do tap (`PipelineShaders::stages_since`, leitura que não consome: o `take_new` continua do portão), compõe o fragment com os defs da variante sem os `PRISM_DEBUG*` mais os globais do cache e grava o tamanho em `prism_debug::complexity` (chave: id do material + hash dos defs). O `specialize_debug` lê a tabela e põe o tamanho (KB) no def `PRISM_DEBUG_COMPLEXITY`. Uma medida nova avança uma época (bits 16..32 do estado de debug, na `DebugKey` só no modo 12) e toca os materiais: re-especializam uma vez. O primeiro frame no modo sai cinza escuro (sem medida).
- Cor: rampa "jet" em `log2(KB / 32) / 3` (32 KB azul, 256 KB vermelho). Escala absoluta, não relativa à cena, para a cor de um material não depender dos outros.
- `view_complexity` (golden `debug_view_complexity`): `DbgMat` 74 481 bytes (73 KB, ciano) e `DbgHeavy` (o mesmo Surface com ruídos, worley, curl, cor e SDF da biblioteca) 84 626 bytes (83 KB, mais quente): no centro das esferas, R − B = −162 contra −57; o golden reexecutado dá 0/255. O 74 481 é o mesmo tamanho do main pass medido na leva 3. Os goldens dos modos 1–11 não mudaram (0/255). O `view_color` ganhou um argumento; o def entra em todo fragment de debug (valor 0 fora do modo).
- Não conferido no caminho instanciado nem com um dinâmico (o mesmo `specialize_debug`): prism-0cz.30.

### Demo `material_lab` (prism-sjr.16)

- `crates/bevy_prism/examples/material_lab.rs` (`required-features = ["inspector"]`), assets em `assets/materials/lab/` (`rock.mat.ron`/`.wesl`, `lava.mat.ron`/`.wesl`) e `assets/models/` (`rocks.glb`, `gltf_material_map.ron`).
- **Roteiro** (`PRISM_EXIT_AFTER`), com os eventos reais: `ValueChange` no slider `moss_amount`, `Activate` no Save, `KeyboardInput` F6/F7, `ValueChange<bool>` no checkbox `broken`. A seleção do material e da aba é por `InspectorUiCommand` (não por clique na lista). Resultado (build debug, tela bloqueada, captura offscreen):
  - Save: `rock_check.mat.ron`, 1 linha alterada (`moss_amount: 0.85,` com o comentário da linha), comentários iguais;
  - slider: a imagem muda (141 749 bytes); recarregar o arquivo salvo = o frame editado, **0 bytes** de diferença (controle: o valor antigo em memória difere em 141 749);
  - glTF: `rock_a` → `Rock` com albedo `textures/moss.png`, `rock_b` → `Rock` com `textures/moss_b.png` (o mesmo handle da textura base do `/std`), `grass` → `StandardMaterial`;
  - F6: 127 816 fragmentos com NaN/Inf; F7: pixel (1676, 552), material `lava`, `NaN/Inf no Surface: ["emissive"]`; desligar `broken`: 127 816 → 0.
- **Desvios do critério da §7:**
  - "recarregar dá o mesmo frame (golden `Exact`)": a comparação é captura × captura no próprio exemplo (os exemplos não têm goldens em disco), byte a byte, com controle.
  - O roteiro trabalha numa **cópia** (`materials/lab/rock_check.mat.ron`, no `.gitignore`, apagada no fim) para não mexer no arquivo versionado. Sem `PRISM_EXIT_AFTER`, o exemplo carrega e salva o `rock.mat.ron` de verdade.
  - Para recarregar, o roteiro tira o hash do próprio save de `SavedHashes` antes do `AssetServer::reload`: o hot reload ignora de propósito o eco do próprio save (leva 2).
  - A lava planta o NaN no `emissive` (`sqrt` de negativo nas fendas), não na rugosidade: um `roughness = NaN` não chega à cor (achado da leva 3), e a demo quer o NaN visível também no modo `NanInf`.
- **Achados:**
  - O painel Buffers pede `ReadBuffer` do primeiro buffer com o inspector aberto em qualquer aba; na demo esse buffer era o de debug (um handle de UUID), e o `get_strong_handle` devolve `None` para UUID: a barra mostrava "buffer … não existe". Corrigido no `prism_inspector_core` (handle de UUID direto); a leitura com a aba fechada fica na prism-0cz.29.
  - O `*` (não salvo) da lista não sai quando o arquivo é recarregado (prism-0cz.28).
  - A barra Debug mostra o modo do `CurrentView` do inspector; mudar o modo direto pelo `InspectorCommand::ViewMode` não a atualiza. A demo usa o `ViewCommand` do inspector.
- Capturas (`PRISM_INSPECTOR_SHOTS`, conferidas a olho): `docs/img/phase-4/material_lab_{2_slider,3_saved,4_gltf,5_nan,6_pixel,6_pixel_bar,7_fixed}.jpg`.

### Marco (prism-sjr.17)

- Os guias que a §7 listava como `docs/guide/{assets.md, debug.md, inspector.md}`: não há `assets.md`; os materiais como dados estão no `docs/guide/materials.md` §12 desde a leva 1 (`.mat.ron`, dinâmico, save, hot reload, pre-warm, glTF), e o `.kernel.ron` no `advanced-compute.md` §10. A demo entrou no `inspector.md` §6.
- `CHANGELOG.md` (`[0.4.0]`), README (estado, guias, exemplo, capturas, fases) e os guias atualizados para v0.4.0.
- Regra de marcos: todos os filhos do prism-sjr estão fechados, menos o próprio marco; as pendências das levas 1–4 já estavam em beads com marco (fase futura) e as desta leva entraram abaixo. Transversal (`prism-3xc`) revisado: prism-3xc.4, 3xc.5, 3xc.9, 3xc.10, 3xc.11 e prism-aov.46 continuam contínuos, sem mudança; entrou o 3xc.13.

### O que fica (beads)

- Fase 5 (prism-0cz): prism-0cz.28 (`*` depois do reload), prism-0cz.29 (painel Buffers lendo com outra aba), prism-0cz.30 (`Complexity` no instanciado e no dinâmico). Já estavam: 0cz.18–0cz.27 e sjr.27/sjr.28 (reparentados na leva 3).
- Fase 6 (prism-c9z): prism-c9z.11 (dinâmicos com o mesmo nome desenhando certo).
- Transversal (prism-3xc): prism-3xc.13 (pipelines das cópias soltas na fila do `PipelineCache`).
