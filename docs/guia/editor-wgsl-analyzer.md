# Editor: wgsl-analyzer com módulos gerados pelo Prism

> **Status: não verificado (bead WGSLA aberto).** O `wgsl-analyzer` não estava instalado na máquina de desenvolvimento em 2026-11-24, então esta configuração segue o que o próprio Bevy 0.20.1 usa (`bevy-0.20.1/Cargo.toml`, `bevy_pbr-0.20.1/Cargo.toml`) e o spike A (`docs/spikes/spike-a-wesl-modules.md` §Q4), mas ainda não foi testada com o LSP.

## O que o Prism escreve em disco

Os módulos WESL gerados a partir do Rust (`GeneratedModules::register`, `register_wesl_module`, `register_gpu_type`) só existem em memória para o Bevy. Para o editor, o `PrismShaderPlugin` espelha cada módulo em `PrismShaderSettings::mirror_dir` (padrão: `target/prism/wesl`, relativo ao diretório de trabalho do processo):

```
target/prism/wesl/
  game/
    wesl.toml          # edition = "2026_pre", root = "."
    boids.wesl         # módulo game::boids
    bindings.wesl      # módulo game::bindings
```

- O espelho é escrito ao registrar/atualizar o módulo (hot reload incluso) e reescrito por inteiro quando `mirror_dir` muda em runtime.
- `mirror_dir: None` desliga o espelho (ex.: builds de release ou testes).
- Para que os caminhos batam com o `Cargo.toml`, rode o jogo a partir da raiz do pacote (o padrão do `cargo run`).

## Configuração recomendada

No `Cargo.toml` do jogo:

```toml
[package.metadata.wgsl-analyzer]
edition = "2026_pre"
root = "assets"                         # onde ficam os seus .wesl

# Um bloco por pacote gerado (o primeiro segmento do caminho do módulo: `game::boids` → `game`).
[package.metadata.wgsl-analyzer.dependencies.game]
path = "target/prism/wesl/game"

# Módulo virtual `constants` (montado pelo Bevy a partir dos ShaderDefVal::Int/UInt).
# O Prism ainda não gera este stub; crie à mão `target/prism/wesl/constants/` com um
# `wesl.toml` e as constantes usadas (ex.: `const PRISM_GROUP = 1;`), como o Bevy faz em
# `bevy_pbr` (`dependencies.constants.path = "../../constants"`).
[package.metadata.wgsl-analyzer.dependencies.constants]
path = "target/prism/wesl/constants"

# Biblioteca padrão do Prism (Fase 2+).
[package.metadata.wgsl-analyzer.dependencies.bevy_prism]
path = "target/prism/wesl/bevy_prism"
```

Shaders do usuário importam os módulos normalmente:

```wgsl
import game::boids::{Boid, FLAG_ALIVE};
import game::bindings::{boids, params};
```

## Como verificar (pendente)

1. Instalar o `wgsl-analyzer` (extensão do VS Code ou o servidor via `cargo install`).
2. Rodar o jogo uma vez para gerar `target/prism/wesl/`.
3. Abrir um `.wesl` do jogo que importa `game::boids` e confirmar que não há diagnóstico de import não resolvido e que "go to definition" em `Boid` abre `target/prism/wesl/game/boids.wesl`.
4. Confirmar como o wgsl-analyzer resolve o pacote `constants` (estrutura exata do stub).

Ao concluir, atualizar este guia, `docs/fase-0.md` §3.1 ("Editor") e fechar o bead WGSLA.

## Enquanto isso: erros em runtime

Mesmo sem o LSP, o Prism valida os shaders observados (`ShaderWatch`, registrado pelos kernels) e reporta erros no formato do rustc, com arquivo:linha:coluna do `.wesl` original. Isso inclui imports de módulos inexistentes, que o Bevy deixaria pendentes para sempre sem erro.
