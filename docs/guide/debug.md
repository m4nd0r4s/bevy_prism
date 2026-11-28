# Debug nos shaders: `watch`, inspetores de pixel e de thread, modos e NaN

Este guia mostra como ver, de dentro de um material ou kernel, os valores que o shader calculou. Ele cobre o `debug::watch_*`, o inspetor de pixel, o inspetor de thread, os modos de visualização e o detector de NaN/Inf. O desenho e os desvios ficam em [`docs/phase-4-design.md`](../phase-4-design.md) (§4 e "Desvios (Leva 3)").

> Base: Bevy **0.20.1** e Prism 0.4.0 (Fase 4). Aqui tudo é lido pelos recursos `DebugSelection`, `DebugSettings` e `DebugReports`, pelo log e por teclas. Com a feature `inspector` (leva 4), a barra Debug e os painéis mostram o mesmo: ver o [guia do inspector](inspector.md).

Este guia supõe o [guia de materiais](materials.md) e o [compute avançado](advanced-compute.md).

## 1. Ligar: a feature `debug`

O debug é opt-in (decisão P3): ligue a feature `debug` do `bevy_prism`.

```toml
[dependencies]
bevy_prism = { path = "…", features = ["debug"] }
```

```sh
cargo run -p bevy_prism --example boids --features debug
```

| | Sem a feature | Com a feature, nada escolhido | Com a feature, algo escolhido |
|---|---|---|---|
| Layout do material | igual ao de antes | + `@group(3) @binding(127)` (storage, só fragment) | idem |
| Shader do material | igual ao de antes | igual ao de antes | variante de debug (defs `PRISM_DEBUG*`) no fragment do main pass e do G-buffer |
| Kernels | igual ao de antes | igual ao de antes | só o job escolhido ganha o `@group(3)` |
| CPU por frame | nada | uma comparação | reescreve o buffer de debug (11 KB) e lê de volta |

`import bevy_prism::debug;` compila sempre. Sem a variante de debug, as funções são no-op e o código do usuário não muda entre debug e release.

Ligar ou desligar a variante (escolher um pixel, trocar de modo, ligar o detector) re-especializa os materiais Prism uma vez. No Mac isso é um engasgo de um frame.

## 2. `debug::watch_*`

WGSL não tem sobrecarga, então há uma função por tipo: `watch_f32`, `watch_vec2`, `watch_vec3`, `watch_vec4`, `watch_u32` e `watch_i32`. O primeiro argumento é o slot (0–15).

```wesl
import bevy_prism::debug;

// material: o template já marcou o fragmento do pixel escolhido
fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    // ...
    if debug::is_selected() {
        debug::watch_vec3(0u, in.world_normal);
        debug::watch_f32(1u, s.roughness);
    }
    return s;
}

// kernel: a thread se marca com o próprio gid
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if debug::select_thread(gid) {
        debug::watch_vec2(0u, velocity);
    }
    debug::watch_f32(1u, dist);   // fora do if: só grava na thread escolhida
}
```

Os nomes dos slots e o log ficam no componente `DebugWatch`. Ponha-o na entidade do job (inspetor de thread) ou da câmera (inspetor de pixel):

```rust
use bevy_prism::debug::{DebugWatch, DebugSelection};

commands.entity(job).insert(DebugWatch::labels(["velocity", "dist"]).log());
// log: "prism_debug: thread [10, 0, 0]: velocity = (75.1, -20.6), dist = 3"
```

O log só sai quando os valores mudam.

## 3. Inspetor de pixel

```rust
commands.insert_resource(DebugSelection::Pixel { camera, pos: UVec2::new(640, 360) });

fn show(reports: Res<DebugReports>) {
    let Some(p) = &reports.pixel else { return };
    if let Some(r) = p.visible_record() {
        info!("{:?} base_color {} roughness {} lit {:?}", r.material_name,
              r.surface.base_color, r.surface.roughness, r.lit);
    }
}
```

