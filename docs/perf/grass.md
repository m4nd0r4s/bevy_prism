# Desempenho do exemplo `grass` (1M lâminas)

Medições do exemplo [`grass.rs`](../../crates/bevy_prism/examples/grass.rs) (prism-aov.17; escala 1× no prism-aov.32; sombras da grama e várias câmeras na v0.3.2, prism-aov.34).

## Configuração

- Apple M4 Pro (14 núcleos, 48 GB), macOS 15.7.7, Metal, Bevy 0.20.1, `--release`.
- Janela de 1280×720 lógicos (`resizable: false`), `PRISM_NO_VSYNC=1`, `PRISM_EXIT_AFTER=900` (900 frames; a média e os percentis descartam os primeiros 25 %). Com `PRISM_EXIT_AFTER` a verificação roda e para a câmera por ≈ 1,5 s; o p95 inclui esse trecho.
- 1M lâminas semeadas; ≈ 323–347 mil visíveis por frame depois do culling por câmera; sem sombra da grama (o caminho instanciado não projeta sombra, prism-aov.22); terreno com sombras.
- Escala da janela: `PRISM_SCALE_FACTOR=1` (1280×720 px) ou `PRISM_SCALE_FACTOR=2` (2560×1440 px, a escala nativa da tela Retina usada). O fator vem do `PrismExamplePlugin`, que imprime o tamanho real da janela na saída (`janela: 1280x720 lógicos, 1280x720 px (escala 1)`).

```sh
PRISM_SCALE_FACTOR=1 PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=900 cargo run --release -p bevy_prism --example grass
PRISM_SCALE_FACTOR=2 PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=900 cargo run --release -p bevy_prism --example grass
PRISM_GPU_TIMINGS=1 ...   # tempo de GPU dos nós do Prism (reset + culling + auditoria)
```

## v0.3.2 (2026-11-25): grama com sombra

O que mudou na cena: a grama projeta sombra (luz direcional, 4 cascatas até 40 m), com culling próprio em cada cascata (`RunInShadowViews`: mais 4 culls de 1M lâminas por frame e 4 auditorias), sete árvores e a luz mais alta.

**O fps não pôde ser medido.** A tela do Mac ficou bloqueada durante todo o trabalho, e com ela bloqueada a apresentação na janela fica em 60 Hz: todo exemplo dá 60,0 fps, até o `surface_basic`. Isso não depende da GPU:

| Escala | Pixels | fps (média) | p50 | p95 |
|---|---|---|---|---|
| 1× | 1280×720 | 60,0 / 60,0 | 16,64 / 16,60 ms | 19,3 / 19,1 ms |
| 2× | 2560×1440 | 60,0 / 60,0 | 16,66 / 16,64 ms | 18,3 / 18,5 ms |

(`PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=900`, duas execuções por escala, todas `PASS`.) Tentativas que não serviram: tirar a câmera de apresentação (nada vai para a janela) continua em 60 Hz; a "Device Utilization %" do `ioreg` marca ≈ 100 % até no `surface_basic`; o `RenderDiagnosticsPlugin` do Bevy só dá tempos de CPU neste Metal. A medição com a tela desbloqueada é uma pendência do marco (ver "Desvios (v0.3.2)" em `docs/fase-3-design.md`).

O que foi medido é o tempo de GPU do Prism (`PRISM_GPU_TIMINGS=1`, 1×, média por frame; com os timings ligados há um compute pass por dispatch):

| Modo | O que roda | GPU do Prism |
|---|---|---|
| `PRISM_GRASS_SHADOWS=off` | reset + culling e auditoria da câmera; grama sem sombra | 0,27 ms |
| `PRISM_GRASS_SHADOWS=camera` | o mesmo; as cascatas desenham a lista da câmera | 0,27 ms |
| padrão (`cascades`) | + culling e auditoria em cada uma das 4 cascatas | **1,16–1,20 ms** |
| `PRISM_GRASS_CAMERAS=2` | 2 câmeras + 4 cascatas de cada (10 views) | 3,65–3,72 ms |

- O culling por cascata custa ≈ 0,9 ms (≈ 0,22 ms por cascata para 1M lâminas). A escala não muda o compute (1,20 ms a 1× e a 2×).
- Listas por frame: a câmera vê 321–345 mil lâminas; as cascatas, 127–440 mil (LOD de sombra pela distância à câmera); 0 lâminas sem lugar na lista (`CAP` = 520 mil por view).
- Não medido: o custo de desenho das cascatas (vértices das lâminas nas 4 sombras), que só aparece no fps.

## Resultados (2026-11-25, v0.3.1)

Três execuções por escala, intercaladas (1×, 2×, 1×, 2×, 1×, 2×), load average ≈ 6–8 (outras compilações na máquina). Todas imprimiram `PASS`.

| Escala | Pixels | fps (média) | Tempo de frame médio | p50 | p95 |
|---|---|---|---|---|---|
| 1× | 1280×720 | **165,8 / 160,4 / 164,9** | 6,03 / 6,23 / 6,06 ms | 5,47 / 5,45 / 5,49 ms | 14,6 ms |
| 2× | 2560×1440 | **121,8 / 123,3 / 122,5** | 8,21 / 8,11 / 8,16 ms | 5,97 / 5,94 / 5,99 ms | 16,8 ms |

- GPU do Prism (reset + culling + auditoria, `PRISM_GPU_TIMINGS=1`, 1×): **0,41 ms** de média por frame (p50 0,35 ms).
- A diferença entre as escalas (≈ 2 ms/frame) é o custo por pixel do desenho das lâminas e do terreno (4× mais pixels). O compute não depende da resolução.
- A medição da v0.3.0 (só 2×: 111,6 e 120,7 fps) é compatível com a de agora (122–123 fps).
- O critério do prism-aov.17 ("1M a 60 fps") vale com folga nas duas escalas.
