//! Presets de `ComputeJob` em arquivo: `.kernel.ron` (`docs/phase-4-design.md` §2.6, prism-sjr.7).
//!
//! ```ron
//! // assets/jobs/erosion.kernel.ron
//! (
//!     kernel: "shaders/erosion.wesl#erode",
//!     set: ( rate: 0.3, iterations: U32(50), rain: (0.01, 0.0) ),
//!     bind: ( heights: "terrain.heights", water: "terrain.water" ),
//!     defs: ( HIGH_QUALITY: true ),
//!     dispatch: PerElement("terrain.heights"),    // ou Threads(1024, 1024, 1), Workgroups(..), PerPixel("img")
//!     run: Every(Frame),                          // Every(FixedHz(30.0)), Every(Fixed), Once, Manual, OnChange
//!     stage: FrameStart, scope: Global,
//! )
//! ```
//!
//! `commands.spawn(KernelPresetJob(server.load("jobs/erosion.kernel.ron")))` cria e mantém o
//! `ComputeJob` (nível 1, por nome) e os componentes de execução. Os nomes de `bind` e do
//! `dispatch` vêm do [`GpuResourceNames`]. Com hot reload, mudar `set` só troca valores (mesmo
//! pipeline); mudar `defs` dá um pipeline novo; mudar `kernel`, outro shader. Um nome que não
//! existe vira [`ShaderError`] com "você quis dizer" e o job fica parado com
//! `JobStatus::Error`.

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, LoadContext};
use bevy::math::UVec3;
use bevy::prelude::*;
use prism_compute::{
    ComputeJob, Dispatch, GpuResourceNames, GpuStage, JobStatus, JobValue, RunEvery, RunManual,
    RunOnChange, RunOnce, Scope, load_kernel_asset,
};
use prism_shader::{ShaderDefVal, ShaderDiagnostic, ShaderError, did_you_mean};

use crate::doc::{Entry, doc_err, fields};
use crate::error::MatError;
use crate::value::{Lit, MatValue, infer};

/// Dispatch de um preset.
#[derive(Clone, Debug, PartialEq)]
pub enum PresetDispatch {
    /// Threads fixas.
    Threads(UVec3),
    /// Workgroups fixos.
    Workgroups(UVec3),
    /// Uma thread por elemento do buffer registrado com este nome.
    PerElement(String),
    /// Uma thread por pixel da imagem registrada com este nome.
    PerPixel(String),
}

/// Quando o job roda.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PresetRun {
    /// `RunEvery`.
    Every(RunEvery),
    /// `RunOnce`.
    Once,
    /// `RunManual`.
    Manual,
    /// `RunOnChange`.
    OnChange,
}

/// Um `.kernel.ron` lido.
#[derive(Asset, TypePath, Clone, Debug)]
pub struct KernelPreset {
    /// `"caminho.wesl#entry"`.
    pub kernel: String,
    /// Valores (`.set`).
    pub set: Vec<(String, JobValue)>,
    /// Ligações: binding do shader → nome no [`GpuResourceNames`].
    pub bind: Vec<(String, String)>,
    /// Shader defs.
    pub defs: Vec<ShaderDefVal>,
    /// Dispatch.
    pub dispatch: PresetDispatch,
    /// Execução.
    pub run: PresetRun,
    /// Estágio.
    pub stage: GpuStage,
    /// Escopo declarado (conferido contra o estágio).
    pub scope: Option<Scope>,
    /// Caminho do arquivo (diagnósticos).
    pub path: String,
}

const KEYS: &[&str] = &[
    "kernel", "set", "bind", "defs", "dispatch", "run", "stage", "scope",
];

fn to_job_value(v: &MatValue) -> Option<JobValue> {
    Some(match v {
        MatValue::F32(x) => (*x).into(),
        MatValue::U32(x) => (*x).into(),
        MatValue::I32(x) => (*x).into(),
        MatValue::Vec2(x) => (*x).into(),
        MatValue::Vec3(x) => (*x).into(),
        MatValue::Vec4(x) => (*x).into(),
        MatValue::Color(c) => Vec4::from(c.to_f32_array()).into(),
        MatValue::Mat4(m) => (*m).into(),
        MatValue::Bool(b) => (*b).into(),
        _ => return None,
    })
}

