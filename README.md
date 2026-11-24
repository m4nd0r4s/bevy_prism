# Prism

Materiais e compute shaders de primeira classe para o **Bevy 0.20**. O objetivo é que sejam tão fáceis de usar quanto no Godot ou no Unity, e tão poderosos quanto no Unreal.

> Fase 0 (viabilidade) concluída contra o Bevy 0.20.1; a biblioteca começa na Fase 1.

- **Proposta completa:** [docs/proposta.md](docs/proposta.md)
- **Fase 0 (viabilidade, concluída):** [docs/fase-0.md](docs/fase-0.md) · decisões em [docs/decisoes.md](docs/decisoes.md) · spikes em `spikes/`
- **Roadmap:** no beads (`bd ready`, `bd list --type epic`, `bd graph`)

## Ideias centrais

1. **Uma única fonte de verdade:** os tipos Rust (`#[derive(GpuType)]`) geram módulos WESL, e a reflection do shader gera os layouts.
2. **Compute sem `RenderApp`:** um dispatch é uma entidade ou um comando no main world. O Prism gera os sistemas de render e a ordenação por recurso da GPU.
3. **Surface materials:** você escreve `fn surface(in) -> Surface` e o resto (forward, deferred, prepass, shadow e OIT) é gerado, sobre um contrato estável `surface@1`.
4. **`GpuBuffer<T>`:** um `ShaderBuffer` tipado que circula entre compute e materiais sem passar pela CPU.
5. **Ferramentas:** erros com arquivo:linha, hot reload, inspector, inspeção de pixel e de thread, testes headless.

## Fases

| Fase | Entrega |
|---|---|
| 0 | Spikes de viabilidade contra o Bevy 0.20 |
| 1 | Compute MVP |
| 2 | Compute completo |
| 3 | Surface materials |
| 4 | Assets e ferramentas |
| 5 | Expansão (custom lighting, post, 2D, VFX) |
| 6 | Shader graph |
| 7 | Upstream para o Bevy |

## Licença

MIT ou Apache-2.0 (a definir).
