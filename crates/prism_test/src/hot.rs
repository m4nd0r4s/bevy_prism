//! Hot reload harness (`docs/phase-4-design.md` §6.1, B7).
//!
//! With [`GpuTestConfig::hot_reload`](crate::GpuTestConfig::hot_reload), the `Default` asset
//! source of the [`GpuTestContext`](crate::GpuTestContext) becomes an **in-memory** folder
//! (`MemoryAssetReader` + `Dir`) with a fake watcher that hands out Bevy's
//! `Sender<AssetSourceEvent>` — the same pattern as `bevy_asset`'s tests (`lib.rs:2590-2625`),
//! without the `file_watcher` feature (`notify` is not in the lockfile). The path to the
//! `AssetServer` is the real watcher's (`queue_ancestors` included): a modified `.mat.ron`
//! reloads the children that read it with `read_asset_bytes`.
//!
//! The files in `<crate>/assets/` are copied into memory on creation; built-in modules
//! (`embedded://`) stay in the `embedded` source.
//!
//! ```no_run
//! use prism_test::{GpuTestConfig, GpuTestContext};
//!
//! let mut gpu = GpuTestContext::with_config(GpuTestConfig { hot_reload: true, ..Default::default() }).unwrap();
//! let fs = gpu.hot_assets().unwrap().clone();
//! fs.write("materials/rock.mat.ron", "( params: ( moss_amount: 0.3 ) )");
//! // ... load, advance frames ...
//! fs.modify("materials/rock.mat.ron", "( params: ( moss_amount: 0.9 ) )");
//! ```

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::asset::io::memory::{Dir, MemoryAssetReader};
use bevy::asset::io::{AssetSourceBuilder, AssetSourceEvent, AssetSourceId, AssetWatcher};
use bevy::prelude::*;

type Send_ = Arc<dyn Fn(AssetSourceEvent) + Send + Sync>;

/// The in-memory assets folder of a [`GpuTestContext`](crate::GpuTestContext) with hot reload.
#[derive(Clone)]
pub struct HotAssets {
    dir: Dir,
    sender: Arc<Mutex<Option<Send_>>>,
}

struct FakeWatcher;
impl AssetWatcher for FakeWatcher {}

impl HotAssets {
    /// Registers the in-memory `Default` source in `app` (before the `AssetPlugin`).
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
                panic!(
                    "prism_test: the fake watcher was not created (hot_reload without AssetPlugin?)"
                )
            }
        }
    }

    /// Writes `path` without notifying the watcher (initial state, before loading).
    pub fn write(&self, path: &str, text: &str) {
        self.dir.insert_asset_text(Path::new(path), text);
    }

    /// Writes bytes without notifying the watcher.
    pub fn write_bytes(&self, path: &str, bytes: Vec<u8>) {
        self.dir.insert_asset(Path::new(path), bytes);
    }

    /// Writes `path` and sends `AssetSourceEvent::ModifiedAsset` (like the real watcher).
    pub fn modify(&self, path: &str, text: &str) {
        self.write(path, text);
        self.send(AssetSourceEvent::ModifiedAsset(PathBuf::from(path)));
    }

    /// Sends `AssetSourceEvent::ModifiedAsset` without writing (the file was already written some
    /// other way, e.g. `prism_asset`'s save-back with a `MatStore` over [`Self::dir`]).
    pub fn notify(&self, path: &str) {
        self.send(AssetSourceEvent::ModifiedAsset(PathBuf::from(path)));
    }

    /// Like [`Self::modify`], with bytes.
    pub fn modify_bytes(&self, path: &str, bytes: Vec<u8>) {
        self.write_bytes(path, bytes);
        self.send(AssetSourceEvent::ModifiedAsset(PathBuf::from(path)));
    }

    /// Current contents of `path` as text.
    pub fn read(&self, path: &str) -> Option<String> {
        self.dir
            .get_asset(Path::new(path))
            .map(|d| String::from_utf8_lossy(d.value()).into_owned())
    }

    /// Removes `path` and sends `AssetSourceEvent::RemovedAsset`.
    pub fn remove(&self, path: &str) {
        self.dir.remove_asset(Path::new(path));
        self.send(AssetSourceEvent::RemovedAsset(PathBuf::from(path)));
    }

    /// The in-memory `Dir`.
    pub fn dir(&self) -> &Dir {
        &self.dir
    }
}
