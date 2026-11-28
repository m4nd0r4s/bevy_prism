# Prism: materiais e compute shaders de primeira classe no Bevy

> **Status:** proposta v0.3 · 2026-11-24 · **Fase 0 concluída** (GO) — resultados em [`docs/phase-0.md`](phase-0.md), decisões em [`docs/decisions.md`](decisions.md)
> **Nome:** provisório (`bevy_prism`)
> **Base:** **Bevy 0.20** (lançado em 2026-10-08), conferido nas notas de lançamento e nos guias de migração 0.17→0.18, 0.18→0.19 e 0.19→0.20 (fontes na §23).
> Os itens **⚠️ verificar** foram resolvidos na Fase 0 (spikes contra o código real da 0.20.1); os que restam estão registrados como beads.

---

## 0. Resumo

Prism é um conjunto de crates para o Bevy 0.20 que torna **materiais** e **compute shaders** tão fáceis quanto no Godot ou no Unity, e tão poderosos quanto no Unreal, sem esconder o wgpu de quem precisa dele.

As cinco ideias centrais:

1. **Uma única fonte de verdade:** os tipos Rust geram módulos **WESL**, e a reflection do shader gera os layouts. Bindings divergentes viram erro de carregamento.
2. **Compute sem RenderApp:** um dispatch é uma entidade ou um comando no *main world*. O Prism gera os **sistemas de render** (o modelo da 0.19+), a ordenação, os bind groups e os pipelines.
3. **Surface materials:** você escreve `fn surface(in) -> Surface`, e o Prism gera forward, deferred, prepass, shadow e OIT. O contrato é estável mesmo quando o `bevy_pbr` muda por dentro.
4. **Dados da GPU são dados do ECS:** `GpuBuffer<T>` é um `ShaderBuffer` tipado que circula entre compute e materiais sem passar pela CPU.
5. **Ferramentas de primeira linha:** erros com arquivo:linha, hot reload de tudo, inspector, inspeção de pixel e de thread, watch de valores no shader, timings e testes headless.

---

## 1. Linha de base: o que o Bevy 0.20 já oferece e o que falta

O Bevy avançou muito entre a 0.17 e a 0.20. O Prism **não reimplementa** nada disso, constrói por cima.

| Área | O Bevy 0.20 já tem | O que o Prism acrescenta |
|---|---|---|
| Linguagem | **WESL nativo** (`.wesl`, `import a::b;`, `@if(DEF)`, `constants::NAME`); o naga_oil e o dialeto `#import/#ifdef` foram removidos; wgsl-analyzer como LSP | Módulos WESL **gerados a partir do Rust**, biblioteca `bevy_prism::*`, validação Rust↔shader, erros mapeados |
| Passes de render | Render graph substituído por **sistemas**: `RenderContext` como `SystemParam`, `ViewQuery<..>`, schedules `Core3d`/`Core2d` com `Core3dSystems::{Prepass, MainPass, EarlyPostProcess, PostProcess}`, schedule `RenderGraph` com `RenderGraphSystems::{Begin, Render, Submit, Finish}`; ordenação **weak** por acesso a dados (0.20) | Gerar esses sistemas automaticamente a partir de jobs declarativos, com ordenação **por recurso da GPU** (que o scheduler do ECS não enxerga) |
| Buffers | `ShaderBuffer` (antigo `ShaderStorageBuffer`), com dados em `AlignedVec`, `bytemuck::NoUninit`, `cast_slice`, `resize`/`resize_buffer`, `ShaderBufferData::Uninitialized` | Tipagem (`GpuBuffer<T>`), layout validado contra o WGSL, padding automático, double buffers, contadores, indirect |
| Pipelines | `BindGroupLayoutDescriptor` nos descriptors (layouts criados sob demanda e cacheados), `SpecializedComputePipelines`, `RenderStartup`, `init_gpu_resource` | Layouts **gerados pela reflection**, specialization por variantes declaradas, política para pipeline pendente |
| Materiais | Crate `bevy_material`; `Material`/`MaterialExtension` com `enable_prepass`, `enable_shadows`, `enable_oit`; `AsBindGroup` com `BindGroupBuilder`/`build_bind_group`; bindless parcial (checa as necessidades reais de cada material) | Contrato `surface@1` (só a superfície; o resto é gerado), material como asset com herança, globals, params por instância, variantes declarativas |
| 2D | `Material2d`, **`MaterialExtension2d`/`ExtendedMaterial2d`**, sprites sobre `Mesh2d` com **`SpriteMeshMaterial`** | `SurfaceMaterial2d` e sprites com o mesmo modelo de surface/asset/globals |
| Post-process | **`FullscreenMaterial`** (0.18) com `schedule_configs(..)` (0.19) | `PostProcessMaterial` com acesso padronizado à cena (depth, normal, motion) e blending por peso |
| Geometria GPU | **Mesh shaders iniciais** (`MeshPipelineDescriptor`, `draw_mesh_tasks`), sem integração com `StandardMaterial` | `GpuInstances` (instâncias e draw indirect vindos de buffers), `GpuMesh`; mesh shaders com surface material no futuro |
| Robustez | **`RenderErrorHandler`** (`Recover`/`StopRendering`/`Ignore`); `FallbackErrorHandler` | Reconstruir os recursos do Prism depois de um `DeviceLost` (re-upload, re-run de jobs `RunOnce`) |
| Extração | Crate `bevy_extract`, `SyncComponent<RenderApp>`, `#[extract_app(RenderApp)]` | Extração diferencial automática de jobs, params e globals |
| glTF | `bevy_gltf` sem dependência do `bevy_pbr`; gera **`GltfMaterial`** | **Remapeamento** de `GltfMaterial` para materiais Prism na importação |
| Readback | `bevy::render::gpu_readback::{Readback, ReadbackOnce}` (latência de 2 frames; **não** sobrevive a recover — spike E/F) | Readback tipado, `CpuMirror<T>`, latência exposta, caminho próprio tolerante a recovery |

### As dores que continuam na 0.20

- **Compute ainda dá muito trabalho.** Melhorou (é um sistema, não um `Node`), mas ainda exige `RenderApp`, recursos de pipeline em `RenderStartup`, specialization, bind groups em `Prepare`, um sistema com `RenderContext` e ordenação manual. Além disso, o scheduler **não vê** dependências de GPU: dois sistemas que tocam o mesmo buffer da GPU sem conflito no ECS podem ser reordenados pela ordenação weak da 0.20.
- **Customizar o PBR** continua a exigir `ExtendedMaterial` + funções internas, e na 0.20 todos os caminhos mudaram (por exemplo, `bevy_pbr::forward_io` virou `bevy_pbr::render::forward_io`). Esse tipo de quebra é exatamente o que o contrato `surface@1` absorve.
- **Bindings declarados duas vezes** (o `@binding(N)` no WESL e o `#[uniform(N)]` no Rust).
- **Faltam instâncias de material, globals, params por objeto, material como dado, shader graph e ferramentas de debug.**

---

## 2. Princípios de design

1. **Progressive disclosure, em 4 níveis:**
   - **Dados:** `.mat.ron`, graph.
   - **API tipada:** `derive`.
   - **API imperativa:** `GpuCommands`.
   - **Sistema de render normal do Bevy** com acesso declarado.

   Sempre se pode descer um nível.
