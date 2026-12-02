// User module of `StdParticleMaterial` (prism_particles): the particle's quad (a billboard, a
// stretched quad, an oriented quad, a mesh or a ribbon segment: one pipeline variant each), with an
// optional texture, an optional flipbook, a soft fade against the scene depth, and the cheap
// lighting (a per-emitter ambient plus one directional term) when the material is lit. The
// particle's color is in the instance (`instances`), its rotation, life and age in `extras`, and,
// for the shapes that need them, the velocity, frame and axis after them (`ATTRS`: three `vec4`s per
// particle).
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface};
import bevy_prism::particles::draw::{
    ParticleExtras, ParticleAttrs, particle_extras, particle_attrs, safe_normalize,
    billboard_rotated, stretched, oriented, mesh, mesh_group, ribbon, ribbon_flat,
};
import bevy_prism::uv::{flipbook_uv, flipbook_blend};
import bevy_prism::scene;
import prism_generated::std_particle_material as m;

struct Varyings {
    // The particle's color (a ribbon's changes along the strip).
    color: vec4<f32>,
}

fn load_extras(i: u32) -> ParticleExtras {
    @if(ATTRS) {
        return particle_extras(m::extras[i * 3u]);
    }
    @if(!ATTRS) {
        return particle_extras(m::extras[i]);
    }
}

@if(ATTRS)
fn load_attrs(i: u32) -> ParticleAttrs {
    return particle_attrs(m::extras[i * 3u + 1u], m::extras[i * 3u + 2u]);
}

fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {
    let i = in.instance_index;
    let cur = m::instances[i];
    (*v).color = cur.color;
    @if(RIBBON_SHAPE) {
        // Instance `i` is the segment from the previous point of its ribbon (`i - 1`) to its own
        // point; the first point of a ribbon collapses. `a` and `b` are the directions of the
        // neighbouring segments, so the joins have no cracks. The gather kernel marks the end of
        // the list with an empty group.
        let ca = load_attrs(i);
        let ce = load_extras(i);
        var p0 = cur.position_scale.xyz;
        var p1 = p0;
        var w0 = 0.0;
        var w1 = 0.0;
        var u0 = ce.life01;
        var color0 = cur.color;
        var a = vec3<f32>(0.0);
        var b = vec3<f32>(0.0);
        if i > 0u && load_attrs(i - 1u).group == ca.group {
            let prev = m::instances[i - 1u];
            p0 = prev.position_scale.xyz;
            w0 = prev.position_scale.w * m::params.ribbon.x;
            w1 = cur.position_scale.w * m::params.ribbon.x;
            u0 = load_extras(i - 1u).life01;
            color0 = prev.color;
            if i > 1u && load_attrs(i - 2u).group == ca.group {
                a = safe_normalize(p0 - m::instances[i - 2u].position_scale.xyz, vec3<f32>(0.0));
            }
            if load_attrs(i + 1u).group == ca.group {
                b = safe_normalize(m::instances[i + 1u].position_scale.xyz - p1, vec3<f32>(0.0));
            }
        }
        var out: VertexOut;
        @if(RIBBON_FLAT) {
            // The strip lies in the plane whose normal is the points' `axis` (the previous point's at
            // `p0`, so the segments stay joined).
            var axis0 = ca.axis;
            if i > 0u && load_attrs(i - 1u).group == ca.group {
                axis0 = load_attrs(i - 1u).axis;
            }
            out = ribbon_flat(in, p0, p1, w0, w1, a, b, u0 * m::params.ribbon.y, ce.life01 * m::params.ribbon.y, axis0, ca.axis);
        }
        @if(!RIBBON_FLAT) {
            out = ribbon(in, p0, p1, w0, w1, a, b, u0 * m::params.ribbon.y, ce.life01 * m::params.ribbon.y);
        }
        (*v).color = mix(color0, cur.color, in.local_position.x + 0.5);
        return out;
    }
    @if(!RIBBON_SHAPE) {
        let e = load_extras(i);
        @if(STRETCHED) {
            let at = load_attrs(i);
            return stretched(in, cur, at.velocity, m::params.stretch.x, m::params.stretch.y, m::params.stretch.z);
        }
        @if(ORIENTED) {
            let at = load_attrs(i);
            return oriented(in, cur, at.axis, e.rotation);
        }
        @if(MESH_SHAPE) {
            let at = load_attrs(i);
            @if(MESH_GROUPS) {
                return mesh_group(in, cur, at.axis, e.rotation, at.group);
            }
            @if(!MESH_GROUPS) {
                return mesh(in, cur, at.axis, e.rotation);
            }
        }
        @if(!STRETCHED && !ORIENTED && !MESH_SHAPE) {
            return billboard_rotated(in, cur, e.rotation);
        }
    }
}

