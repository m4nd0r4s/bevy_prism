// Tiles of the `material2d` example: ONE material for all of them, each one's color comes from
// the `#[instance]` (via MeshTag; one draw). Rounded corners by mask (blend = Masked).
import bevy_prism::surface2d::{Surface2dInput, Surface2d, default_surface2d};
import prism_generated::tile2d;

fn surface2d(in: Surface2dInput) -> Surface2d {
    var s = default_surface2d();
    let c = tile2d::instance_at(in.tag).color;
    let d = abs(in.uv - vec2<f32>(0.5)) * 2.0;
    let q = max(d - vec2<f32>(0.7), vec2<f32>(0.0));
    let corner = length(q) / 0.3;
    s.alpha = 1.0 - step(1.0, corner);
    let edge = max(d.x, d.y) > 1.0 - tile2d::params.border || corner > 1.0 - tile2d::params.border / 0.3;
    s.color = select(c.rgb, c.rgb * 0.55, edge);
    return s;
}