2. **Main world first:** os casos comuns nunca exigem tocar no `RenderApp`.
3. **Uma única fonte de verdade:** Rust → WESL para tipos, e WESL → layout para bindings.
4. **Contratos estáveis e versionados:** `bevy_prism::surface@1` não muda quando o `bevy_pbr` muda.
5. **Nativo do Bevy 0.20:** o código gerado é exatamente o que um especialista escreveria à mão: sistemas em `Core3d`/`RenderGraph`, `Material`/`MaterialExtension`, `ShaderBuffer`, `FullscreenMaterial`, WESL padrão (**sem preprocessador próprio**).
6. **Erros no nível do compilador Rust.**
7. **Tudo com hot reload.**
8. **Sem custo escondido:** caches e benchmarks contra código manual equivalente.

---

## 3. Tour em 5 minutos (exemplo de ponta a ponta)

Um campo com 1 milhão de lâminas de grama. Um compute faz o culling por câmera e escreve as lâminas visíveis; um material instanciado lê esse buffer; o vento vem de um parâmetro global.

```rust
use bevy::prelude::*;
use bevy_prism::prelude::*;

// 1. Tipo partilhado Rust <-> WESL (gera o módulo `game::grass`)
#[gpu_type(module = "game::grass", auto_pad)]   // atributo: insere padding (um derive não pode)
#[derive(Clone, Copy, Default)]
struct Blade { position: Vec3, height: f32, facing: f32, stiffness: f32 }

// 2. Parâmetros globais, visíveis em TODOS os shaders e kernels
#[derive(MaterialGlobals, Resource, Default)]
struct Weather { wind_dir: Vec2, wind_strength: f32 }

// 3. Kernel de culling (executado POR CÂMERA)
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/grass_cull.wesl", entry = "cull", scope = PerView)]
struct CullGrass {
    #[storage(read)]       all: GpuBuffer<Blade>,
    #[storage(write)]      visible: GpuBuffer<Blade>,
    #[storage(read_write)] args: GpuBuffer<DrawIndirectArgs>,
}

// 4. Surface material
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/grass.wesl", model = Lit, cull = None)]
struct Grass {
    #[param] base: LinearRgba,
    #[param] tip: LinearRgba,
    #[storage(read)] blades: GpuBuffer<Blade>, // alimentado pelo compute
}

fn setup(mut commands: Commands, mut gpu: GpuAssets, mut mats: ResMut<Assets<Grass>>,
         mut meshes: ResMut<Assets<Mesh>>) {
    let all     = gpu.buffer(generate_blades(1_000_000));
    let visible = gpu.buffer_uninit::<Blade>(1_000_000);   // ShaderBufferData::Uninitialized
    let args    = gpu.buffer(vec![DrawIndirectArgs::for_mesh_vertices(7)]);

    commands.spawn((
        CullGrass { all: all.clone(), visible: visible.clone(), args: args.clone() },
        Dispatch::per_element(&all),
        RunEvery::Frame,
        GpuStage::AfterPrepass,        // vira um sistema em Core3d, depois de Core3dSystems::Prepass
    ));

    commands.spawn((
        Mesh3d(meshes.add(blade_mesh())),
        MeshMaterial3d(mats.add(Grass { base: DARK_GREEN, tip: LIME, blades: visible.clone() })),
        GpuInstances::indirect(&args),
    ));
}

fn wind(time: Res<Time>, mut w: ResMut<Weather>) {
    w.wind_strength = 0.5 + 0.3 * (time.elapsed_secs() * 0.7).sin();
}
```

```wesl
// assets/materials/grass.wesl
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};
import bevy_prism::globals::weather::weather;
import bevy_prism::noise::simplex2;
import bevy_prism::math::rotate_y;
import game::grass::Blade;
import prism_generated::grass::material;   // gerado: params + blades, com os @binding certos

fn vertex(in: VertexInput) -> VertexOut {
    let b = material::blades[in.instance_index];
    var out = default_vertex(in);
    let bend = simplex2(b.position.xz * 0.1 + weather.wind_dir * in.time) * weather.wind_strength;
    out.world_position = b.position + rotate_y(in.position * vec3(1.0, b.height, 1.0), b.facing)
                       + vec3(weather.wind_dir.x, 0.0, weather.wind_dir.y) * bend * in.uv.y * in.uv.y;
    return out;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = mix(material::params.base.rgb, material::params.tip.rgb, in.uv.y);
    s.roughness  = 0.7;
    s.subsurface = 0.4;
    return s;
}
```

O que **não** aparece em nenhum lugar: `RenderApp`, `RenderStartup`, `SpecializedComputePipelines`, `BindGroupLayoutDescriptor`, `@binding(N)`, sistemas de render, `.before/.after`, prepass, shadow pass e OIT.

---

## 4. Arquitetura

```
bevy_prism            (umbrella + feature flags)
├── prism_shader      geração de módulos WESL, reflection (naga), biblioteca bevy_prism::*, mapeamento de erros
├── prism_gpu         GpuType, GpuBuffer<T> (sobre ShaderBuffer), GpuTexture, DoubleBuffer, readback, capabilities, recovery
├── prism_compute     Kernel, ComputeJob, Dispatch, RunEvery, GpuCommands, ComputeSequence, PrismRenderSystem
├── prism_graph       grafo de dependências da GPU → sistemas + ordenação em RenderGraph/Core3d/Core2d
├── prism_material    SurfaceMaterial (sobre Material/MaterialExtension), 2D/sprite, post (sobre FullscreenMaterial)
├── prism_asset       .mat.ron / .kernel.ron / .pgraph, loaders, hot reload, save-back, remapeamento de glTF
├── prism_std         algoritmos GPU prontos (scan, sort, reduce, compact, blur, mips, JFA…)
├── prism_debug       watch de valores, inspetor de pixel/thread, modos de visualização, NaN detector
├── prism_inspector   UI (Feathers / bevy_ui; ver §13)
├── prism_test        harness headless: kernels, golden images, schedule shuffle
├── prism_nodes       shader graph (fase final)
└── prism_vfx         partículas GPU (demonstrador / dogfooding)
```

Toda a interação com APIs internas do Bevy fica isolada em **`prism_bevy_compat`**, que mapeia para a 0.20 e é a única parte a reescrever a cada release do Bevy.

---

## 5. `prism_shader`: a camada de linguagem (WESL nativo)

### 5.1 `GpuType`: tipos partilhados

Na 0.20, o `ShaderBuffer` usa **bytemuck** (`NoUninit`), não mais encase. Isso significa que o layout de memória **do Rust** é o que vai para a GPU, e precisa bater com as regras de alinhamento do WGSL. O `GpuType` cuida disso:

```rust
#[gpu_type(module = "game::boids", auto_pad)]   // atributo: reescreve o struct com campos _padN + gera Boid::new(..)
#[derive(Clone, Copy, Default)]
// alternativa sem reescrita: #[derive(GpuType)] + #[repr(C)] → só valida o layout
pub struct Boid {
    pub position: Vec3,   // WGSL: vec3<f32> tem align 16 → o derive insere 4 bytes depois se necessário
    pub velocity: Vec3,
    pub flags: u32,
}
```

- Gera `#[repr(C)]` e campos de padding, e implementa `bytemuck::Pod` e `NoUninit`.
- **Sem `auto_pad`:** se o layout Rust for ilegal em WGSL, dá **erro de compilação** com sugestão (`use Vec3A`, `reordene`, ou `adicione #[gpu(auto_pad)]`).
- Gera um **módulo WESL** a partir do layout real, usando `@size`/`@align` quando preciso para bater byte a byte:

  ```wesl
  // gerado: game/boids.wesl (embedded://game/boids.wesl → importável como game::boids)
  struct Boid { position: vec3<f32>, velocity: vec3<f32>, flags: u32 }
  const BoidState_Idle: u32 = 0u;
  ```
