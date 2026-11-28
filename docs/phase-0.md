# Fase 0 — Relatório de viabilidade (Bevy 0.20.1)

> **Data:** 2026-11-24 · **Hardware:** Apple M4 Pro (Metal) · **Bevy:** 0.20.1 (`default-features = false, features = ["3d"]`)
> **Veredito:** ✅ **GO para a Fase 1.** Todos os riscos técnicos da proposta foram testados com código que roda e se verifica sozinho. Nenhum bloqueia. Dois exigem implementação própria do Prism (mapeamento de erros e readback tolerante a recovery), e nenhum exige mudança no Bevy.

Relatórios detalhados de cada spike: [`docs/spikes/`](spikes/). Decisões: [`docs/decisions.md`](decisions.md).

---

## 1. Resumo dos spikes

| Spike | Pergunta | Veredito | Evidência principal |
|---|---|---|---|
| **A** — módulos WESL gerados | Um módulo gerado em Rust é importável? Os `var`s de binding também? E o hot reload? | ✅ | `Shader::from_wesl(src, "embedded://game/boids.wesl")` → `import game::boids::Boid;`. Importar `var`s funciona; substituir o módulo recompila os 4 pipelines dependentes em 3 frames. Readback byte a byte: 6/6 PASS. |
| **B** — executor como sistema de render | Onde e como disparar compute, e a ordem é garantida? | ✅ / ⚠️ | Ordem A→B correta (4096/4096); traço atômico na GPU `START→A→B→VIEW→VIEW→END` em 30/30 frames. PerView roda 1× por câmera. ⚠️ A ordem na GPU é a **ordem topológica** do schedule: sem arestas, 8 de 16 seeds reordenam; com `.after()` forte, 16/16 ficam corretas. |
| **C** — `surface()` → template PBR | Um `surface()` do usuário reproduz o PBR do Bevy em todos os passes? | ✅ | Comparado ao `StandardMaterial`: forward 2/255, MSAA 1/255, deferred 0/255, OIT 1/255, masked 2/255 (controle sem sombra: 191/255). Funciona tanto com `Material` custom quanto com `ExtendedMaterial`. `vertex()`: 6/255 em 3 de 256k px (precisão de `sin`). |
| **D** — `light()` customizado | Dá para trocar o BRDF por luz mantendo clusters e sombras? | ✅ | Opção (a): o loop de luzes é reimplementado só com funções **públicas** do `bevy_pbr`, **sem PR upstream**. `light_std::standard()` reproduz o PBR com 1/255; demo toon com sombras das duas luzes (`spikes/img/spike_d_toon.png`). |
| **E** — readback | O `Readback` existe na 0.20? Qual a latência? | ✅ | `bevy::render::gpu_readback::Readback`; 1M `u32` por frame com latência de **exatamente 2 frames** (340/340). O custo ainda falta medir em release. |
| **F** — recovery | O que sobrevive a `RenderErrorHandler::Recover`? | ⚠️ | `Validation` e `DeviceLost` **reais** foram recuperados. Funciona sob 5 regras (§3.4). O `Readback` do Bevy **não** sobrevive a um recover. |
| **G** — `GpuType` (bytemuck ↔ WGSL) | Dá para garantir o layout em tempo de compilação? | ✅ | Validação via const-eval com o trait `GpuLayout`; erros com campo, offsets e sugestão; round-trip byte a byte na GPU em 7 casos + 1 controle negativo (o struct sem `GpuType` lê valores errados). |
| **H** — reflection + erros | Reflection pós-composição; erros apontam para o `.wesl` original? | ✅ / ⚠️ | O Prism compõe com o `bevy::shader::ShaderResolver` (mesmo resultado do Bevy) → reflection completa. ⚠️ Erros de tipo vêm do naga e apontam para o WGSL composto; o mapeamento próprio por declaração foi implementado e acerta os 2 casos testados. Stride 16 vs 12 detectado. |

**Verificação independente:** os spikes A, B, C (forward, OIT, masked), D (check), E, G e H foram rodados de novo pelo coordenador no final, e todos dão PASS. O workspace `spikes/` compila sem warnings.

## 2. Decisões tomadas

