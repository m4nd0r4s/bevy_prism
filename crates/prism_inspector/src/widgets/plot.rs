//! `plot`: gráfico de linhas ou de barras (timings, histogramas) num `UiMaterial` com as
//! amostras num uniform (até [`PLOT_SAMPLES`]).

use bevy::prelude::*;
use bevy::shader::ShaderRef;
use bevy::ui_render::prelude::{MaterialNode, UiMaterial};
use prism_bevy_compat::material::{AsBindGroup, ShaderType};

/// Amostras máximas de um gráfico.
pub const PLOT_SAMPLES: usize = 128;

/// Linhas ou barras.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlotMode {
    /// Linha com área preenchida.
    #[default]
    Lines,
    /// Barras (histograma).
    Bars,
}

#[derive(Clone, Copy, Debug, ShaderType)]
struct PlotUniform {
    params: Vec4,
    color: Vec4,
    background: Vec4,
    samples: [Vec4; PLOT_SAMPLES / 4],
}

/// O material do gráfico.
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

/// Um gráfico (componente do nó). Mude `samples`/`range`/`mode` e o material acompanha.
#[derive(Component, Clone, Debug)]
pub struct Plot {
    /// Amostras (as últimas [`PLOT_SAMPLES`] são desenhadas).
    pub samples: Vec<f32>,
    /// Faixa vertical; `None` = de 0 ao máximo das amostras.
    pub range: Option<(f32, f32)>,
    /// Linhas ou barras.
    pub mode: PlotMode,
    /// Cor.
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
    /// A faixa efetiva (min, max).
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

/// Spawna um gráfico `w`×`h` px como filho de `parent`.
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

/// Cria/atualiza o material de cada [`Plot`] mudado.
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
