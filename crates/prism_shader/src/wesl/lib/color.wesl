// bevy_prism::color — library v1 (docs/phase-3-design.md §5.2). Colors in linear RGB unless
// stated otherwise; Oklab by Björn Ottosson (2020).

/// @node(category = "Color", name = "sRGB To Linear", keywords = "gamma, convert")
fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

/// @node(category = "Color", name = "Linear To sRGB", keywords = "gamma, convert")
fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

fn cbrt(x: f32) -> f32 {
    return sign(x) * pow(abs(x), 1.0 / 3.0);
}

/// @node(category = "Color", name = "Linear To Oklab", keywords = "perceptual, convert")
fn linear_to_oklab(c: vec3<f32>) -> vec3<f32> {
    let l = 0.4122214708 * c.r + 0.5363325363 * c.g + 0.0514459929 * c.b;
    let m = 0.2119034982 * c.r + 0.6806995451 * c.g + 0.1073969566 * c.b;
    let s = 0.0883024619 * c.r + 0.2817188376 * c.g + 0.6299787005 * c.b;
    let l_ = cbrt(l);
    let m_ = cbrt(m);
    let s_ = cbrt(s);
    return vec3<f32>(
        0.2104542553 * l_ + 0.7936177850 * m_ - 0.0040720468 * s_,
        1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_,
        0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_,
    );
}

/// @node(category = "Color", name = "Oklab To Linear", keywords = "perceptual, convert")
fn oklab_to_linear(lab: vec3<f32>) -> vec3<f32> {
    let l_ = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
    let m_ = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
    let s_ = lab.x - 0.0894841775 * lab.y - 1.2914855480 * lab.z;
    let l = l_ * l_ * l_;
    let m = m_ * m_ * m_;
    let s = s_ * s_ * s_;
    return vec3<f32>(
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    );
}

/// Oklab (L, a, b) → Oklch (L, C, h), h in radians (-π, π].
/// @node(category = "Color", name = "Oklab To Oklch", keywords = "hue, chroma, convert")
fn oklab_to_oklch(lab: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(lab.x, length(lab.yz), atan2(lab.z, lab.y));
}

/// @node(category = "Color", name = "Oklch To Oklab", keywords = "hue, chroma, convert")
fn oklch_to_oklab(lch: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(lch.x, lch.y * cos(lch.z), lch.y * sin(lch.z));
}

/// HSV with h, s, v in [0, 1].
/// @node(category = "Color", name = "RGB To HSV", keywords = "hue, saturation, convert")
fn rgb_to_hsv(c: vec3<f32>) -> vec3<f32> {
    let mx = max(c.r, max(c.g, c.b));
    let mn = min(c.r, min(c.g, c.b));
    let d = mx - mn;
    var h = 0.0;
    if d > 0.0 {
        if mx == c.r {
            h = (c.g - c.b) / d;
            if h < 0.0 {
                h += 6.0;
            }
        } else if mx == c.g {
            h = (c.b - c.r) / d + 2.0;
        } else {
            h = (c.r - c.g) / d + 4.0;
        }
        h /= 6.0;
    }
    let s = select(0.0, d / mx, mx > 0.0);
    return vec3<f32>(h, s, mx);
}

/// @node(category = "Color", name = "HSV To RGB", keywords = "hue, saturation, convert")
fn hsv_to_rgb(hsv: vec3<f32>) -> vec3<f32> {
    let k = vec3<f32>(5.0, 3.0, 1.0);
    let p = (k + vec3<f32>(hsv.x * 6.0)) % vec3<f32>(6.0);
    let t = clamp(min(p, vec3<f32>(4.0) - p), vec3<f32>(0.0), vec3<f32>(1.0));
    return hsv.z - hsv.z * hsv.y * t;
}

/// Relative luminance (Rec. 709) of a linear color.
/// @node(category = "Color", name = "Luminance", keywords = "brightness, grayscale, desaturate")
fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

