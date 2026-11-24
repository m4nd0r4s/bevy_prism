# Spike A: módulos WESL gerados a partir do Rust

Bevy 0.20.1 · Apple M4 Pro / Metal · 2026-11-24

## Perguntas

1. Dá para gerar WESL em runtime a partir do Rust (struct `Boid` + consts), registrá-lo e importá-lo com `import game::boids::Boid;` num compute shader?
2. Um módulo gerado pode declarar `var`s de binding (`var<storage>`, `var<uniform>`) que o usuário importa e usa? `@group(constants::X)` funciona dentro do módulo gerado? Se não funcionar, a concatenação de prefixo serve como fallback?
3. Re-registrar o módulo gerado (com outro conteúdo) recompila os pipelines que dependem dele?
4. O mesmo módulo pode ser escrito em disco para o wgsl-analyzer? Que configuração seria precisa?

## O que foi feito

- `spikes/spike_a_wesl_modules/src/main.rs`: app Bevy com 4 compute pipelines. Cada um escreve 64 `Boid` num `ShaderBuffer`, e o resultado é lido de volta com `Readback::buffer` e verificado elemento a elemento: `position == (i, MAGIC, scale)`, `velocity == (1,2,3)*i`, `flags == 1 | i<<8`.
- `spikes/spike_a_wesl_modules/assets/shaders/`
  - `a1_types.wesl`: importa só tipos e consts e declara os bindings localmente.
  - `a2_import_vars.wesl`: `import game::bindings::{boids, params};`.
  - `a2b_module_qualified.wesl`: `import game::bindings;` com uso de `bindings::boids[i]`.
  - `a2c_body.wesl`: corpo para o fallback de concatenação.
- Os módulos gerados são `game::boids` (struct + `FLAG_ALIVE` + `MAGIC`) e `game::bindings`, que contém `struct Params` e dois `var`s com `@group(constants::PRISM_GROUP)`. `PRISM_GROUP = 1` vem de `ShaderDefVal::UInt` no `ComputePipelineDescriptor.shader_defs`, e o bind group é posto de fato no grupo 1.
- Para rodar, a partir de `spikes/`: `cargo run -p spike_a_wesl_modules`. A app sai sozinha e o exit code é 1 se algo falhar.

Saída:

```
PASS A1: readback ok (MAGIC=7, scale=1.5) at frame 6
PASS A2: readback ok (MAGIC=7, scale=2.5) at frame 6
PASS A2b: readback ok (MAGIC=7, scale=3.5) at frame 6
PASS A2c: readback ok (MAGIC=7, scale=4.5) at frame 6
PASS A4: wrote .../target/prism/wesl/game/{boids,bindings}.wesl + wesl.toml
PASS A3: all dependent pipelines recompiled and observed MAGIC=9 after 3 frames
```

## Resultados

### Q1: módulo gerado, registrado e importável ✅ viável

- Basta `Assets<Shader>::add(Shader::from_wesl(src, "embedded://game/boids.wesl"))`. Não é preciso `embedded_asset!` nem `EmbeddedAssetRegistry`.
- `Shader::from_wesl` transforma um caminho `embedded://a/b.wesl` em `ShaderImport::Custom("a::b")` (`bevy_shader-0.20.1/src/shader.rs:180-189`). Qualquer outro caminho vira `ShaderImport::AssetPath("/a/b")`, que corresponde a `PathOrigin::Absolute` e é importável como `import package::a::b::item;`. Os diagnósticos o mostram como `package::shaders::h_broken_syntax`. O log confirma: `registered generated modules: Custom("game::boids") / Custom("game::bindings")`.
- No render world, `PipelineCache::extract_shaders` (`bevy_render-0.20.1/src/render_resource/pipeline_cache.rs:947-990`) chama `ShaderCache::set_shader`, que indexa `module_path_to_asset_id` (`shader_cache.rs:408-428`). O `ShaderResolver` (`shader_cache.rs:479-507`) resolve os imports por esse mapa, sem passar pelo disco.
- Shaders do usuário carregados do disco (`asset_server.load("shaders/a1_types.wesl")`) importam o módulo gerado sem nenhuma configuração extra. Se o import ainda não existir, o pipeline fica em `ShaderImportNotYetAvailable` e é refeito sozinho (`pipeline_cache.rs:911-917`).
- O layout `Boid { vec3, vec3, u32 }` tem 32 bytes no WGSL, e `flags` ocupa o padding do segundo `vec3`. O lado Rust é `#[repr(C)] {[f32;3], u32 pad, [f32;3], u32}` e o readback bate byte a byte.

