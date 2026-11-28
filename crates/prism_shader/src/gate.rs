//! Portão de validação de shaders com rollback (`docs/phase-4-design.md` §3.2, prism-sjr.20).
//!
//! No Bevy 0.20.1 um `Shader` modificado re-enfileira os pipelines dependentes **no mesmo id**;
//! se a fonte nova não compila, o pipeline vira `Err` e o material some até a próxima mudança
//! (B2, spike S3c). O portão impede isso: quando chega um `AssetEvent<Shader>::Modified` de um
//! shader que pertence ao fechamento de imports de algum pipeline do Prism (label `prism_*`), ele
//! recompõe na CPU **todos** os pipelines dependentes, com os `shader_defs` de cada variante já
//! vista (a mesma composição do `ShaderCache`, [`crate::reflect_with`]), valida no naga e roda os
//! validadores extras (o `prism_material` registra a validação de bindings do módulo do
//! usuário).
//!
//! - **Válido:** a fonte vira a nova "última boa".
//! - **Inválido:** a última boa volta para o `Assets<Shader>` **no mesmo frame**, antes do
//!   extract. O extract do Bevy clona do `Assets` no evento (`pipeline_cache.rs:947-990`), então o
//!   render world só vê a fonte boa: nenhum frame sem desenho. Os erros saem como [`ShaderError`]
//!   com arquivo:linha e no log. A fonte rejeitada fica guardada e é **re-tentada** quando outro
//!   shader do mesmo fechamento é aceito (ex.: o `.wesl` usa um param que o `.mat.ron` ainda não
//!   declarou; quando o módulo gerado muda, o `.wesl` entra).
//!
//! **Shaders derivados:** quando a fonte nova muda shaders gerados a partir dela (os templates de
//! um surface material dependem do hook `vertex()`/`Varyings` do módulo do usuário), um
//! [`GatePreview`] devolve as versões regeneradas; a validação compõe com elas no lugar das
//! atuais (trocadas sem evento e devolvidas logo depois). Assim, remover o `vertex()` é
//! validado contra os templates novos, não contra os antigos que ainda chamam `user::vertex`
//! (prism-sjr.23). Quem aplica os derivados de verdade continua sendo o dono deles, depois do
//! portão aceitar.
//!
//! Custo: nenhum sem `Modified` de shader; com um, a composição de cada variante dependente
//! (milissegundos). Os pipelines vistos vêm do render world por um
//! [`PipelineShaders`] (estágios dos pipelines
//! `prism_*` e os defs globais do `PipelineCache`).

use bevy::asset::AssetId;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use prism_bevy_compat::pipelines::PipelineShaders;
use prism_bevy_compat::shader::{ShaderDefVal, import_closure};

use crate::diagnostic::{ShaderDiagnostic, ShaderError, ShaderSeverity};
use crate::reflection::reflect_with;
use crate::watch::ShaderWatch;

/// Prefixo dos labels dos pipelines protegidos pelo portão (`prism_material_*`,
/// `prism_kernel_*`, ...).
pub const GATE_LABEL_PREFIX: &str = "prism_";

/// Validador extra: recebe o world, o shader modificado e a fonte nova; devolve diagnósticos
/// (só os de severidade `Error` rejeitam).
pub type GateValidator =
    Box<dyn Fn(&World, AssetId<Shader>, &Shader) -> Vec<ShaderDiagnostic> + Send + Sync>;

/// Prévia de shaders derivados: recebe o world, o shader modificado e a fonte nova; devolve os
/// shaders (id, fonte) que o dono regeraria se a fonte for aceita. Vazio = nada muda.
pub type GatePreview =
    Box<dyn Fn(&World, AssetId<Shader>, &Shader) -> Vec<(AssetId<Shader>, Shader)> + Send + Sync>;

/// Conjunto do sistema do portão (`PostUpdate`, depois de `AssetEventSystems`). Quem lê
/// `Assets<Shader>` reagindo a `AssetEvent<Shader>` deve rodar depois dele.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShaderGateSystems;

/// Contadores do portão.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GateStats {
    /// Mudanças verificadas.
    pub checked: u64,
    /// Aceitas.
    pub accepted: u64,
    /// Rejeitadas (rollback feito).
    pub rejected: u64,
    /// Fontes rejeitadas re-tentadas depois de outra mudança aceita.
    pub retried: u64,
}

