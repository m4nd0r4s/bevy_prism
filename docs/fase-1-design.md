# Fase 1 — Desenho de implementação (Compute MVP)

> Contrato entre as crates da Fase 1. A implementação deve seguir estas APIs públicas. Mudanças são permitidas desde que fiquem registradas aqui.
> Base: Bevy **0.20.1**. Referências: `docs/proposta.md` §5–§7 e §17, `docs/fase-0.md` (resultados dos spikes) e o código de `spikes/`.

## 0. Regras gerais

- **Crates da Fase 1:** `prism_bevy_compat`, `prism_macros` (nova, proc-macro), `prism_shader`, `prism_gpu`, `prism_compute`, `bevy_prism` (umbrella + exemplos).
- **Acesso ao Bevy:** só a `prism_bevy_compat` importa módulos internos ou instáveis (`bevy::render::*` de baixo nível, `bevy::core_pipeline::schedule`, `bevy::shader::ShaderResolver`, `gpu_readback`, `RenderErrorHandler`). As outras crates usam a API pública estável (`prelude`, `App`, `Assets`, `Handle`, `Image`, `Shader`, `ShaderRef`) e o que a compat reexporta. A regra é verificada por `crates/prism_bevy_compat/tests/boundary.rs`, que procura, nas outras crates, `use bevy::render::render_resource` etc. fora de uma allowlist.
- **Recovery desde o dia 1 (fase-0 §3.4):** handles de GPU só são criados em `RenderStartup` ou por frame, e os pipelines especializados usam `init_gpu_resource`.
- **Ordenação:** sistemas de render gerados recebem sempre arestas **fortes** (fase-0 §3.2).
- **Disco:** builds com `CARGO_INCREMENTAL=0` quando houver pressão de espaço. Nunca `cargo clean` nem `--release` sem necessidade.
- **Testes de GPU:** sem adapter disponível, imprimem `SKIP` e passam. Testes pesados ficam em `tests/` ou nos exemplos, com saída `PASS`/`FAIL`.
- **Qualidade:** `scripts/check.sh` verde (fmt, clippy `-D warnings`, test, doc `-D warnings`).
- **Idioma:** documentação pública (rustdoc) em português; identificadores em inglês.

## 1. `prism_bevy_compat`

Módulos fixos, cada um com um dono durante a implementação paralela:

| Módulo | Conteúdo | Dono |
|---|---|---|
| `schedule` | reexporta `camera_driver`, `Core3d`, `Core2d`, `Core3dSystems`, `Core2dSystems`, `RenderGraph`, `RenderGraphSystems`, `RenderStartup`, `Render`, `RenderSystems`, `RenderApp`, `ExtractSchedule` | gpu |
| `render` | reexporta `RenderContext`, `RenderDevice`, `RenderQueue`, `PipelineCache`, `render_resource::*` necessários, `RenderAssets`, `GpuImage`, `GpuShaderBuffer`, `ViewQuery`, `ViewUniformOffset`, `init_gpu_resource`, `ExtractResource` | gpu |
| `readback` | `Readback`, `ReadbackOnce`, `ReadbackComplete` | gpu |
| `shader` | `ShaderResolver`, `ShaderCacheError`, tipos de composição WESL usados pela reflection | shader |
| `error` | `RenderErrorHandler`, `RenderErrorPolicy`, `ErrorType` | gpu |

## 2. `prism_macros` (proc-macro)

- **`#[derive(GpuType)]`** e o atributo **`#[gpu_type(module = "...", auto_pad, uniform)]`**: portar o `spikes/spike_g_gputype_derive`.
- **`#[derive(Kernel)]`**: entra no passo 3 (dono: compute).
- **Caminhos:** usar `proc-macro-crate`. Se a crate do usuário depende de `bevy_prism`, emite `::bevy_prism::__private::{gpu, compute, shader}`; senão, `::prism_gpu` etc.

## 3. `prism_shader`