- Os enums `#[derive(GpuType)]` viram constantes `u32`.
- Registro via `embedded://`. A 0.20 deixa importar shaders `embedded://crate/arquivo.wesl` como `crate::arquivo`.
- O mesmo conteúdo é escrito em `target/prism/wesl/` para o wgsl-analyzer resolver os imports no editor.
- Asserts em tempo de compilação (`const _: () = assert!(size_of::<Boid>() == 48)`) comparam com o tamanho calculado pelas regras WGSL.

### 5.2 Reflection

`ShaderReflection` (cache por hash do módulo **já composto** pelo WESL) contém:

- entry points e `@workgroup_size`;
- `override` constants;
- bindings (nome, grupo, slot, tipo, acesso);
- structs;
- immediates.

É a base para gerar o `BindGroupLayoutDescriptor` da 0.20, validar bindings tipados e dinâmicos, inferir dispatches e montar a UI do inspector.

### 5.3 Bindings sem números (sem preprocessador)

A 0.20 já resolve `constants::NAME` a partir de shader defs `UInt`, por exemplo `@binding(constants::MATERIAL_BIND_GROUP)`. O Prism aproveita isso: para cada material ou kernel, gera um **módulo de bindings** com as declarações completas.

```wesl
// gerado: prism_generated/grass.wesl
import game::grass::Blade;
struct GrassParams { base: vec4<f32>, tip: vec4<f32> }
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: GrassParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<storage, read> blades: array<Blade>;
```

O shader do usuário só faz `import prism_generated::grass::material;` e usa `material::params`. **Nenhum número, nenhuma declaração duplicada, e é WESL 100% padrão.** Quem preferir pode declarar à mão; o Prism então só valida.

> ✅ **Confirmado na Fase 0 (spike A):** importar `var`s de binding de um módulo gerado funciona (`import prism_generated::grass::{params, blades};` ou `import prism_generated::grass;` + `grass::params`), e `@group(constants::...)` funciona dentro do módulo gerado. Decisão D4: bindings sempre gerados, com opt-out validado.

### 5.4 Biblioteca `bevy_prism::*`

| Módulo | Conteúdo |
|---|---|
| `bevy_prism::math` | remap, rotações, quat, matrizes, `rotate_y` |
| `bevy_prism::random` | pcg, xxhash32, `rand_f32`, `rand_unit_sphere` |
| `bevy_prism::noise` | value, perlin, simplex 2/3/4D, worley, fbm, curl, domain warp |
| `bevy_prism::sdf` | primitivas, ops (smooth union etc.), normal a partir de SDF |
| `bevy_prism::color` | srgb↔linear, oklab, hsv, luminance, blackbody |
| `bevy_prism::uv` | triplanar, parallax, flipbook, polar |
| `bevy_prism::surface` | `Surface`, `SurfaceInput`, `VertexInput/Out`, defaults (§9) |
| `bevy_prism::scene` | depth, normals, motion, scene color, `world_pos_from_depth` (usa `bevy_pbr::prepass::utils` por baixo) |
| `bevy_prism::globals::*` | gerados por `MaterialGlobals` |
| `bevy_prism::compute` | índices, bounds check, atomics, subgroups com fallback (`@if(SUBGROUPS)`) |
| `bevy_prism::debug` | `watch`, `is_selected_pixel/thread` (§12) |

O código é escrito em WESL com `@if` para as variações de plataforma, e os módulos ficam em `embedded://bevy_prism/...`.

### 5.5 Erros

```
error[prism::binding]: tipo incompatível no binding `velocities`
  --> assets/shaders/boids.wesl:14:5
   |
14 |     var<storage, read_write> velocities: array<vec4<f32>>;
   |                                          ^^^^^^^^^^^^^^^^ shader espera 16 bytes/elem
  ::: src/boids.rs:22:5
   |
22 |     #[storage(read_write)] velocities: GpuBuffer<Vec3>,
   |                                        --------------- Rust fornece 12 bytes/elem (bytemuck, sem padding)
   = help: use GpuBuffer<Vec4>/Vec3A, ou um #[derive(GpuType)] com auto_pad
```

- As posições são remapeadas para o arquivo `.wesl` original **depois** da composição de módulos. O wesl 0.6 só tem source map por declaração: erros de sintaxe já apontam para o original, e os de tipo e nome (que vêm do naga) usam o mapeamento próprio do Prism (declaração + linha), prototipado no spike H.
- **Import de módulo inexistente:** o Bevy não falha (o shader fica em `ShaderImportNotYetAvailable` para sempre). O Prism detecta e reporta como erro.
- Saídas: terminal, evento `ShaderError`, overlay no jogo e o `FallbackErrorHandler` do Bevy, sem crash. O pipeline anterior continua ativo até o corrigido compilar.

---

## 6. `prism_gpu`: recursos

### 6.1 Buffers tipados (sobre `ShaderBuffer`)

```rust
fn setup(mut gpu: GpuAssets) {
    let a: GpuBuffer<Boid> = gpu.buffer(vec![Boid::default(); 10_000]);     // ShaderBuffer::from(Vec<T>)
    let b: GpuBuffer<Boid> = gpu.buffer_uninit(10_000);                     // ShaderBufferData::Uninitialized
    let c: GpuBuffer<u32>  = gpu.buffer_desc(GpuBufferDesc::zeroed(1).usage(GpuUsage::STORAGE | GpuUsage::INDIRECT));
    let counter = gpu.counter();                       // GpuBuffer<u32> com atomics no shader
    let ping    = gpu.double_buffer::<Boid>(10_000);   // DoubleBuffer<Boid>
}
```

- `GpuBuffer<T: GpuType>` = `Handle<ShaderBuffer>` + `PhantomData<T>`, clonável e serializável.
- Acesso na CPU via `cast_slice::<T>()` e `cast_slice_mut::<T>()` da 0.20, **sem cópia**.
- `resize(n)` usa o `resize` (CPU+GPU) ou o `resize_buffer` (só GPU) da 0.20.
- `write_range(offset, &[T])` faz upload parcial. `fill` e `copy` rodam como comandos na GPU.
- **Usos inferidos** das ligações (`buffer_usage` da 0.20). O explícito é opcional.
- **Política de recovery:**
  - `GpuBuffer` com `keep_cpu_copy` (padrão quando há dado inicial) é re-enviado depois de um `DeviceLost`.
  - Buffers só-GPU disparam `GpuStateLost` para o app reinicializar.

### 6.2 Texturas

```rust
let field: GpuTexture = gpu.storage_texture_2d(UVec2::new(512, 512), TextureFormat::Rgba16Float);
let vol:   GpuTexture = gpu.storage_texture_3d(UVec3::splat(128), TextureFormat::R32Float);
// GpuTexture deref → Handle<Image>: usável em materiais, UI, Sprite
```

### 6.3 Readback

```rust
commands.readback(&counter).once().observe(|t: On<GpuRead<u32>>| info!("vivos: {}", t.data()[0]));
commands.readback(&stats).every_frame();
let data: Vec<Boid> = gpu_reader.read(&boids).await;
commands.spawn(CpuMirror::<Stats>::new(&stats_buf));   // .latest(), .frame_age()
```

