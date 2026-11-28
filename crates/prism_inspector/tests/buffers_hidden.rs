//! prism-0cz.29 (`docs/phase-5-design.md` §5.5): the Buffers panel only reads from the GPU with its tab
//! visible. With the inspector open on Materials, no read (`GpuBytesMirror`) for 30
//! frames; the Buffers tab creates the read; going back to Materials (or closing) removes it.
//!
//!   cargo test -p prism_inspector --test buffers_hidden

use bevy::prelude::*;
use prism_gpu::GpuBytesMirror;
use prism_inspector::{InspectorPlugin, InspectorUiCommand, Panel};
use prism_test::GpuTestContext;

fn reads(gpu: &mut GpuTestContext) -> usize {
    let w = gpu.world_mut();
    w.query::<&GpuBytesMirror>().iter(w).count()
}

fn show(gpu: &mut GpuTestContext, c: InspectorUiCommand) {
    gpu.world_mut().write_message(c);
    gpu.update();
}

#[test]
fn buffers_panel_reads_only_when_visible() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP (no GPU adapter)");
        return;
    };
    gpu.app().add_plugins(InspectorPlugin);
    let _buffer = gpu.buffer((0..256).map(|i| i as f32).collect::<Vec<f32>>());
    gpu.update_n(2);
    show(&mut gpu, InspectorUiCommand::Show(Panel::Materials));
    for frame in 0..30 {
        assert_eq!(reads(&mut gpu), 0, "frame {frame} with the Materials tab");
        gpu.update();
    }
    show(&mut gpu, InspectorUiCommand::Show(Panel::Buffers));
    gpu.update_until("the Buffers tab read", 30, |w| {
        w.query::<&GpuBytesMirror>().iter(w).count() == 1
    });
    // Another tab: the read goes away and does not come back.
    show(&mut gpu, InspectorUiCommand::Show(Panel::Materials));
    gpu.update();
    for frame in 0..30 {
        assert_eq!(
            reads(&mut gpu),
            0,
            "frame {frame} after leaving the Buffers tab"
        );
        gpu.update();
    }
    // The tab again: the read (and the detail) come back; closing the inspector removes it.
    show(&mut gpu, InspectorUiCommand::Show(Panel::Buffers));
    gpu.update_until("the read back", 30, |w| {
        w.query::<&GpuBytesMirror>().iter(w).count() == 1
    });
    show(&mut gpu, InspectorUiCommand::Open(false));
    gpu.update();
    assert_eq!(reads(&mut gpu), 0, "inspector closed");
}
