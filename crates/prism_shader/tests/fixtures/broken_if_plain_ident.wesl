// wesl reports the identifier without a span (only "in declaration `run`"); Prism finds the line.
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
