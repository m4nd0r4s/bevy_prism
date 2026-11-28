//! Spike B / Q3 — weak vs strong ordering under `ScheduleBuildSettings::shuffle_seed`.
//!
//! Reproduces the mechanism of Bevy 0.20's `RenderContext`: each system records "commands" into a
//! `Deferred<SystemBuffer>`, and `SystemBuffer::queue` appends them to a shared resource
//! (like `RenderContextState` → `PendingCommandBuffers`). The order in that resource is the
//! GPU submission order.
//!
//! Variants per pair (X must come before Y, both "touch the same GPU buffer", no ECS conflict):
//!   none      : no ordering
//!   weak      : X.before_weak(Y), systems with Deferred (like RenderContext)
//!   strong    : X.before(Y)
//!   weak_nodef: X.before_weak(Y), systems WITHOUT Deferred (write into a Mutex inside a Res)

use bevy_ecs::prelude::*;
use bevy_ecs::schedule::{ScheduleBuildSettings, ScheduleLabel};
use bevy_ecs::system::{Deferred, SystemBuffer, SystemMeta};
use bevy_ecs::world::DeferredWorld;
use std::sync::Mutex;

#[derive(Resource, Default)]
struct PendingCommands(Vec<&'static str>);

#[derive(Resource, Default)]
struct SharedGpuBuffer; // "the same GPU buffer": read-only in the ECS

#[derive(Resource, Default)]
struct MutexLog(Mutex<Vec<&'static str>>);

#[derive(Default)]
struct FakeRenderContext(Vec<&'static str>);
impl SystemBuffer for FakeRenderContext {
    fn queue(&mut self, _meta: &SystemMeta, mut world: DeferredWorld) {
        let mut p = world.resource_mut::<PendingCommands>();
        p.0.append(&mut self.0);
    }
}

fn x(mut ctx: Deferred<FakeRenderContext>, _b: Res<SharedGpuBuffer>) {
    ctx.0.push("X");
}
fn y(mut ctx: Deferred<FakeRenderContext>, _b: Res<SharedGpuBuffer>) {
    ctx.0.push("Y");
}
fn x_nodef(log: Res<MutexLog>, _b: Res<SharedGpuBuffer>) {
    log.0.lock().unwrap().push("X");
}
fn y_nodef(log: Res<MutexLog>, _b: Res<SharedGpuBuffer>) {
    log.0.lock().unwrap().push("Y");
}
// Unrelated "filler" systems, to give the shuffle more nodes to permute.
fn f1(_b: Res<SharedGpuBuffer>) {}
fn f2(_b: Res<SharedGpuBuffer>) {}
fn f3(_b: Res<SharedGpuBuffer>) {}

#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash)]
struct S;

fn run(variant: &str, seed: u64, auto_sync: bool) -> String {
    let mut world = World::new();
    world.init_resource::<PendingCommands>();
    world.init_resource::<SharedGpuBuffer>();
    world.init_resource::<MutexLog>();
    let mut schedule = Schedule::new(S);
    schedule.set_build_settings(ScheduleBuildSettings {
        auto_insert_apply_deferred: auto_sync, // false = Core3d/Core2d; true = RenderGraph
        shuffle_seed: Some(seed),
        ..Default::default()
    });
    schedule.add_systems((f1, f2, f3));
    match variant {
        "none" => {
            schedule.add_systems((x, y));
        }
        "weak" => {
            schedule.add_systems((x, y).chain_weak());
        }
        "strong" => {
            schedule.add_systems((x, y).chain());
        }
        "weak_nodef" => {
            schedule.add_systems((x_nodef, y_nodef).chain_weak());
        }
        _ => unreachable!(),
    }
    // Two frames to stabilize
    schedule.run(&mut world);
    world.resource_mut::<PendingCommands>().0.clear();
    world.resource::<MutexLog>().0.lock().unwrap().clear();
    schedule.run(&mut world);
    let mut out: Vec<_> = world.resource::<PendingCommands>().0.clone();
    out.extend(world.resource::<MutexLog>().0.lock().unwrap().iter().copied());
    out.join("")
}

fn main() {
    bevy_tasks::ComputeTaskPool::get_or_init(bevy_tasks::TaskPool::default);
    let mut ok = true;
    for auto_sync in [false, true] {
        println!(
            "--- auto_insert_apply_deferred = {auto_sync} ({})",
            if auto_sync { "like RenderGraph" } else { "like Core3d/Core2d" }
        );
        for variant in ["none", "weak", "strong", "weak_nodef"] {
            let orders: Vec<String> = (0..16u64).map(|seed| run(variant, seed * 7919 + 1, auto_sync)).collect();
            let xy = orders.iter().filter(|o| *o == "XY").count();
            let yx = orders.iter().filter(|o| *o == "YX").count();
            println!("{variant:>10}: XY={xy:2} YX={yx:2}  (16 seeds) {:?}", orders);
            match variant {
                "weak" | "strong" => ok &= yx == 0,
                _ => {}
            }
        }
    }
    println!("{}", if ok { "PASS (weak with Deferred and strong preserve X→Y across 16 seeds)" } else { "FAIL" });
}
