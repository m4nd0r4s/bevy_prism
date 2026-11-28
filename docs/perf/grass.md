# Desempenho do exemplo `grass` (1M lâminas)

Medições do exemplo [`grass.rs`](../../crates/bevy_prism/examples/grass.rs) (prism-aov.17; escala 1× no prism-aov.32; sombras da grama e várias câmeras na v0.3.2, prism-aov.34).

## Configuração

- Apple M4 Pro (14 núcleos, 48 GB), macOS 15.7.7, Metal, Bevy 0.20.1, `--release`.
- Janela de 1280×720 lógicos (`resizable: false`), `PRISM_NO_VSYNC=1`, `PRISM_EXIT_AFTER=900` (900 frames; a média e os percentis descartam os primeiros 25 %). Com `PRISM_EXIT_AFTER` a verificação roda e para a câmera por ≈ 1,5 s; o p95 inclui esse trecho.
- 1M lâminas semeadas; ≈ 321–347 mil visíveis por frame depois do culling por câmera. Até a v0.3.1, sem sombra da grama (o caminho instanciado não projetava sombra, prism-aov.22); na v0.3.2 a grama projeta sombra (`PRISM_GRASS_SHADOWS=cascades|camera|off`).
- Escala da janela: `PRISM_SCALE_FACTOR=1` (1280×720 px) ou `PRISM_SCALE_FACTOR=2` (2560×1440 px, a escala nativa da tela Retina usada). O fator vem do `PrismExamplePlugin`, que imprime o tamanho real da janela na saída (`janela: 1280x720 lógicos, 1280x720 px (escala 1)`).

```sh
PRISM_SCALE_FACTOR=1 PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=900 cargo run --release -p bevy_prism --example grass
PRISM_SCALE_FACTOR=2 PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=900 cargo run --release -p bevy_prism --example grass
PRISM_GPU_TIMINGS=1 ...   # tempo de GPU dos nós do Prism (reset + culling + auditoria)
PRISM_CAPTURE=window ...   # a câmera na janela (sem a imagem offscreen e a câmera de apresentação da checagem)
MTL_HUD_ENABLED=1 MTL_HUD_LOG_ENABLED=1 ...   # HUD do Metal; o log (stderr) traz, por frame, o intervalo de apresentação e o tempo de GPU
cargo run --release -p bevy_prism --example grass --features bevy/trace_chrome   # trace por sistema (TRACE_CHROME=arquivo.json)
```

## v0.3.2 (2026-11-25): grama com sombra

O que mudou na cena: a grama projeta sombra (luz direcional, 4 cascatas até 40 m), com culling próprio em cada cascata (`RunInShadowViews`: mais 4 culls de 1M lâminas por frame e 4 auditorias), sete árvores e a luz mais alta.

Medido com a **tela desbloqueada** (prism-aov.42). A tela é de 120 Hz (ProMotion) e a janela é composta pelo macOS (o HUD do Metal mostra "Composited"). Todas as execuções abaixo imprimiram `PASS`.

### fps

`PRISM_NO_VSYNC=1`, 1280×720 lógicos. Uma execução de 900 frames e uma de 600 por célula (a de 600 com o HUD do Metal ligado), salvo as do autor.

**Modo de checagem padrão** (câmera numa imagem offscreen + câmera de apresentação na janela):

| Modo (`PRISM_GRASS_SHADOWS`) | 1× fps | 1× p50 | 2× fps | 2× p50 |
|---|---|---|---|---|
| `off` (grama sem sombra) | 135,6 / 134,3 | 5,6 ms | 87,2 / 92,1 | 6,9–7,0 ms |
| `camera` (lista da câmera nas cascatas) | 90,0 / 99,1 (autor: 85,1 / 83,7) | 8,4–8,6 ms | 85,8 / 87,1 (autor: 86,7 / 85,7) | 8,8 ms |
| `cascades` (padrão) | 95,6 / 99,2 (autor: 88,8 / 88,1) | 8,5–8,7 ms | 83,8 / 84,6 (autor: 83,2 / 83,5) | 8,9 ms |

**`PRISM_CAPTURE=window`** (a câmera desenha direto na janela, sem imagem offscreen nem câmera de apresentação):

| Modo | 1× fps | 1× p50 | 2× fps | 2× p50 |
|---|---|---|---|---|
| `off` | 162,1 / 158,5 | 5,4–5,5 ms | 122,2 / 120,0 | 5,9–6,0 ms |
| `camera` | 120,5 / 115,9 | 8,2–8,3 ms | 94,0 / 89,4 | 8,5–8,7 ms |
| `cascades` | 112,4 / 108,2 | 7,7–8,2 ms | 89,3 / 85,2 | 8,6–8,9 ms |

A grama sem sombra em `PRISM_CAPTURE=window` reproduz a v0.3.1 (160–166 fps a 1×, 122–123 a 2×). Ligar a sombra da grama custa ≈ 30 % a 1× (162 → 108–120 fps) e ≈ 25 % a 2× (122 → 85–94).

### O que limita o frame

