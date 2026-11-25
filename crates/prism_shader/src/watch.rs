//! Observação de shaders: reflection em cache por `(shader, shader_defs)` e detecção de erros,
//! incluindo imports de módulos inexistentes (que o Bevy deixa pendentes para sempre).
//!
//! ## Custo
//!
//! Só os shaders registrados com [`ShaderWatch::watch`] são observados (o `prism_compute` registra
//! os shaders dos kernels; o usuário pode registrar os seus). A recomposição só acontece quando
//! chega um `AssetEvent<Shader>` (carga, hot reload, módulo gerado novo/alterado) ou quando um
//! shader acaba de ser registrado. Fora disso, o sistema só percorre as entradas com import
//! pendente para contar frames.
//!
//! ## Import faltante
//!
//! Um `ModuleNotFound` pode ser transitório: o arquivo importado ainda está carregando, ou o
//! módulo gerado ainda vai ser registrado. Por isso o erro só é emitido depois de
//! [`ShaderWatch::missing_import_grace_frames`] frames seguidos sem o módulo aparecer.

use bevy::asset::AssetId;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_bevy_compat::shader::ShaderDefVal;

use crate::diagnostic::{ShaderDiagnostic, ShaderError};
use crate::reflection::{MISSING_IMPORT, ReflectOptions, ShaderReflection, reflect_with};

type WatchKey = (AssetId<Shader>, Vec<ShaderDefVal>);

/// Estado observado de um shader.
#[derive(Debug)]
pub enum WatchStatus {
    /// Ainda não verificado (ou o asset ainda não carregou).
    Pending,
    /// Compõe e valida; a reflection está disponível.
    Ok(Box<ShaderReflection>),
    /// Falhou (o diagnóstico já foi emitido como [`ShaderError`], salvo import em período de
    /// carência).
    Err(ShaderDiagnostic),
}

#[derive(Debug)]
struct WatchEntry {
    // Mantém o shader vivo enquanto observado.
    _handle: Handle<Shader>,
    dirty: bool,
    status: WatchStatus,
    /// Frame em que o import faltante foi visto pela primeira vez (seguido).
    missing_since: Option<u32>,
    reported: Option<ShaderDiagnostic>,
}

/// Shaders observados pelo Prism.
#[derive(Resource, Debug)]
pub struct ShaderWatch {
    /// Quantos frames seguidos um import precisa ficar sem resolver antes de virar erro.
    /// Padrão: 60.
    pub missing_import_grace_frames: u32,
    /// Opções da reflection (capacidades do naga).
    pub options: ReflectOptions,
    entries: HashMap<WatchKey, WatchEntry>,
    /// Muda sempre que algum estado muda (ver [`Self::generation`]).
    generation: u64,
}

impl Default for ShaderWatch {
    fn default() -> Self {
        Self {
            missing_import_grace_frames: 60,
            options: ReflectOptions::default(),
            entries: HashMap::default(),
            generation: 0,
        }
    }
}

impl ShaderWatch {
    /// Passa a observar `shader` composto com `shader_defs`. Idempotente.
    pub fn watch(&mut self, shader: &Handle<Shader>, shader_defs: Vec<ShaderDefVal>) {
        let generation = &mut self.generation;
        self.entries
            .entry((shader.id(), shader_defs))
            .or_insert_with(|| {
                *generation += 1;
                WatchEntry {
                    _handle: shader.clone(),
                    dirty: true,
                    status: WatchStatus::Pending,
                    missing_since: None,
                    reported: None,
                }
            });
    }

    /// Deixa de observar `shader` com `shader_defs`.
    pub fn unwatch(&mut self, shader: impl Into<AssetId<Shader>>, shader_defs: &[ShaderDefVal]) {
        if self
            .entries
            .remove(&(shader.into(), shader_defs.to_vec()))
            .is_some()
        {
            self.generation += 1;
        }
    }

