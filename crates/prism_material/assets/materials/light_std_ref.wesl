// Módulo do USUÁRIO de `LightStdRef` (tests/light_custom.rs; model = Custom): surface() igual ao
// derived_ref.wesl e light()/ambient() pelos helpers do light_std. `mode` escolhe a variante:
// 0: = StandardMaterial; 1: controle (sombra ignorada); 2: sem indireto; 3: sem rect;
// 4: rect só com o difuso exato (LTC); 5: rect pelo difuso de Lambert com a radiância aproximada
// pelo centro (4 vs 5 mede a aproximação do `l.radiance` da rect).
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