/// Resultado da última verificação.
#[derive(Clone, Debug)]
pub struct GateReport {
    /// Shader modificado.
    pub shader: AssetId<Shader>,
    /// Caminho do shader (`Shader::path`).
    pub path: String,
    /// Pipelines (label) cujo shader raiz depende do modificado; só estes foram recompostos.
    pub pipelines: Vec<String>,
    /// Composições validadas (raízes × variantes).
    pub compositions: usize,
    /// `true` = aceito.
    pub accepted: bool,
    /// Erros (vazio se aceito).
    pub diagnostics: Vec<ShaderDiagnostic>,
}

/// O portão (recurso do main world). Ver o [módulo](self).
#[derive(Resource)]
pub struct ShaderGate {
    /// Liga/desliga (padrão: ligado). Desligado, um shader inválido chega ao `PipelineCache`,
    /// como no Bevy puro.
    pub enabled: bool,
    roots: HashMap<AssetId<Shader>, Vec<Vec<ShaderDefVal>>>,
    labels: HashMap<AssetId<Shader>, Vec<String>>,
    last_good: HashMap<AssetId<Shader>, Shader>,
    rejected: HashMap<AssetId<Shader>, Shader>,
    /// Original → cópias usadas como raiz de pipelines (kernels dinâmicos).
    aliases: HashMap<AssetId<Shader>, Vec<AssetId<Shader>>>,
    alias_pending: Vec<AssetId<Shader>>,
    validators: Vec<GateValidator>,
    previews: Vec<GatePreview>,
    stats: GateStats,
    reports: Vec<GateReport>,
}

impl Default for ShaderGate {
    fn default() -> Self {
        Self {
            enabled: true,
            roots: HashMap::default(),
            labels: HashMap::default(),
            last_good: HashMap::default(),
            rejected: HashMap::default(),
            aliases: HashMap::default(),
            alias_pending: Vec::new(),
            validators: Vec::new(),
            previews: Vec::new(),
            stats: GateStats::default(),
            reports: Vec::new(),
        }
    }
}

impl ShaderGate {
    /// Acrescenta um validador extra.
    pub fn add_validator(&mut self, v: GateValidator) {
        self.validators.push(v);
    }

    /// Acrescenta uma prévia de shaders derivados (ver o [módulo](self)).
    pub fn add_preview(&mut self, p: GatePreview) {
        self.previews.push(p);
    }

    /// `copy` é uma cópia de `original` usada como raiz de pipelines (o `prism_compute` faz uma
    /// cópia por layout para os `ComputeJob`): um `Modified` de `original` é validado compondo
    /// `original` com os defs das variantes vistas de `copy`, e rejeitado volta para a última
    /// fonte boa como qualquer shader protegido.
    pub fn alias(&mut self, original: AssetId<Shader>, copy: AssetId<Shader>) {
        let v = self.aliases.entry(original).or_default();
        if !v.contains(&copy) {
            v.push(copy);
        }
        self.alias_pending.push(original);
    }

    /// Esquece um shader que deixou de existir (a cópia de um `ComputeJob` solta,
    /// prism-3xc.12): alias, variantes vistas, última fonte boa e fonte rejeitada.
    pub fn forget(&mut self, shader: AssetId<Shader>) {
        for copies in self.aliases.values_mut() {
            copies.retain(|c| *c != shader);
        }
        self.aliases.retain(|_, v| !v.is_empty());
        self.roots.remove(&shader);
        self.labels.remove(&shader);
        self.last_good.remove(&shader);
        self.rejected.remove(&shader);
    }

    /// Contadores.
    pub fn stats(&self) -> GateStats {
        self.stats
    }

    /// Relatórios das verificações, do mais antigo para o mais novo (até 64).
    pub fn reports(&self) -> &[GateReport] {
        &self.reports
    }

    /// `true` se `shader` pertence ao fechamento de algum pipeline protegido (tem uma última
    /// fonte boa guardada).
    pub fn protects(&self, shader: impl Into<AssetId<Shader>>) -> bool {
        self.last_good.contains_key(&shader.into())
    }