```rust
pub struct PrismShaderPlugin;                       // adiciona GeneratedModules, ShaderErrors, detecção de import faltante
#[derive(Resource)] pub struct GeneratedModules;     // registro de módulos WESL gerados
impl GeneratedModules {
    /// Registra/atualiza `<pkg>::<path>` (ex.: "game::boids") com `source`. Idempotente: mesmo id → `Assets::insert` (hot reload).
    pub fn register(&mut self, shaders: &mut Assets<Shader>, module: &str, source: impl Into<String>) -> Handle<Shader>;
    pub fn get(&self, module: &str) -> Option<&Handle<Shader>>;
}
pub trait GeneratedModulesAppExt { fn register_wesl_module(&mut self, module: &str, source: impl Into<String>) -> &mut Self; }
#[derive(Resource)] pub struct PrismShaderSettings { pub mirror_dir: Option<PathBuf> } // padrão: Some("target/prism/wesl"); escreve .wesl + wesl.toml

pub struct ShaderReflection { pub bindings: Vec<BindingInfo>, pub entry_points: Vec<EntryPointInfo>, pub overrides: Vec<OverrideInfo>, pub structs: Vec<StructInfo> }
pub struct BindingInfo { pub group: u32, pub binding: u32, pub name: String, pub kind: BindingKind, pub ty: String, pub size: Option<u64>, pub stride: Option<u64> }
pub enum BindingKind { Uniform, Storage { read_only: bool }, StorageTexture { format: TextureFormat, access: StorageAccess, dim: Dim }, Texture { dim: Dim, sample: SampleKind }, Sampler }
pub struct EntryPointInfo { pub name: String, pub stage: Stage, pub workgroup_size: [u32; 3] }

/// Compõe o shader (mesmo resolver do Bevy) com os defs dados e reflete com naga.
pub fn reflect(world_or_assets: &Assets<Shader>, shader: &Handle<Shader>, shader_defs: &[ShaderDefVal]) -> Result<ShaderReflection, ShaderDiagnostic>;

/// Erro estilo rustc com arquivo:linha original (mapeamento por declaração do spike H).
pub struct ShaderDiagnostic { pub severity, pub message: String, pub file: Option<String>, pub line: Option<u32>, pub column: Option<u32>, pub notes: Vec<String>, pub help: Vec<String> }
impl Display for ShaderDiagnostic  // formato rustc
#[derive(Message)] pub struct ShaderError(pub ShaderDiagnostic);
```

- **Import faltante:** um sistema detecta shaders presos em `ShaderImportNotYetAvailable` (ou `ResolveError::ModuleNotFound` na reflection) por mais de N frames e emite `ShaderError`.
- **Bead WGSLA:** verificar o wgsl-analyzer, se estiver instalado; senão, documentar o setup e deixar o bead aberto com a nota.

### Desvios (implementação do §3)

