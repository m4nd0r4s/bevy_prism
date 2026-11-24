//! Casos deliberadamente errados. Cada um fica atrás de uma feature:
//!   cargo build -p spike_g_gputype --example compile_fail --features compile_fail_vec3
//!   cargo build -p spike_g_gputype --example compile_fail --features compile_fail_mat3
//!   cargo build -p spike_g_gputype --example compile_fail --features compile_fail_array_vec3
//!   cargo build -p spike_g_gputype --example compile_fail --features compile_fail_uniform_array
//!   cargo build -p spike_g_gputype --example compile_fail --features compile_fail_f64
#![allow(dead_code, unused_imports)]
use bevy::math::*;
use spike_g_gputype::*;

/// Vec3 seguido de Vec3: em Rust `velocity` fica no offset 12, em WGSL no 16.
#[cfg(feature = "compile_fail_vec3")]
#[derive(GpuType, Clone, Copy)]
#[gpu(module = "game::boids")]
#[repr(C)]
pub struct Boid {
    pub position: Vec3,
    pub velocity: Vec3,
    pub flags: u32,
}

#[cfg(feature = "compile_fail_mat3")]
#[gpu_type(module = "game::xf", auto_pad)]
#[derive(Clone, Copy)]
pub struct Xf {
    pub basis: Mat3,
    pub scale: f32,
}

#[cfg(feature = "compile_fail_array_vec3")]
#[gpu_type(module = "game::path", auto_pad)]
#[derive(Clone, Copy)]
pub struct Path {
    pub points: [Vec3; 4],
}

#[cfg(feature = "compile_fail_uniform_array")]
#[gpu_type(module = "game::cfg", auto_pad, uniform)]
#[derive(Clone, Copy)]
pub struct Cfg {
    pub weights: [f32; 4],
    pub count: u32,
}

#[cfg(feature = "compile_fail_f64")]
#[gpu_type(module = "game::d", auto_pad)]
#[derive(Clone, Copy)]
pub struct D {
    pub x: f64,
}

fn main() {}
