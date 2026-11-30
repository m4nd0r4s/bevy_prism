// Copy (for prism_asset/tests/dynamic_model.rs) of the USER module of `LightStdRef` (tests/light_custom.rs; model = Custom): surface() equal to
// derived_ref.wesl and light()/ambient() through the light_std helpers. `mode` picks the variant:
// 0: = StandardMaterial; 1: control (shadow ignored); 2: no indirect light; 3: no rect;
// 4: rect with the exact diffuse only (LTC); 5: rect via Lambert diffuse with the radiance approximated
// at the center (4 vs 5 measures the approximation of the rect's `l.radiance`).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::light::{LightInput, AmbientInput, LIGHT_KIND_RECT};
import bevy_prism::light_std::{standard, standard_diffuse, standard_ambient, lambert};
import prism_generated::light_std_ref;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = light_std_ref::params.base_color.rgb;
    s.alpha = light_std_ref::params.base_color.a;
    s.metallic = light_std_ref::params.metallic;
    s.roughness = light_std_ref::params.roughness;
    s.reflectance = light_std_ref::params.reflectance;
    s.emissive = light_std_ref::params.emissive.rgb;
    return s;
}

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let mode = light_std_ref::params.mode;
    if l.kind == LIGHT_KIND_RECT {
        if mode == 3u {
            return vec3<f32>(0.0);
        }
        if mode == 4u {
            return standard_diffuse(l, s);
        }
        if mode == 5u {
            return lambert(l, s);
        }
    }
    if mode == 1u {
        var l2 = l;
        l2.shadow = 1.0;
        return standard(l2, s);
    }
    return standard(l, s);
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    if light_std_ref::params.mode == 2u {
        return vec3<f32>(0.0);
    }
    return standard_ambient(a, s);
}