1. **A GPU, por causa do desenho das lâminas nas cascatas.** Tempo de GPU por frame (HUD do Metal, `MTL_HUD_ENABLED=1 MTL_HUD_LOG_ENABLED=1`, p50 depois do aquecimento; é o intervalo dos command buffers do frame, então pode incluir sobreposição com o frame anterior; o formato do log não é documentado: tomamos a 2ª coluna de cada par por frame como o tempo de GPU, que fica perto do valor "GPU" do HUD na tela: 12,5 ms em `cascades` 1× rodando sem `PRISM_EXIT_AFTER`):

   | | `off` | `camera` | `cascades` |
   |---|---|---|---|
   | janela, 1× | 4,5 ms | 11,4 ms | 11,6 ms |
   | janela, 2× | 7,2 ms | 16,4 ms | 17,1 ms |
   | offscreen, 1× | 4,2 ms | 8,2 ms | 8,7 ms |
   | offscreen, 2× | 6,9 ms | 10,7 ms | 11,4 ms |

   O compute do Prism é só 0,3 ms (`off`, `camera`) ou 1,2–1,4 ms (`cascades`) disso (`PRISM_GPU_TIMINGS=1`). O resto do que a sombra acrescenta (≈ 4–7 ms) é desenhar as lâminas nos 4 shadow passes: ≈ 1M instâncias por frame em `cascades` (listas de 128–437 mil por cascata) e ≈ 1,35M em `camera` (a lista de ≈ 340 mil da câmera em cada uma das 4 cascatas). Esse custo não depende da resolução da janela.
2. **Não a CPU.** Trace por sistema (`--features bevy/trace_chrome`, `PRISM_CAPTURE=window`, 1×, média por frame): o main world leva 1,2 ms; o render world leva 7,8 ms em `cascades` (5,5 ms em `off`), dos quais **5,0 ms (2,8 ms em `off`) são o `prepare_windows` esperando a próxima drawable da swapchain**, ou seja, esperando a GPU e o compositor. O `render_system` (gravar e submeter os passes) leva 1,3 ms; os sistemas do Prism (`record_batch`, `exec_stage`) somam < 0,2 ms. Tirar 0,9 ms de compute (`camera`) não muda nada porque a CPU já está ociosa.
3. **A apresentação quantiza o tempo de frame.** Mesmo com `AutoNoVsync`, a janela composta só libera uma drawable no intervalo de 8,33 ms da tela: o HUD mostra intervalos de apresentação de 8,33, 16,67 e 25,00 ms exatos, e pares de frames somam múltiplos de 8,33 ms (3,0 + 13,7; 3,1 + 22,0). Um frame que passa de ≈ 8,3 ms de GPU espera o próximo intervalo; o fps médio vira uma mistura de frames de 1, 2 e 3 intervalos (por isso o p50 fica em ≈ 8,5 ms e o p95 em 17 ou 22 ms). Com isso, diferenças de 1–3 ms de GPU (1× contra 2×, `camera` contra `cascades`) mudam pouco o fps. **O fps não é uma medida linear do custo nesta máquina**: para comparar custos, usar o tempo de GPU.
4. **O modo de checagem offscreen custa mais**: com `PRISM_EXIT_AFTER` sem `PRISM_CAPTURE=window`, a câmera de apresentação desenha as próprias cascatas da sombra direcional (prism-aov.47), há uma imagem offscreen a mais e o quad da apresentação. A 1× sem sombra da grama: 162 → 135 fps. Por isso o modo padrão de checagem dá 1× ≈ 2× com a sombra: os dois ficam entre 1 e 2 intervalos de tela.

### GPU do Prism

`PRISM_GPU_TIMINGS=1`, 1×, média por frame; com os timings ligados há um compute pass por dispatch:

| Modo | O que roda | GPU do Prism |
|---|---|---|
| `PRISM_GRASS_SHADOWS=off` | reset + culling e auditoria da câmera; grama sem sombra | 0,27–0,37 ms |
| `PRISM_GRASS_SHADOWS=camera` | o mesmo; as cascatas desenham a lista da câmera | 0,27–0,33 ms |
| padrão (`cascades`) | + culling e auditoria em cada uma das 4 cascatas | **1,16–1,37 ms** |
| `PRISM_GRASS_CAMERAS=2` | 2 câmeras + 4 cascatas de cada (10 views) | 3,65–3,72 ms |

- O culling por cascata custa ≈ 0,9 ms (≈ 0,22 ms por cascata para 1M lâminas). A escala não muda o compute (1,20 ms a 1× e a 2×).
- Listas por frame: a câmera vê 321–347 mil lâminas; as cascatas, 127–440 mil (LOD de sombra pela distância à câmera); 0 lâminas sem lugar na lista (`CAP` = 520 mil por view).
- `cascades` contra `camera`: o culling por cascata custa 0,9 ms de compute e economiza o desenho de ≈ 0,35M instâncias nas sombras; no tempo de GPU os dois empatam (11,4–11,6 ms a 1× na janela). A vantagem do `cascades` é a correção (lâminas fora da tela projetam sombra; ver "Desvios (v0.3.2)" em `docs/phase-3-design.md`), não o custo.
- Com a tela bloqueada (sessão anterior) todo exemplo ficava em 60,0 fps, até o `surface_basic`: aquelas medições não servem.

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