### Q2: `var`s de binding importados de módulo gerado ✅ viável (o fallback também funciona)

- **A2 e A2b passam.** O WESL da 0.20 permite importar `var<storage>` e `var<uniform>` de outro módulo, por item (`import game::bindings::{boids, params}`) ou por módulo (`import game::bindings;` + `bindings::params.count`). No WGSL composto aparecem como `game_bindings_boids` e `game_bindings_params`, já com `@group/@binding` resolvidos. O nome muda pelo mangling, mas o grupo e o slot não.
- **`@group(constants::PRISM_GROUP)` dentro do módulo gerado funciona.** O Bevy monta o módulo virtual `constants` a partir de **todos** os `ShaderDefVal::Int/UInt`: os do pipeline, os do shader raiz e os dos módulos importados (`closure_defs`, `shader_cache.rs:230-281`). Os do pipeline foram testados (grupo 1 de verdade). Pelo código, um módulo gerado também pode trazer os próprios defs em `Shader.shader_defs`.
- **Fallback A2c (concatenação), também ✅.** Ele foi feito como *merge de AST*: o código faz parse de gerado e usuário com `wesl::syntax::TranslationUnit`, junta imports, depois declarações, e gera um `Shader::from_wesl(.., "embedded://spike_a/a2c_combined.wesl")`. Duas lições:
  1. Não dá para pôr um prefixo textual simples, porque **imports têm de vir antes de qualquer declaração**. Por isso o merge é feito na AST.
  2. Na primeira tentativa, o prefixo tinha `import game::boids::Boid;` e o usuário também importava `Boid`. O resultado foi o erro `duplicate declaration of 'Boid'`. **O prefixo gerado não deve ter imports**: usa caminhos qualificados inline (`array<game::boids::Boid>`), que o WESL aceita.
  - Com o import de `var` funcionando, o fallback só vale como plano B. Ele também perde o mapeamento 1:1 de linhas do arquivo do usuário.

### Q3: hot reload / re-registro ✅ viável

- `shaders.insert(handle.id(), Shader::from_wesl(novo_src, mesmo_path))` emite `AssetEvent::Modified`. Daí `extract_shaders` chama `ShaderCache::set_shader`, e `clear()` percorre os `dependents` transitivamente (`shader_cache.rs:356-372`). Cada pipeline afetado volta a `Queued` (`pipeline_cache.rs:517-523`).
- **Os 4 pipelines** recompilaram e passaram a escrever `MAGIC=9` **3 frames** depois da troca. Isso inclui o A2c, que é dependente de 2º nível (o merge importa `game::boids`). Nenhum código Prism foi preciso para invalidar.
- Atenção: registrar um **novo** `AssetId` com o mesmo caminho também funciona, mas gera `warn!("Shader module path ... was registered to a different shader, replacing")` (`shader_cache.rs:411-419`). O Prism deve reusar o mesmo handle, ou um `Handle::Uuid` estável por módulo.

### Q4: módulo em disco para o wgsl-analyzer ⚠️ viável, mas não verificado com o LSP

