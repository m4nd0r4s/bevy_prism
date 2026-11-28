# Decisões (ADR) — Fase 0

Registro das decisões da Fase 0. Cada uma corresponde a um bead do tipo `decision` no épico da Fase 0.
Data: 2026-11-24. São revogáveis: para mudar uma, edite este arquivo e reabra o bead.

---

## D1 — Política de versões do Bevy

**Decisão:** suportar **só a versão estável mais recente** do Bevy, que hoje é a **0.20.x**.

- Cada versão minor do Prism mira uma versão do Bevy. O README terá uma tabela de compatibilidade (`prism 0.1 ↔ bevy 0.20`).
- Toda a API interna do Bevy passa pela `prism_bevy_compat`, que é a única crate a migrar a cada release.
- Para antecipar quebras, o projeto acompanha a `main` do Bevy (bead "Acompanhar Bevy main / 0.21").

**Por quê:** o Bevy lança cerca de 2 releases por ano com mudanças grandes no render (render graph → sistemas, `ShaderBuffer`, WESL). Suportar duas versões ao mesmo tempo duplicaria a crate de compatibilidade sem benefício real para um projeto pequeno. É também o que o ecossistema do Bevy pratica.

## D2 — Kernel: definição vs execução

**Decisão:** a **definição** de um kernel é um `#[derive(Kernel)]` (tipado) ou um `Handle<Kernel>` carregado de `shader.wesl#entry` (dinâmico). A **execução** é sempre um componente (`Dispatch` + `RunEvery`/`RunOnce`) ou um comando (`GpuCommands`).

**Por quê:** separar "o que" de "quando" permite reutilizar a mesma definição com vários agendamentos, mantém os jobs inspecionáveis como entidades e segue o modelo do `Material` (definição) + `MeshMaterial3d` (uso).

## D3 — UI do inspector

**Decisão:** usar **Feathers / bevy_ui** nativo, com um núcleo sem UI (`prism_inspector_core`). O egui fica fora do escopo inicial e pode entrar depois como frontend alternativo sobre o mesmo núcleo.

**Por quê:** o `bevy_feathers` 0.20.1 já tem os widgets necessários (`listview`, `select`, `number_input`, `color_input`, `color_wheel`, `slider`, `text_input`, `dialog`, `menu`, `checkbox`, `toggle_switch`, `disclosure_toggle`, `scrollbar`). Isso evita a dependência do egui e alinha o inspector com o futuro editor oficial do Bevy.

## D4 — Bindings gerados (`prism_generated::*`)

**Decisão:** bindings **sempre gerados** num módulo `prism_generated::<nome>`, que o shader do usuário importa (`import prism_generated::grass::{params, blades};` ou `import prism_generated::grass;` + `grass::params`). Há um **opt-out**: o usuário declara os bindings à mão e o Prism só valida contra a reflection.

**Por quê:** o spike A provou na 0.20.1 que:

- um módulo registrado com `Shader::from_wesl(src, "embedded://...")` é importável;
- é possível importar `var`s de binding desse módulo;
- `@group(constants::MATERIAL_BIND_GROUP)` funciona dentro do módulo gerado;
- substituir o módulo recompila todos os pipelines dependentes.

O fallback por concatenação não é necessário (ele funcionaria, mas exigiria um merge de AST).

## D5 — Nome do projeto e das crates

**Decisão:** manter **Prism**.

- A crate umbrella é **`bevy_prism`** (o nome estava livre no crates.io em 2026-11-24: a API devolveu 404).
- As sub-crates têm nomes internos `prism_*`. Na publicação, saem como **`bevy_prism_*`** (por exemplo `bevy_prism_shader`), para evitar colisões com nomes genéricos `prism_*` e seguir a convenção `bevy_*` do ecossistema.
- Até a publicação, os nomes internos continuam `prism_*`, e a renomeação dos packages entra no bead de publicação.

## D6 — Formato dos materiais como dados

**Decisão:** usar **`.mat.ron` agora** e reavaliar o BSN quando o Bevy lançar o loader de arquivos `.bsn`.

**Por quê:** na 0.20, o BSN existe apenas como macro `bsn!`. A documentação do `bevy_scene` 0.20.1 diz que os assets `.bsn` virão "in the future", e não há `AssetLoader` de `.bsn`. O RON é o formato de dados padrão do ecossistema e tem suporte a `serde` e `Reflect`. O acompanhamento fica no bead "Acompanhar Bevy main / 0.21".

## D7 — Licença

**Decisão:** licença dupla **MIT OR Apache-2.0**, o padrão do Bevy e do ecossistema. Os arquivos `LICENSE-MIT` e `LICENSE-APACHE` já estão na raiz, e `license = "MIT OR Apache-2.0"` está no `[workspace.package]`.
