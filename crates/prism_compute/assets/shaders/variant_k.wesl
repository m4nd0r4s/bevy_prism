// `#[variant] double: bool` → @if(DOUBLE); `#[variant] mode: Mode` → constants::MODE + @if(MODE_B).
import prism_generated::variant_k::out;
import ktest::modes::Mode_B;

@if(DOUBLE) const FACTOR: u32 = 2u;
@if(!DOUBLE) const FACTOR: u32 = 1u;
@if(MODE_B) const MB: u32 = 7u;
@if(!MODE_B) const MB: u32 = 0u;

@compute @workgroup_size(1)
fn main() {
    out[0] = FACTOR * 100u + constants::MODE;
    out[1] = MB;
    out[2] = Mode_B;
}
