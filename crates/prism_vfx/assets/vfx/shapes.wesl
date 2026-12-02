// Test (tests/renderers.rs): a layout with the renderer roles (`axis`, `frame`, `mesh_index`,
// `ribbon_id`, `ribbon_order`) and a few fixed scenes, picked by `params.mode`. The particles never
// die and do not move (`integrate = false`).
import prism_generated::shapes_layout::{ShapesLayout, SpawnInput, UpdateInput};
import prism_generated::shapes::params;

fn spawn(in: SpawnInput) -> ShapesLayout {
    var p = in.particle;
    p.life = 1000.0;
    p.size = 0.2;
    p.color = vec4<f32>(1.0);
    let j = in.index;
    let mode = u32(params.mode);
    if mode == 0u {
        // Stretched: one particle moving along X, one along Y (they do not move, only their
        // velocity says so).
        p.pos = in.origin + vec3<f32>(select(-1.5, 1.5, j == 1u), 0.0, 0.0);
        p.vel = select(vec3<f32>(8.0, 0.0, 0.0), vec3<f32>(0.0, 8.0, 0.0), j == 1u);
    } else if mode == 1u {
        // Oriented: the first faces +Z (toward the camera), the second +Y (edge-on).
        p.pos = in.origin + vec3<f32>(select(-1.5, 1.5, j == 1u), 0.0, 0.0);
        p.size = 1.2;
        p.axis = select(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, 1.0, 0.0), j == 1u);
    } else if mode == 2u {
        // Meshes: the mesh is a tall box; the first lies along +X, the second along +Y.
        p.pos = in.origin + vec3<f32>(select(-1.5, 1.5, j == 1u), 0.0, 0.0);
        p.size = 1.2;
        p.axis = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), j == 1u);
    } else if mode == 3u {
        // Two ribbons of three points each, on one row, with a gap between them.
        let r = j / 3u;
        let k = j % 3u;
        p.pos = in.origin + vec3<f32>(select(-2.0, 0.8, r == 1u) + f32(k) * 0.6, 0.0, 0.0);
        p.size = 0.5;
        p.trail = r;
    } else if mode == 4u {
        // Two overlapping translucent quads: red at the back (z = -0.5), blue in front (z = 0.5).
        p.pos = in.origin + vec3<f32>(0.0, 0.0, select(-0.5, 0.5, j == 1u));
        p.size = 2.0;
        p.color = select(vec4<f32>(1.0, 0.0, 0.0, 0.6), vec4<f32>(0.0, 0.0, 1.0, 0.6), j == 1u);
    } else if mode == 6u {
        // Several meshes in one draw: the first particle picks mesh 0 (a tall bar), the second mesh 1
        // (a wide one), the third mesh 2 (a cube); all stand upright (`axis` +Y).
        p.pos = in.origin + vec3<f32>(-1.2 + 1.2 * f32(j), 0.0, 0.0);
        p.size = 1.0;
        p.axis = vec3<f32>(0.0, 1.0, 0.0);
        p.mesh_index = j;
    } else {
        // Lit: one big sphere-lit puff.
        p.pos = in.origin;
        p.size = 3.0;
    }
    return p;
}

fn update(in: UpdateInput, p: ShapesLayout) -> ShapesLayout {
    return p;
}
