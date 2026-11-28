//! prism-0cz.29 (`docs/phase-5-design.md` §5.5): o painel Buffers só lê da GPU com a aba
//! visível. Com o inspector aberto em Materials, nenhuma leitura (`GpuBytesMirror`) por 30
//! frames; a aba Buffers cria a leitura; voltar para Materials (ou fechar) a remove.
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
        println!("SKIP: sem adapter de GPU");
        return;
    };
    gpu.app().add_plugins(InspectorPlugin);
    let _buffer = gpu.buffer((0..256).map(|i| i as f32).collect::<Vec<f32>>());
    gpu.update_n(2);
    show(&mut gpu, InspectorUiCommand::Show(Panel::Materials));
    for frame in 0..30 {
        assert_eq!(reads(&mut gpu), 0, "frame {frame} com a aba Materials");
        gpu.update();
    }
    show(&mut gpu, InspectorUiCommand::Show(Panel::Buffers));
    gpu.update_until("a leitura da aba Buffers", 30, |w| {
        w.query::<&GpuBytesMirror>().iter(w).count() == 1
    });
    // Outra aba: a leitura some e não volta.
    show(&mut gpu, InspectorUiCommand::Show(Panel::Materials));
    gpu.update();
    for frame in 0..30 {
        assert_eq!(
            reads(&mut gpu),
            0,
            "frame {frame} depois de sair da aba Buffers"
        );
        gpu.update();
    }
    // A aba de novo: a leitura (e o detalhe) voltam; fechar o inspector a remove.
    show(&mut gpu, InspectorUiCommand::Show(Panel::Buffers));
    gpu.update_until("a leitura de volta", 30, |w| {
        w.query::<&GpuBytesMirror>().iter(w).count() == 1
    });
    show(&mut gpu, InspectorUiCommand::Open(false));
    gpu.update();
    assert_eq!(reads(&mut gpu), 0, "inspector fechado");
}
