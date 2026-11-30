//! Thread inspector: reading around **one dispatch** and choosing which dispatch (prism-0cz.21;
//! `docs/phase-4-design.md` §4.4). Requires the `debug` feature:
//!
//!   cargo test -p prism_compute --features debug --test debug_thread_scope
//!
//! - `band_is_the_chosen_dispatch`: two jobs write the same buffer (`output = input * 2 + 1`, then
//!   `output *= 10`). Selecting the first, `after` is what it wrote (not the end-of-frame value,
//!   which includes the second); selecting the second, `before` is the first's result and `after`
//!   its own.
//! - `sequence_step_is_selectable`: a `ComputeSequence` of the same two dispatches; `step: Some(n)`
//!   debugs only step `n` (one `select_thread` hit, its watch values, its element band).
//! - `command_dispatch_by_label`: a `GpuCommands` dispatch selected by its label.
//! - `per_view_slot_is_selectable`: a `#[view]` job in two cameras; a view slot in the scope makes
//!   only that view's dispatch the selected one.

use bevy::camera::RenderTarget;
use bevy::prelude::*;
use prism_bevy_compat::render::TextureFormat;
use prism_compute::load_kernel_asset;
use prism_compute::prelude::*;
use prism_debug::{
    DebugReports, DebugSelection, DebugThreadScope, DebugWatch, ThreadBinding, WatchValue,
};
use prism_gpu::GpuBuffer;
use prism_test::{GpuTestContext, prism_test};

const GID: UVec3 = UVec3::new(37, 0, 0);

struct Scene {
    input: Vec<f32>,
    out: GpuBuffer<f32>,
    affine: ComputeJob,
    scale: ComputeJob,
}

fn scene(gpu: &mut GpuTestContext) -> Scene {
    let affine = load_kernel_asset(gpu.world_mut(), "shaders/dbg_affine.wesl#main");
    let scale = load_kernel_asset(gpu.world_mut(), "shaders/dbg_scale.wesl#main");
    let input: Vec<f32> = (0..256).map(|i| i as f32 * 0.5).collect();
    let a = gpu.buffer(input.clone());
    let out = gpu.buffer(vec![0.0f32; 256]);
    Scene {
        input,
        affine: ComputeJob::new(affine)
            .bind("input", &a)
            .bind("output", &out),
        scale: ComputeJob::new(scale).bind("output", &out),
        out,
    }
}

fn wait_ready(gpu: &mut GpuTestContext, jobs: &[Entity]) {
    for &job in jobs {
        gpu.update_until("the job", 600, |w| {
            w.entity(job)
                .get::<JobStatus>()
                .is_some_and(|s| s.is_ready())
        });
    }
}

fn binding(gpu: &GpuTestContext, name: &str) -> ThreadBinding {
    gpu.world()
        .resource::<DebugReports>()
        .thread_bindings
        .iter()
        .find(|b| b.name == name)
        .unwrap_or_else(|| panic!("no `{name}` binding"))
        .clone()
}

fn f(b: &Option<Vec<u8>>) -> f32 {
    ThreadBinding::read::<f32>(b.as_ref()).expect("an f32 element")
}

/// Waits for `output[GID]` to be read around the dispatch (the band stamp is set).
fn wait_band(gpu: &mut GpuTestContext) -> ThreadBinding {
    gpu.update_until("the band", 120, |w| {
        w.resource::<DebugReports>()
            .thread_bindings
            .iter()
            .any(|b| b.name == "output" && b.after.is_some())
    });
    gpu.update_n(2);
    binding(gpu, "output")
}