// The cheap lighting: `base * (ambient + light * wrapped N.L)`. `N` is the quad's own normal blended
// toward a sphere's (the UV as a point on a hemisphere) by `lighting.z`; the light is the scene's
// directional lights (up to four), the brightest at unit brightness and the others in proportion
// (their direction and tint are what matter), scaled by `lighting.x`. With no directional light only the
// ambient term remains.
fn lit_factor(in: SurfaceInput, ambient: vec3<f32>, light_scale: f32, wrap: f32, sphere: f32) -> vec3<f32> {
    var n = normalize(in.world_normal);
    if sphere > 0.0 {
        let xy = vec2<f32>(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
        let z = sqrt(max(1.0 - dot(xy, xy), 0.0));
        let t = in.world_tangent.xyz;
        let b = cross(n, t) * in.world_tangent.w;
        n = normalize(mix(n, normalize(t * xy.x + b * xy.y + n * z), sphere));
    }
    var light = vec3<f32>(0.0);
    for (var k = 0u; k < scene::directional_light_count(); k++) {
        let d = clamp((dot(n, scene::directional_light_direction(k)) + wrap) / (1.0 + wrap), 0.0, 1.0);
        light += scene::directional_light_color(k) * (light_scale * d);
    }
    return ambient + light;
}

fn surface(in: SurfaceInput, v: Varyings) -> Surface {
    var s = default_surface();
    let i = in.instance_index;
    var c = v.color * m::params.tint;

    @if(HAS_TEXTURE) {
        @if(FLIPBOOK) {
            let cols = max(u32(m::params.flipbook_grid.x), 1u);
            let rows = max(u32(m::params.flipbook_grid.y), 1u);
            let fps = m::params.flipbook_grid.z;
            var frame = 0.0;
            @if(FRAME_ROLE) {
                // The particle says which frame it shows (the layout's `frame` role).
                frame = load_attrs(i).frame;
            }
            @if(!FRAME_ROLE) {
                // `fps > 0`: that many frames per second of the particle's age (looping). `fps == 0`:
                // the animation plays once over the particle's life.
                let e = load_extras(i);
                frame = select(e.life01 * f32(cols * rows), e.age * fps, fps > 0.0);
            }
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
        // No texture: a soft disc (a ribbon: a soft band across its width; a mesh: its own surface).
        @if(RIBBON_SHAPE) {
            c.a = c.a * (1.0 - smoothstep(0.5, 1.0, abs(in.uv.y * 2.0 - 1.0)));
        }
        @if(!RIBBON_SHAPE && !MESH_SHAPE) {
            c.a = c.a * (1.0 - smoothstep(0.4, 1.0, length(in.uv * 2.0 - 1.0)));
        }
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
    var rgb = c.rgb;
    @if(LIT) {
        rgb = rgb * lit_factor(in, m::params.ambient.rgb, m::params.lighting.x, m::params.lighting.y, m::params.lighting.z);
    }
    s.base_color = rgb * m::params.emissive_scale;
    s.alpha = c.a;
    return s;
}
