//! **SPIKE code** of session U0 (prism-az1.2, `docs/spikes/ux.md`): fixtures that the spike tests
//! (`tests/ux_spike_*.rs`) and the hand-check examples (`examples/ux_spike_*.rs`) share. It is
//! throwaway: U2 builds the real `Tooltip`, `ContextMenu` and `SplitView` and deletes what it
//! replaces. Only compiled with the `testing` feature.

pub mod bench;
pub mod popover;
pub mod splitter;
pub mod wire;