> ✅ **Fase 0 (spike E):** o `Readback`/`ReadbackOnce` existe na 0.20, com latência de 2 frames (1M `u32`/frame, 340/340). O Prism começa por cima dele. ⚠️ **Spike F:** o pool de staging do Bevy não sobrevive a um `DeviceLost`, então apps com recovery usam o readback próprio do Prism (staging ring recriado em `RenderStartup`).

### 6.4 Capabilities e recovery

- `Res<GpuCapabilities>` informa: compute, subgroups, mesh shaders (não suportado na web), timestamp queries, limites de binding arrays (relevante para o bindless no Metal) e formatos de storage.
- **Recovery:** o Prism instala um wrapper sobre o `RenderErrorHandler` do usuário. Num `Recover` (por exemplo `DeviceLost`):
  - invalida os caches (layouts, pipelines, bind groups);
  - re-envia os buffers com cópia na CPU;
  - re-executa os jobs marcados com `rerun_on_recovery`;
  - emite `GpuStateLost`.

---

## 7. `prism_compute`: compute de primeira classe

### 7.1 Nível 1: dinâmico, por nome

```rust
let blur: Handle<Kernel> = assets.load("shaders/blur.wesl#blur_h");

commands.spawn((
    ComputeJob::new(blur)
        .bind("src", image_a.clone())
        .bind("dst", image_b.clone())
        .set("radius", 4.0_f32),       // uniform ou override constant
    Dispatch::per_pixel(&image_a),
    RunEvery::Frame,
));
```

### 7.2 Nível 2: tipado

```rust
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/boids.wesl", entry = "simulate", constants(WG = 128))]
struct SimulateBoids {
    #[storage(ping_pong)] boids: DoubleBuffer<Boid>,   // gera `boids_in` (read) / `boids_out` (write)
    #[storage(read)]      obstacles: GpuBuffer<Obstacle>,
    #[uniform]            params: BoidParams,
    #[texture(sample)]    flow_field: Handle<Image>,
    #[variant]            use_obstacles: bool,         // shader def → `@if(USE_OBSTACLES)` no WESL
}
```

- O `derive` gera:
  - o módulo `prism_generated::simulate_boids` com os bindings (§5.3);
  - um `impl AsBindGroup` (com `build_bind_group`/`BindGroupBuilder`, a API da 0.20);
  - um `SpecializedComputePipeline` cuja key são os `#[variant]`;
  - metadados de acesso para o grafo.
- `Changed<SimulateBoids>` recria só o bind group. Mudar um `#[variant]` troca o pipeline (cacheado).

### 7.3 Dispatch, agendamento e escopo

```rust
Dispatch::threads(10_000) | ::threads_3d(..) | ::workgroups(..) | ::per_element(&buf) | ::per_pixel(&img) | ::indirect(&args, off)

RunEvery::Frame | RunEvery::FixedHz(60.0) | RunEvery::Fixed     // Fixed = segue o FixedUpdate
RunOnce | RunOnChange | RunManual
Paused                                                          // marcador

// ONDE roda
GpuStage::FrameStart        // schedule RenderGraph, .before(camera_driver)
GpuStage::BeforePrepass     // Core3d, antes de Core3dSystems::Prepass  (por câmera)
GpuStage::AfterPrepass      // Core3d, depois de Prepass, antes de MainPass
GpuStage::AfterMainPass     // Core3d, entre MainPass e EarlyPostProcess
GpuStage::PostProcess       // Core3d, em PostProcess
GpuStage::FrameEnd          // RenderGraph, .after(camera_driver).in_set(RenderGraphSystems::Render)

// QUANTAS vezes
Scope::Global               // uma vez por frame (padrão para FrameStart/FrameEnd)
Scope::PerView              // uma vez por câmera; o kernel recebe a view (ViewQuery) → culling, efeitos de tela
```

`Scope::PerView` aproveita o modelo da 0.19+: o sistema gerado roda dentro de `Core3d` (ou `Core2d`) e recebe `ViewQuery<..>`. Os bindings `#[view]` dão acesso à view uniform, à depth e às texturas de prepass dessa câmera.

**Política para pipeline pendente:** `SkipUntilReady` (padrão), `BlockOnFirstUse` ou `Fallback(kernel)`.

### 7.4 Nível 3: imperativo (`GpuCommands`)

```rust
fn explode(mut gpu: GpuCommands, q: Query<&Emitter>, keys: Res<ButtonInput<KeyCode>>) {
    if keys.just_pressed(KeyCode::Space) {
        for e in &q {
            gpu.dispatch(SpawnBurst { particles: e.buffer.clone(), count: 500, origin: e.pos })
               .threads(500)
               .stage(GpuStage::FrameStart)
               .label("burst");
        }
    }
}
```

### 7.5 Sequências multipass

```rust
let sim = ComputeSequence::new("fluid")
    .step(Advect { .. },     Dispatch::per_pixel(&vel))
    .step(Divergence { .. }, Dispatch::per_pixel(&vel))
    .repeat(40, |s, _| s.step(Jacobi { .. }, Dispatch::per_pixel(&pressure)).swap(&pressure))
    .step(Project { .. },    Dispatch::per_pixel(&vel));
commands.spawn((sim, RunEvery::Frame));
```

### 7.6 Nível 4: sistemas de render normais do Bevy, integrados ao grafo

Na 0.20, um pass customizado **já é** um sistema com `RenderContext`. O Prism não inventa um trait novo: você escreve um sistema normal e declara o que ele acessa na GPU.

```rust
fn my_pass(view: ViewQuery<&ViewTarget>, mut ctx: RenderContext, res: PrismResources) {
    let buf = res.buffer(&MY_BUFFER);            // GpuBuffer resolvido para o wgpu::Buffer
    let enc = ctx.command_encoder();
    /* ... wgpu cru ... */
}

app.add_prism_render_system(
    Core3d,
    my_pass.gpu_reads(&input).gpu_writes(&output),  // entra no grafo de dependências do Prism
);
```

### 7.7 Ponte compute → render

```rust
GpuInstances::count(10_000)                  // o shader lê o buffer por instance_index
GpuInstances::indirect(&draw_args)           // contagem decidida pela GPU
GpuMesh::new(&vertices, &indices).indirect(&args)   // geometria gerada na GPU
```

Mesh shaders (introduzidos na 0.20, sem integração com `StandardMaterial` e sem suporte na web) entram na Fase 5 como `MeshTaskKernel` + surface material (§9.10).

### 7.8 Headless

```rust
App::new().add_plugins((MinimalPlugins, PrismHeadlessPlugin)).add_systems(Startup, run_sim).run();
```

Usa os feature collections da 0.18+ (`default-features = false` + render mínimo) para GPGPU sem janela.

---

## 8. `prism_graph`: dependências da GPU → ordenação de sistemas

Na 0.20, **a ordem dos sistemas de render é a ordem dos comandos na GPU**, e a ordenação weak (`chain_weak`, `before_weak`, `after_weak`) só ordena sistemas com **acesso conflitante no ECS**. Buffers da GPU não aparecem como acesso no ECS, então sem o Prism é fácil o scheduler reordenar dois dispatches que dependem um do outro.

O Prism resolve assim:

1. **Coleta:** junta os jobs, sequências, comandos e sistemas `add_prism_render_system`, além dos **consumidores** (materiais e `GpuInstances` que leem buffers).
2. **Acesso por recurso:** `read`, `write` ou `read_write` para cada `GpuBuffer` e `GpuTexture`.
3. **DAG:** writer→reader, reader→writer (WAR) e writer→writer na ordem de submissão.
4. **Estágio:** o explícito é respeitado. Sem ele, é inferido como "o mais tarde possível antes do primeiro consumidor" (por exemplo, um compute que alimenta a geometria de um material vai para antes do `Core3dSystems::Prepass`).
5. **Materialização:**
   - Cada estágio vira um **sistema executor** do Prism registrado no schedule certo (`RenderGraph` ou `Core3d`/`Core2d`), com **ordenação forte** (`.after()`/`.before()`) em relação aos sistemas do Bevy (por exemplo, `.after(Core3dSystems::Prepass).before(Core3dSystems::MainPass)`).
   - Dentro do executor, o Prism grava os dispatches em ordem topológica e agrupa os que não têm dependência num único `ComputePass`.
   - Os sistemas de usuário (§7.6) ganham `.after()`/`.before()` gerados a partir do DAG.
6. **Conflitos:** ciclos e escritas ambíguas geram erro com o caminho completo; `GpuOrder::after("label")` resolve.
7. **Testes:** o `prism_test` roda com o `ScheduleBuildSettings::shuffle_seed` da 0.20 (feature `debug`) para garantir que nenhuma dependência da GPU depende de ordem acidental.
8. **Observabilidade:** timestamps por nó, debug groups com labels, dump em DOT e visualização no inspector.

---

## 9. `prism_material`: surface materials

### 9.1 O contrato `bevy_prism::surface@1`

```wesl
struct SurfaceInput {
    world_position: vec3<f32>, world_normal: vec3<f32>, world_tangent: vec4<f32>,
    uv: vec2<f32>, uv_b: vec2<f32>, color: vec4<f32>,
    view_dir: vec3<f32>, screen_uv: vec2<f32>, frag_coord: vec4<f32>,
    is_front_facing: bool, instance_index: u32, time: f32,
}

struct Surface {
    base_color: vec3<f32>, alpha: f32,
    metallic: f32, roughness: f32, reflectance: f32,
    normal: vec3<f32>, normal_space: u32,       // tangent (padrão) | world
    emissive: vec3<f32>, occlusion: f32,
    clearcoat: f32, clearcoat_roughness: f32,
    anisotropy: f32, anisotropy_dir: vec2<f32>,
    transmission: f32, thickness: f32, ior: f32,
    subsurface: f32, subsurface_color: vec3<f32>,
    custom: vec4<f32>,
}

fn surface(in: SurfaceInput) -> Surface;          // obrigatório
fn vertex(in: VertexInput) -> VertexOut;          // opcional
// varyings customizados: struct `Varyings` opcional no módulo do usuário, detectado pela reflection
```

O Prism gera, a partir do **mesmo** `surface()`:

| Pass | Na 0.20 |
|---|---|
| Prepass (depth/normal/motion) | Controlado pelo `Material::enable_prepass`; só calcula `alpha` (se masked) + normal |
| Shadow | `Material::enable_shadows`; só o `vertex()` + `alpha` |
| Forward | Chama o PBR do Bevy via `import bevy_pbr::render::...` (caminhos da 0.20) |
| Deferred | Empacota `Surface` no GBuffer do Bevy |
| **OIT** | `Material::enable_oit`; o Prism faz o `@if(MATERIAL_OIT_ENABLED)` e chama `oit_draw` com cor **premultiplicada** (como a 0.20 exige), suportando `Blend`/`Premultiplied`/`Add` |

> **Por que é estável:** os caminhos `bevy_pbr::*` mudaram na 0.20 (por exemplo, `forward_io` passou para `bevy_pbr::render::forward_io`). Com o Prism, essa mudança fica **só** no template gerado; o `surface()` do usuário não muda. Golden tests (§14) garantem a equivalência visual.

### 9.2 Declaração em Rust

```rust
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/rock.wesl", model = Lit, blend = Opaque)]
struct Rock {
    #[param] tint: LinearRgba,
    #[param(range = 0.0..=1.0, ui = "slider")] moss_amount: f32,
    #[texture(srgb)] albedo: Handle<Image>,
    #[texture(normal_map)] normal: Option<Handle<Image>>,   // None → @if(HAS_NORMAL) = false
    #[texture] moss: Handle<Image>,
    #[variant] triplanar: bool,                              // → @if(TRIPLANAR)
    #[variant] quality: Quality,                             // → @if(QUALITY_HIGH) / constants::QUALITY
    #[instance] wetness: f32,                                // por entidade (§9.5)
}
```

```wesl
// assets/materials/rock.wesl
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::uv::triplanar_sample;
import prism_generated::rock::material;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    @if(TRIPLANAR)
    let base = triplanar_sample(material::albedo, material::albedo_sampler, in.world_position, in.world_normal, 0.5).rgb;
    @else
    let base = textureSample(material::albedo, material::albedo_sampler, in.uv).rgb;

    let up   = saturate(in.world_normal.y);
    let moss = textureSample(material::moss, material::moss_sampler, in.uv).rgb;
    s.base_color = mix(base * material::params.tint.rgb, moss, up * material::params.moss_amount);
    s.roughness  = mix(0.8, 0.2, material::instance().wetness);
    return s;
}
```

> ✅ **Fase 0 (spike C):** `@if/@else` em `let`/`return` consecutivos funciona. Todos os imports (inclusive os condicionais) têm de vir antes de qualquer declaração.

**Implementação:** `#[derive(SurfaceMaterial)]` gera um `impl Material` (crate `bevy_material`) com:

- os shaders gerados;
- `enable_prepass`, `enable_shadows` e `enable_oit` derivados do `blend` e dos atributos;
- `specialize` a partir dos `#[variant]`;
- `AsBindGroup` (bindless quando o material cabe nos limites; a 0.20 já decide isso pelas necessidades reais do material).

### 9.3 Shading models

- `Lit`, `Unlit`.
- `Custom`: `fn light(s, l: LightSample, ctx) -> vec3` e `fn ambient(s, ctx) -> vec3`. O Prism envolve o light loop clusterizado do Bevy.

  > ✅ **Fase 0 (spike D):** viável **sem upstream**. O template reimplementa o loop de luzes (~90 linhas) só com funções públicas (`clustering::*`, `shadows::fetch_*_shadow`, `getDistanceAttenuation`) e chama o `light()` do usuário por luz; `light_std::standard()` reproduz o PBR com 1/255. Ainda faltam spot verificado, contact shadows, lightmaps, env maps e clearcoat.
- Modelos prontos em `prism_std`: `Toon`, `Foliage`, `Cloth`.

### 9.4 Blend e estado

`blend = Opaque | Masked(0.5) | AlphaBlend | Premultiplied | Additive | Multiply`, mapeado para o `AlphaMode` do `bevy_material`, mais `cull`, `depth_write`, `depth_test`, `sort_bias` e `oit: bool`.

### 9.5 Parâmetros por instância

Os campos `#[instance]` vão para um struct gerado (`RockInstance`) guardado num buffer por instância, indexado pelo `MeshTag` da 0.20 (`MeshTag::new(slot)`). O **batching não quebra**.

```rust
commands.spawn((Mesh3d(m), MeshMaterial3d(rock.clone()), RockInstance { wetness: 0.9 }));
```

> ⚠️ verificar se usar o `MeshTag` como índice conflita com usos do próprio usuário. A alternativa é um buffer indexado pelo índice de instância do mesh.

