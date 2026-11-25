//! R5 (prism-aov.28): um kernel com mais storage buffers do que o limite por estágio falha na
//! validação (sem chegar ao wgpu) com a lista dos bindings no `JobStatus::Error`/`ShaderError`.
//! O limite do WebGPU (8) é forçado com `set_storage_buffer_limit_override`; com o limite do
//! device (31 no Metal do M4) o mesmo kernel roda.
//!
//! Binário próprio: o limite forçado é global ao processo.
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

/// O mesmo kernel, para rodar com o limite do device (a validação de cada tipo de kernel é
/// memorizada; o limite não muda em runtime fora dos testes).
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
    assert!(e.message.contains("acima do limite (8 por estágio)"), "{e}");
    for name in ["a0", "a7", "out"] {
        assert!(
            e.message.contains(&format!("`{name}`: GpuBuffer<u32>")),
            "{e}"
        );
    }
    assert!(e.message.contains("storage_limit.rs:"), "posição Rust: {e}");
    assert!(prism_compute::check_storage_buffer_limit("many_storage", &k, 9).is_ok());
}

#[prism_test]
fn kernel_over_the_limit_fails_with_the_list(gpu: &mut GpuTestContext) {
    gpu.update();
    let device = storage_buffer_limit().expect("limite do device");
    println!("max_storage_buffers_per_shader_stage do device: {device}");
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
        // Com o limite do device, o mesmo layout roda.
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
        .expect_err("acima do limite o kernel deveria falhar")
        .downcast::<String>()
        .map(|s| *s)
        .unwrap_or_default();
    println!("{msg}");
    assert!(msg.contains("acima do limite (8 por estágio)"), "{msg}");
    assert!(msg.contains("`a0`") && msg.contains("`out`"), "{msg}");
}
