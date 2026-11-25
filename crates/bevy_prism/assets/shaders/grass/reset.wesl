// Exemplo grass (FrameStart): zera o instance_count do desenho indireto e o contador da auditoria.
import prism_generated::cull_reset::{args, stats};

@compute @workgroup_size(1)
fn main() {
    atomicStore(&args[1], 0u);
    atomicStore(&stats[0], 0u);
}