fn int_args(args: &[Lit]) -> Option<Vec<u32>> {
    args.iter()
        .map(|a| match a {
            Lit::Num { value, int: true } if *value >= 0.0 => Some(*value as u32),
            _ => None,
        })
        .collect()
}

fn uvec3(args: &[Lit]) -> Option<UVec3> {
    let v = int_args(args)?;
    match v.as_slice() {
        [x] => Some(UVec3::new(*x, 1, 1)),
        [x, y] => Some(UVec3::new(*x, *y, 1)),
        [x, y, z] => Some(UVec3::new(*x, *y, *z)),
        _ => None,
    }
}

fn stage(name: &str) -> Option<GpuStage> {
    GpuStage::ALL.into_iter().find(|s| format!("{s:?}") == name)
}

/// Faz o parse de um `.kernel.ron` (`path` só para as mensagens).
pub fn parse_kernel_preset(path: &str, src: &str) -> Result<KernelPreset, MatError> {
    let at = |off: usize, m: String| MatError::doc(path, doc_err(src, off, m));
    let root = fields(src, src).map_err(|e| MatError::doc(path, e))?;
    for e in &root {
        if !KEYS.contains(&e.key) {
            let mut m = format!("chave desconhecida `{}`", e.key);
            if let Some(s) = did_you_mean(e.key, KEYS.iter().copied()) {
                m.push_str(&format!(" (você quis dizer `{s}`?)"));
            }
            return Err(at(e.key_span.start, m));
        }
    }
    let get = |k: &str| root.iter().find(|e| e.key == k);
    let lit = |e: &Entry<'_>| e.lit().map_err(|v| at(e.span.start, v.0));
    let section = |k: &str| -> Result<Vec<Entry<'_>>, MatError> {
        match get(k) {
            None => Ok(Vec::new()),
            Some(e) if e.value.starts_with('(') => {
                fields(src, e.value).map_err(|d| MatError::doc(path, d))
            }
            Some(e) => Err(at(
                e.span.start,
                format!("`{k}` deve ser `( nome: valor, .. )`"),
            )),
        }
    };
    let kernel = match get("kernel").map(lit).transpose()? {
        Some(Lit::Str(s)) => s,
        Some(_) => {
            return Err(at(
                get("kernel").unwrap().span.start,
                "`kernel` deve ser uma string".into(),
            ));
        }
        None => {
            return Err(MatError::Other(format!(
                "{path}: falta `kernel: \"x.wesl#entry\"`"
            )));
        }
    };
    let mut set = Vec::new();
    for e in section("set")? {
        let v = infer(&lit(&e)?).map_err(|v| at(e.span.start, format!("`{}`: {}", e.key, v.0)))?;
        let j = to_job_value(&v)
            .ok_or_else(|| at(e.span.start, format!("`{}`: valor não suportado", e.key)))?;
        set.push((e.key.to_string(), j));
    }
    let mut bind = Vec::new();
    for e in section("bind")? {
        match lit(&e)? {
            Lit::Str(s) => bind.push((e.key.to_string(), s)),
            _ => {
                return Err(at(
                    e.span.start,
                    format!("`{}`: esperado o nome registrado (\"..\")", e.key),
                ));
            }
        }
    }
    let mut defs = Vec::new();
    for e in section("defs")? {
        let k: std::borrow::Cow<'static, str> = e.key.to_string().into();
        defs.push(match lit(&e)? {
            Lit::Bool(b) => ShaderDefVal::Bool(k, b),
            Lit::Call(n, a) if n == "U32" && a.len() == 1 => match &a[0] {
                Lit::Num { value, int: true } if *value >= 0.0 => {
                    ShaderDefVal::UInt(k, *value as u32)
                }
                _ => return Err(at(e.span.start, "U32(n) com n inteiro ≥ 0".into())),
            },
            Lit::Call(n, a) if n == "I32" && a.len() == 1 => match &a[0] {
                Lit::Num { value, int: true } => ShaderDefVal::Int(k, *value as i32),
                _ => return Err(at(e.span.start, "I32(n) com n inteiro".into())),
            },
            _ => {
                return Err(at(
                    e.span.start,
                    format!("`{k}`: esperado true/false, U32(n) ou I32(n)"),
                ));
            }
        });
    }
    let dispatch = match get("dispatch") {
        None => return Err(MatError::Other(format!("{path}: falta `dispatch`"))),
        Some(e) => {
            let bad = || {
                at(e.span.start, "`dispatch`: Threads(x[, y, z]), Workgroups(..), PerElement(\"nome\") ou PerPixel(\"nome\")".into())
            };
            match lit(e)? {
                Lit::Call(n, a) if n == "Threads" => {
                    PresetDispatch::Threads(uvec3(&a).ok_or_else(bad)?)
                }
                Lit::Call(n, a) if n == "Workgroups" => {
                    PresetDispatch::Workgroups(uvec3(&a).ok_or_else(bad)?)
                }
                Lit::Call(n, a) if n == "PerElement" || n == "PerPixel" => match a.as_slice() {
                    [Lit::Str(s)] if n == "PerElement" => PresetDispatch::PerElement(s.clone()),
                    [Lit::Str(s)] => PresetDispatch::PerPixel(s.clone()),
                    _ => return Err(bad()),
                },
                _ => return Err(bad()),
            }
        }
    };
    let run = match get("run") {
        None => PresetRun::Every(RunEvery::Frame),
        Some(e) => {
            let bad = || {
                at(e.span.start, "`run`: Every(Frame), Every(FixedHz(hz)), Every(Fixed), Once, Manual ou OnChange".into())
            };
            match lit(e)? {
                Lit::Ident(i) if i == "Once" => PresetRun::Once,
                Lit::Ident(i) if i == "Manual" => PresetRun::Manual,
                Lit::Ident(i) if i == "OnChange" => PresetRun::OnChange,
                Lit::Call(n, a) if n == "Every" => match a.as_slice() {
                    [Lit::Ident(i)] if i == "Frame" => PresetRun::Every(RunEvery::Frame),
                    [Lit::Ident(i)] if i == "Fixed" => PresetRun::Every(RunEvery::Fixed),
                    [Lit::Call(f, h)] if f == "FixedHz" => match h.as_slice() {
                        [Lit::Num { value, .. }] => {
                            PresetRun::Every(RunEvery::FixedHz(*value as f32))
                        }
                        _ => return Err(bad()),
                    },
                    _ => return Err(bad()),
                },
                _ => return Err(bad()),
            }
        }
    };
    let stage = match get("stage") {
        None => GpuStage::FrameStart,
        Some(e) => match lit(e)? {
            Lit::Ident(i) => stage(&i).ok_or_else(|| {
                let names: Vec<String> = GpuStage::ALL.iter().map(|s| format!("{s:?}")).collect();
                let mut m = format!("estágio desconhecido `{i}`");
                if let Some(s) = did_you_mean(&i, names.iter().map(String::as_str)) {
                    m.push_str(&format!(" (você quis dizer `{s}`?)"));
                }
                at(e.span.start, m)
            })?,
            _ => {
                return Err(at(
                    e.span.start,
                    "`stage`: um GpuStage (FrameStart, ..)".into(),
                ));
            }
        },
    };
    let scope = match get("scope") {
        None => None,
        Some(e) => {
            let s = match lit(e)? {
                Lit::Ident(i) if i == "Global" => Scope::Global,
                Lit::Ident(i) if i == "PerView" => Scope::PerView,
                _ => return Err(at(e.span.start, "`scope`: Global ou PerView".into())),
            };
            let per_view = stage.is_per_view();
            if (s == Scope::PerView) != per_view {
                return Err(at(
                    e.span.start,
                    format!(
                        "`scope: {s:?}` não combina com `stage: {stage:?}` (FrameStart/FrameEnd são globais; os outros, por câmera)"
                    ),
                ));
            }
            Some(s)
        }
    };
    Ok(KernelPreset {
        kernel,
        set,
        bind,
        defs,
        dispatch,
        run,
        stage,
        scope,
        path: path.to_string(),
    })
}

