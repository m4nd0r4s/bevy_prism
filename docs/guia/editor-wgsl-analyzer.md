# Editor: wgsl-analyzer com módulos gerados pelo Prism

> **Status: verificado em 2026-11-25 (prism-r9i.16)** com o servidor `wgsl-analyzer 0.11.538-standalone` (release `2026-11-02`, binário `wgsl-analyzer-aarch64-apple-darwin`), dirigido por um cliente LSP em script (não pela extensão do VS Code). Detalhes em [Como foi verificado](#como-foi-verificado).

## O que o Prism escreve em disco

Os módulos WESL gerados a partir do Rust (`GeneratedModules::register`, `register_wesl_module`, `register_gpu_type`, `#[derive(Kernel)]`, `#[derive(SurfaceMaterial)]`, `MaterialGlobals`, a biblioteca `bevy_prism::*`) só existem em memória para o Bevy. Para o editor, o `PrismShaderPlugin` espelha cada módulo em `PrismShaderSettings::mirror_dir` (padrão: `target/prism/wesl`, relativo ao diretório de trabalho do processo), um pacote por primeiro segmento do caminho, cada um com o seu `wesl.toml`:

```
target/prism/wesl/
  bevy_prism/        # surface, math, random, color, noise, sdf, uv, scene, globals/<nome>, ...
    wesl.toml        # edition = "2026_pre", root = "."
  prism_generated/   # um arquivo por kernel e por surface material (rock.wesl, boids.wesl, ...)
    wesl.toml
  game/              # GpuTypes com #[gpu_type(module = "game::...")]
    wesl.toml
```

- O espelho é escrito ao registrar/atualizar o módulo (hot reload incluso) e reescrito por inteiro quando `mirror_dir` muda em runtime.
- `mirror_dir: None` desliga o espelho (ex.: builds de release ou testes).
- Para os caminhos baterem com o `Cargo.toml`, rode o jogo uma vez a partir da raiz do workspace (o padrão do `cargo run`).

## Configuração

No `Cargo.toml` do pacote com os shaders (o wgsl-analyzer lê o `[package.metadata.wgsl-analyzer]` como um `wesl.toml`; o pacote precisa de um alvo, `src/lib.rs` ou `src/main.rs`, porque a descoberta passa pelo `cargo metadata`):

```toml
[package.metadata.wgsl-analyzer]
edition = "2026_pre"
root = "assets"                          # onde ficam os seus .wesl

# Um item por pacote gerado: o primeiro segmento do caminho do módulo
# (`prism_generated::rock` → `prism_generated`; `game::boids` → `game`).
[package.metadata.wgsl-analyzer.dependencies]
prism_generated = { path = "target/prism/wesl/prism_generated" }
bevy_prism = { path = "target/prism/wesl/bevy_prism" }
game = { path = "target/prism/wesl/game" }
```

Num workspace, os caminhos são relativos ao `Cargo.toml` do pacote (ex.: `../../target/prism/wesl/...`); caminhos absolutos também funcionam.

Shaders do usuário importam os módulos normalmente:

```wgsl
import bevy_prism::uv::triplanar_sample;
import prism_generated::rock;
// rock::params.scale, rock::albedo, ...
```

## O que funciona (verificado)

| Recurso | Resultado |
|---|---|
| Go to definition num item de módulo gerado (`rock::params` em `materials/rock.wesl`) | abre `target/prism/wesl/prism_generated/rock.wesl:16` (a `var<uniform> params`) |
| Go to definition numa função da biblioteca (`triplanar_sample`) | abre `target/prism/wesl/bevy_prism/uv.wesl:20` |
| Go to definition num kernel (`boids[i]`, `Boid` em `shaders/boids.wesl`) | `prism_generated/boids.wesl:4` e `boids/types.wesl:2` |
| Autocomplete de membro (`rock::params.`) | os 6 campos do `RockParams` gerado (`tint`, `moss_tint`, `scale`, `moss_amount`, `alpha_cutoff`, `flags`) |
| Diagnóstico de item inexistente (`rock::parms`) | `` `parms` not found in other file `` na linha certa |
| Diagnósticos no `rock.wesl` do usuário e no módulo gerado | nenhum (o `constants::MATERIAL_BIND_GROUP` dos módulos gerados não gera erro, então **não** é preciso um stub `constants`) |

## Limitações (verificado)

- **Autocomplete depois de `rock::`** não lista os itens do módulo (`params`, `albedo`, ...): devolve os nomes do escopo (builtins, imports). Só o autocomplete de membro (`rock::params.`) usa o módulo gerado.
- **Hover** não devolveu nada (nem em itens locais) nesta versão.
- Os módulos espelhados só existem depois de rodar o jogo uma vez, e ficam desatualizados até a próxima execução depois de mudar o Rust.
- Não verificado: a extensão do VS Code em si (só o servidor, pelo protocolo LSP), outros editores, e shaders que importam `bevy_pbr::*` (só a `prism_bevy_compat` faz isso).

## Como foi verificado

1. Binário `wgsl-analyzer-aarch64-apple-darwin.gz` da release `2026-11-02` do repositório `wgsl-analyzer/wgsl-analyzer` (`wgsl-analyzer --version` → `0.11.538-standalone`).
2. `target/prism/wesl/` gerado pelos exemplos do repositório.
3. Um pacote mínimo com o `Cargo.toml` acima (`root = "assets"`, `materials/rock.wesl` e `shaders/boids.wesl` do `bevy_prism`), com as dependências apontando para cópias do espelho e, numa segunda rodada, para o próprio `target/prism/wesl` por caminho absoluto (mesmo resultado).
4. Um cliente LSP em Python: `initialize` → `didOpen` → `textDocument/definition`, `textDocument/completion`, `textDocument/hover` em posições fixas, e as `publishDiagnostics`.

## Erros em runtime

Mesmo sem o LSP, o Prism valida os shaders: kernels contra o Rust (`ShaderWatch`) e o módulo do usuário dos surface materials contra o layout gerado (`prism_material::codegen::validate`), no formato do rustc, com arquivo:linha:coluna do `.wesl` original.