    /// Shaders raiz conhecidos (estágios de pipelines `prism_*`) e quantas variantes de cada.
    pub fn roots(&self) -> impl Iterator<Item = (AssetId<Shader>, usize)> + '_ {
        self.roots.iter().map(|(id, v)| (*id, v.len()))
    }

    /// `true` se há uma fonte rejeitada esperando para `shader`.
    pub fn has_rejected(&self, shader: impl Into<AssetId<Shader>>) -> bool {
        self.rejected.contains_key(&shader.into())
    }

    fn push_report(&mut self, r: GateReport) {
        if self.reports.len() >= 64 {
            self.reports.remove(0);
        }
        self.reports.push(r);
    }

    /// Fechamento de imports de `root` (composto com os defs da primeira variante vista).
    fn closure(
        &self,
        shaders: &Assets<Shader>,
        root: AssetId<Shader>,
        globals: &[ShaderDefVal],
    ) -> Vec<AssetId<Shader>> {
        let mut defs = globals.to_vec();
        if let Some(v) = self.roots.get(&root).and_then(|v| v.first()) {
            defs.extend(v.iter().cloned());
        }
        import_closure(shaders, root, &defs)
    }

    /// Absorve os estágios novos do tap e guarda a fonte atual do fechamento de cada raiz nova.
    fn absorb(&mut self, shaders: &Assets<Shader>, tap: &PipelineShaders) {
        let globals = tap.global_defs().unwrap_or_default();
        let mut new_roots = HashSet::new();
        for s in tap.take_new() {
            let variants = self.roots.entry(s.shader).or_default();
            if !variants.contains(&s.defs) {
                variants.push(s.defs);
            }
            let labels = self.labels.entry(s.shader).or_default();
            if !labels.contains(&s.label) {
                labels.push(s.label);
            }
            new_roots.insert(s.shader);
        }
        for root in new_roots {
            self.snapshot_closure(shaders, root, &globals);
        }
        for original in std::mem::take(&mut self.alias_pending) {
            if let Some(s) = shaders.get(original)
                && !self.last_good.contains_key(&original)
            {
                self.last_good.insert(original, s.clone());
            }
        }
    }

    fn snapshot_closure(
        &mut self,
        shaders: &Assets<Shader>,
        root: AssetId<Shader>,
        globals: &[ShaderDefVal],
    ) {
        for id in self.closure(shaders, root, globals) {
            if let Some(s) = shaders.get(id)
                && !self.last_good.contains_key(&id)
            {
                self.last_good.insert(id, s.clone());
            }
        }
    }
}

/// Troca as fontes de `shaders` no `Assets<Shader>` sem `AssetEvent` e devolve as que estavam
/// lá (para desfazer com outra chamada).
fn swap_untracked(
    world: &mut World,
    shaders: Vec<(AssetId<Shader>, Shader)>,
) -> Vec<(AssetId<Shader>, Shader)> {
    let mut assets = world.resource_mut::<Assets<Shader>>();
    shaders
        .into_iter()
        .filter_map(|(id, s)| {
            let slot = assets.get_mut_untracked(id)?;
            Some((id, std::mem::replace(slot, s)))
        })
        .collect()
}

fn same_source(a: &Shader, b: &Shader) -> bool {
    a.source.as_str() == b.source.as_str() && a.shader_defs == b.shader_defs
}

/// Registra o portão: recurso, tap no render world e o sistema. Chamado pelo
/// [`PrismShaderPlugin`](crate::PrismShaderPlugin).
pub(crate) fn install(app: &mut App) {
    app.init_resource::<ShaderGate>();
    if !app.world().contains_resource::<PipelineShaders>() {
        prism_bevy_compat::pipelines::install_pipeline_shader_tap(app, GATE_LABEL_PREFIX);
    }
}

/// Sistema do portão (exclusivo; `PostUpdate`, [`ShaderGateSystems`]).
pub fn gate_shader_changes(
    world: &mut World,
    mut cursor: Local<bevy::ecs::message::MessageCursor<AssetEvent<Shader>>>,
) {
    let Some(mut gate) = world.remove_resource::<ShaderGate>() else {
        return;
    };
    run_gate(world, &mut gate, &mut cursor);
    world.insert_resource(gate);
}

