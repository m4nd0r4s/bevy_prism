// prism_vfx: início do frame de um efeito (uma thread). O que o `update` do frame anterior
// deixou na lista `dead` passa a ser o que os nascimentos deste frame podem ocupar, a partir do
// que os eventos (sub-emissor) já usaram; zera os contadores do frame.
import prism_generated::vfx_begin::counters;

@compute @workgroup_size(1)
fn main() {
    let dead_n = atomicLoad(&counters[0]);
    let used = min(atomicLoad(&counters[4]), dead_n);
    atomicStore(&counters[1], dead_n);   // AVAIL
    atomicStore(&counters[2], used);     // CURSOR (nascimentos começam depois dos eventos)
    atomicStore(&counters[0], 0u);       // DEAD (o update reconstrói)
    atomicStore(&counters[3], 0u);       // EVENTS
    atomicStore(&counters[4], 0u);       // EVENT_CURSOR
    atomicStore(&counters[5], 0u);       // TUNNEL
    atomicStore(&counters[7], 0u);       // INVERSIONS
}
