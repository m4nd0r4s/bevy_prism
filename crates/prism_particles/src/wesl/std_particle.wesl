// User module of `StdParticleMaterial` (prism_particles): the billboard of a particle, with an
// optional texture, an optional flipbook and a soft fade against the scene depth. Unlit; the
// particle's color is in the instance (`instances`), its rotation, life and age in `extras`.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface};
import bevy_prism::particles::draw::billboard_rotated;
import bevy_prism::uv::{flipbook_uv, flipbook_blend};
import bevy_prism::scene;
import prism_generated::std_particle_material as m;

fn vertex(in: VertexInput) -> VertexOut {
    let e = m::extras[in.instance_index];
    return billboard_rotated(in, m::instances[in.instance_index], e.x);
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let inst = m::instances[in.instance_index];
    let e = m::extras[in.instance_index];
    var c = inst.color * m::params.tint;

    @if(HAS_TEXTURE) {
        @if(FLIPBOOK) {
            let cols = max(u32(m::params.flipbook_grid.x), 1u);
            let rows = max(u32(m::params.flipbook_grid.y), 1u);
            let fps = m::params.flipbook_grid.z;
            // `fps > 0`: that many frames per second of the particle's age (looping). `fps == 0`:
            // the animation plays once over the particle's life.
            let frame = select(e.y * f32(cols * rows), e.z * fps, fps > 0.0);
            @if(BLEND_FRAMES) {
                c = c * flipbook_blend(m::texture, m::texture_sampler, in.uv, frame, cols, rows);
            }
            @if(!BLEND_FRAMES) {
                c = c * textureSample(m::texture, m::texture_sampler, flipbook_uv(in.uv, frame, cols, rows));
            }
        }
        @if(!FLIPBOOK) {
            c = c * textureSample(m::texture, m::texture_sampler, in.uv);
        }
    }
    @if(!HAS_TEXTURE) {
        // No texture: a soft disc.
        c.a = c.a * (1.0 - smoothstep(0.4, 1.0, length(in.uv * 2.0 - 1.0)));
    }

    // Soft particles: fade out where the quad meets opaque geometry (needs the camera's depth
    // prepass; without it the fade does nothing).
    if m::params.soft_fade > 0.0 && scene::has_depth() {
        let behind = scene::depth_linear(in.frag_coord) - scene::fragment_depth_linear(in.frag_coord);
        c.a = c.a * clamp(behind / m::params.soft_fade, 0.0, 1.0);
    }

    if c.a < 0.004 {
        discard;
    }
    s.base_color = c.rgb * m::params.emissive_scale;
    s.alpha = c.a;
    return s;
}