- `pos` é o pixel **físico** no alvo da câmera. O shader compara também o viewport da view, então duas câmeras em tela dividida não se misturam.
- Cada fragmento que cai no pixel vira um `PixelRecord` (até 16). O registro tem o `SurfaceInput` (posição, normal, UVs, `instance_index`, `tag`, ...), o `Surface` devolvido pelo `surface()`, os `N`/`V`/oclusão que a luz usou, a cor iluminada (`lit`), a cor final (`out`) e os `watch` daquele fragmento.
- `records` vem ordenado do mais perto (maior z, Z invertido) para o mais longe. `visible` aponta o primeiro completo e opaco. Fragmentos escondidos também aparecem: isso mostra o overdraw.
- `complete = false` quer dizer que o fragmento foi descartado (alpha mask) depois do `surface()`.
- **Deferred:** o registro vem do G-buffer, e `lit` e `out` são `None`. A luz sai no pass do Bevy.
- **`GpuInstances`:** o mesmo registro; `input.instance_index` é a instância do desenho.
- **`DynamicSurfaceMaterial`:** também é registrado (o nome do registro é o da definição).
- Materiais que não são do Prism (`StandardMaterial`) não aparecem.

O relatório chega 2–3 frames depois do pedido (é um readback).

## 4. Inspetor de thread

```rust
commands.insert_resource(DebugSelection::Thread { job, gid: UVec3::new(10, 0, 0) });
```

- Só o job escolhido roda a variante de debug, com o buffer no `@group(3)`. Os outros não mudam.
- `reports.thread` traz os `watch` da thread e `hits` (quantas invocações se reconheceram; 1 no caso normal, 0 se o kernel não chama `select_thread`).
- **Bindings lidos sem instrumentar o shader:** cada `var<storage>` do `@group(0)` do job é lido inteiro, e o elemento `linear(gid)` aparece em `ThreadBinding` com `before` (leitura do frame anterior) e `after` (deste frame). O índice padrão é `gid.x + gid.y * largura + gid.z * largura * altura`, com largura/altura do dispatch em threads; troque com `DebugWatch::index(|gid| ..)`.
- `ThreadBinding::read::<T>(b.after.as_ref())` devolve o elemento como um `T` (`#[gpu_type]`).
- Vale para kernels tipados (`#[derive(Kernel)]`) e para `ComputeJob`. Passos de `ComputeSequence`/`GpuCommands` ainda não entram (prism-0cz.21).

O exemplo `boids` com `--features debug` acompanha a thread 10 do passo `Simulate`: vizinhos e vetor para o centro no log, e o PASS exige o relatório.

## 5. Modos de visualização

```rust
commands.insert_resource(DebugSettings { view: DebugView::Roughness, ..default() });
```

| Modo | Saída (só materiais Prism; o resto desenha normal) |
|---|---|
| `Lit` | normal |
| `BaseColor`, `Normal` (mundo, `N*0.5+0.5`), `Roughness`, `Metallic`, `Occlusion`, `Emissive`, `Alpha` | o canal do `Surface`, sem luz |
| `MaterialId`, `VariantId` | cor por hash do id do material (por tipo) / da chave de variante |
| `Overdraw` | aditivo, 0,1 por fragmento, sem teste de profundidade |
| `NanInf` | magenta onde há NaN/Inf; o resto em cinza |
| `Complexity` (12) | cor pelo tamanho do WGSL composto do fragment da variante: azul ≤ 32 KB, vermelho ≥ 256 KB (escala log2); cinza escuro até a medida chegar |

O `Complexity` mede no main world: no modo, cada pipeline `prism_material_*_main` novo tem o fragment composto na CPU com os defs da variante, e o tamanho vai para `prism_debug::complexity`. O `specialize` lê a tabela; uma medida nova re-especializa os materiais uma vez, então o primeiro frame no modo sai cinza e o seguinte já colorido. Um material típico fica perto de 75 KB (ciano); bibliotecas e variantes grandes puxam para o amarelo e o vermelho.