- **Composição na compat:** `prism_bevy_compat::shader::compose(&Assets<Shader>, AssetId, &[ShaderDefVal]) -> Result<Composition, ComposeError>` replica o `ShaderCache::get` do Bevy 0.20.1: mesmo `ShaderResolver` (embrulhado só para dar nomes de exibição ao sourcemap), mesmas `CompileOptions`, mesmo `constants` e flags `@if` (incluindo os `shader_defs` dos módulos importados). Só os shaders alcançáveis pelos imports são clonados; um `ModuleNotFound` de um módulo que existe em `Assets` (caminho inline não varrido) é acrescentado e a composição é refeita. A compat também reexporta `naga`, `wesl`, `ShaderResolver`, `ShaderCacheError`, `ShaderDefVal`, `ShaderImport`, `TextureFormat` e ganhou as dependências `wesl`, `naga` e `wgpu-naga-bridge` (formato de storage texture naga → wgpu).
- **`reflect`:** assinatura mantida (`&Assets<Shader>`, `&Handle<Shader>`, defs). Acrescentados `reflect_with(.., AssetId, .., &ReflectOptions)` (capacidades do naga; padrão `all()`) e `reflect_composition`. O módulo Rust chama-se `reflection` (`reflect` colidia com a função).
- **Tipos de reflection:** `BindingInfo` ganhou `module` (origem, `None` = raiz), `composed_name` (nome mangled) e `location` (declaração no arquivo original); `name` e `ty` são desmangled (`boids`, `array<Boid>`). `size` é `None` para arrays dinâmicos e recursos opacos; `stride` também cobre o array dinâmico final de um struct. `BindingKind::Texture` ganhou `multisampled`, `Sampler` ganhou `comparison`, e há `Other`. `ShaderReflection` ganhou `stripped_bindings` (vars com `@binding` removidas pelo strip) e `wgsl` (composto). `StructInfo`/`MemberInfo` trazem tamanho, alinhamento e offset.
- **`ShaderDiagnostic`:** além dos campos do contrato, `code` (`prism::binding`, `prism::missing_import`), `snippet` e `label` (para o trecho estilo rustc). O enum de gravidade chama-se `ShaderSeverity` (o prelude do Bevy já exporta `Severity`).
- **Validação Rust↔shader:** `validate_binding(&ExpectedBinding, &BindingInfo)` (por referência) e `ShaderReflection::require_binding(name)`, que dá erro com "você quis dizer" (distância de edição) ou **aviso** se o binding foi removido pelo strip.
- **Import faltante:** `ShaderWatch` (recurso) + `ShaderWatchAppExt::watch_shader`. Só shaders registrados são observados (o `prism_compute` registra os dos kernels); observar todos os shaders do Bevy geraria ruído, porque muitos só compõem com os defs do pipeline. A recomposição só acontece com `AssetEvent<Shader>` ou ao registrar; o `ModuleNotFound` vira `ShaderError` após `missing_import_grace_frames` (padrão 60) frames seguidos; os outros erros saem na hora, uma vez por diagnóstico distinto. O `ShaderWatch` também guarda a reflection por `(shader, defs)`, que o compute pode usar.
- **Espelho:** o `PrismShaderPlugin` aplica `PrismShaderSettings::mirror_dir` ao `GeneratedModules` no `build` e quando o recurso muda (reescreve os módulos já registrados: `GeneratedModules::sync_mirror`). O stub de `constants` ainda não é gerado (ver `docs/guia/editor-wgsl-analyzer.md`).
- **Bead WGSLA:** wgsl-analyzer não instalado; setup documentado em `docs/guia/editor-wgsl-analyzer.md`, bead continua aberto.

## 4. `prism_gpu`

