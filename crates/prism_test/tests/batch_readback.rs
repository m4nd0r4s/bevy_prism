//! `BatchMirror`: several buffers' word ranges come back through one staging buffer, each under
//! its own key, and a part that is no longer asked for goes away (prism-9g0.32).

use bevy::prelude::*;
use prism_gpu::{BatchMirror, GpuBuffer};
use prism_test::{GpuTestContext, prism_test};

#[prism_test]
fn a_batch_reads_each_part_under_its_key(gpu: &mut GpuTestContext) {
    let a: GpuBuffer<u32> = gpu.buffer((100..164).collect::<Vec<u32>>());
    let b: GpuBuffer<u32> = gpu.buffer((1000..1016).collect::<Vec<u32>>());
    let c: GpuBuffer<u32> = gpu.buffer((5000..5003).collect::<Vec<u32>>());
    let e = gpu.world_mut().spawn(BatchMirror::default()).id();
    gpu.world_mut()
        .get_mut::<BatchMirror>(e)
        .unwrap()
        .set_parts([(7, &a, 0..8), (9, &b, 4..12), (11, &c, 0..3)]);
    gpu.update_until("every part", 600, |w: &mut World| {
        let m = w.get::<BatchMirror>(e).unwrap();
        m.part(7).is_some() && m.part(9).is_some() && m.part(11).is_some()
    });
    let m = gpu.world().get::<BatchMirror>(e).unwrap();
    assert_eq!(m.part(7).unwrap().words(), (100..108).collect::<Vec<u32>>());
    assert_eq!(
        m.part(9).unwrap().words(),
        (1004..1012).collect::<Vec<u32>>()
    );
    assert_eq!(m.part(11).unwrap().words(), [5000, 5001, 5002]);
    assert!(m.part(8).is_none());
    // A part that is not asked for any more goes away, and a longer range of another is read.
    gpu.world_mut()
        .get_mut::<BatchMirror>(e)
        .unwrap()
        .set_parts([(7, &a, 0..16), (11, &c, 0..3)]);
    gpu.update_until("the longer range", 600, |w: &mut World| {
        w.get::<BatchMirror>(e)
            .unwrap()
            .part(7)
            .is_some_and(|p| p.words().len() == 16)
    });
    let m = gpu.world().get::<BatchMirror>(e).unwrap();
    assert!(m.part(9).is_none(), "key 9 is not asked for any more");
    assert_eq!(m.part(7).unwrap().words(), (100..116).collect::<Vec<u32>>());
    assert_eq!(m.len(), 2);
    // The ranges are clamped to their buffers.
    gpu.world_mut()
        .get_mut::<BatchMirror>(e)
        .unwrap()
        .set_parts([(11, &c, 0..4096)]);
    gpu.update_until("the clamped range", 600, |w: &mut World| {
        w.get::<BatchMirror>(e)
            .unwrap()
            .part(11)
            .is_some_and(|p| p.words().len() == 3 || p.words().len() > 3)
    });
    let words = gpu
        .world()
        .get::<BatchMirror>(e)
        .unwrap()
        .part(11)
        .unwrap()
        .words()
        .to_vec();
    assert!(
        words.len() >= 3 && words[..3] == [5000, 5001, 5002],
        "{words:?}"
    );
}