fn run_gate(
    world: &mut World,
    gate: &mut ShaderGate,
    cursor: &mut bevy::ecs::message::MessageCursor<AssetEvent<Shader>>,
) {
    let Some(shaders) = world.get_resource::<Assets<Shader>>() else {
        return;
    };
    if let Some(tap) = world.get_resource::<PipelineShaders>() {
        gate.absorb(shaders, tap);
    }
    let modified: Vec<AssetId<Shader>> = {
        let Some(events) = world.get_resource::<Messages<AssetEvent<Shader>>>() else {
            return;
        };
        let mut seen = Vec::new();
        for e in cursor.read(events) {
            if let AssetEvent::Modified { id } = e
                && !seen.contains(id)
            {
                seen.push(*id);
            }
        }
        seen
    };
    if modified.is_empty() || !gate.enabled {
        // Desligado: segue a fonte nova como "boa" para não reverter ao religar.
        if !gate.enabled {
            let shaders = world.resource::<Assets<Shader>>();
            for id in modified {
                if let (Some(s), true) = (shaders.get(id), gate.last_good.contains_key(&id)) {
                    gate.last_good.insert(id, s.clone());
                }
            }
        }
        return;
    }
    let globals = world
        .get_resource::<PipelineShaders>()
        .and_then(PipelineShaders::global_defs)
        .unwrap_or_default();
    let options = world
        .get_resource::<ShaderWatch>()
        .map(|w| w.options.clone())
        .unwrap_or_default();

    for id in modified {
        let shaders = world.resource::<Assets<Shader>>();
        let Some(current) = shaders.get(id).cloned() else {
            continue;
        };
        let Some(good) = gate.last_good.get(&id) else {
            continue;
        };
        if same_source(good, &current) {
            // O eco do próprio rollback (ou um reload sem mudança).
            continue;
        }
        gate.stats.checked += 1;
        // Derivados regenerados para a fonte nova, no lugar dos atuais só durante a validação.
        let derived: Vec<(AssetId<Shader>, Shader)> = gate
            .previews
            .iter()
            .flat_map(|p| p(world, id, &current))
            .collect();
        let swapped = swap_untracked(world, derived);
        let shaders = world.resource::<Assets<Shader>>();
        // Raízes afetadas: as que têm `id` no fechamento (ou são cópias de `id`).
        let copies = gate.aliases.get(&id).cloned().unwrap_or_default();
        let affected: Vec<AssetId<Shader>> = gate
            .roots
            .keys()
            .copied()
            .filter(|root| {
                *root == id
                    || copies.contains(root)
                    || gate.closure(shaders, *root, &globals).contains(&id)
            })
            .collect();
        let mut diagnostics: Vec<ShaderDiagnostic> = Vec::new();
        let mut compositions = 0;
        for root in &affected {
            for defs in &gate.roots[root] {
                compositions += 1;
                let mut all = globals.clone();
                all.extend(defs.iter().cloned());
                let target = if copies.contains(root) { id } else { *root };
                if let Err(d) = reflect_with(shaders, target, &all, &options) {
                    if !diagnostics.contains(&d) {
                        diagnostics.push(d);
                    }
                    // Uma variante inválida basta para esta raiz.
                    break;
                }
            }
        }
        for v in &gate.validators {
            for d in v(world, id, &current) {
                if d.severity == ShaderSeverity::Error && !diagnostics.contains(&d) {
                    diagnostics.push(d);
                }
            }
        }
        let pipelines: Vec<String> = affected
            .iter()
            .flat_map(|r| gate.labels.get(r).cloned().unwrap_or_default())
            .collect();
        // Os derivados voltam ao que eram (o dono aplica os novos se a fonte for aceita).
        swap_untracked(world, swapped);
        let path = current.path.clone();
        if diagnostics.is_empty() {
            gate.stats.accepted += 1;
            gate.last_good.insert(id, current);
            gate.rejected.remove(&id);
            // O fechamento pode ter crescido (import novo).
            let shaders = world.resource::<Assets<Shader>>();
            for root in &affected {
                gate.snapshot_closure(shaders, *root, &globals);
            }
            // Re-tenta fontes rejeitadas do mesmo fechamento: entram pelo caminho normal no
            // próximo frame (o `insert` gera um `Modified`).
            let retry: Vec<AssetId<Shader>> = gate
                .rejected
                .keys()
                .copied()
                .filter(|r| {
                    affected.iter().any(|root| {
                        *root == *r || gate.closure(shaders, *root, &globals).contains(r)
                    })
                })
                .collect();
            for r in retry {
                if let Some(src) = gate.rejected.remove(&r) {
                    gate.stats.retried += 1;
                    info!(
                        "prism: portão de shaders: re-tentando `{}` depois da mudança em `{path}`",
                        src.path
                    );
                    let _ = world.resource_mut::<Assets<Shader>>().insert(r, src);
                }
            }
            gate.push_report(GateReport {
                shader: id,
                path,
                pipelines,
                compositions,
                accepted: true,
                diagnostics: Vec::new(),
            });
        } else {
            gate.stats.rejected += 1;
            let good = gate.last_good[&id].clone();
            let _ = world.resource_mut::<Assets<Shader>>().insert(id, good);
            warn!(
                "prism: `{path}` não compila; mantendo a última versão boa (portão de shaders, \
                 {} pipeline(s) protegidos)",
                pipelines.len()
            );
            if let Some(mut errors) = world.get_resource_mut::<Messages<ShaderError>>() {
                for d in &diagnostics {
                    error!("{d}");
                    errors.write(ShaderError(d.clone()));
                }
            } else {
                for d in &diagnostics {
                    error!("{d}");
                }
            }
            gate.rejected.insert(id, current);
            gate.push_report(GateReport {
                shader: id,
                path,
                pipelines,
                compositions,
                accepted: false,
                diagnostics,
            });
        }
    }
}