    /// Contador que muda sempre que o estado de alguma entrada pode ter mudado (entrada nova,
    /// removida ou verificada de novo). Permite a quem consulta [`Self::status`] todo frame
    /// pular a consulta enquanto ele não muda.
    #[doc(hidden)]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Estado atual de `shader` com `shader_defs`, se observado.
    pub fn status(
        &self,
        shader: impl Into<AssetId<Shader>>,
        shader_defs: &[ShaderDefVal],
    ) -> Option<&WatchStatus> {
        self.entries
            .get(&(shader.into(), shader_defs.to_vec()))
            .map(|e| &e.status)
    }

    /// Reflection em cache de `shader` com `shader_defs`, se compôs sem erro.
    pub fn reflection(
        &self,
        shader: impl Into<AssetId<Shader>>,
        shader_defs: &[ShaderDefVal],
    ) -> Option<&ShaderReflection> {
        match self.status(shader, shader_defs)? {
            WatchStatus::Ok(r) => Some(r),
            _ => None,
        }
    }

    /// Número de shaders observados.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` se nenhum shader é observado.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Extensão do [`App`] para observar shaders.
pub trait ShaderWatchAppExt {
    /// Observa `shader` com `shader_defs` (ver [`ShaderWatch::watch`]).
    fn watch_shader(
        &mut self,
        shader: &Handle<Shader>,
        shader_defs: Vec<ShaderDefVal>,
    ) -> &mut Self;
}

impl ShaderWatchAppExt for App {
    fn watch_shader(
        &mut self,
        shader: &Handle<Shader>,
        shader_defs: Vec<ShaderDefVal>,
    ) -> &mut Self {
        self.world_mut()
            .get_resource_or_init::<ShaderWatch>()
            .watch(shader, shader_defs);
        self
    }
}

/// Sistema: recompõe os shaders observados quando algo muda e emite [`ShaderError`].
pub fn check_watched_shaders(
    mut events: MessageReader<AssetEvent<Shader>>,
    shaders: Res<Assets<Shader>>,
    mut watch: ResMut<ShaderWatch>,
    mut errors: MessageWriter<ShaderError>,
    mut frame: Local<u32>,
) {
    *frame = frame.wrapping_add(1);
    let now = *frame;
    let changed = events.read().count() > 0;
    let grace = watch.missing_import_grace_frames;
    let ShaderWatch {
        options,
        entries,
        generation,
        ..
    } = &mut *watch;
    // O mesmo erro em várias variantes (defs diferentes) do mesmo shader sai uma vez só.
    let mut emitted: Vec<ShaderDiagnostic> = Vec::new();
    for ((id, defs), entry) in entries.iter_mut() {
        if changed {
            entry.dirty = true;
        }
        if entry.dirty {
            entry.dirty = false;
            *generation += 1;
            if shaders.get(*id).is_none() {
                // Ainda carregando: o `AssetEvent` de carga marca de novo.
                entry.status = WatchStatus::Pending;
                continue;
            }
            match reflect_with(&shaders, *id, defs, options) {
                Ok(r) => {
                    entry.status = WatchStatus::Ok(Box::new(r));
                    entry.missing_since = None;
                    entry.reported = None;
                }
                Err(d) => {
                    let missing = d.code.as_deref() == Some(MISSING_IMPORT);
                    if missing {
                        entry.missing_since.get_or_insert(now);
                    } else {
                        entry.missing_since = None;
                    }
                    entry.status = WatchStatus::Err(d);
                }
            }
        }
        let WatchStatus::Err(d) = &entry.status else {
            continue;
        };
        let due = match entry.missing_since {
            Some(since) => now.wrapping_sub(since) >= grace,
            None => true,
        };
        if due && entry.reported.as_ref() != Some(d) {
            if !emitted.contains(d) {
                error!("{d}");
                errors.write(ShaderError(d.clone()));
                emitted.push(d.clone());
            }
            entry.reported = Some(d.clone());
        }
    }
}