### 9.6 Parâmetros globais

```rust
#[derive(MaterialGlobals, Resource, Default)]
struct Weather { wind_dir: Vec2, wind_strength: f32, wetness: f32, snow: f32 }
app.add_material_globals::<Weather>();
```

- Ficam em `import bevy_prism::globals::weather::weather;` em todos os materiais e kernels.
- São extraídos via `ExtractResource`. Como a 0.19+ suporta **resources imutáveis**, um global declarado imutável é enviado uma única vez.

### 9.7 Variantes e pré-compilação

- `#[variant]` aceita `bool`, enums e `Option<Handle>`, e vira shader def (`@if(NAME)` ou `constants::NAME`).
- **Stripping:** só as variantes usadas são compiladas.
- **Pre-warm:** `prism.prewarm(&handles)` + um registro persistente de variantes vistas (`prism_pipelines.ron`) + o cache de pipelines do wgpu onde existir.

### 9.8 Materiais lendo compute

`#[storage(read)]` e `GpuBuffer`/`GpuTexture` num material funcionam como no kernel, e o grafo (§8) garante a ordem.

### 9.9 Outros tipos de material

| Tipo Prism | Construído sobre (0.20) | Função do usuário |
|---|---|---|
| `PostProcessMaterial` | **`FullscreenMaterial`** + `schedule_configs` | `fn post(in: PostInput) -> vec4` com `bevy_prism::scene::*`; `#[post(stage = BeforeTonemap \| AfterTonemap)]`, `weight` |
| `SurfaceMaterial2d` | **`MaterialExtension2d` / `ExtendedMaterial2d`** sobre `ColorMaterial` | `fn surface2d(in) -> Surface2d` |
| `SpriteSurface` | **`SpriteMeshMaterial`** (sprites sobre `Mesh2d`, com `Sprite::alpha_mode`) | `fn sprite(in) -> vec4`, com acesso a `sample_sprite_texture`/`get_final_color` |
| `UiSurfaceMaterial` | `UiMaterial` | `fn ui(in) -> vec4` |
| `DecalMaterial` | decals do Bevy | `fn decal(in) -> Surface` |
| `SkyMaterial` | skybox / atmosphere | `fn sky(dir) -> vec3` |

### 9.10 Futuro: surface em mesh shaders

Quando a geometria vier de um `MeshTaskKernel` (task + mesh shader via `MeshPipelineDescriptor`), o mesmo `surface()` é reaproveitado no fragment. Isso fica para a Fase 5+, porque a 0.20 ainda não integra mesh shaders com materiais.

---

## 10. `prism_asset`: materiais e kernels como dados

### 10.1 Material base e instâncias

```ron
// assets/materials/rock.mat.ron
(
    type: "game::Rock",
    params:   { tint: Rgba(0.6, 0.55, 0.5, 1.0), moss_amount: 0.3 },
    textures: { albedo: "textures/rock_a.ktx2", moss: "textures/moss.ktx2" },
    variants: { triplanar: true, quality: High },
)

// assets/materials/rock_mossy.mat.ron
( parent: "materials/rock.mat.ron", params: { moss_amount: 0.9 } )
```

- Mesmas variantes significam mesmo pipeline, e com bindless entram no mesmo batch.
- Edição via `Assets::get_mut`, que na 0.19+ retorna `AssetMut` e só emite `Modified` quando há mudança real. O Prism compara antes de escrever para não gerar re-uploads à toa.

### 10.2 Material dinâmico

```rust
let m: Handle<DynamicSurfaceMaterial> = assets.load("materials/lava.mat.ron");   // `shader: "..."` sem tipo Rust
dyn_mats.get_mut(&m).unwrap().set("flow_speed", 2.0)?;
```

### 10.3 Remapeamento de glTF

Desde a 0.19 o glTF gera um `GltfMaterial` (sem depender do PBR). O Prism registra um mapeador:

```rust
app.add_gltf_material_mapper(|gltf: &GltfMaterial, label: &str| -> Option<PrismMaterialRef> {
    if gltf.name.as_deref()?.starts_with("rock") { Some(load("materials/rock.mat.ron").with_texture("albedo", gltf.base_color_texture.clone()?)) }
    else { None }   // None → cai no StandardMaterial (/std)
});
```

Dá para usar regras por nome, por extensão glTF (`extras`) ou um arquivo `gltf_material_map.ron`. É o equivalente ao "material remap" na importação do Unity e do Unreal.

### 10.4 Hot reload

| Mudança | Custo |
|---|---|
| Parâmetro | Upload do uniform |
| Textura | Rebind |
| Variante | Troca de pipeline (cacheado) |
| Corpo do `.wesl` | Recompila os pipelines afetados; o antigo fica ativo até o novo estar pronto |
| Layout / bindings | Regenera o módulo `prism_generated::*`, os layouts e os bind groups, e revalida |
| Import alterado | Grafo de dependências de módulos WESL; recompila só os dependentes |

Save-back: o inspector grava as edições no `.mat.ron`.

> **Futuro:** quando o Bevy lançar o loader de `.bsn`, materiais e kernels poderão também ser declarados em BSN, ao lado das cenas.

---

## 11. `prism_std`: algoritmos prontos

```rust
gpu.run(prism_std::scan::ExclusiveSum::new(&counts, &offsets));
gpu.run(prism_std::sort::RadixSort::new(&keys).values(&ids));
gpu.run(prism_std::reduce::Sum::new(&values, &out));
gpu.run(prism_std::compact::Compact::new(&src, &flags, &dst, &count));
gpu.run(prism_std::histogram::Histogram::new(&data, &bins));
gpu.run(prism_std::image::GaussianBlur::new(&img, 4.0));
gpu.run(prism_std::image::GenerateMips::new(&img));    // ou reaproveitar o DownsamplePipeline da 0.20
gpu.run(prism_std::image::JumpFlood::new(&seeds, &sdf_out));
gpu.run(prism_std::indirect::ArgsFromCount::new(&count, &args, 64));
```

Usa subgroups via `@if(SUBGROUPS)`, com fallback em shared memory. Cada algoritmo traz teste contra a CPU e benchmark.

---

## 12. `prism_debug`

Como o WESL agora é padrão, o Prism **não** usa preprocessador próprio. O debug é feito com funções normais.

### 12.1 Watch de valores

```wesl
import bevy_prism::debug;
if debug::is_selected_thread() {           // thread ou pixel escolhido no inspector
    debug::watch(0u, b.velocity);          // até N slots: f32, vec2/3/4, u32, i32
    debug::watch(1u, d);
}
```

```rust
commands.entity(job).insert(DebugWatch::labels(["velocity", "dist"]));
```

Os valores aparecem no inspector e no log. Tudo fica dentro de `@if(PRISM_DEBUG)` e some na variante de release.

### 12.2 Inspetor de pixel e de thread

- Um clique num pixel mostra `SurfaceInput` e `Surface` naquele pixel, mais o resultado da iluminação. Funciona por uma variante de debug que escreve os valores num buffer quando `frag_coord == selected`.
- Para compute, escolhe-se o `global_invocation_id`.

### 12.3 Modos de visualização e outros

- Modos: base color, normal, roughness, metallic, AO, emissive, overdraw, id do material e da variante, complexidade.
- **NaN/Inf detector.**
- Labels/debug groups automáticos em todos os passes (RenderDoc, PIX, Xcode).
- **Integração com o render recovery:** o painel mostra os erros de GPU tipados da 0.19+ (`ErrorType::Validation` etc.) associados ao job ou material que os causou.

