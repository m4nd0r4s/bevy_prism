// Generates a grid on the GPU (33×33 vertices, 32×32 cells) with polynomial height (the same
// math as the CPU reference in tests/gpu_mesh.rs): position, analytic normal, UV and indices.
import prism_generated::grid_mesh::{vertices, indices};
import bevy_prism::mesh::GpuMeshVertex;

const CELLS: u32 = 32u;
const SIZE: f32 = 4.0;

fn height(x: f32, z: f32) -> f32 {
    return 0.08 * x * x - 0.05 * z * z + 0.06 * x * z;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = CELLS + 1u;
    let v = id.x;
    if v >= n * n { return; }
    let i = v % n;
    let j = v / n;
    let u = f32(i) / f32(CELLS);
    let w = f32(j) / f32(CELLS);
    let x = -0.5 * SIZE + SIZE * u;
    let z = -0.5 * SIZE + SIZE * w;
    let dx = 0.16 * x + 0.06 * z;
    let dz = -0.1 * z + 0.06 * x;
    let nrm = normalize(vec3<f32>(-dx, 1.0, -dz));
    vertices[v] = GpuMeshVertex(
        array<f32, 3>(x, height(x, z), z),
        array<f32, 3>(nrm.x, nrm.y, nrm.z),
        array<f32, 2>(u, w),
    );
    if i < CELLS && j < CELLS {
        let c = (j * CELLS + i) * 6u;
        let v00 = v;
        let v10 = v + 1u;
        let v01 = v + n;
        let v11 = v + n + 1u;
        indices[c] = v00;
        indices[c + 1u] = v01;
        indices[c + 2u] = v10;
        indices[c + 3u] = v10;
        indices[c + 4u] = v01;
        indices[c + 5u] = v11;
    }
}
