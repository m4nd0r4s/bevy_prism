// O wesl acusa o identificador sem span (só "na declaração `run`"); o Prism procura a linha.
@if(!SECOND)
fn run() -> u32 {
    return 1u;
}

@if(SECOND)
fn run() -> u32 {
    return NOT_DECLARED;
}

@compute @workgroup_size(1)
fn main() {
    _ = run();
}
