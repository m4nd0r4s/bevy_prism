# Inspector: painéis, overlay de erros e o modelo sem UI

Este guia mostra como abrir o inspector do Prism num jogo, o que cada painel faz, como editar e salvar um material ao vivo, e como usar o mesmo modelo em testes, sem UI. O desenho e os desvios ficam em [`docs/phase-4-design.md`](../phase-4-design.md) (§5 e "Desvios (Leva 4)").

> Base: Bevy **0.20.1** e Prism 0.4.0 (Fase 4). A UI usa o Feathers do Bevy, que ainda é novo; o modelo (`prism_inspector_core`) não depende dele.

Este guia supõe o [guia de materiais](materials.md) e o [guia de debug](debug.md).

![O painel Materials no exemplo grass](../img/phase-4/inspector_materials.jpg)

## 1. Ligar: a feature `inspector`

```toml
[dependencies]
bevy_prism = { path = "…", features = ["inspector"] }
```

```sh
cargo run -p bevy_prism --example grass --features inspector
```

A feature puxa `bevy/ui` e `bevy/bevy_feathers` e liga também `debug` e `assets`. Com ela, o `PrismPlugins` já inclui o `InspectorPlugin`: não há nada a registrar.

| Tecla | Efeito |
|---|---|
| `F12` | mostra/esconde o inspector |
| `F5` | próximo modo de visualização (os do Prism, depois os do overlay do `bevy_dev_tools`, e volta ao `Lit`) |
| `F6` | liga/desliga o detector de NaN/Inf |
| `F7` | leva o inspetor de pixel ao primeiro NaN |
| clique na cena | inspetor de pixel no pixel clicado (cliques sobre a UI não contam) |

`PRISM_INSPECTOR=1` abre o inspector no começo; `PRISM_INSPECTOR=Buffers` (ou outro painel) abre direto nele.

**Custo.** Fechado, o inspector só coleta erros (para o overlay). Aberto, no `grass` em release, o tempo de CPU do main world vai de 1,5 ms para 2,2–2,4 ms por frame. Os timings de GPU por job ficam ligados enquanto ele está aberto, o que custa um compute pass por dispatch.

## 2. Os painéis

### Materials

O painel lista os materiais tipados, os dinâmicos e os `StandardMaterial` do Bevy. Cada linha mostra o tipo e o arquivo; um `*` marca edições não salvas.

Para o material escolhido, cada campo tem um widget pelo tipo:

| Tipo | Widget |
|---|---|
| `f32` com faixa (`#[param(range = a..=b)]`) | slider |
| `f32` sem faixa | campo numérico |
| cor | quatro sliders R/G/B/A |
| `vec2/3/4` | `vec_input` (campos x/y/z/w) |
| `bool` | checkbox |
| textura | o caminho (só leitura) |

Ao lado de cada campo aparece a origem do valor: `arquivo`, `herdado de <pai>`, `padrão` ou `código`. O botão "herdar" volta o campo ao valor do pai, ou ao `Default` do tipo.

**Save.**
- Num material que veio de um `.mat.ron`, o botão usa o save-back: só as linhas que mudaram são reescritas, e os comentários ficam ([guia de materiais](materials.md)).
- Num material criado em código, o botão vira "Salvar como `materials/<nome>_inspector.mat.ron`" (decisão P2). O arquivo novo tem todos os campos e o `type:`.
- O `StandardMaterial` é editável, mas não tem save.

A seção "pipelines" mostra os passes `prism_material_<nome>_*` e o estado de cada um.

### Compute

O painel lista os jobs com o estado (`ok`, `pendente`, `pausado`, `quarentena`, `erro`), o estágio e o tempo médio de GPU. Para o job escolhido, ele mostra:
- o gráfico dos últimos 120 tempos;
- Pausar, Continuar e "1 frame" (roda uma vez os jobs pausados pelo inspector);
- o inspetor de thread: escolha o `gid.x` e clique em "Inspecionar thread". O relatório mostra os `watch_*` e os elementos lidos antes e depois do dispatch, campo a campo quando o elemento é um struct.

![Compute](../img/phase-4/inspector_compute.jpg)

### Buffers

O painel lista os buffers de storage, com o tipo do elemento, o número de elementos e os jobs que os usam. O buffer escolhido aparece numa tabela por campo, com colunas pela declaração WGSL do `GpuType`.

A tabela é virtual: só as linhas visíveis existem, e só elas são lidas da GPU (uma leitura de faixa). Ela navega as 1M lâminas do `grass` sem custo visível; use a roda do mouse. Abaixo da tabela ficam a contagem de NaN/Inf nas linhas lidas e um gráfico de barras do primeiro campo `f32`.

![Buffers](../img/phase-4/inspector_buffers.jpg)

### Textures

