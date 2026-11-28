//! Compute thread inspector (`docs/phase-4-design.md` §4.4): the report. Reading the job's
//! bindings before/after the dispatch is done by `prism_compute` (which knows the jobs and the
//! reflection), which fills in [`ThreadReport::bindings`].

use bevy::math::UVec3;
use bevy::prelude::*;

use crate::watch::WatchValue;

/// Element `linear(gid)` of one of the job's `var<storage>`s, read before and after the dispatch.
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadBinding {
    /// Binding name in the shader.
    pub name: String,
    /// WGSL type of the element.
    pub element_type: String,
    /// Index of the element read.
    pub index: u64,
    /// Element bytes in the frame before the dispatch (`None`: not read yet).
    pub before: Option<Vec<u8>>,
    /// Element bytes after the dispatch (the whole buffer read at the end of frame `frame`).
    pub after: Option<Vec<u8>>,
    /// Main-world frame of the `after` readback (`before` is the readback preceding it).
    pub frame: u32,
    /// Fields (`name`, byte offset, WGSL type) of the element, if it is a known struct.
    pub fields: Vec<(String, u32, String)>,
    /// The buffer cannot be read ("not readable (no COPY_SRC)"): `before`/`after` stay `None`.
    pub error: Option<String>,
}

impl ThreadBinding {
    /// The bytes (before/after) as a `T` (`None` without data or with the wrong size).
    pub fn read<T: bytemuck::AnyBitPattern>(bytes: Option<&Vec<u8>>) -> Option<T> {
        let b = bytes?;
        (b.len() == size_of::<T>()).then(|| bytemuck::pod_read_unaligned(b))
    }
}

/// Thread inspector report (one frame).
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadReport {
    /// Selected job.
    pub job: Entity,
    /// Selected `global_invocation_id`.
    pub gid: UVec3,
    /// Main-world frame that requested the readback.
    pub frame: u32,
    /// Invocations that called `debug::select_thread` and were the selected thread (0 if the
    /// kernel does not use `debug::select_thread`).
    pub hits: u32,
    /// The thread's `debug::watch_*` values.
    pub watch: Vec<(u32, WatchValue)>,
    /// Elements of the job's storage bindings (filled in by `prism_compute`).
    pub bindings: Vec<ThreadBinding>,
}
