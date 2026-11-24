# Spike H: reflection do módulo composto + mapeamento de erros

Bevy 0.20.1 · wesl 0.6.0 · naga 30.0.2 · Apple M4 Pro / Metal · 2026-11-24

## Perguntas

1. Dá para obter reflection do naga **depois** da composição WESL (imports resolvidos)? Isso inclui bindings, entry points com `@workgroup_size`, `override`s e layouts de structs. O módulo composto do Bevy é acessível a partir do código do usuário?
2. Num erro de tipo num `.wesl` que importa um módulo gerado, o que o Bevy reporta e se aponta para o arquivo e a linha originais. O wesl 0.6 tem source maps? Como o Prism pode mapear os erros?
3. Dá para detectar um mismatch Rust↔shader, como `Vec3` de 12 bytes contra o stride 16 de `array<vec3<f32>>`?

## O que foi feito

- `spikes/spike_h_reflection/src/main.rs` tem 4 partes:
  1. Compõe `assets/shaders/h_user.wesl` com o **próprio resolver do Bevy** (`bevy::shader::ShaderResolver`, público) e as **mesmas** `wesl::CompileOptions` do `ShaderCache::get`. Os módulos gerados `game::boids` e `game::bindings` (iguais aos do spike A) são registrados como `Shader::from_wesl(.., "embedded://game/*.wesl")`. Depois passa por `naga::front::wgsl::parse_str`, `Validator::validate` e `proc::Layouter`, e imprime a tabela de reflection.
  2. Compara strides do naga com `size_of` do Rust.
  3. Compõe 4 shaders quebrados e mostra o erro do naga sobre o WGSL composto e o remapeamento do Prism para o `.wesl` original.
  4. Roda os mesmos shaders quebrados, mais um com módulo inexistente, num `PipelineCache` real do Bevy e imprime o `CachedPipelineState::Err(ShaderCacheError)`.
- Shaders em `assets/shaders/`: `h_user.wesl`, `h_broken_type.wesl`, `h_broken_ident.wesl`, `h_broken_import.wesl`, `h_broken_syntax.wesl` e `h_broken_module.wesl`.
- Para rodar, a partir de `spikes/`: `cargo run -p spike_h_reflection`. Dependências diretas: `wesl = 0.6.0 (naga-ext)` e `naga = 30.0.2 (wgsl-in)`. São as mesmas que o Bevy já compila, então não houve rebuild.

## Resultados

### Q1: reflection do módulo composto ✅ viável (compondo nós mesmos com o resolver do Bevy)

**O Bevy não expõe o módulo composto.** Em `ShaderCache::get` (`bevy_shader-0.20.1/src/shader_cache.rs:289-330`), o resultado de `wesl::compile` vira `String` (`ShaderCacheSource::Wgsl`) e vai direto para `load_module`. Esse por sua vez chama `create_shader_module` (`bevy_render-0.20.1/src/render_resource/pipeline_cache.rs:133-181`) e guarda só o `WgpuShaderModule`. Não há `naga::Module` nem fonte composta acessível; `ShaderCache` está atrás de um `Mutex` privado no `PipelineCache`.

**Mas tudo o que é preciso para reproduzir a composição é público:**
- `bevy::shader::ShaderResolver::new(&HashMap<ModulePath, AssetId<Shader>>, &HashMap<AssetId<Shader>, Shader>, constants_src)`;
- `Shader.import_path`;
- as opções `{imports: true, condcomp: true, visibility: false, ..Default}`;
- a fonte do `constants`, que é só `const NAME = value;\n` por `ShaderDefVal::Int/UInt` (`shader_cache.rs:249-281`).

A única função privada é `wesl_module_path`, com 15 linhas, e foi replicada. Com os mesmos `shader_defs`, o WGSL que o Prism compõe é **byte a byte o que o Bevy envia ao wgpu**. Isso se confirma comparando as mensagens de erro da Parte 3 com as da Parte 4: mesmas linhas e colunas (`wgsl:9:5`, `wgsl:5:41`).

Saída (resumo):

```
naga validation: OK
group binding name                              space         type
0     0       positions                         storage,read  array<vec3<f32>>
0     1       locals                            storage,rw    array<Local>
0     2       tex                               handle        texture_storage_2d<rgba8unorm,write>
1     1       game_bindings_params              uniform       game_bindings_Params
1     0       game_bindings_boids               storage,rw    array<game_boids_Boid>
entry points:
  Compute simulate @workgroup_size[64, 1, 1]
  Compute clear @workgroup_size[8, 8, 1]
overrides:
  WG_SCALE : f32 (id None, has_default=true)
structs (naga Layouter):
  struct Local size=48 align=16       +0 a f32 | +16 b vec3<f32> | +32 c vec2<f32>
  struct game_bindings_Params size=16 align=4
  struct game_boids_Boid size=32 align=16   +0 position | +16 velocity | +28 flags
sourcemap (mangled -> origem):
  game_bindings_boids -> game::bindings::boids (Some("embedded://game/bindings.wesl"))
  game_boids_Boid -> game::boids::Boid (Some("embedded://game/boids.wesl"))
```