| # | Decisão |
|---|---|
| D1 | Só a versão estável mais recente do Bevy (0.20.x); compat isolado na `prism_bevy_compat`. |
| D2 | Definição = `#[derive(Kernel)]` / `Handle<Kernel>`; execução = componente `Dispatch` + `RunEvery` ou `GpuCommands`. |
| D3 | Inspector em Feathers/bevy_ui + `prism_inspector_core` sem UI. |
| D4 | Bindings **sempre gerados** (`prism_generated::<nome>`, `var` importável), com opt-out validado. |
| D5 | Nome Prism; umbrella `bevy_prism` (livre no crates.io); sub-crates publicadas como `bevy_prism_*`. |
| D6 | `.mat.ron` agora; BSN quando o Bevy lançar o loader `.bsn`. |
| D7 | MIT OR Apache-2.0. |

## 3. O que muda na proposta

### 3.1 Linguagem (§5)
- **`GpuType`:** um `derive` não consegue adicionar campos. A API fica com duas formas:
  - `#[derive(GpuType)]` com `#[repr(C)]`, que só valida;
  - o atributo `#[gpu_type(module = "...", auto_pad)]`, que reescreve o struct com campos `_padN` e gera um `const fn new(..)`.
- **Tipos:** `Mat3` não é suportável (36 vs 48 B); usa-se `Mat3A`. Também `[Vec3; N]` → `[Vec3A; N]`/`[Vec4; N]` e `bool` → `u32`.
- **Uniforms ainda usam encase:** o `#[uniform]` do `AsBindGroup`, o `storage_buffer::<T: ShaderType>` e o `ReadbackComplete::to_shader_type` passam por encase. Para os uniforms tipados, o `GpuType` precisa gerar um `ShaderType` que copia bytes; para storage, basta `storage_buffer_sized(.., T::SIZE)`.
- **Módulos gerados:** `Assets<Shader>::add(Shader::from_wesl(src, "embedded://<pkg>/<mod>.wesl"))`, sem macro. O hot reload é automático: um `insert` no mesmo id basta.
- **Bindings gerados (§5.3):** o ⚠️ sai. Importar `var` funciona, e `@group(constants::...)` também funciona dentro do módulo gerado.
- **Reflection (§5.2):** vem de uma **composição própria** com o `ShaderResolver` do Bevy, porque o Bevy não expõe o módulo composto. O dead-code stripping remove o que não é usado, então "declarado no Rust mas não usado no shader" deve ser um warning, não um erro.
- **Erros (§5.5):** o wesl 0.6 só tem source map por declaração. Erros de sintaxe já apontam para o original; os de tipo e nome precisam do mapeamento próprio (declaração + linha). **Novo:** um import de módulo inexistente não falha (o shader fica em `ShaderImportNotYetAvailable` para sempre), então o Prism deve reportá-lo como erro.
- **Editor:** escrever `wesl.toml` + um stub de `constants` em `target/prism/wesl/` e documentar `[package.metadata.wgsl-analyzer]`. Isso ainda não foi verificado com o LSP; virou bead.

### 3.2 Executor e grafo (§7, §8, §17): mapeamento confirmado

| `GpuStage` | Schedule | Registro | Scope padrão |
|---|---|---|---|
| `FrameStart` | `RenderGraph` | `.before(camera_driver)` | Global |
| `BeforePrepass` | `Core3d`/`Core2d` | `.before(Core3dSystems::Prepass)` | PerView |
| `AfterPrepass` | `Core3d`/`Core2d` | `.after(Core3dSystems::Prepass).before(Core3dSystems::MainPass)` | PerView |
| `AfterMainPass` | `Core3d`/`Core2d` | `.after(Core3dSystems::MainPass).before(Core3dSystems::EarlyPostProcess)` | PerView |
| `PostProcess` | `Core3d`/`Core2d` | `.in_set(Core3dSystems::PostProcess)` (`.before(tonemapping)` para HDR) | PerView |
| `FrameEnd` | `RenderGraph` | `.after(camera_driver).in_set(RenderGraphSystems::Render)` (antes do `Submit`) | Global |

- A ordem dos comandos na GPU é a **ordem topológica** do schedule, não a ordem temporal. O Prism gera **sempre arestas fortes**.
- O Bevy hoje mantém arestas weak quando o sistema de origem tem `RenderContext` (buffers deferred contam como conflito), mas isso é um detalhe de implementação e o Prism não deve depender dele.
- Views auxiliares (sombras) não passam por `Core3d`.
- O `debug` do `bevy` recompila tudo, então os testes de shuffle devem usar `bevy_ecs` com `debug` numa crate de teste separada.
- Override constants (`ComputePipelineDescriptor::constants`) funcionam com WESL.

