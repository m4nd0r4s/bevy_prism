# Desempenho do exemplo `grass` (1M lâminas)

Medições do exemplo [`grass.rs`](../../crates/bevy_prism/examples/grass.rs) (prism-aov.17; escala 1× no prism-aov.32).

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