O painel lista as `Image` vivas e mostra a escolhida com canais (R/G/B/A), mip e exposição. Com o cursor sobre a imagem, ele mostra o valor do texel. Esse valor sai da cópia na CPU. Uma textura que só existe na GPU mostra "só GPU". Um alvo de render ou de storage também, porque a cópia na CPU dele é só o preenchimento inicial. O visualizador aceita só texturas 2D filtráveis (`Rgba8`, `Bgra8`, `Rgba16Float`, `R8`, `Rg8`).

Com o A marcado, o alfa compõe a cor sobre um xadrez: onde o alfa é 0 só se vê o xadrez. Desmarque o A para ignorar o alfa e ver o RGB opaco.

Toda app com texto tem páginas de atlas de fonte (`FontAtlasSet` do Bevy, 512×512 `Rgba8UnormSrgb`). Elas aparecem na lista com "(fonte)". Uma página dessas tem glifos brancos com a cobertura no alfa, e o resto é transparente. No visualizador ela fica quase toda xadrez, com glifos minúsculos num canto. Por isso a textura escolhida de início é a primeira 2D que não é atlas.

![Textures: a imagem offscreen da cena no grass](../img/phase-4/inspector_textures.jpg)

### Graph

O painel mostra o DAG do `prism_graph` na ordem final: jobs, sistemas de render e materiais consumidores, com o estágio (`*` = inferido) e as arestas (RAW/WAR/WAW). Arraste para mover a vista e use a roda para aproximar.

![Graph](../img/phase-4/inspector_graph.jpg)

### Errors

O painel lista os erros com origem, dono e contagem:

| Origem | De onde vem |
|---|---|
| shader | o portão e a validação (arquivo:linha:coluna) |
| pipeline | pipelines em `Err` no `PipelineCache` |
| GPU | erros do wgpu entregues ao handler do Prism |
| job | `JobStatus::Error` |

"Abrir …" chama o editor: `$PRISM_EDITOR`, com `{file}`, `{line}` e `{col}`. O padrão é `code -g {file}:{line}:{col}`.

### Barra Debug

A barra mostra o modo atual e tem os botões Modo, NaN, "1º NaN" e "×", que limpa a seleção. Ela também resume o inspetor de pixel: o número de fragmentos e, para o fragmento visível, o material, a instância, `base_color`, `roughness` e `lit`.

![Pixel](../img/phase-4/inspector_pixel.jpg)

## 3. Overlay de erros

Com o inspector fechado, um erro novo aparece como aviso no canto superior esquerdo:
- cada aviso mostra o dono, `arquivo:linha`, a mensagem e a contagem;
- a pilha guarda até 5 avisos, e cada um some 10 s depois da última ocorrência;
- clicar num aviso abre o painel Errors nesse erro.

Exemplo: salve um `.wesl` inválido com o jogo rodando. O portão rejeita a fonte, o material continua com a última fonte boa, e o aviso diz onde está o erro.

![Overlay](../img/phase-4/inspector_error_overlay.jpg)

**Quarentena.** Com a feature `debug`, um erro de validação da GPU com dono é tratado assim:
- o handler devolve `Ignore`, então o app não fecha;
- o job ganha `Paused` + `Quarantined` e `JobStatus::Error("quarentena: …")`;
- "Continuar", no painel Compute, tira a quarentena.

Sem dono, vale a política de recover da Fase 2. O dono sai do label `prism_kernel_*` na mensagem do wgpu e, sem label (o wgpu 30 não os põe nos erros de dispatch), dos workgroups do dispatch que o Prism gravou.

## 4. O modelo sem UI (testes, ferramentas)

O `prism_inspector_core` é o mesmo modelo que a UI lê, sem Feathers e sem janela:

```rust
use bevy::prelude::*;
use bevy_prism::inspector_core::*;

fn bump(inspector: Inspector, mut out: MessageWriter<InspectorCommand>) {
    for m in inspector.materials().filter(|m| m.name == "rock") {
        if let Some(p) = m.field("moss_amount") {
            println!("{} = {:?} ({:?})", p.name, p.value, p.source);
        }
        out.write(InspectorCommand::SetParam {
            material: m.id,
            name: "moss_amount".into(),
            value: 0.8f32.into(),
        });
        out.write(InspectorCommand::Save { material: m.id });
    }
}
```

- `InspectorEnabled(true)` atualiza o modelo todo frame (no `Last`). Num teste, `refresh_now(world)` atualiza na hora.
- Os comandos são aplicados no `Update`. Trocar o material de uma entidade (`AssignMaterial`) também acontece lá, antes de o Bevy decidir a especialização (prism-sjr.24). De outro schedule, use `MaterialSwaps::queue`.
- `ReadBuffer { buffer, rows }` lê só uma faixa de elementos e mantém a leitura todo frame (`StopReadBuffer` para). `layout::format_field` formata um campo.
- Os erros ficam no `ErrorLog`, que é coletado mesmo com o inspector fechado.