```rust
pub trait GpuLayout: 'static { const SIZE: u64; const ALIGN: u64; const UNIFORM_ALIGN: u64; fn wgsl_type() -> Cow<'static, str>; }
pub unsafe trait GpuType: GpuLayout + bytemuck::Pod + Send + Sync {
    const MODULE: Option<&'static str>;   // "game::boids"
    fn wgsl_definitions() -> String;      // structs (deduplicados, dependências primeiro)
}
pub trait GpuTypeAppExt { fn register_gpu_type<T: GpuType>(&mut self) -> &mut Self; } // registra o módulo via GeneratedModules

#[derive(Clone, Debug, PartialEq, Eq, Hash)] pub struct GpuBuffer<T: GpuType> { handle: Handle<ShaderBuffer>, _m: PhantomData<T> }
impl<T> GpuBuffer<T> { pub fn handle(&self) -> &Handle<ShaderBuffer>; pub fn id(&self) -> AssetId<ShaderBuffer>; }

#[derive(SystemParam)] pub struct GpuAssets<'w> { buffers: ResMut<Assets<ShaderBuffer>>, images: ResMut<Assets<Image>> }
impl GpuAssets {
    pub fn buffer<T: GpuType>(&mut self, data: Vec<T>) -> GpuBuffer<T>;
    pub fn buffer_uninit<T: GpuType>(&mut self, len: u64) -> GpuBuffer<T>;           // ShaderBufferData::Uninitialized
    pub fn buffer_desc<T: GpuType>(&mut self, desc: GpuBufferDesc<T>) -> GpuBuffer<T>; // usage, keep_cpu_copy, label
    pub fn counter(&mut self) -> GpuBuffer<u32>;
    pub fn read<T>(&self, b: &GpuBuffer<T>) -> Option<&[T]>;                       // cópia na CPU (cast_slice)
    pub fn write_range<T>(&mut self, b: &GpuBuffer<T>, offset: u64, data: &[T]);
    pub fn resize<T>(&mut self, b: &GpuBuffer<T>, len: u64);
    pub fn len<T>(&self, b: &GpuBuffer<T>) -> Option<u64>;
    pub fn storage_texture_2d(&mut self, size: UVec2, format: TextureFormat) -> GpuTexture;
    pub fn storage_texture_3d(&mut self, size: UVec3, format: TextureFormat) -> GpuTexture;
}
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deref)] pub struct GpuTexture(pub Handle<Image>);

// Readback (sobre o Readback do Bevy; fase-0 §3.4)
pub trait GpuReadbackCommandsExt { fn readback<T: GpuType>(&mut self, b: &GpuBuffer<T>) -> ReadbackBuilder<'_, T>; }
impl ReadbackBuilder { pub fn once(self) -> EntityCommands; pub fn every_frame(self) -> EntityCommands; }
#[derive(EntityEvent)] pub struct GpuRead<T: GpuType> { pub entity: Entity, data: Vec<u8>, pub frame_age: u32 } // .data() -> &[T]
#[derive(Component)] pub struct CpuMirror<T: GpuType> { .. } // CpuMirror::new(&buf); .latest() -> Option<&[T]>, .frame_age()
pub struct PrismGpuPlugin;
```

- **Bead GTENC:** o `GpuType` gera também `encase::ShaderType`, `ShaderSize` e `WriteInto` por cópia de bytes, para poder ser usado em `#[uniform]` do `AsBindGroup`. Teste: bytes idênticos.
- **`keep_cpu_copy`:** padrão `true` quando há dados iniciais, o que dá `RenderAssetUsages::default()`; sem cópia, `RENDER_WORLD` (fase-0 §3.4).

**Desvios (implementação do passo 2):**
- `GpuLayout: bytemuck::Pod + 'static` (o `Pod` garante a soundness do `Pod` gerado) e tem consts/métodos `#[doc(hidden)]` usados pelo derive (`WGSL_SIZE`, `KIND`, `UNIFORM_OK`, `ARRAY_STRIDE`, `collect_structs`). O cálculo em `const` fica no módulo público `prism_gpu::layout`.
- O derive usa o helper `#[gpu(module = "...", uniform)]` (e `#[gpu(pad)]` nos campos de padding); o atributo `#[gpu_type(..)]` gera esse helper. Os tipos básicos e `[T; N]` também implementam `GpuType` (com `MODULE = None`), o que permite `GpuBuffer<u32>` etc. `Mat2` é suportado (align WGSL 8; em glam tem align 16, o que o `check_layout` apanha se der offset diferente).
- `UNIFORM_OK` é calculado: um struct storage cujo layout é igual nos dois address spaces também é aceito em `#[uniform]`.
- `register_gpu_type` publica dependências de outros módulos no próprio módulo e gera `import pkg::mod::Nome;` no módulo que as usa. Estado em `GpuTypeModules`.
- `GpuRead<T>` guarda um `Vec<T>` alinhado (o `Vec<u8>` do Bevy não garante o alinhamento de `T`) e tem `into_data()`. `.once()` despawna a entidade depois de disparar o `GpuRead`. `frame_age` vem do recurso `ReadbackLatency` (2 com pipelined rendering, 1 sem), não é medido.
- `CpuMirror::frame_age()` é a idade dos dados quando chegaram; há também `updates()`. O componente adiciona/remove o `Readback` por hooks e usa um observer global por tipo.
- `GpuBufferDesc<T>` tem os campos `data`, `len`, `usage`, `keep_cpu_copy`, `label` e os construtores `from_data`/`uninit`. Com `keep_cpu_copy` e sem dados, a cópia na CPU começa zerada. Buffers sem cópia na CPU usam `copy_on_resize`.
- `write_range` recebe o offset em elementos, reenvia o buffer inteiro e só emite um aviso para buffers sem cópia na CPU. `GpuAssets` também tem `shader_buffers()`/`images()` como escape hatch.
- `bevy_prism` ganhou `__private::gpu` (reexport de `prism_gpu`), que é o caminho usado pelo código gerado.

