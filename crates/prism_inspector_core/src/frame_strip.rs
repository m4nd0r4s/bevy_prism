//! The frame strip of the Compute page (`docs/ux-overhaul-proposal.md` §5.3): every node of the
//! last resolved frame as a bar on a shared time axis, in execution order.
//!
//! The numbers are [`PrismTimings`]' own: a segment's time is the node's `gpu_ms`, the total is
//! [`PrismTimings::total_ms`], and the fractions are each time over that total. The page draws what
//! this returns and a test compares it with the resource.

use prism_compute::{GpuStage, PrismTimings};

/// One node of the frame.
#[derive(Clone, Debug, PartialEq)]
pub struct StripSegment {
    /// The node's name (the same as a job's, so a click finds the job).
    pub name: String,
    /// The stage it ran in.
    pub stage: GpuStage,
    /// GPU time over every run in the frame, in ms.
    pub ms: f64,
    /// Runs measured in the frame (a per-view job runs once per camera).
    pub runs: u32,
    /// `ms` over the frame's total, 0 to 1 (0 when the total is 0).
    pub frac: f32,
}

/// The strip: the nodes of the last resolved frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameStrip {
    /// `None` before the render world reports; `Some(false)` without timestamp queries.
    pub supported: Option<bool>,
    /// The nodes, in execution order.
    pub segments: Vec<StripSegment>,
    /// The sum of the segments, in ms.
    pub total_ms: f64,
    /// The index of the longest segment.
    pub longest: Option<usize>,
    /// Frames the timings have resolved so far.
    pub frames: u64,
}

impl FrameStrip {
    /// The strip of `t`.
    pub fn of(t: &PrismTimings) -> Self {
        let total_ms = t.total_ms();
        let segments: Vec<StripSegment> = t
            .nodes
            .iter()
            .map(|n| StripSegment {
                name: n.name.clone(),
                stage: n.stage,
                ms: n.gpu_ms,
                runs: n.runs,
                frac: if total_ms > 0.0 {
                    (n.gpu_ms / total_ms) as f32
                } else {
                    0.0
                },
            })
            .collect();
        let longest = segments
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.ms.total_cmp(&b.1.ms))
            .map(|(i, _)| i);
        Self {
            supported: t.supported,
            segments,
            total_ms,
            longest,
            frames: t.frames,
        }
    }

    /// The device measures nothing (the strip says so instead of drawing empty bars).
    pub fn unavailable(&self) -> bool {
        self.supported == Some(false)
    }

    /// The summary line: `Total 1.234 ms · longest cull_grass 0.800 ms`.
    pub fn summary(&self) -> String {
        match self.longest.and_then(|i| self.segments.get(i)) {
            Some(l) => format!(
                "Total {:.3} ms · longest {} {:.3} ms",
                self.total_ms, l.name, l.ms
            ),
            None => "No timings in this frame".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_compute::NodeTiming;

    #[test]
    fn the_strip_is_the_timings() {
        let t = PrismTimings {
            supported: Some(true),
            inside_encoders: false,
            nodes: vec![
                NodeTiming {
                    name: "a".into(),
                    stage: GpuStage::FrameStart,
                    gpu_ms: 0.25,
                    runs: 1,
                },
                NodeTiming {
                    name: "b".into(),
                    stage: GpuStage::BeforePrepass,
                    gpu_ms: 0.75,
                    runs: 2,
                },
            ],
            frames: 9,
        };
        let s = FrameStrip::of(&t);
        assert_eq!(s.total_ms, t.total_ms());
        assert_eq!(s.longest, Some(1));
        assert_eq!(s.segments[0].frac, 0.25);
        assert_eq!(s.segments[1].frac, 0.75);
        assert_eq!(s.segments[1].runs, 2);
        assert_eq!(s.summary(), "Total 1.000 ms · longest b 0.750 ms");
        assert!(!s.unavailable());
    }

    #[test]
    fn an_unsupported_device_has_no_segments() {
        let t = PrismTimings {
            supported: Some(false),
            ..Default::default()
        };
        let s = FrameStrip::of(&t);
        assert!(s.unavailable());
        assert!(s.segments.is_empty());
        assert_eq!(s.summary(), "No timings in this frame");
    }
}