/// Color (linear, normalized) of a black body at `kelvin` K (1000–40000); Tanner Helland's
/// analytic approximation over sRGB.
/// @node(category = "Color", name = "Blackbody", keywords = "temperature, kelvin, fire")
/// @param(kelvin, range = 1000..40000, default = 6500.0)
fn blackbody(kelvin: f32) -> vec3<f32> {
    let t = clamp(kelvin, 1000.0, 40000.0) / 100.0;
    var c: vec3<f32>;
    if t <= 66.0 {
        c.r = 1.0;
        c.g = 0.390081578769 * log(t) - 0.631841443788;
    } else {
        c.r = 1.29293618606 * pow(t - 60.0, -0.1332047592);
        c.g = 1.12989086089 * pow(t - 60.0, -0.0755148492);
    }
    if t >= 66.0 {
        c.b = 1.0;
    } else if t <= 19.0 {
        c.b = 0.0;
    } else {
        c.b = 0.543206789110 * log(t - 10.0) - 1.19625408914;
    }
    return srgb_to_linear(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)));
}

/// Perceptual blend: `a` to `b` by `t` in Oklab (no hue shift through gray, unlike a linear mix).
/// @node(category = "Color", name = "Oklab Mix", keywords = "perceptual blend, lerp, gradient")
/// @param(t, range = 0..1, default = 0.5)
fn oklab_mix(a: vec3<f32>, b: vec3<f32>, t: f32) -> vec3<f32> {
    return oklab_to_linear(mix(linear_to_oklab(a), linear_to_oklab(b), t));
}

// ---- blend modes (the shader graph's `Blend` node; `base` under `blend`, linear, 0..1) ----

/// @node(category = "Color", name = "Blend Multiply", keywords = "blend, darken, layer")
fn blend_multiply(base: vec3<f32>, blend: vec3<f32>) -> vec3<f32> {
    return base * blend;
}

/// @node(category = "Color", name = "Blend Screen", keywords = "blend, lighten, layer")
fn blend_screen(base: vec3<f32>, blend: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(1.0) - (vec3<f32>(1.0) - base) * (vec3<f32>(1.0) - blend);
}

/// Multiply where the base is dark, screen where it is light.
/// @node(category = "Color", name = "Blend Overlay", keywords = "blend, contrast, layer")
fn blend_overlay(base: vec3<f32>, blend: vec3<f32>) -> vec3<f32> {
    let lo = 2.0 * base * blend;
    let hi = vec3<f32>(1.0) - 2.0 * (vec3<f32>(1.0) - base) * (vec3<f32>(1.0) - blend);
    return select(hi, lo, base < vec3<f32>(0.5));
}

/// W3C compositing spec soft light.
/// @node(category = "Color", name = "Blend Soft Light", keywords = "blend, gentle contrast, layer")
fn blend_soft_light(base: vec3<f32>, blend: vec3<f32>) -> vec3<f32> {
    let d = select(sqrt(base), ((16.0 * base - vec3<f32>(12.0)) * base + vec3<f32>(4.0)) * base, base <= vec3<f32>(0.25));
    let lo = base - (vec3<f32>(1.0) - 2.0 * blend) * base * (vec3<f32>(1.0) - base);
    let hi = base + (2.0 * blend - vec3<f32>(1.0)) * (d - base);
    return select(hi, lo, blend <= vec3<f32>(0.5));
}

/// @node(category = "Color", name = "Blend Add", keywords = "blend, linear dodge, layer")
fn blend_add(base: vec3<f32>, blend: vec3<f32>) -> vec3<f32> {
    return base + blend;
}

/// @node(category = "Color", name = "Blend Subtract", keywords = "blend, layer")
fn blend_subtract(base: vec3<f32>, blend: vec3<f32>) -> vec3<f32> {
    return base - blend;
}

/// @node(category = "Color", name = "Blend Difference", keywords = "blend, layer")
fn blend_difference(base: vec3<f32>, blend: vec3<f32>) -> vec3<f32> {
    return abs(base - blend);
}

/// @node(category = "Color", name = "Blend Darken", keywords = "blend, min, layer")
fn blend_darken(base: vec3<f32>, blend: vec3<f32>) -> vec3<f32> {
    return min(base, blend);
}

/// @node(category = "Color", name = "Blend Lighten", keywords = "blend, max, layer")
fn blend_lighten(base: vec3<f32>, blend: vec3<f32>) -> vec3<f32> {
    return max(base, blend);
}