/// Loader de `.kernel.ron`.
#[derive(TypePath, Default)]
pub struct KernelPresetLoader;

impl AssetLoader for KernelPresetLoader {
    type Asset = KernelPreset;
    type Settings = ();
    type Error = MatError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        ctx: &mut LoadContext<'_>,
    ) -> Result<KernelPreset, MatError> {
        let path = ctx.path().to_string();
        let mut bytes = Vec::new();
        reader
            .read_to_end(&mut bytes)
            .await
            .map_err(|e| MatError::Io {
                file: path.clone(),
                message: e.to_string(),
            })?;
        let src = String::from_utf8(bytes).map_err(|e| MatError::Io {
            file: path.clone(),
            message: e.to_string(),
        })?;
        parse_kernel_preset(&path, &src)
    }

    fn extensions(&self) -> &[&str] {
        &["kernel.ron"]
    }
}

/// Entidade cujo `ComputeJob` vem de um `.kernel.ron`.
#[derive(Component, Clone, Debug)]
pub struct KernelPresetJob(pub Handle<KernelPreset>);

/// Plugin dos presets (`.kernel.ron`).
pub struct KernelPresetPlugin;

impl Plugin for KernelPresetPlugin {
    fn build(&self, app: &mut App) {
        app.init_asset::<KernelPreset>()
            .register_asset_loader(KernelPresetLoader)
            .init_resource::<GpuResourceNames>()
            .add_systems(Update, apply_kernel_presets);
    }
}