## 5. Roteiro de checagem (`PRISM_INSPECTOR_CHECK`)

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_EXIT_AFTER=640 PRISM_INSPECTOR_CHECK=1 \
  cargo run -p bevy_prism --features inspector --example grass
```

Depois das capturas normais do `grass`, o roteiro:
1. abre os seis painéis e confere que foram populados;
2. manda um `ValueChange` real ao slider R da cor `tip` e confere que os pixels mudam;
3. rola a tabela das 1M lâminas;
4. seleciona um pixel sobre a grama;
5. com o inspector fechado, injeta um `grass.wesl` inválido e confere o overlay e a grama visível.

O resultado entra no `PASS`/`FAIL` do exemplo. `PRISM_INSPECTOR_SHOTS=<pasta>` grava um PNG de cada painel. Esse PNG sai da imagem de apresentação, com a cena e a UI, e funciona com a tela bloqueada.

## 6. A demo `material_lab`

O exemplo `material_lab` junta a Fase 4 numa cena: uma rocha de `.mat.ron`, o `rocks.glb` com os materiais remapeados e uma lava dinâmica com um NaN plantado.

```sh
BEVY_ASSET_ROOT=crates/bevy_prism cargo run -p bevy_prism --example material_lab --features inspector
```

1. **Editar e salvar.** O inspector abre em Materials com a `rock` (`materials/lab/rock.mat.ron`). Mova o slider `moss_amount`: o musgo muda no frame seguinte. O **Save** grava o arquivo mudando só a linha do campo; os comentários ficam.
2. **glTF.** O `models/rocks.glb` entra com as regras de `models/gltf_material_map.ron`: os materiais `rock_a`/`rock_b` viram `Rock` com o albedo tirado da textura base do glTF; o `grass` fica com o `StandardMaterial`. A lista do painel mostra os dois `Rock` derivados como "(código)". A cena já começa remapeada; na captura 4 o painel mostra o `Rock` do `rock_a`, com o albedo `textures/moss.png` tirado do glTF.
3. **NaN.** `F6` liga o detector (a barra Debug mostra a contagem), `F7` leva o inspetor de pixel ao primeiro NaN e a barra mostra `NaN/Inf no Surface: emissive`. Escolha a `lava` na lista e desmarque `broken`: o detector volta a 0.

| Slider | Save (1 linha) | glTF remapeado |
|---|---|---|
| ![slider](../img/phase-4/material_lab_2_slider.jpg) | ![save](../img/phase-4/material_lab_3_saved.jpg) | ![glTF](../img/phase-4/material_lab_4_gltf.jpg) |

| F6 + modo NanInf | F7: o campo com NaN | `broken` desligada |
|---|---|---|
| ![nan](../img/phase-4/material_lab_5_nan.jpg) | ![pixel](../img/phase-4/material_lab_6_pixel.jpg) | ![fixed](../img/phase-4/material_lab_7_fixed.jpg) |

![A barra Debug no primeiro NaN](../img/phase-4/material_lab_6_pixel_bar.jpg)

Com `PRISM_EXIT_AFTER`, o exemplo faz a mesma sequência por código, com os eventos reais dos widgets (`ValueChange` no slider e no checkbox, `Activate` no Save) e das teclas (`KeyboardInput` F6/F7), e imprime `PASS`/`FAIL`/`SKIP`:

```sh
BEVY_ASSET_ROOT=crates/bevy_prism PRISM_EXIT_AFTER=600 PRISM_INSPECTOR_SHOTS=/tmp/lab \
  cargo run -p bevy_prism --example material_lab --features inspector
```

Ele confere que o arquivo salvo tem uma linha alterada e os mesmos comentários, que recarregar o arquivo dá o mesmo frame da edição (0 bytes de diferença, com um controle), o remapeamento e o albedo de cada rocha do glTF, o campo `emissive` no primeiro NaN e o detector em 0 depois da correção. Para não mexer no arquivo versionado, o roteiro trabalha numa cópia (`rock_check.mat.ron`, apagada no fim).

## 7. Limites (v0.4)

- O preview do material (esfera num `ViewportNode`) não existe; o material é visto na própria cena.
- Variantes enum e `blend` aparecem só como texto. O "salvar como" usa um caminho fixo (`materials/<nome>_inspector.mat.ron`), sem diálogo (prism-0cz.25).
- O `*` (não salvo) só sai com o Save, não com um reload do arquivo (prism-0cz.28).
- A textura sob o cursor só é lida da cópia na CPU. Um alvo de render mostra "só GPU" (prism-0cz.24).
- O overlay de erros é só sobre o Feathers (decisão P4). Com só a feature `debug`, os erros vão para o log.