#[prism_test]
fn band_is_the_chosen_dispatch(gpu: &mut GpuTestContext) {
    let s = scene(gpu);
    let a = gpu.spawn((
        s.affine.clone(),
        Dispatch::per_element(&s.out),
        JobOrder(0),
        DebugWatch::labels(["v", "i"]),
    ));
    let b = gpu.spawn((s.scale.clone(), Dispatch::per_element(&s.out), JobOrder(1)));
    wait_ready(gpu, &[a, b]);
    gpu.update_n(5);
    let i = GID.x as usize;
    let first = s.input[i] * 2.0 + 1.0;

    // The end-of-frame value includes the second job.
    assert_eq!(
        gpu.read(&s.out)[i],
        first * 10.0,
        "the buffer after the frame"
    );

    gpu.world_mut()
        .insert_resource(DebugSelection::Thread { job: a, gid: GID });
    let o = wait_band(gpu);
    println!("first job: before {} after {}", f(&o.before), f(&o.after));
    assert_eq!(
        f(&o.after),
        first,
        "after = right after the chosen dispatch"
    );
    assert_eq!(
        f(&o.before),
        first * 10.0,
        "before = the previous frame's final value"
    );

    gpu.world_mut()
        .insert_resource(DebugSelection::Thread { job: b, gid: GID });
    gpu.update_until("the second job's band", 120, |w| {
        let r = w.resource::<DebugReports>();
        r.thread.as_ref().is_some_and(|t| t.job == b)
            && r.thread_bindings
                .iter()
                .any(|x| x.name == "output" && x.after.is_some())
    });
    gpu.update_n(2);
    let o = binding(gpu, "output");
    println!("second job: before {} after {}", f(&o.before), f(&o.after));
    assert_eq!(f(&o.before), first, "before = the first job's result");
    assert_eq!(f(&o.after), first * 10.0);
}

#[prism_test]
fn sequence_step_is_selectable(gpu: &mut GpuTestContext) {
    let s = scene(gpu);
    let seq = ComputeSequence::new("two_steps")
        .step(s.affine.clone(), Dispatch::per_element(&s.out))
        .step(s.scale.clone(), Dispatch::per_element(&s.out));
    let e = gpu.spawn((seq, RunEvery::Frame));
    wait_ready(gpu, &[e]);
    gpu.update_n(5);
    let i = GID.x as usize;
    let first = s.input[i] * 2.0 + 1.0;

    // Step 0 (affine): the watch is the input, the band is its result.
    gpu.world_mut().insert_resource(DebugThreadScope {
        step: Some(0),
        ..default()
    });
    gpu.world_mut()
        .insert_resource(DebugSelection::Thread { job: e, gid: GID });
    let o = wait_band(gpu);
    let t = gpu
        .world()
        .resource::<DebugReports>()
        .thread
        .clone()
        .unwrap();
    println!(
        "step 0: watch {:?}, output {} -> {}",
        t.watch,
        f(&o.before),
        f(&o.after)
    );
    assert_eq!(t.hits, 1, "only the selected step runs the debug variant");
    assert_eq!(t.watch.first(), Some(&(0, WatchValue::F32(s.input[i]))));
    assert_eq!(f(&o.after), first);

    // Step 1 (scale): the watch is the value it read (step 0's result), the band is x10.
    gpu.world_mut().insert_resource(DebugThreadScope {
        step: Some(1),
        ..default()
    });
    gpu.update_until("step 1's report", 120, |w| {
        let r = w.resource::<DebugReports>();
        r.thread
            .as_ref()
            .is_some_and(|t| t.watch.first() == Some(&(0, WatchValue::F32(first))))
            && r.thread_bindings
                .iter()
                .any(|b| b.name == "output" && b.after.is_some())
    });
    gpu.update_n(2);
    let o = binding(gpu, "output");
    let t = gpu
        .world()
        .resource::<DebugReports>()
        .thread
        .clone()
        .unwrap();
    println!(
        "step 1: watch {:?}, output {} -> {}",
        t.watch,
        f(&o.before),
        f(&o.after)
    );
    assert_eq!(t.hits, 1);
    assert_eq!(
        f(&o.before),
        first,
        "before = step 0's result, in the same frame"
    );
    assert_eq!(f(&o.after), first * 10.0);
}