---

## 13. `prism_inspector` (UI)

| Painel | Conteúdo |
|---|---|
| Materials | Lista, parâmetros ao vivo (tipados pela reflection), variantes, preview, "Save" |
| Compute | Jobs e sequências: estado, pausa, step de frame, timings, escopo (global/por view) |
| Buffers | Tabela struct-aware (`GpuType`), histograma, gráfico |
| Textures | Canais, mip, slice 3D, exposure, valor sob o cursor |
| Graph | DAG da GPU → sistemas gerados e ordem final |
| Errors | Erros de shader (arquivo:linha clicável) e erros de GPU |

**UI:** a 0.20 já tem **Feathers** maduro (color input, list views, dropdowns, menus) e `EditableText`. Recomendação: fazer o inspector em **Feathers/bevy_ui** (nativo, sem dependência de egui, e alinhado ao futuro editor do Bevy), com um núcleo sem UI (`prism_inspector_core`). O egui fica como alternativa opcional.

---

## 14. `prism_test`

```rust
#[prism_test]   // skip se não houver adapter; em CI usa lavapipe/WARP
fn exclusive_sum_matches_cpu(gpu: &mut GpuTestContext) {
    let input = gpu.buffer(vec![1u32; 4096]);
    let out   = gpu.buffer_uninit::<u32>(4096);
    gpu.run(ExclusiveSum::new(&input, &out));
    assert_eq!(gpu.read(&out), (0..4096).collect::<Vec<u32>>());
}

#[prism_test(shuffle_seeds = 16)]   // ScheduleBuildSettings::shuffle_seed da 0.20
fn boids_order_independent(gpu: &mut GpuTestContext) { /* mesmo resultado em 16 ordens de sistemas */ }

#[prism_test]
fn rock_material_golden(gpu: &mut GpuTestContext) {
    let img = gpu.render_material_preview::<Rock>("materials/rock.mat.ron", PreviewScene::Sphere);
    gpu.assert_golden("rock_sphere", &img, Tolerance::perceptual(0.01));
}
```

---

## 15. `prism_nodes`: shader graph

- O graph é um asset (`.pgraph`) que compila para **WESL padrão** usando o contrato `surface@1`.
- **Nós definidos por funções WESL com metadados num sidecar** (`noise.nodes.ron`) ou em comentários de documentação (`/// @node(...)`, que são só comentários e não quebram o WESL):

  ```wesl
  /// @node(category = "Noise", name = "FBM")
  /// @param(octaves, range = 1..8, default = 4)
  fn fbm(p: vec3<f32>, octaves: i32) -> f32 { ... }
  ```
- Subgraphs viram funções; "Convert to code" exporta WESL; há preview por nó.
- Graphs de compute ficam para depois.
- **UI:** Feathers (pan/zoom, nós e conexões como widgets).

---

## 16. `prism_vfx` (demonstrador)

Partículas GPU construídas **só** com a API pública: `spawn → update → compact → sort → draw (GpuInstances::indirect)`, mais colisão com a depth do prepass via `Scope::PerView`. Serve de dogfooding: se for doloroso escrevê-lo, é bug na API.

---

## 17. Como tudo funciona num frame (Bevy 0.20)

```
MAIN WORLD
 ├─ sistemas do usuário: componentes (Kernel, Dispatch, materiais), globals, GpuCommands
 ├─ PrismSystems::Prepare (PostUpdate)
 │    • valida bindings vs reflection (erro → evento; job marcado "Error")
 │    • change detection → bind groups/uniforms sujos; RunOnce/OnChange/FixedHz → "dispatch neste frame?"
 └─ ExtractSchedule (bevy_extract; SyncComponent<RenderApp>, #[extract_app(RenderApp)])
      • extração diferencial de jobs, comandos, params, globals, readbacks

RENDER WORLD
 ├─ RenderStartup: recursos base do Prism (init_gpu_resource), layouts dos módulos embedded
 ├─ Render schedule
 │    • RenderSystems::Specialize → pipelines (SpecializedComputePipelines / Material specialize)
 │         pendente → PipelinePolicy
 │    • RenderSystems::Prepare → bind groups (cache por layout + ids/gerações), uploads diferenciais
 │    • prism_graph: DAG por recurso → plano de execução por estágio
 ├─ RenderGraph schedule (Begin → Render → Submit → Finish)
 │    • executor FrameStart   (.before(camera_driver))
 │    • Core3d / Core2d por câmera:
 │         BeforePrepass → [Core3dSystems::Prepass] → AfterPrepass → [MainPass] → AfterMainPass
 │         → [EarlyPostProcess] → [PostProcess] (+ PostProcessMaterial via FullscreenMaterial)
 │      cada executor = um sistema com RenderContext (+ ViewQuery para Scope::PerView),
 │      com ordenação FORTE contra os sistemas do Bevy
 │    • executor FrameEnd → cópias de readback (staging ring)
 └─ map assíncrono → GpuRead<T> no main world N frames depois

ERROS
 • erro de shader → ShaderError + overlay; pipeline antigo mantido
 • erro de GPU → RenderErrorHandler (wrapper do Prism) → Recover: invalida caches, re-upload, re-run
```

---

## 18. Comparação

| Capacidade | Bevy 0.20 | Godot | Unity | Unreal | **Prism** |
|---|---|---|---|---|---|
| Material só com superfície | ⚠️ ExtendedMaterial + internos | ✅ `fragment()` | ✅ Shader Graph | ✅ Material Editor | ✅ `surface()` |
| Custom lighting | ⚠️ difícil | ✅ `light()` | ⚠️ | ⚠️ | ✅ `light()` |
| Post-process de alto nível | ✅ `FullscreenMaterial` | ✅ | ✅ | ✅ | ✅ + acesso padronizado à cena |
| Materiais 2D/sprite customizáveis | ✅ `MaterialExtension2d`, `SpriteMeshMaterial` | ✅ | ✅ | – | ✅ mesmo modelo do 3D |
| Material instances | ❌ | ⚠️ | ✅ | ✅ | ✅ `.mat.ron` + parent |
| Params por objeto sem quebrar batch | ⚠️ manual (`MeshTag`) | ✅ | ✅ MPB | ✅ | ✅ `#[instance]` |
| Params globais | ❌ manual | ✅ | ✅ | ✅ MPC | ✅ `MaterialGlobals` |
| Remapeamento de materiais glTF | ⚠️ manual (`GltfExtensionHandler`) | ✅ | ✅ | ✅ | ✅ mapper/arquivo |
| Compute em poucas linhas | ⚠️ melhor (sistema), ainda verboso | ⚠️ | ✅ | ⚠️ | ✅ |
| Ordem compute↔render automática | ❌ (weak ordering não vê a GPU) | ❌ | ⚠️ | ✅ RDG | ✅ |
| Tipos partilhados CPU↔GPU | ❌ | ❌ | ❌ | ⚠️ | ✅ `GpuType` (bytemuck + WESL) |
| Linguagem com módulos | ✅ WESL | ⚠️ | ⚠️ HLSL includes | ⚠️ | ✅ WESL + `bevy_prism::*` |
| Recuperação de device lost | ✅ `RenderErrorHandler` | ⚠️ | ✅ | ✅ | ✅ + restauração dos recursos do Prism |
| Algoritmos GPU prontos | ❌ | ❌ | ⚠️ | ✅ | ✅ |
| Debug de valores no shader | ❌ | ❌ | ❌ | ⚠️ | ✅ `debug::watch` |
| Testes de shader headless | ❌ | ❌ | ⚠️ | ⚠️ | ✅ (+ shuffle de schedule) |
| Shader graph | ❌ | ✅ | ✅ | ✅ | ✅ (fase 6) |

