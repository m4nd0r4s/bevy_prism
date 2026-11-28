//! R5 (prism-aov.28): a kernel with more storage buffers than the per-stage limit fails
//! validation (without reaching wgpu) with the list of bindings in `JobStatus::Error`/`ShaderError`.
//! The WebGPU limit (8) is forced with `set_storage_buffer_limit_override`; with the device limit
//! (31 on the M4's Metal) the same kernel runs.
//!
//! Separate binary: the forced limit is process-global.
//!
//!   cargo test -p prism_compute --test storage_limit

use std::panic::{AssertUnwindSafe, catch_unwind};

use bevy::math::UVec3;
use prism_compute::prelude::*;
use prism_gpu::capabilities::{
    WEBGPU_MAX_STORAGE_BUFFERS_PER_STAGE, set_storage_buffer_limit_override, storage_buffer_limit,
};
use prism_gpu::prelude::*;
use prism_test::{GpuTestContext, prism_test};

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/many_storage.wesl", entry = "main")]
struct ManyStorage {
    #[storage(read)]
    a0: GpuBuffer<u32>,
    #[storage(read)]
    a1: GpuBuffer<u32>,
    #[storage(read)]
    a2: GpuBuffer<u32>,
    #[storage(read)]
    a3: GpuBuffer<u32>,
    #[storage(read)]
    a4: GpuBuffer<u32>,
    #[storage(read)]
    a5: GpuBuffer<u32>,
    #[storage(read)]
    a6: GpuBuffer<u32>,
    #[storage(read)]
    a7: GpuBuffer<u32>,
    #[storage(write)]
    out: GpuBuffer<u32>,
}

/// The same kernel, to run with the device limit (validation of each kernel type is memoized; the
/// limit does not change at runtime outside tests).
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/many_storage_native.wesl", entry = "main")]
struct ManyStorageNative {
    #[storage(read)]
    a0: GpuBuffer<u32>,
    #[storage(read)]
    a1: GpuBuffer<u32>,
    #[storage(read)]
    a2: GpuBuffer<u32>,
    #[storage(read)]
    a3: GpuBuffer<u32>,
    #[storage(read)]
    a4: GpuBuffer<u32>,
    #[storage(read)]
    a5: GpuBuffer<u32>,
    #[storage(read)]
    a6: GpuBuffer<u32>,
    #[storage(read)]
    a7: GpuBuffer<u32>,
    #[storage(write)]
    out: GpuBuffer<u32>,
}

#[test]
fn message_lists_the_bindings() {
    let k = ManyStorage::bindings();
    let e = prism_compute::check_storage_buffer_limit("many_storage", &k, 8).unwrap_err();
    assert!(e.message.contains("9 storage buffers"), "{e}");
    assert!(e.message.contains("above the limit (8 per stage)"), "{e}");
    for name in ["a0", "a7", "out"] {
        assert!(
            e.message.contains(&format!("`{name}`: GpuBuffer<u32>")),
            "{e}"
        );
    }
    assert!(
        e.message.contains("storage_limit.rs:"),
        "Rust location: {e}"
    );
    assert!(prism_compute::check_storage_buffer_limit("many_storage", &k, 9).is_ok());
}

#[prism_test]
fn kernel_over_the_limit_fails_with_the_list(gpu: &mut GpuTestContext) {
    gpu.update();
    let device = storage_buffer_limit().expect("device limit");
    println!("device max_storage_buffers_per_shader_stage: {device}");
    let ones = gpu.buffer(vec![1u32; 4]);
    let out = gpu.buffer(vec![0u32; 1]);
    let k = ManyStorage {
        a0: ones.clone(),
        a1: ones.clone(),
        a2: ones.clone(),
        a3: ones.clone(),
        a4: ones.clone(),
        a5: ones.clone(),
        a6: ones.clone(),
        a7: ones.clone(),
        out: out.clone(),
    };
    set_storage_buffer_limit_override(Some(WEBGPU_MAX_STORAGE_BUFFERS_PER_STAGE));
    let r = catch_unwind(AssertUnwindSafe(|| {
        gpu.run(k, Dispatch::Workgroups(UVec3::ONE));
    }));
    set_storage_buffer_limit_override(None);
    if device > WEBGPU_MAX_STORAGE_BUFFERS_PER_STAGE {
        // With the device limit, the same layout runs.
        let n = ManyStorageNative {
            a0: ones.clone(),
            a1: ones.clone(),
            a2: ones.clone(),
            a3: ones.clone(),
            a4: ones.clone(),
            a5: ones.clone(),
            a6: ones.clone(),
            a7: ones.clone(),
            out: out.clone(),
        };
        gpu.run(n, Dispatch::Workgroups(UVec3::ONE));
        assert_eq!(gpu.read(&out), [8]);
    }
    let msg = r
        .expect_err("above the limit the kernel should fail")
        .downcast::<String>()
        .map(|s| *s)
        .unwrap_or_default();
    println!("{msg}");
    assert!(msg.contains("above the limit (8 per stage)"), "{msg}");
    assert!(msg.contains("`a0`") && msg.contains("`out`"), "{msg}");
}

/// prism-aov.38: storage textures and uniform buffers count too (on the CPU, no device).
#[test]
fn kernel_limits_count_storage_textures_and_uniforms() {
    use prism_compute::{Access, KernelBinding, ViewResource, check_stage_limit};
    use prism_gpu::capabilities::{
        StageResource, WEBGPU_MAX_STORAGE_TEXTURES_PER_STAGE, WEBGPU_MAX_UNIFORM_BUFFERS_PER_STAGE,
    };
    const TEX: [&str; 5] = ["t0", "t1", "t2", "t3", "t4"];
    let textures: Vec<KernelBinding> = TEX
        .iter()
        .enumerate()
        .map(|(i, n)| {
            KernelBinding::storage_texture(n, i as u32, Access::Write, "rgba8unorm", false, "", "")
        })
        .collect();
    let e = check_stage_limit(
        "tex",
        &textures,
        StageResource::StorageTextures,
        WEBGPU_MAX_STORAGE_TEXTURES_PER_STAGE,
    )
    .unwrap_err();
    let msg = e.to_string();
    println!("{msg}");
    assert!(
        msg.contains("5 storage textures in the compute stage"),
        "{msg}"
    );
    assert!(msg.contains("`t4`"), "{msg}");
    // Storage buffers do not count the textures.
    assert!(check_stage_limit("tex", &textures, StageResource::StorageBuffers, 0).is_ok());

    const UNI: [&str; 13] = [
        "u0", "u1", "u2", "u3", "u4", "u5", "u6", "u7", "u8", "u9", "u10", "u11", "u12",
    ];
    let mut uniforms: Vec<KernelBinding> = UNI[..12]
        .iter()
        .enumerate()
        .map(|(i, n)| KernelBinding::uniform::<u32>(n, i as u32, "u32", ""))
        .collect();
    let limit = WEBGPU_MAX_UNIFORM_BUFFERS_PER_STAGE;
    assert!(check_stage_limit("uni", &uniforms, StageResource::UniformBuffers, limit).is_ok());
    // `#[view]` (the view uniform) is the 13th.
    uniforms.push(KernelBinding::view(
        UNI[12],
        0,
        ViewResource::Uniform,
        "ViewBinding",
        "",
    ));
    let e = check_stage_limit("uni", &uniforms, StageResource::UniformBuffers, limit).unwrap_err();
    let msg = e.to_string();
    println!("{msg}");
    assert!(
        msg.contains("13 uniform buffers in the compute stage"),
        "{msg}"
    );
    assert!(msg.contains("`u12`"), "{msg}");
}