#[prism_test]
fn command_dispatch_by_label(gpu: &mut GpuTestContext) {
    let s = scene(gpu);
    let a = gpu.spawn((s.affine.clone(), Dispatch::per_element(&s.out), JobOrder(0)));
    wait_ready(gpu, &[a]);
    let scale = s.scale.clone();
    let n = 256u32;
    gpu.app().add_systems(Update, move |mut cmds: GpuCommands| {
        cmds.dispatch(scale.clone())
            .threads(n)
            .stage(GpuStage::FrameStart)
            .label("scale_cmd");
    });
    gpu.update_n(10);
    let i = GID.x as usize;
    let first = s.input[i] * 2.0 + 1.0;
    gpu.world_mut().insert_resource(DebugThreadScope {
        command: Some("scale_cmd".into()),
        ..default()
    });
    gpu.world_mut().insert_resource(DebugSelection::Thread {
        job: Entity::PLACEHOLDER,
        gid: GID,
    });
    let o = wait_band(gpu);
    let t = gpu
        .world()
        .resource::<DebugReports>()
        .thread
        .clone()
        .unwrap();
    println!(
        "command: watch {:?}, output {} -> {}",
        t.watch,
        f(&o.before),
        f(&o.after)
    );
    assert_eq!(t.hits, 1);
    assert_eq!(
        f(&o.after),
        f(&o.before) * 10.0,
        "the command's own element"
    );
    assert!(
        f(&o.before) >= first,
        "the command reads the affine job's result"
    );
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/dbg_view.wesl", entry = "main")]
struct DbgView {
    #[storage(read_write)]
    out: GpuBuffer<u32>,
    #[view(info)]
    info: ViewBinding,
}

#[prism_test]
fn per_view_slot_is_selectable(gpu: &mut GpuTestContext) {
    gpu.add_kernel::<DbgView>();
    for i in 0..2 {
        let target =
            gpu.world_mut()
                .resource_mut::<Assets<Image>>()
                .add(Image::new_target_texture(
                    32,
                    32,
                    TextureFormat::Rgba8UnormSrgb,
                    None,
                ));
        gpu.spawn((
            Camera3d::default(),
            Camera {
                order: i,
                ..default()
            },
            RenderTarget::Image(target.into()),
            Transform::from_xyz(0.0, 1.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
        ));
    }
    let out = gpu.buffer(vec![0u32; 8]);
    let job = gpu.spawn((
        DbgView {
            out: out.clone(),
            info: ViewBinding,
        },
        Dispatch::threads(1),
        GpuStage::BeforePrepass,
        RunEvery::Frame,
        PipelinePolicy::BlockOnFirstUse,
    ));
    gpu.update_n(20);
    let got = gpu.read(&out);
    assert_eq!(&got[..2], &[100, 101], "the job ran in both views");
    let gid = UVec3::ZERO;
    let select = |gpu: &mut GpuTestContext, view: Option<u32>| {
        gpu.world_mut()
            .insert_resource(DebugThreadScope { view, ..default() });
        gpu.world_mut()
            .insert_resource(DebugSelection::Thread { job, gid });
        gpu.update_until("the thread report", 120, |w| {
            w.resource::<DebugReports>()
                .thread
                .as_ref()
                .is_some_and(|t| t.job == job && !t.watch.is_empty())
        });
        gpu.update_n(3);
        gpu.world()
            .resource::<DebugReports>()
            .thread
            .clone()
            .unwrap()
    };
    // No view in the scope: both views' dispatches are the selected thread.
    let all = select(gpu, None);
    println!("no view: hits {}, watch {:?}", all.hits, all.watch);
    assert_eq!(all.hits, 2);
    // A view slot: only that view's dispatch.
    for slot in [0u32, 1] {
        let t = select(gpu, Some(slot));
        println!("view {slot}: hits {}, watch {:?}", t.hits, t.watch);
        assert_eq!(t.hits, 1, "view {slot}");
        assert_eq!(t.watch, vec![(0, WatchValue::U32(slot))]);
    }
}