### 3.3 Materiais (§9)
- **Templates:** forward, prepass, shadow, deferred e OIT confirmados, com o **mesmo** `surface()`, tanto via `Material` custom quanto via `ExtendedMaterial`.
- **`specialize` gerado:** tem de definir `cull_mode` em **todos** os passes, porque o prepass e o shadow do Bevy vêm sem cull por padrão. Sem isso, um material masked deixa as faces de trás aparecerem nos buracos. Também tem de adicionar o atributo `NORMAL` no prepass/shadow quando há `vertex()`.
- **`compat` (~150 linhas):** concentra o que muda a cada versão do Bevy:
  - o bloco de SSAO copiado de `pbr_fragment.wesl:537-546`;
  - o `globals` do prepass (binding 1 em vez de 11), que precisa de declaração própria;
  - os caminhos de import;
  - as flags (`StandardMaterialFlags`) passadas num campo oculto do uniform.
- **Imports do usuário:** o Prism precisa carregar explicitamente (`asset_server.load`) o módulo do usuário que o template importa.
- **Custom lighting (§9.3):** ✅ **sem upstream**.
  - O loop de luzes (~90 linhas) vive no template gerado por material.
  - O contrato ganha `LightInput.shadow` e o helper `light_std::standard()`.
  - Ainda faltam: spot verificado, contact shadows, lightmaps, env maps, clearcoat e `ambient()`.
- **Golden do `vertex()`:** usar uma tolerância maior (≤ 8/255 por pixel).

### 3.4 Recursos, readback e recovery (§6)
- **Readback (§6.3):** começar **sobre o `Readback` do Bevy** (`ReadbackOnce`/`Readback::buffer`), com `frame_age = 2` exposto. No caminho com recovery é preciso um readback próprio, porque o pool do Bevy guarda buffers do device antigo e quebra em `gpu_readback.rs:409/411`.
- **Recovery (§6.4):** cinco regras.
  1. Todo handle de GPU é criado em `RenderStartup` ou por frame, nunca guardado entre frames sem ser recriável.
  2. Caches de pipelines especializados usam `init_gpu_resource`.
  3. Poll do device por frame; sem ele, o `DeviceLost` só foi percebido cerca de 140 frames depois.
  4. Tolerar um 2º erro residual logo depois do recover.
  5. Readback próprio tolerante a recovery.
- **`keep_cpu_copy`:** vale `RenderAssetUsages::default()` (MAIN|RENDER). Sem cópia, é `RENDER_WORLD`, e os dados voltam vazios depois do recover.
- **Wrapper do handler:** o `RenderErrorHandler` é um `fn` sem captura, então o wrapper guarda o handler do usuário num recurso.

## 4. Riscos: antes e depois

| Risco | Antes | Depois |
|---|---|---|
| Custom lighting precisa de hook upstream | Alto | **Baixo**: reimplementação com funções públicas + golden test |
| Importar `var` entre módulos WESL | Médio | **Resolvido** |
| Source maps para erros | Médio | **Médio→Baixo**: mapeamento próprio funciona; falta robustez com código reformatado |
| `Readback` sumiu ou mudou | Baixo | **Resolvido**, mas ⚠️ não sobrevive a recover |
| Weak ordering reordenar sistemas | Médio | **Confirmado e mitigado** com arestas fortes |
| `surface@1` dependente do `bevy_pbr` interno | Alto | **Médio**: superfície do compat medida (~150 + ~90 linhas WESL) |
| Disco/tempo de build | — | **Novo**: o build do Bevy leva ~3 min e o `target` ~3 GB; `CARGO_INCREMENTAL=0` nos spikes |

## 5. Pendências convertidas em beads
- Verificar o wgsl-analyzer com módulos gerados (`wesl.toml` + `[package.metadata.wgsl-analyzer]`).
- Medir o custo do readback de 1M `u32`/frame em release numa máquina ociosa.
- `GpuType`: gerar um impl encase `ShaderType` por cópia de bytes para `#[uniform]`.
- Readback próprio tolerante a recovery.
- Notas técnicas anexadas aos beads das Fases 1–5 afetadas (GpuType, executor, readback, recovery, derive de material, golden tests, custom lighting).

## 6. Como reproduzir

```bash
cd spikes
export CARGO_INCREMENTAL=0
cargo run -p spike_a_wesl_modules
cargo run -p spike_b_executor
cargo run -p spike_c_surface -- forward   # msaa | deferred | oit | masked | vertex
cargo run -p spike_d_light -- check       # toon
cargo run -p spike_e_readback
cargo run -p spike_f_recovery             # ver doc para os modos
cargo run -p spike_g_gputype
cargo run -p spike_h_reflection
```
