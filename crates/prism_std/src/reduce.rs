//! Reductions of `u32` and `f32`: [`Sum`], [`Min`], [`Max`] and [`MinMax`]. The result goes to a
//! 1-element buffer (`out[0]`; for [`MinMax`], a `UVec2`/`Vec2` with `(min, max)`).
//!
//! Three levels of 1024-element blocks (like [`scan`](crate::scan)); the workgroup reduction
//! uses `subgroupShuffleXor` when subgroups are available, otherwise a tree in shared memory.
//! The `u32` sum is modulo 2³²; the `f32` sum follows the tree order (it differs from the
//! CPU's sequential sum by rounding).

use std::marker::PhantomData;

use bevy::prelude::*;
use prism_compute::{GpuAlgorithm, GpuCommands};
use prism_gpu::{GpuBuffer, GpuType};

use crate::kernels::StdReduce;
use crate::{
    BLOCK, SLOT_MAIN, args_buf, args_offset, as_u32, info_buf, record_setup, register_core,
    sums_buf, use_subgroups,
};

mod sealed {
    pub trait Sealed {}
    impl Sealed for u32 {}
    impl Sealed for f32 {}
}

/// Types accepted by the reductions: `u32` and `f32`.
pub trait ReduceElement: GpuType + sealed::Sealed {
    /// `true` for `f32`.
    const FLOAT: bool;
    /// The `(min, max)` pair of [`MinMax`]: `UVec2` or `Vec2`.
    type Pair: GpuType;
}

impl ReduceElement for u32 {
    const FLOAT: bool = false;
    type Pair = UVec2;
}

impl ReduceElement for f32 {
    const FLOAT: bool = true;
    type Pair = Vec2;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum Op {
    Sum = 0,
    Min = 1,
    Max = 2,
    MinMax = 3,
}

impl Op {
    fn name(self) -> &'static str {
        match self {
            Op::Sum => "prism_std::reduce_sum",
            Op::Min => "prism_std::reduce_min",
            Op::Max => "prism_std::reduce_max",
            Op::MinMax => "prism_std::reduce_minmax",
        }
    }
}

fn record(
    gpu: &mut GpuCommands,
    input: GpuBuffer<u32>,
    out: GpuBuffer<u32>,
    float: bool,
    op: Op,
    subgroups: Option<bool>,
) {
    let label = op.name();
    let subgroups = use_subgroups(subgroups);
    record_setup(gpu, label, &input, BLOCK, SLOT_MAIN, 0, 0);
    let k = |level: u32| StdReduce {
        src: input.clone(),
        out: out.clone(),
        sums: sums_buf(),
        info: info_buf(),
        p: UVec4::new(level, SLOT_MAIN, 0, 0),
        float,
        op: op as u32,
        subgroups,
    };
    let args = args_buf();
    gpu.dispatch(k(0))
        .indirect(&args, args_offset(SLOT_MAIN, 0))
        .label(format!("{label}/level0"));
    gpu.dispatch(k(1))
        .indirect(&args, args_offset(SLOT_MAIN, 1))
        .label(format!("{label}/level1"));
    gpu.dispatch(k(2))
        .workgroups(UVec3::ONE)
        .label(format!("{label}/level2"));
}

macro_rules! scalar_reduction {
    ($(#[$doc:meta])* $name:ident, $op:expr, $ex:literal) => {
        $(#[$doc])*
        ///
        /// ```no_run
        /// # use bevy::prelude::*;
        /// # use prism_compute::prelude::*;
        /// # use prism_gpu::GpuBuffer;
        /// # #[derive(Resource)] struct Bufs { values: GpuBuffer<f32>, out: GpuBuffer<f32> }
        /// fn system(mut gpu: GpuCommands, b: Res<Bufs>) {
        #[doc = concat!("    gpu.run(prism_std::reduce::", $ex, "::new(&b.values, &b.out));")]
        /// }
        /// ```
        #[derive(Clone, Debug)]
        pub struct $name<T: ReduceElement> {
            input: GpuBuffer<T>,
            out: GpuBuffer<T>,
            subgroups: Option<bool>,
        }

        impl<T: ReduceElement> $name<T> {
            /// Reduces `input` into `out[0]` (`out` with at least 1 element).
            pub fn new(input: &GpuBuffer<T>, out: &GpuBuffer<T>) -> Self {
                Self { input: input.clone(), out: out.clone(), subgroups: None }
            }

            /// Forces (or forbids) the subgroups path.
            pub fn subgroups(mut self, on: bool) -> Self {
                self.subgroups = Some(on);
                self
            }
        }

        impl<T: ReduceElement> GpuAlgorithm for $name<T> {
            fn record(self, gpu: &mut GpuCommands) {
                record(gpu, as_u32(&self.input), as_u32(&self.out), T::FLOAT, $op, self.subgroups);
            }

            fn register(app: &mut App) {
                register_core(app);
            }
        }
    };
}

scalar_reduction!(
    /// Sum of all elements.
    Sum,
    Op::Sum,
    "Sum"
);
scalar_reduction!(
    /// Smallest element (`u32::MAX`/`+∞` for a buffer with no valid values).
    Min,
    Op::Min,
    "Min"
);
scalar_reduction!(
    /// Largest element.
    Max,
    Op::Max,
    "Max"
);

/// Min and max in a single pass: `out[0] = (min, max)` (`UVec2` for `u32`, `Vec2` for
/// `f32`).
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_compute::prelude::*;
/// # use prism_gpu::GpuBuffer;
/// # #[derive(Resource)] struct Bufs { values: GpuBuffer<f32>, range: GpuBuffer<Vec2> }
/// fn system(mut gpu: GpuCommands, b: Res<Bufs>) {
///     gpu.run(prism_std::reduce::MinMax::new(&b.values, &b.range));
/// }
/// ```
#[derive(Clone, Debug)]
pub struct MinMax<T: ReduceElement> {
    input: GpuBuffer<T>,
    out: GpuBuffer<T::Pair>,
    subgroups: Option<bool>,
    _t: PhantomData<T>,
}

impl<T: ReduceElement> MinMax<T> {
    /// Min and max of `input` into `out[0]`.
    pub fn new(input: &GpuBuffer<T>, out: &GpuBuffer<T::Pair>) -> Self {
        Self {
            input: input.clone(),
            out: out.clone(),
            subgroups: None,
            _t: PhantomData,
        }
    }

    /// Forces (or forbids) the subgroups path.
    pub fn subgroups(mut self, on: bool) -> Self {
        self.subgroups = Some(on);
        self
    }
}

impl<T: ReduceElement> GpuAlgorithm for MinMax<T> {
    fn record(self, gpu: &mut GpuCommands) {
        record(
            gpu,
            as_u32(&self.input),
            as_u32(&self.out),
            T::FLOAT,
            Op::MinMax,
            self.subgroups,
        );
    }

    fn register(app: &mut App) {
        register_core(app);
    }
}