## 5. `prism_compute` (depois do passo 4)

```rust
pub trait Kernel: Component + Clone + Send + Sync + 'static {   // implementado por #[derive(Kernel)]
    fn shader() -> ShaderRef; fn entry_point() -> &'static str;
    fn bindings() -> &'static [KernelBinding];          // nome, tipo, acesso (read/write/read_write), grupo/slot gerados
    fn constants(&self) -> Vec<(String, f64)>;          // override constants
    fn variant_key(&self) -> u64; fn shader_defs(&self) -> Vec<ShaderDefVal>;  // #[variant]
    fn generated_module() -> (&'static str, String);    // prism_generated::<snake_name> com os bindings (decisão D4)
    // + preparação do bind group (resolver handles → recursos GPU)
}
pub trait KernelAppExt { fn add_kernel<K: Kernel>(&mut self) -> &mut Self; }

#[derive(Component, Clone)] pub enum Dispatch { Threads(UVec3), Workgroups(UVec3), PerElement(UntypedHandle /*ShaderBuffer*/), PerPixel(Handle<Image>) }
impl Dispatch { pub fn threads(n: u32) -> Self; pub fn threads_3d(v: UVec3); pub fn workgroups(v: UVec3); pub fn per_element<T: GpuType>(b: &GpuBuffer<T>); pub fn per_pixel(img: &Handle<Image>); }
#[derive(Component, Clone, Copy, Default)] pub enum RunEvery { #[default] Frame }   // FixedHz/Fixed/OnChange/Manual: Fase 2
#[derive(Component, Clone, Copy)] pub struct RunOnce;   // roda 1× quando o pipeline fica pronto; depois o componente é removido
#[derive(Component, Clone, Copy)] pub struct Paused;
#[derive(Component, Clone, Copy, Default, PartialEq, Eq, Hash)] pub enum GpuStage { #[default] FrameStart, BeforePrepass, AfterPrepass, AfterMainPass, PostProcess, FrameEnd }
#[derive(Component, Clone, Copy, Default)] pub enum PipelinePolicy { #[default] SkipUntilReady, BlockOnFirstUse /* , Fallback: Fase 2 */ }
#[derive(Component, Clone, Debug, Default)] pub enum JobStatus { #[default] Pending, Ready, Error(String) }   // sincronizado do render world
pub struct PrismComputePlugin;  // executores por estágio (tabela da fase-0 §3.2), arestas fortes, ordem de submissão dentro do estágio
```

- **Estágios PerView:** `BeforePrepass`, `AfterPrepass`, `AfterMainPass` e `PostProcess` executam uma vez por câmera 3D. Na Fase 1, o kernel não recebe bindings da view (isso é a Fase 2, `Scope::PerView`); só a execução por câmera é garantida.
- **Exemplos** (em `crates/bevy_prism/examples/`):
  - `game_of_life.rs`: duas `GpuTexture`, exibição num `Sprite`, menos de 50 linhas de Rust;
  - `boids.rs`: 100k boids, contagem lida na CPU via `CpuMirror`/`GpuRead`, menos de 80 linhas de Rust sem contar o shader.

  Ambos aceitam `--frames N` (ou a env `PRISM_EXIT_AFTER`) para sair sozinhos e imprimir `PASS`.
