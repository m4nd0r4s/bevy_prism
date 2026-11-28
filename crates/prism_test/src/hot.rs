//! Harness de hot reload (`docs/phase-4-design.md` §6.1, B7).
//!
//! Com [`GpuTestConfig::hot_reload`](crate::GpuTestConfig::hot_reload), a fonte de assets
//! `Default` do [`GpuTestContext`](crate::GpuTestContext) vira uma pasta **em memória** (`MemoryAssetReader` + `Dir`)
//! com um watcher falso que entrega o `Sender<AssetSourceEvent>` do Bevy — o mesmo padrão dos
//! testes do `bevy_asset` (`lib.rs:2590-2625`), sem a feature `file_watcher` (o `notify` não está
//! no lockfile). O caminho até o `AssetServer` é o do watcher real (`queue_ancestors` incluído):
//! um `.mat.ron` modificado recarrega os filhos que o leram com `read_asset_bytes`.
//!
//! Os arquivos de `<crate>/assets/` são copiados para a memória na criação; os módulos embutidos
//! (`embedded://`) continuam na fonte `embedded`.
//!
//! ```no_run
//! use prism_test::{GpuTestConfig, GpuTestContext};
//!
//! let mut gpu = GpuTestContext::with_config(GpuTestConfig { hot_reload: true, ..Default::default() }).unwrap();
//! let fs = gpu.hot_assets().unwrap().clone();
//! fs.write("materials/rock.mat.ron", "( params: ( moss_amount: 0.3 ) )");
//! // ... carregar, avançar frames ...
//! fs.modify("materials/rock.mat.ron", "( params: ( moss_amount: 0.9 ) )");
//! ```

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::asset::io::memory::{Dir, MemoryAssetReader};
use bevy::asset::io::{AssetSourceBuilder, AssetSourceEvent, AssetSourceId, AssetWatcher};
use bevy::prelude::*;

type Send_ = Arc<dyn Fn(AssetSourceEvent) + Send + Sync>;

/// A pasta de assets em memória de um [`GpuTestContext`](crate::GpuTestContext) com hot reload.
#[derive(Clone)]
pub struct HotAssets {
    dir: Dir,
    sender: Arc<Mutex<Option<Send_>>>,
}

struct FakeWatcher;
impl AssetWatcher for FakeWatcher {}

impl HotAssets {
    /// Registra a fonte `Default` em memória em `app` (antes do `AssetPlugin`).
    pub(crate) fn install(app: &mut App) -> Self {
        let dir = Dir::default();
        let reader = MemoryAssetReader { root: dir.clone() };
        let sender: Arc<Mutex<Option<Send_>>> = Arc::default();
        let slot = sender.clone();
        app.register_asset_source(
            AssetSourceId::Default,
            AssetSourceBuilder::new(move || Box::new(reader.clone())).with_watcher(move |s| {
                let f: Send_ = Arc::new(move |e| {
                    let _ = s.try_send(e);
                });
                *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(f);
                Some(Box::new(FakeWatcher))
            }),
        );
        let hot = Self { dir, sender };
        if let Some(root) = std::env::var_os("CARGO_MANIFEST_DIR") {
            hot.copy_dir(&PathBuf::from(root).join("assets"), Path::new(""));
        }
        hot
    }

    fn copy_dir(&self, from: &Path, to: &Path) {
        let Ok(entries) = std::fs::read_dir(from) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            let rel = to.join(e.file_name());
            if p.is_dir() {
                self.copy_dir(&p, &rel);
            } else if let Ok(bytes) = std::fs::read(&p) {
                self.dir.insert_asset(&rel, bytes);
            }
        }
    }

    fn send(&self, e: AssetSourceEvent) {
        let s = self
            .sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        match s {
            Some(f) => f(e),
            None => {
                panic!("prism_test: o watcher falso não foi criado (hot_reload sem AssetPlugin?)")
            }
        }
    }

    /// Grava `path` sem avisar o watcher (estado inicial, antes de carregar).
    pub fn write(&self, path: &str, text: &str) {
        self.dir.insert_asset_text(Path::new(path), text);
    }

    /// Grava bytes sem avisar o watcher.
    pub fn write_bytes(&self, path: &str, bytes: Vec<u8>) {
        self.dir.insert_asset(Path::new(path), bytes);
    }

    /// Grava `path` e manda `AssetSourceEvent::ModifiedAsset` (como o watcher real).
    pub fn modify(&self, path: &str, text: &str) {
        self.write(path, text);
        self.send(AssetSourceEvent::ModifiedAsset(PathBuf::from(path)));
    }

    /// Manda `AssetSourceEvent::ModifiedAsset` sem gravar (o arquivo já foi gravado por outro
    /// caminho, ex.: o save-back do `prism_asset` com um `MatStore` sobre a [`Self::dir`]).
    pub fn notify(&self, path: &str) {
        self.send(AssetSourceEvent::ModifiedAsset(PathBuf::from(path)));
    }

    /// Como [`Self::modify`], com bytes.
    pub fn modify_bytes(&self, path: &str, bytes: Vec<u8>) {
        self.write_bytes(path, bytes);
        self.send(AssetSourceEvent::ModifiedAsset(PathBuf::from(path)));
    }

    /// Conteúdo atual de `path` como texto.
    pub fn read(&self, path: &str) -> Option<String> {
        self.dir
            .get_asset(Path::new(path))
            .map(|d| String::from_utf8_lossy(d.value()).into_owned())
    }

    /// Remove `path` e manda `AssetSourceEvent::RemovedAsset`.
    pub fn remove(&self, path: &str) {
        self.dir.remove_asset(Path::new(path));
        self.send(AssetSourceEvent::RemovedAsset(PathBuf::from(path)));
    }

    /// A `Dir` em memória.
    pub fn dir(&self) -> &Dir {
        &self.dir
    }
}