Observações importantes:
- **`strip: true` (default do Bevy) elimina o que não é alcançável a partir dos entry points.** `override USE_FAST: bool` foi declarado em `h_user.wesl`, mas não é usado, e **não aparece** no módulo composto. O mesmo vale para bindings não usados. A reflection do Prism mostra, portanto, o que o pipeline de fato usa, e isso é o certo para gerar o `BindGroupLayoutDescriptor`. Mas a validação de "binding declarado no Rust e não usado no shader" tem de tratar a ausência como aviso, não como erro.
- Os nomes vindos de outros módulos chegam **mangled** (`game_bindings_boids`). O sourcemap do wesl (`CompileResult.sourcemap`, `SourceMap::item(mangled)`) devolve `(ModulePath, nome)`, e com isso a reflection mostra `game::bindings::boids`.
- A reflection depende dos `shader_defs` da variante, por causa de `@if` e `constants::`. O cache tem de ser por `(shader, defs)`, como o próprio `ShaderCache` faz.

### Q2: mapeamento de erros ⚠️ viável com mapeamento próprio do Prism

O que o Bevy reporta depende da fase do erro:

| Erro | Fase | `ShaderCacheError` | Aponta para o `.wesl` original? |
|---|---|---|---|
| sintaxe (`h_broken_syntax.wesl`) | parser WESL | `ProcessShaderError` | ✅ `--> shaders/h_broken_syntax.wesl:8:5` |
| item inexistente (`import game::boids::{Bpid}`) | resolução WESL | `ProcessShaderError` | ⚠️ `module 'game::boids' has no declaration 'Bpid'`, `note: in unknown module`, sem linha |
| tipo (`b.flags = MAGIC;` f32→u32) | naga, dentro do wgpu | `CreateShaderModule` | ❌ `Shader '' parsing error ... ┌─ wgsl:9:5` com `game_boids_MAGIC` |
| identificador inexistente | naga | `CreateShaderModule` | ❌ `┌─ wgsl:5:41` (o WESL do Bevy não valida nomes; `validate` exige a feature `eval`) |
| módulo inexistente (`import game::nope::Thing`) | resolver | `ShaderImportNotYetAvailable` | ⚠️ só um `WARN ... unresolved import`, e o pipeline **fica pendente para sempre** (estado após 250 frames: `Err(ShaderImportNotYetAvailable)`) |

Saída real do Bevy para o erro de tipo (`error!` em `pipeline_cache.rs:930-932`):
```
failed to create shader module: Validation Error
  In Device::create_shader_module
Shader '' parsing error: automatic conversions cannot convert elements of `f32` to `u32`
  ┌─ wgsl:9:5
9 │     b.flags = game_boids_MAGIC;
```
A linha 9 é do WGSL **composto**. No arquivo original é a linha 11. O label do módulo é `None` (`pipeline_cache.rs:147-150`), por isso aparece `Shader ''`.

**Source maps do wesl 0.6:** existem, mas só ao nível de **declaração**. O `BasicSourceMap` guarda `nome mangled → SourceMapEntry { path, name, span: Option<Span> }` e a fonte de cada módulo. O `span` é sempre `None` (`wesl-0.6.0/src/sourcemap.rs:33-37, 186-198`). O WGSL de saída é **re-impresso** a partir da AST (`CompileResult: Display`), então não há correspondência de offsets. O sourcemap é usado pelo próprio wesl para os seus erros (`Diagnostic::with_sourcemap`, `error.rs:304`), mas os erros do naga acontecem depois, no wgpu, e não passam por ele.

**Mapeamento do Prism (implementado em `prism_map`, funcionando):**
1. Pega o span do naga no WGSL composto (`ParseError::labels()` / `location()`; para erros de validação, `WithSpan::spans()`).
2. Faz parse do WGSL composto com `wesl::syntax::TranslationUnit`. Os nós `GlobalDeclarationNode` são `Spanned`, então dá para achar a declaração global que contém o span.
3. Consulta `sourcemap.item(nome)` para obter `(módulo, nome original)`. Se não houver entrada, a declaração é do módulo principal, que não é mangled.
4. Faz parse da fonte original (`sourcemap.source(módulo)`), acha a mesma declaração e, dentro dela, a linha cujo texto tokenizado, com nomes desmangled pelo sourcemap e sem comentários, é igual ao da linha composta. A coluna é ajustada pela indentação.

Resultado:
```
naga location in COMPOSED source: line 9 col 5
PRISM MAPPED -> shaders/h_broken_type.wesl:11:5 (decl `main` em `package::shaders::h_broken_type`; linha: `b.flags = MAGIC; ...`)
naga location in COMPOSED source: line 5 col 41
PRISM MAPPED -> shaders/h_broken_ident.wesl:9:41 (decl `main` ...)
```
Os dois casos foram mapeados para a linha e coluna corretas do arquivo original. É uma heurística: falha se a linha original for re-formatada pelo printer, por exemplo uma expressão quebrada em várias linhas ou `@if` dentro da função. Nesse caso cai no nível de declaração (`arquivo:linha_da_decl`), o que já é muito melhor que `wgsl:9`.

