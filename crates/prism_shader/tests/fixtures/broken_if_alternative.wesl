// Two `@if` alternatives of the same function; the error is in the second (active with SECOND).
@group(0) @binding(0) var<storage, read_write> data: array<atomic<u32>>;

@if(!SECOND)
fn run() -> u32 {
    return 1u;
}

@if(SECOND)
fn run() -> u32 {
    return atomicAdd(&NOT_DECLARED[0], 1u);
}

@compute @workgroup_size(1)
fn main() {
    atomicAdd(&data[0], run());
}
