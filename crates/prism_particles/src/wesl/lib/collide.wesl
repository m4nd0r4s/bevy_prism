// bevy_prism::particles::collide — the analytic colliders (`ParticleCollider` entities, see
// `prism_particles::world`). `contact` tests the segment a particle travelled this frame against
// one collider (continuously, so a fast particle does not tunnel through a thin box). Pure: the
// simulation's world pass loops over `world.colliders` and applies the emitter's response.
import bevy_prism::particles::types::GpuCollider;

// A hit: the point where the particle meets the surface (inflated by its radius) and the surface
// normal, both in world space.
struct Contact {
    hit: bool,
    point: vec3<f32>,
    normal: vec3<f32>,
}

fn no_contact() -> Contact {
    return Contact(false, vec3<f32>(0.0), vec3<f32>(0.0, 1.0, 0.0));
}

fn local_point(c: GpuCollider, p: vec3<f32>) -> vec3<f32> {
    let d = p - c.center;
    return vec3<f32>(dot(c.rx, d), dot(c.ry, d), dot(c.rz, d));
}

fn world_dir(c: GpuCollider, v: vec3<f32>) -> vec3<f32> {
    return c.rx * v.x + c.ry * v.y + c.rz * v.z;
}

fn finish(c: GpuCollider, point: vec3<f32>, normal: vec3<f32>) -> Contact {
    return Contact(true, c.center + world_dir(c, point), normalize(world_dir(c, normal)));
}

fn plane_contact(c: GpuCollider, a: vec3<f32>, b: vec3<f32>, r: f32) -> Contact {
    if b.y >= r {
        return no_contact();
    }
    var p = vec3<f32>(b.x, r, b.z);
    if a.y >= r {
        let t = (a.y - r) / max(a.y - b.y, 1.0e-6);
        p = a + (b - a) * t;
    }
    return finish(c, p, vec3<f32>(0.0, 1.0, 0.0));
}

fn sphere_contact(c: GpuCollider, a: vec3<f32>, b: vec3<f32>, r: f32) -> Contact {
    let rr = c.size.x + r;
    let d = b - a;
    let aa = dot(d, d);
    let bb = dot(a, d);
    let cc = dot(a, a) - rr * rr;
    if cc > 0.0 {
        // Started outside: the first crossing of the sphere, if the segment reaches it.
        if aa < 1.0e-12 {
            return no_contact();
        }
        let disc = bb * bb - aa * cc;
        if disc < 0.0 {
            return no_contact();
        }
        let t = (-bb - sqrt(disc)) / aa;
        if t < 0.0 || t > 1.0 {
            return no_contact();
        }
        let p = a + d * t;
        return finish(c, p, p);
    }
    // Started inside (spawned in it, or pushed in): out along the radius.
    var n = b;
    if dot(n, n) < 1.0e-8 {
        n = a;
    }
    if dot(n, n) < 1.0e-8 {
        n = vec3<f32>(0.0, 1.0, 0.0);
    }
    n = normalize(n);
    return finish(c, n * rr, n);
}

fn box_contact(c: GpuCollider, a: vec3<f32>, b: vec3<f32>, r: f32) -> Contact {
    let h = c.size + vec3<f32>(r);
    let a_out = any(abs(a) > h);
    if !a_out {
        // Started inside: out through the nearest face of where it is now.
        let pen = h - abs(b);
        if any(pen < vec3<f32>(0.0)) {
            return no_contact();
        }
        var axis = 0u;
        if pen.y < pen.x && pen.y <= pen.z {
            axis = 1u;
        } else if pen.z < pen.x && pen.z < pen.y {
            axis = 2u;
        }
        var p = b;
        var n = vec3<f32>(0.0);
        let s = select(-1.0, 1.0, b[axis] >= 0.0);
        p[axis] = s * h[axis];
        n[axis] = s;
        return finish(c, p, n);
    }
    // Slab test of the segment: the entry face.
    let d = b - a;
    var t0 = 0.0;
    var t1 = 1.0;
    var axis = 0u;
    var sgn = 1.0;
    for (var i = 0u; i < 3u; i++) {
        if abs(d[i]) < 1.0e-9 {
            if abs(a[i]) > h[i] {
                return no_contact();
            }
        } else {
            let inv = 1.0 / d[i];
            var ta = (-h[i] - a[i]) * inv;
            var tb = (h[i] - a[i]) * inv;
            var s = -1.0;
            if ta > tb {
                let tmp = ta;
                ta = tb;
                tb = tmp;
                s = 1.0;
            }
            if ta > t0 {
                t0 = ta;
                axis = i;
                sgn = s;
            }
            t1 = min(t1, tb);
            if t0 > t1 {
                return no_contact();
            }
        }
    }
    if t0 <= 0.0 {
        return no_contact();
    }
    var n = vec3<f32>(0.0);
    n[axis] = sgn;
    return finish(c, a + d * t0, n);
}

fn capsule_contact(c: GpuCollider, a: vec3<f32>, b: vec3<f32>, r: f32) -> Contact {
    let rr = c.size.x + r;
    let hh = c.size.y;
    // The segment is sampled eight times (a capsule has no closed form that is worth it here): the
    // first sample inside is where the particle entered.
    for (var k = 1u; k <= 8u; k++) {
        let q = mix(a, b, f32(k) * 0.125);
        let core = vec3<f32>(0.0, clamp(q.y, -hh, hh), 0.0);
        let off = q - core;
        let d2 = dot(off, off);
        if d2 < rr * rr {
            var n = vec3<f32>(1.0, 0.0, 0.0);
            if d2 > 1.0e-10 {
                n = off * inverseSqrt(d2);
            } else {
                let prev = mix(a, b, f32(k - 1u) * 0.125) - core;
                if dot(prev, prev) > 1.0e-10 {
                    n = normalize(prev);
                }
            }
            return finish(c, core + n * rr, n);
        }
    }
    return no_contact();
}

// The contact of the segment `p0 -> p1` (world space) with collider `c` for a particle of radius
// `radius`; the surface is the collider's, inflated by the radius.
fn contact(c: GpuCollider, p0: vec3<f32>, p1: vec3<f32>, radius: f32) -> Contact {
    let a = local_point(c, p0);
    let b = local_point(c, p1);
    switch c.kind {
        case 0u: {
            return sphere_contact(c, a, b, radius);
        }
        case 1u: {
            return box_contact(c, a, b, radius);
        }
        case 2u: {
            return capsule_contact(c, a, b, radius);
        }
        default: {
            return plane_contact(c, a, b, radius);
        }
    }
}