Como o Prism obtém o erro: `PipelineCache::get_compute_pipeline_state(id)` / `get_render_pipeline_state(id)` devolvem `&CachedPipelineState::Err(ShaderCacheError)` (público). O texto bruto do erro vem daí. Em seguida, o Prism recompõe com o próprio compositor, valida com o naga e mapeia. Ou então valida **antes** de entregar ao Bevy, o que é melhor porque evita o `error!` do Bevy com linhas erradas.

### Q3: mismatch Rust↔shader ✅ viável

```
MISMATCH: binding `positions`: shader `array<vec3<f32>>` stride=16 (elem size 12, align 16) vs Rust GpuBuffer<Vec3> size_of=12
MISMATCH: binding `locals`: shader `array<Local>` stride=48 (elem size 48, align 16) vs Rust GpuBuffer<RustLocal{f32,[f32;3],[f32;2]}> size_of=24
```
O stride vem de `TypeInner::Array { stride, .. }`, e o tamanho e o alinhamento de `naga::proc::Layouter` (`layouter.update(module.to_ctx())`, `layouter[ty].size/.alignment`). Os offsets dos membros vêm de `StructMember::offset`. Isso cobre o erro de exemplo da §5.5 (12 contra 16 bytes por elemento).

## Implicações para a proposta

- **§5.2 (Reflection):** o `ShaderReflection` tem de vir de uma **composição própria** do Prism. O Bevy não expõe o módulo composto. Essa composição usa `bevy::shader::ShaderResolver` sobre um espelho de `Assets<Shader>` (o Prism observa `AssetEvent<Shader>`) e as mesmas `CompileOptions`, e produz o mesmo WGSL que o Bevy. O cache é por `(shader, shader_defs)`. Documentar que `strip` remove itens não usados: overrides e bindings não alcançáveis não aparecem. Os nomes de outros módulos são desmangled pelo sourcemap.
- **§5.5 (Erros):** resolver o ⚠️. O wesl 0.6 **não** tem source map de posições, só de declarações. Erros de sintaxe e de resolução já apontam para o arquivo original via wesl. Erros de tipo e de nome, que vêm do naga, apontam para o WGSL composto. O Prism precisa do **próprio mapeamento** (declaração via sourcemap mais alinhamento de linha), e isso está demonstrado aqui. Recomendação: o Prism valida com o naga *antes* do Bevy (no `prism_shader`), emite o `ShaderError` mapeado e, se possível, não entrega ao `PipelineCache` uma variante que se sabe quebrada, para manter o pipeline anterior ativo.
- Novo ponto para a §5.5: **import de módulo inexistente não falha**. O pipeline fica em `ShaderImportNotYetAvailable` para sempre, com um `WARN`. O Prism deve detectá-lo (o próprio compositor devolve `ResolveError::ModuleNotFound`) e reportá-lo como erro quando o módulo não for um que o Prism ainda vai gerar.
- **§5.1/§5.5 (validação Rust↔shader):** viável só com a reflection do naga (stride, tamanho, alinhamento, offsets). Não é preciso nenhum parser próprio.

## Notas de API para a implementação real

- Composição: `wesl::compile(&ModulePath, &CompileOptions, &impl wesl::Resolver) -> Result<CompileResult, wesl::Error>`. O `CompileResult` tem `syntax`, `modules`, `sourcemap: Option<BasicSourceMap>` e `used_items`. `to_string()` gera o WGSL.
- Erros do wesl: `e.diagnostic()` → `Diagnostic { detail: Detail { module_path, display_name, declaration, span } }`, e `render_plain()` dá o texto que o Bevy loga.
- naga 30: `naga::front::wgsl::parse_str`, `ParseError::{labels(), location(src), emit_to_string_with_path}`, `naga::valid::Validator::new(ValidationFlags::all(), Capabilities::all())`, `naga::proc::Layouter`, `naga::common::wgsl::TypeContext` (para `module.types.type_to_string(h)`), `GlobalVariable { binding: Option<ResourceBinding>, space: AddressSpace::Storage { access } | Uniform | Handle }`, `EntryPoint { workgroup_size, workgroup_size_overrides }`, `module.overrides`.
- Use `Capabilities` iguais às do device (`RenderDevice::features()`), e não `all()`, para que a validação do Prism rejeite o que o device rejeita.
- O Bevy só cria o módulo com `create_shader_module` (unchecked) quando `ValidateShader::Disabled`. Mesmo assim o naga do wgpu faz parse e validação, por isso os erros aparecem.
- Mapeamento de nomes: `ManglerKind::Escape`. O sourcemap resolve os dois sentidos; não é preciso reimplementar o mangler.
