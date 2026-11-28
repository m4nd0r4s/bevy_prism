// Test kernel (tests/globals.rs): copies the `Weather` global to `out`.
import prism_generated::read_weather::out;
import bevy_prism::globals::weather::weather;

@compute @workgroup_size(1)
fn main() {
    out[0] = weather.wind_dir.x;
    out[1] = weather.wind_dir.y;
    out[2] = weather.wind_strength;
    out[3] = weather.snow;
}