/// Monta o `ComputeJob` e os componentes de execução a partir dos presets (novos, recarregados
/// ou com o registro de nomes mudado).
fn apply_kernel_presets(
    world: &mut World,
    mut cursor: Local<bevy::ecs::message::MessageCursor<AssetEvent<KernelPreset>>>,
) {
    let changed: Vec<AssetId<KernelPreset>> = {
        let events = world.resource::<Messages<AssetEvent<KernelPreset>>>();
        cursor
            .read(events)
            .filter_map(|e| match e {
                AssetEvent::Added { id } | AssetEvent::Modified { id } => Some(*id),
                _ => None,
            })
            .collect()
    };
    let names_changed = world.is_resource_changed::<GpuResourceNames>();
    let entities: Vec<(Entity, Handle<KernelPreset>, bool)> = world
        .query::<(Entity, Ref<KernelPresetJob>)>()
        .iter(world)
        .map(|(e, j)| (e, j.0.clone(), j.is_added()))
        .collect();
    for (e, h, added) in entities {
        if !(added || names_changed || changed.contains(&h.id())) {
            continue;
        }
        let Some(p) = world.resource::<Assets<KernelPreset>>().get(&h).cloned() else {
            continue; // ainda carregando: o `Added` do asset chama de novo
        };
        apply(world, e, &p);
    }
}

fn name_error(world: &mut World, e: Entity, p: &KernelPreset, what: &str, name: &str) {
    let names = world.resource::<GpuResourceNames>();
    let mut d = ShaderDiagnostic::error(format!(
        "{}: {what} `{name}` não está no GpuResourceNames",
        p.path
    ))
    .with_file(p.path.clone());
    if let Some(s) = did_you_mean(name, names.names()) {
        d = d.with_help(format!("você quis dizer `{s}`?"));
    }
    let msg = d.message.clone();
    if matches!(world.get::<JobStatus>(e), Some(JobStatus::Error(m)) if *m == msg) {
        return; // já reportado
    }
    error!("{d}");
    world.write_message(ShaderError(d));
    world
        .entity_mut(e)
        .remove::<ComputeJob>()
        .insert(JobStatus::Error(msg));
}

