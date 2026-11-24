# Changelog

Todas as mudanças relevantes do Prism. O formato segue o [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/), e o projeto usa [versionamento semântico](https://semver.org/lang/pt-BR/). Antes da 1.0, mudanças incompatíveis podem acontecer em versões menores.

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
