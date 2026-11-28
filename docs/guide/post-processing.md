# Pós-processamento: `PostProcessMaterial`

Um efeito de pós no Prism é um **componente da câmera** com um módulo WESL que escreve `fn post(in: PostInput) -> vec4<f32>`. O derive gera os bindings (como nos surface materials) e o Prism roda o efeito no estágio pedido, em câmeras 3D e 2D, lendo a depth, as normais e o movimento do prepass quando o efeito pede. Os exemplos são o [`post_effects.rs`](../../crates/bevy_prism/examples/post_effects.rs) (contorno + vinheta), a demo [`toon_scene.rs`](../../crates/bevy_prism/examples/toon_scene.rs) e o pós 2D da demo [`sprite_game.rs`](../../crates/bevy_prism/examples/sprite_game.rs).

| `post_effects`: `Outline` (depth + normal) e vinheta | `sprite_game`: linhas de varredura numa `Camera2d` |
|---|---|
| ![post_effects](../img/phase-5/post_effects.png) | ![sprite_game](../img/phase-5/sprite_game.png) |

> Base: Bevy **0.20.1** e Prism 0.5.0 (Fase 5). Desenho e desvios em [`docs/phase-5-design.md`](../phase-5-design.md) §3 e "Desvios (Leva 3)".

## 1. Um efeito

```rust
#[derive(PostProcessMaterial, Component, Clone)]
#[post(shader = "post/outline.wesl", stage = BeforeTonemap, reads(depth, normal))]
struct Outline {
    #[param] color: LinearRgba,
    #[param(range = 0.5..=4.0)] thickness: f32,
    #[param] depth_threshold: f32,
    #[param] normal_threshold: f32,
}

app.add_post_process_material::<Outline>();
commands.spawn((
    Camera3d::default(),
    DepthPrepass, NormalPrepass, Msaa::Off,      // o que reads(..) pede
    Outline { color: LinearRgba::BLACK, thickness: 1.5, depth_threshold: 0.04, normal_threshold: 0.6 },
));
```

```wesl
// assets/post/outline.wesl
import bevy_prism::post::PostInput;
import bevy_prism::scene;
import prism_generated::outline::params;

fn post(in: PostInput) -> vec4<f32> {
    let f = in.frag_coord;
    let d = scene::depth_linear(f);
    let n = scene::normal(f);
    var edge = false;
    let offsets = array<vec2<f32>, 4>(vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0));
    for (var i = 0; i < 4; i++) {
        let p = vec4<f32>(clamp(f.xy + offsets[i] * params.thickness, vec2(0.5), in.size - 0.5), f.zw);
        if abs(scene::depth_linear(p) - d) > params.depth_threshold * d { edge = true; }
        if dot(scene::normal(p), n) < params.normal_threshold { edge = true; }
    }
    return select(in.color, params.color, edge);
}
```

O `PostInput` traz `uv`, `frag_coord`, `size` (o tamanho do alvo em pixels), `time` e `color` (a imagem antes deste efeito, no pixel). `bevy_prism::post::{sample_source(uv), load_source(p)}` leem a origem em outros pontos (blur, distorção). O `bevy_prism::scene` ([materiais](materials.md) §10) funciona igual no pós: `depth_linear`, `normal`, `motion`, `world_position`, `color(uv)` (= a origem) e os eixos da câmera.

## 2. Atributos

| `#[post(..)]` | |
|---|---|
| `shader = "..."` | o módulo do usuário |
| `stage = Early \| BeforeTonemap \| AfterTonemap` | `Early` (antes da pilha de efeitos do Bevy), `BeforeTonemap` (padrão; cor em HDR linear) ou `AfterTonemap` (cor já no espaço de saída) |
| `core = "3d" \| "2d" \| "both"` | em que câmeras o efeito roda (padrão `3d`) |
| `reads(depth, normal, motion)` | texturas do prepass que o efeito lê |
| `order = N` | ordem padrão do tipo entre os efeitos Prism do mesmo estágio |
| `name = "..."` | o nome do módulo gerado (`prism_generated::<nome>`) e do label do pipeline |

Campos: `#[param]` (uniform `params`), `#[texture]` (com `Option<Handle<Image>>` e o def `HAS_<CAMPO>`), `#[variant]` (defs, outro pipeline), `#[weight]` (`f32`, mistura com a imagem de entrada: 0 = sem efeito, 1 = o efeito inteiro) e `#[order]` (`i32`, a ordem desta instância). Mudar um `#[param]` não cria pipeline (o exemplo `post_effects` confere com o `PostPipelineCount`).

**`PostWeight(f32)`** na câmera multiplica o peso de todos os efeitos Prism dela: `PostWeight(0.0)` desliga o pós (o efeito nem entra na pilha). As demos ligam e desligam o pós com ele, e os roteiros usam a captura com peso 0 como controle.

## 3. `reads(..)`, prepass e MSAA

- `reads(depth)` lê a depth **do prepass** (`DepthPrepass`), não a do main pass; `reads(normal)` e `reads(motion)` pedem `NormalPrepass` e `MotionVectorPrepass`.
- Sem o prepass pedido, ou com `Msaa` ≠ `Off`, o efeito é **pulado** naquela câmera, com **um** aviso por (câmera, efeito, motivo) que diz o que falta. O frame segue normal. A variante multisampled é o prism-0cz.41.
- Efeitos sem `reads` rodam com MSAA (leem a imagem resolvida).

## 4. Pós 2D

Uma `Camera2d` não tem prepass: o efeito 2D não declara `reads`. O `sprite_game` põe linhas de varredura depois do tonemapping:

```rust
#[derive(PostProcessMaterial, Component, Clone)]
#[post(shader = "post/crt.wesl", stage = AfterTonemap, core = "2d")]
struct Crt {
    #[param] tint: LinearRgba,
    #[param] line_px: f32,
    #[param(range = 0.0..=1.0)] line_dark: f32,
}
commands.spawn((Camera2d, Msaa::Off, Crt { tint: LinearRgba::WHITE, line_px: 2.0, line_dark: 0.7 }));
```

```wesl
fn post(in: PostInput) -> vec4<f32> {
    let row = u32(in.frag_coord.y / params.line_px) % 2u;
    let k = select(1.0, params.line_dark, row == 1u);
    return vec4<f32>(in.color.rgb * k * params.tint.rgb, in.color.a);
}
```

O roteiro mede a razão de luminância entre as linhas escuras e as claras: 0,83–0,84 com o efeito e 1,00 com `PostWeight(0)`.

## 5. Limites da v0.5

- A ordem contra os efeitos do próprio Bevy no mesmo estágio (vinheta/aberração do `post_processing`, `depth_of_field`, FXAA/SMAA/CAS) não é garantida: os sistemas do Bevy são privados na 0.20.1 (prism-0cz.40).
- Sem `#[storage]` no pós (um histograma de um job, por exemplo) e sem a validação do módulo do usuário contra o layout gerado (prism-0cz.39).
- Sem painel no inspector e sem `.mat.ron` para efeitos (decisão P5 da Fase 5). A quarentena de material ainda não desliga um efeito com erro de GPU (prism-0cz.46).
- Os números (vinheta do usuário = `Vignette` do Bevy em 0/255, contorno com golden, peso e ordem) estão nos testes `crates/prism_material/tests/post_process.rs`.

## 6. Rodando

```sh
cargo run -p bevy_prism --example post_effects        # Espaço liga e desliga o pós
cargo run -p bevy_prism --example toon_scene
cargo run -p bevy_prism --features 2d --example sprite_game
PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example post_effects   # PASS/FAIL
```