fn apply(world: &mut World, e: Entity, p: &KernelPreset) {
    let kernel = load_kernel_asset(world, &p.kernel);
    let mut job = ComputeJob::new(kernel).named(p.path.clone());
    for (binding, name) in &p.bind {
        let Some(r) = world
            .resource::<GpuResourceNames>()
            .get(name)
            .map(|r| r.resource().clone())
        else {
            return name_error(world, e, p, "recurso", name);
        };
        job = job.bind(binding.clone(), r);
    }
    for (k, v) in &p.set {
        job = job.set(k.clone(), v.clone());
    }
    for d in &p.defs {
        job = job.shader_def(d.clone());
    }
    let dispatch = match &p.dispatch {
        PresetDispatch::Threads(v) => Dispatch::threads_3d(*v),
        PresetDispatch::Workgroups(v) => Dispatch::workgroups(*v),
        PresetDispatch::PerElement(n) | PresetDispatch::PerPixel(n) => {
            match world.resource::<GpuResourceNames>().get(n) {
                Some(r) => r.dispatch(),
                None => return name_error(world, e, p, "dispatch", n),
            }
        }
    };
    let mut em = world.entity_mut(e);
    em.remove::<(RunEvery, RunOnce, RunManual, RunOnChange)>();
    em.insert((job, dispatch, p.stage));
    match p.run {
        PresetRun::Every(r) => em.insert(r),
        PresetRun::Once => em.insert(RunOnce),
        PresetRun::Manual => em.insert(RunManual),
        PresetRun::OnChange => em.insert(RunOnChange),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"(
        kernel: "shaders/erosion.wesl#erode",
        set: ( rate: 0.3, iterations: U32(50), rain: (0.01, 0.0) ),
        bind: ( heights: "terrain.heights", water: "terrain.water" ),
        defs: ( HIGH_QUALITY: true ),
        dispatch: PerElement("terrain.heights"),
        run: Every(Frame),
        stage: FrameStart, scope: Global,
    )"#;

    #[test]
    fn parses_design_example() {
        let p = parse_kernel_preset("jobs/erosion.kernel.ron", SRC).unwrap();
        assert_eq!(p.kernel, "shaders/erosion.wesl#erode");
        assert_eq!(p.set.len(), 3);
        assert_eq!(p.set[1].1.wgsl_type(), "u32");
        assert_eq!(p.set[2].1.wgsl_type(), "vec2<f32>");
        assert_eq!(p.bind[1], ("water".into(), "terrain.water".into()));
        assert_eq!(
            p.defs,
            vec![ShaderDefVal::Bool("HIGH_QUALITY".into(), true)]
        );
        assert_eq!(
            p.dispatch,
            PresetDispatch::PerElement("terrain.heights".into())
        );
        assert_eq!(p.run, PresetRun::Every(RunEvery::Frame));
        assert_eq!(p.stage, GpuStage::FrameStart);
    }

    #[test]
    fn errors_have_position_and_suggestion() {
        let e = parse_kernel_preset("j.kernel.ron", &SRC.replace("stage:", "stag:")).unwrap_err();
        assert!(e.to_string().contains("você quis dizer `stage`"), "{e}");
        assert!(e.to_string().starts_with("j.kernel.ron:"), "{e}");
        let e = parse_kernel_preset(
            "j.kernel.ron",
            &SRC.replace("scope: Global", "scope: PerView"),
        )
        .unwrap_err();
        assert!(e.to_string().contains("não combina"), "{e}");
        let e = parse_kernel_preset("j.kernel.ron", &SRC.replace("FrameStart", "FrameStrat"))
            .unwrap_err();
        assert!(e.to_string().contains("FrameStart"), "{e}");
    }
}