---

## 19. Roadmap

Os tamanhos são relativos (S < M < L < XL). Cada fase tem uma **demo de aceitação**.

| Fase | Entrega | Tam. | Demo de aceitação |
|---|---|---|---|
| **0. Spikes na 0.20** ✅ concluída | (a) módulo WESL gerado via `embedded://` e importável; importar `var` de binding entre módulos; (b) sistema executor em `Core3d` e em `RenderGraph`, com ordenação forte e `Scope::PerView` com `ViewQuery`; (c) `surface()` → template chamando `bevy_pbr::render::*` (forward + prepass + OIT); (d) light loop com callback `light()`; (e) existência e API do `Readback` na 0.20; (f) comportamento do `RenderErrorHandler::Recover` com recursos do Prism | S–M | 6 protótipos + relatório de viabilidade |
| **1. Compute MVP** | `GpuType` (bytemuck + auto_pad + WESL), `GpuBuffer<T>`/`GpuTexture` sobre `ShaderBuffer`, `derive(Kernel)`, `Dispatch`, `RunEvery/Once`, `GpuStage`, readback tipado, erros mapeados | M | Game of Life + boids 100k com contagem lida na CPU, **< 80 linhas de Rust** |
| **2. Compute completo** | `ComputeJob`, `GpuCommands`, `DoubleBuffer`, sequências, indirect, `Scope::PerView`, grafo por recurso, `add_prism_render_system`, `prism_std`, `prism_test` (+ shuffle), headless, recovery, timings | L | Fluido 2D + 1M partículas com sort e colisão com depth |
| **3. Surface materials** | `SurfaceMaterial` (sobre `bevy_material`), `surface@1` (forward/deferred/prepass/shadow/OIT), Lit/Unlit, `vertex()`, blend, `#[instance]`, `MaterialGlobals`, variantes, `GpuInstances` | L | Campo de grama (§3) + rocha com musgo + água |
| **4. Assets e ferramentas** | `.mat.ron`, instâncias, `DynamicSurfaceMaterial`, remapeamento de glTF, hot reload completo, inspector (Feathers), `debug::watch`, inspetor de pixel/thread, pre-warm | L | Editar um material ao vivo e salvar; importar um glTF com materiais remapeados; depurar um NaN |
| **5. Expansão** | `light()` customizado, `PostProcessMaterial` (sobre `FullscreenMaterial`), `SurfaceMaterial2d`/`SpriteSurface`, decal/sky/UI, `prism_vfx` v1, experimento com mesh shaders | L | Cena toon com outline, um jogo 2D com sprites customizados, partículas |
| **6. Shader graph** | `.pgraph`, nós a partir de WESL, subgraphs, preview, export para código, UI em Feathers | XL | Rocha recriada no graph com resultado igual pixel a pixel |
| **7. Upstream** | RFCs e PRs para o Bevy: `GpuType`, ordenação por recurso da GPU, contrato de surface, API de kernels | – | Partes do Prism viram API oficial |

---

## 20. Riscos e mitigação

| Risco | Impacto | Mitigação |
|---|---|---|
| A 0.21 (provavelmente no início de 2027) muda de novo as APIs de render; o ritmo é de cerca de 2 releases por ano, com renomeações grandes (render graph, ShaderBuffer, caminhos WESL) | Alto | `prism_bevy_compat`; versão do Prism pinada por versão do Bevy; CI contra a `main` do Bevy para antecipar |
| `surface@1` depende de funções WESL internas do `bevy_pbr` | Alto | Template mantido pelo Prism + golden tests; propor upstream um "surface hook" oficial |
| Custom lighting precisa de um hook no light loop | Baixo (era Médio) | ✅ Spike D: reimplementação do loop com funções públicas + golden test; PR upstream opcional |
| Importar `var` de binding entre módulos WESL pode não ser suportado | ✅ Resolvido | Spike A: funciona |
| Source maps do WESL para erros | Baixo | Spike H: mapeamento próprio por declaração + linha, já prototipado |
| `Readback` do Bevy não sobrevive a recover | Médio | Spike F: readback próprio tolerante a recovery (bead na Fase 2) |
| Ordenação weak da 0.20 reordenar sistemas do Prism | Médio | Executores com ordenação **forte** + testes com `shuffle_seed` |
| Sem compute no WebGL2; sem mesh shaders na web | Baixo | `GpuCapabilities` + política configurável |
| Bindless com `binding_array` mais lento no Metal (nota da 0.19) | Baixo | O Prism respeita a decisão de bindless do Bevy; expõe `#[material(bindless = Auto \| Off)]` |
| Escopo enorme | Alto | Fases com demos; a Fase 1 sozinha já é publicável |

---

## 21. Decisões em aberto

1. **Nome:** Prism? Outro?
2. **Política de versões:** suportar só a versão estável mais recente do Bevy (recomendado) ou manter duas?
3. **Kernel:** asset, componente ou ambos? (Recomendação: definição = derive/asset; execução = componente.)
4. **Inspector:** Feathers (recomendado) ou egui?
5. **Formato:** `.mat.ron` agora e migrar para BSN quando o loader `.bsn` sair?
6. **Bindings gerados (§5.3):** sempre ou opt-in?
7. **Estratégia:** crate do ecossistema primeiro e upstream depois (recomendado).

---

## 22. Próximos passos sugeridos

1. ~~Fechar as decisões e fazer os spikes da Fase 0~~ ✅ (ver `docs/phase-0.md` e `docs/decisions.md`).
2. Começar a Fase 1 (`bd ready`) com a demo de boids como meta.

---

## 23. Fontes (base 0.20)

- [Bevy 0.20 (notas de lançamento)](https://bevy.org/news/bevy-0-20/): WESL nativo, mesh shaders, sprite materials, 2D material extension, Solari, weak ordering.
- [Guia de migração 0.19 → 0.20](https://bevy.org/learn/migration-guides/0-19-to-0-20/): `.wesl`, `import ...;`, `@if`, `constants::`, caminhos `bevy_pbr::render::*`, `ShaderBuffer` com bytemuck, `BindGroupBuilder`, `enable_oit`, `SpriteMeshMaterial`, `bevy_extract`, `chain_weak`, `shuffle_seed`, `MeshTag::new`.
- [Bevy 0.19 (notas de lançamento)](https://bevy.org/news/bevy-0-19/): render graph → sistemas, render recovery, partial bindless.
- [Guia de migração 0.18 → 0.19](https://bevy.org/learn/migration-guides/0-18-to-0-19/): `Core3dSystems`, `RenderContext` como SystemParam, `bevy_material`, `ShaderStorageBuffer` → `ShaderBuffer`, `FullscreenMaterial::schedule_configs`, `GltfMaterial`.
- [Bevy 0.18 (notas de lançamento)](https://bevy.org/news/bevy-0-18/): `FullscreenMaterial`.
- [Guia de migração 0.17 → 0.18](https://bevy.org/learn/migration-guides/0-17-to-0-18/): `BindGroupLayoutDescriptor` em pipelines, `enable_prepass`/`enable_shadows`, draw functions por fase.
