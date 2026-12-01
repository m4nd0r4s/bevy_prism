// User module of the `Streak` material (vfx_trails example): a custom material for the sparks. It is an
// ordinary SurfaceMaterial; its `vertex()` is a particle vertex hook (`stretched`, which lays the
// quad along the particle's velocity as seen from the camera) and it reads the particle's
// attributes from the extras the pool writes (three `vec4`s per particle: `ParticleMaterial::ATTRS`).
// `surface()` shades the quad as a streak: a hot head and a tail that fades, soft across.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface};
import bevy_prism::particles::draw::{particle_attrs, stretched};
import prism_generated::streak as m;

fn vertex(in: VertexInput) -> VertexOut {
    let i = in.instance_index;
    let a = particle_attrs(m::extras[i * 3u + 1u], m::extras[i * 3u + 2u]);
    return stretched(in, m::instances[i], a.velocity, m::params.stretch.x, m::params.stretch.y, m::params.stretch.z);
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let color = m::instances[in.instance_index].color;
    // `uv.y` is 0 at the head (the quad's +Y, the way the particle flies) and 1 at the tail.
    let across = abs(in.uv.x * 2.0 - 1.0);
    let along = mix(1.0, 0.12, in.uv.y);
    let a = color.a * along * (1.0 - smoothstep(0.2, 1.0, across));
    if a < 0.004 {
        discard;
    }
    s.base_color = color.rgb * m::params.intensity;
    s.alpha = a;
    return s;
}
