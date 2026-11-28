//! `plot`: a line or bar chart (timings, histograms) in a `UiMaterial` with the
//! samples in a uniform (up to [`PLOT_SAMPLES`]).

use bevy::prelude::*;
use bevy::shader::ShaderRef;
use bevy::ui_render::prelude::{MaterialNode, UiMaterial};
use prism_bevy_compat::material::{AsBindGroup, ShaderType};

/// Maximum samples in a chart.
pub const PLOT_SAMPLES: usize = 128;

/// Lines or bars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlotMode {
    /// Line with a filled area.
    #[default]
    Lines,
    /// Bars (histogram).
    Bars,
}

#[derive(Clone, Copy, Debug, ShaderType)]
struct PlotUniform {
    params: Vec4,
    color: Vec4,
    background: Vec4,
    samples: [Vec4; PLOT_SAMPLES / 4],
}

/// The chart material.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct PlotMaterial {
    #[uniform(0)]
    uniform: PlotUniform,
}

impl UiMaterial for PlotMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://prism_inspector/widgets/shaders/plot.wesl".into()
    }
}

/// A chart (node component). Change `samples`/`range`/`mode` and the material follows.
#[derive(Component, Clone, Debug)]
pub struct Plot {
    /// Samples (the last [`PLOT_SAMPLES`] are drawn).
    pub samples: Vec<f32>,
    /// Vertical range; `None` = from 0 to the maximum of the samples.
    pub range: Option<(f32, f32)>,
    /// Lines or bars.
    pub mode: PlotMode,
    /// Color.
    pub color: LinearRgba,
}

impl Default for Plot {
    fn default() -> Self {
        Self {
            samples: Vec::new(),
            range: None,
            mode: PlotMode::Lines,
            color: LinearRgba::rgb(0.25, 0.65, 1.0),
        }
    }
}

impl Plot {
    /// The effective range (min, max).
    pub fn effective_range(&self) -> (f32, f32) {
        self.range.unwrap_or_else(|| {
            let max = self.samples.iter().copied().fold(0.0f32, f32::max);
            (0.0, if max > 0.0 { max * 1.1 } else { 1.0 })
        })
    }

    fn uniform(&self) -> PlotUniform {
        let tail = &self.samples[self.samples.len().saturating_sub(PLOT_SAMPLES)..];
        let mut samples = [Vec4::ZERO; PLOT_SAMPLES / 4];
        for (i, v) in tail.iter().enumerate() {
            samples[i / 4][i % 4] = *v;
        }
        let (lo, hi) = self.effective_range();
        PlotUniform {
            params: Vec4::new(
                tail.len() as f32,
                lo,
                hi,
                if self.mode == PlotMode::Bars {
                    1.0
                } else {
                    0.0
                },
            ),
            color: self.color.to_vec4(),
            background: LinearRgba::new(0.02, 0.02, 0.025, 1.0).to_vec4(),
            samples,
        }
    }
}

/// Spawns a `w`×`h` px chart as a child of `parent`.
pub fn spawn_plot(commands: &mut Commands, parent: Entity, plot: Plot, w: f32, h: f32) -> Entity {
    commands
        .spawn((
            plot,
            Node {
                width: Val::Px(w),
                height: Val::Px(h),
                ..default()
            },
            ChildOf(parent),
        ))
        .id()
}

/// Creates/updates the material of each changed [`Plot`].
pub(crate) fn sync_plots(
    mut commands: Commands,
    plots: Query<(Entity, &Plot, Option<&MaterialNode<PlotMaterial>>), Changed<Plot>>,
    mut materials: ResMut<Assets<PlotMaterial>>,
) {
    for (e, p, node) in &plots {
        let u = p.uniform();
        if let Some(n) = node
            && let Some(mut m) = materials.get_mut(&n.0)
        {
            m.uniform = u;
            continue;
        }
        let h = materials.add(PlotMaterial { uniform: u });
        commands.entity(e).insert(MaterialNode(h));
    }
}
