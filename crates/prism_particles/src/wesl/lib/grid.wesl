// bevy_prism::particles::grid — the cell mapping of the neighbours grid, shared by the kernels
// that build it and the `neighbors()` query a module with `neighbors(radius = ..)` gets. The grid
// has no bounds: cells wrap around every `dim` cells per axis (a power of two), so a cell and the
// ones `dim` cells away share a bucket, and the query's distance test discards what does not belong.

// The integer cell of a world position.
fn cell_coord(p: vec3<f32>, cell: f32) -> vec3<i32> {
    return vec3<i32>(floor(p / cell));
}

// The bucket of a cell: the wrapped coordinates, x fastest.
fn cell_index(c: vec3<i32>, dim: u32) -> u32 {
    let m = dim - 1u;
    let x = bitcast<u32>(c.x) & m;
    let y = bitcast<u32>(c.y) & m;
    let z = bitcast<u32>(c.z) & m;
    return x + dim * (y + dim * z);
}
