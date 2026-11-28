//! Coleta dos erros (`docs/phase-4-design.md` §4.6): `ShaderError` do Prism, pipelines em `Err`,
//! erros de GPU do handler (`GpuErrorLog`) e `JobStatus::Error`. Roda sempre (mesmo com o
//! inspector fechado): o overlay de erros lê daqui.

use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use prism_compute::{JobSchedule, JobStatus, Quarantined};
use prism_gpu::GpuErrorLog;
use prism_material::SurfaceMaterialTypes;
use prism_shader::ShaderError;

use crate::model::{ErrorEntry, ErrorSource, PipelineStatus};
use crate::pipelines::PrismPipelines;

/// Todos os erros vistos, agrupados por (origem, dono, mensagem). Só leitura para a UI.
#[derive(Resource, Default, Debug, Clone)]
pub struct ErrorLog {
    entries: Vec<ErrorEntry>,
    /// Muda a cada erro novo ou repetido (a UI e o overlay reagem a isto).
    pub generation: u64,
}

impl ErrorLog {
    /// Os erros, do mais antigo ao mais novo (pela primeira vez visto).
    pub fn entries(&self) -> &[ErrorEntry] {
        &self.entries
    }

    /// Acrescenta (ou conta de novo) um erro.
    pub fn push(&mut self, mut e: ErrorEntry) {
        self.generation += 1;
        if let Some(old) = self
            .entries
            .iter_mut()
            .find(|o| o.source == e.source && o.owner == e.owner && o.message == e.message)
        {
            old.count += 1;
            old.last_frame = e.last_frame;
            old.quarantined |= e.quarantined;
            old.detail = std::mem::take(&mut e.detail);
            return;
        }
        if self.entries.len() >= 500 {
            self.entries.remove(0);
        }
        self.entries.push(e);
    }

    /// Esquece todos (botão "limpar" do painel Errors).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.generation += 1;
    }
}

fn entry(source: ErrorSource, owner: String, message: &str, frame: u32) -> ErrorEntry {
    let first = message
        .lines()
        .next()
        .unwrap_or_default()
        .trim()
        .to_string();
    ErrorEntry {
        source,
        owner,
        message: first,
        detail: message.to_string(),
        file: None,
        line: None,
        column: None,
        count: 1,
        first_frame: frame,
        last_frame: frame,
        quarantined: false,
    }
}

/// Dono legível de um label de pipeline (`prism_material_rock_main` → `material rock`).
pub fn owner_of_label(label: &str, types: Option<&SurfaceMaterialTypes>) -> String {
    if let Some(k) = label.strip_prefix("prism_kernel_") {
        return format!("kernel {k}");
    }
    if let Some(j) = label.strip_prefix("prism_job_") {
        return format!("job {j}");
    }
    if let Some(m) = label.strip_prefix("prism_material_") {
        // O nome do material pode ter `_`: casa com os tipos registrados, senão tira o pass.
        let name = types
            .and_then(|t| {
                t.iter()
                    .filter(|t| m.starts_with(t.name) && m[t.name.len()..].starts_with('_'))
                    .max_by_key(|t| t.name.len())
                    .map(|t| t.name.to_string())
            })
            .unwrap_or_else(|| {
                let n = m.rsplit_once('_').map_or(m, |(a, _)| a);
                // Caminho instanciado: `prism_material_<nome>_instanced_<pass>` (prism-0cz.26).
                n.strip_suffix("_instanced").unwrap_or(n).to_string()
            });
        return format!("material {name}");
    }
    label.to_string()
}

type JobErrorItem = (
    &'static JobStatus,
    Option<&'static JobSchedule>,
    Option<&'static prism_graph::GpuAccesses>,
    Has<Quarantined>,
);
type JobErrorFilter = Or<(Changed<JobStatus>, Added<Quarantined>)>;

#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_errors(
    mut log: ResMut<ErrorLog>,
    mut shader_errors: MessageReader<ShaderError>,
    gpu: Option<Res<GpuErrorLog>>,
    pipelines: Option<Res<PrismPipelines>>,
    types: Option<Res<SurfaceMaterialTypes>>,
    jobs: Query<JobErrorItem, JobErrorFilter>,
    frame: Option<Res<FrameCount>>,
    mut gpu_seen: Local<u64>,
    mut pipeline_errs: Local<Vec<String>>,
) {
    let frame = frame.map_or(0, |f| f.0);
    let types = types.as_deref();
    for ShaderError(d) in shader_errors.read() {
        if d.severity != prism_shader::ShaderSeverity::Error {
            continue;
        }
        // Dono: o material cujo módulo do usuário é o arquivo; senão o próprio arquivo.
        let owner = d
            .file
            .as_deref()
            .and_then(|f| {
                types.and_then(|t| {
                    t.iter()
                        .find(|t| t.shader == f)
                        .map(|t| format!("material {}", t.name))
                })
            })
            .or_else(|| d.file.as_ref().map(|f| format!("shader {f}")))
            .unwrap_or_else(|| "sem dono".into());
        let mut e = entry(ErrorSource::Shader, owner, &d.message, frame);
        e.detail = d.to_string();
        e.file = d.file.clone();
        e.line = d.line;
        e.column = d.column;
        log.push(e);
    }
    if let Some(gpu) = gpu
        && gpu.total != *gpu_seen
    {
        let new = (gpu.total - *gpu_seen).min(gpu.entries.len() as u64) as usize;
        *gpu_seen = gpu.total;
        for r in &gpu.entries[gpu.entries.len() - new..] {
            let owner = r
                .owner
                .as_deref()
                .map_or_else(|| "sem dono".to_string(), |l| owner_of_label(l, types));
            let mut e = entry(
                ErrorSource::Gpu,
                owner,
                &format!("{:?}: {}", r.ty, r.description),
                r.frame,
            );
            e.quarantined = r.quarantined;
            log.push(e);
        }
    }
    if let Some(p) = pipelines {
        let errs: Vec<(String, String)> = p
            .list()
            .into_iter()
            .filter_map(|i| match i.state {
                PipelineStatus::Err(m) => Some((i.label, m)),
                _ => None,
            })
            .collect();
        for (label, msg) in &errs {
            let key = format!("{label}\n{msg}");
            if !pipeline_errs.contains(&key) {
                let mut e = entry(
                    ErrorSource::Pipeline,
                    owner_of_label(label, types),
                    msg,
                    frame,
                );
                e.detail = format!("pipeline `{label}`: {msg}");
                log.push(e);
            }
        }
        *pipeline_errs = errs.iter().map(|(l, m)| format!("{l}\n{m}")).collect();
    }
    for (status, schedule, acc, quarantined) in &jobs {
        if let JobStatus::Error(msg) = status {
            let name = schedule
                .map(|s| s.name.as_str())
                .filter(|n| !n.is_empty())
                .or(acc.map(|a| a.kind_name))
                .unwrap_or("?");
            let mut e = entry(ErrorSource::Job, format!("job {name}"), msg, frame);
            e.quarantined = quarantined;
            log.push(e);
        }
    }
}