- O spike escreve `target/prism/wesl/game/{boids,bindings}.wesl` e um `wesl.toml` (`edition = "2026_pre"`, `root = "."`), no formato de `wesl-0.6.0/src/toml_cfg.rs:1-30`.
- É assim que o próprio Bevy configura o wgsl-analyzer: `[package.metadata.wgsl-analyzer]` no `Cargo.toml`, com `root` e `dependencies.<pacote>.path`. Exemplos: `bevy-0.20.1/Cargo.toml:2686-2703` (`root = "assets/shaders"`, `dependencies.bevy_pbr.path = "crates/bevy_pbr"`) e `bevy_pbr-0.20.1/Cargo.toml:38-49` (`dependencies.constants.path = "../../constants"`, um stub do módulo virtual `constants`).
- Configuração proposta para o jogo do usuário (não testada com o LSP):
  ```toml
  [package.metadata.wgsl-analyzer]
  edition = "2026_pre"
  root = "assets"
  [package.metadata.wgsl-analyzer.dependencies.game]
  path = "target/prism/wesl/game"
  [package.metadata.wgsl-analyzer.dependencies.constants]
  path = "target/prism/wesl/constants"     # o Prism gera um stub com os defs usados
  [package.metadata.wgsl-analyzer.dependencies.bevy_prism]
  path = "target/prism/wesl/bevy_prism"
  ```
- O `wesl` 0.6 em si **não** resolve dependências `path` do `wesl.toml` (`Compiler::create_resolver` só aceita `StaticPackage`, `frontend.rs:357-369`). Por isso não deu para validar a resolução via crate, e isto fica para um teste manual com o wgsl-analyzer.

## Implicações para a proposta

- **§5.1:** confirmado. Usar `Shader::from_wesl(src, "embedded://<pkg>/<mod>.wesl")` + `Assets<Shader>`, sem macro `embedded_asset!`. "Registro via `embedded://`" é só a convenção de caminho; não depende do registry de embedded assets. O texto pode dizer isso explicitamente.
- **§5.3:** remover o ⚠️. **Importar `var`s de módulo funciona**, tanto `import prism_generated::grass::{params, blades}` quanto `import prism_generated::grass;` + `grass::params`. `@group(constants::MATERIAL_BIND_GROUP)` funciona dentro do módulo gerado. O fallback por concatenação continua possível, mas tem de ser um merge de AST com imports hoisted e um prefixo sem `import`s (caminhos qualificados inline).
  - O exemplo da §5.3 (`import prism_generated::grass::material;` + `material::params`) supõe um *submódulo* `material`. O equivalente testado é o módulo inteiro (`import prism_generated::grass_material;` → `grass_material::params`) ou um arquivo `prism_generated/grass/material.wesl`.
- **§10.4 (hot reload):** a recompilação de dependentes é automática no `ShaderCache`. O Prism só precisa de `Assets<Shader>::insert` no mesmo id quando o layout Rust muda.
- **§5.1, `target/prism/wesl/`:** escrever também um `wesl.toml` por pacote e um stub `constants`, e documentar o bloco `[package.metadata.wgsl-analyzer]`.

## Notas de API para a implementação real

- `bevy::shader::{Shader, ShaderImport, ShaderDefVal, ShaderCacheError}`. Os campos úteis de `Shader` são públicos (`import_path`, `imports`, `shader_defs`).
- Bevy usa `wesl::CompileOptions { imports: true, condcomp: true, visibility: false, ..Default::default() }`, o que deixa `strip: true` e `sourcemap: true` (`shader_cache.rs:223-228`; defaults em `wesl-0.6.0/src/frontend.rs:130-149`). Com `visibility: false`, tudo é público, então não é preciso `public` nos módulos gerados.
- Mangling (`ManglerKind::Escape`): `game::boids::Boid` vira `game_boids_Boid`, e `FLAG_ALIVE` vira `game_boids__1FLAG_ALIVE`. Isso importa para a reflection e para os nomes vistos pelo naga (ver spike H).
- Readback de structs com bytemuck: `bytemuck::pod_collect_to_vec::<u8, Boid>(&ev.data)` (`ReadbackComplete` faz `Deref` para `Vec<u8>`). `to_shader_type()` ainda exige `encase::ShaderType`.
- `ComputePipelineDescriptor` (bevy_material) tem `shader_defs`, `constants: Vec<(Cow<str>, f64)>` (overrides), `entry_point: Option<..>` e `immediate_size`.
- Grupos vazios: para usar o grupo 1 é preciso `BindGroupLayoutDescriptor::new("empty", &[])` no índice 0 e `set_bind_group(0, empty_bg)`. O Prism deve gerar isso a partir da reflection.
