// bevy_prism::particles::grid — the cell mapping of the neighbours grid, shared by the kernels
// that build it and the `neighbors()` query a module with `neighbors(radius = ..)` gets. The grid
// has no bounds: cells wrap around every `dim` cells per axis (a power of two), so a cell and the
// ones `dim` cells away share a bucket, and the query's distance test discards what does not belong.

// The integer cell of a world position.
fn cell_coord(p: vec3<f32>, cell: f32) -> vec3<i32> {
    return vec3<i32>(floor(p / cell));
}

// The cell of a world position in a grid whose cells are chosen by two axes (`plane` 1 = xy, 2 = xz,
// 3 = yz: the other axis does not select a cell) or by all three (`plane` 0). The result is
// permuted so a 2D cell is `(a, b, 0)`; `cell_index` then maps it to one of `dim²` buckets.
fn cell_coord_in(p: vec3<f32>, cell: f32, plane: u32) -> vec3<i32> {
    let c = cell_coord(p, cell);
    switch plane {
        case 1u: {
            return vec3<i32>(c.x, c.y, 0);
        }
        case 2u: {
            return vec3<i32>(c.x, c.z, 0);
        }
        case 3u: {
            return vec3<i32>(c.y, c.z, 0);
        }
        default: {
            return c;
        }
    }
}

// The bucket of a cell: the wrapped coordinates, x fastest.
fn cell_index(c: vec3<i32>, dim: u32) -> u32 {
    let m = dim - 1u;
    let x = bitcast<u32>(c.x) & m;
    let y = bitcast<u32>(c.y) & m;
    let z = bitcast<u32>(c.z) & m;
    return x + dim * (y + dim * z);
}