Os modos valem no forward (main pass). No deferred, a cor ainda sai iluminada (prism-0cz.19). Profundidade, normais da view e motion vectors serão do overlay do `bevy_dev_tools` na leva 4 (prism-sjr.31).

## 6. Detector de NaN/Inf

```rust
commands.insert_resource(DebugSettings { nan_detector: true, ..default() });

fn nan(reports: Res<DebugReports>) {
    if let Some(n) = &reports.nan && n.count > 0 {
        warn!("{} fragmentos com NaN/Inf, o primeiro em {:?}", n.count, n.first);
    }
}
```

- O teste é pelos bits do expoente (`(bitcast<u32>(x) & 0x7f800000u) == 0x7f800000u`), que o compilador não dobra como dobraria `x != x`.
- Ele olha os campos do `Surface`, a cor iluminada e a saída de cada fragmento de material Prism. `count` conta fragmentos: com sobreposição, um pixel pode contar mais de uma vez.
- `first` é o primeiro pixel (menor y, depois menor x).
- O modo `NanInf` liga o detector sozinho.
- Um NaN no `Surface` nem sempre chega à cor: o PBR do Bevy limita a rugosidade, então um `roughness = NaN` pode sair com uma cor finita. Por isso o detector olha o `Surface` também.

## 7. Teclas e comandos

| Tecla | Efeito |
|---|---|
| `F5` | próximo modo de visualização |
| `F6` | liga/desliga o detector de NaN |
| `F7` | escolhe no inspetor de pixel o primeiro pixel com NaN (o registro mostra `surface.bad_fields()`) |

As teclas mandam `DebugCommand` (`ViewMode`, `NanDetector`, `SelectFirstNan`, `SelectPixel`, `SelectThread`, `ClearSelection`). Testes e o inspector usam a mesma mensagem.

Roteiro para achar um NaN: ligue o `F6`; se `reports.nan.count > 0`, aperte `F7`; o `reports.pixel` passa a ser o do primeiro NaN, e `visible_record().surface.bad_fields()` diz qual campo do `Surface` estourou.

O exemplo `material_lab` (feature `inspector`) faz esse roteiro numa `lava` com um `sqrt` de negativo plantado: o `F6` acusa os fragmentos, o `F7` leva ao primeiro, e a barra Debug mostra `emissive`. Ver o [guia do inspector](inspector.md#6-a-demo-material_lab).

## 8. Limites e custo

- **R5:** o buffer de debug ocupa um storage buffer do fragment em todo material Prism. Se o material já está no limite por estágio, o pipeline é recusado com a lista dos bindings e a dica "desligue a feature `debug` ou reduza os `#[storage]`".
- O id de material é por tipo (o nome), não por asset (prism-0cz.20).
- Os espelhos internos do debug são `CpuMirror<DebugWord>`, então não aparecem numa consulta `Single<&CpuMirror<u32>>`.

## 9. Testes

| Teste | O quê |
|---|---|
| `prism_material --features debug --test debug_inspector` | `watch`, campos do pixel, dois quads, deferred |
| `prism_material --test debug_binding` (com e sem a feature) | sem a feature, nada de debug no layout nem no shader |
| `prism_material --features debug --test debug_views` | goldens dos modos (inclusive `Complexity`), NaN num quadrante, F5/F6/F7 |
| `prism_compute --test debug_thread` (com e sem a feature) | `ComputeJob` em debug; sem a feature, nada de `@group(3)` |
| `bevy_prism --features debug --test thread_inspector_boids` | inspetor de thread no boids |
| `prism_instances --features debug --test debug_instanced` | pixel no caminho instanciado |
| `prism_asset --features debug --test debug_dynamic` | pixel num material dinâmico |
