// A user module with a function a graph calls (`Call("package::materials::shade_lib::shade")`).
// The `///` lines are its node: the scanner reads them (docs/shader-graph-proposal.md §3.2).

/// Remaps a value to the range a rough surface likes.
/// @node(category = "Test", name = "Shade", keywords = "test")
/// @param(x, range = 0..1)
fn shade(x: f32) -> f32 {
    return x * 0.5 + 0.25;
}
