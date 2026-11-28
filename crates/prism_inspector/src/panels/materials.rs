//! Painel Materials: lista (tipados e dinâmicos, com caminho e `*` = não salvo) e, para o
//! escolhido, os params com o widget pelo tipo (`f32` com faixa → slider; cor → 4 sliders
//! R/G/B/A; `vecN` → `vec_input`; `bool` → checkbox), a origem de cada valor (arquivo, herdado,
//! padrão, código) com "herdar" para voltar ao herdado, as texturas, os pipelines e o **Save** (o
//! save-back do `.mat.ron`; num material de código, "salvar como" um `.mat.ron` novo).

use bevy::asset::UntypedAssetId;
use bevy::prelude::*;
use bevy::ui::{Checked, Pressed};
use bevy::ui_widgets::{Activate, SliderValue, ValueChange};
use prism_inspector_core::{
    InspectorCommand, InspectorModel, MaterialEntry, ParamInfo, PipelineStatus, UiHint, ValueSource,
};
use prism_material::fields::{MatType, MatValue};

use super::{InspectorUi, Panel, clear, fill_list, kv};
use crate::widgets::controls::{button, checkbox, number, slider};
use crate::widgets::style::{InspectorFonts, TextStyle, column, row, text};
use crate::widgets::vec_input::{VecChange, spawn_vec_input};
use crate::widgets::{VirtualTable, VirtualTableData};

/// Um controle de um campo do material escolhido.
#[derive(Component, Clone, Debug)]
pub struct ParamWidget {
    /// O material.
    pub material: UntypedAssetId,
    /// O campo.
    pub name: String,
    /// Que parte do valor o controle edita.
    pub part: Part,
}

/// Que parte do valor um controle edita.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// O valor inteiro (`f32`, `bool`, `vecN`).
    Whole,
    /// Um canal de uma cor (0 = R).
    Channel(usize),
}

/// O botão Save (ou "salvar como") do material escolhido.
#[derive(Component, Clone, Debug)]
pub struct SaveButton {
    /// O material.
    pub material: UntypedAssetId,
    /// `Some(caminho)` = "salvar como".
    pub save_as: Option<String>,
}

/// O texto do resultado do último comando (save, erro).
#[derive(Component)]
pub struct OutcomeText;

fn source_tag(s: &ValueSource) -> String {
    match s {
        ValueSource::File => "arquivo".into(),
        ValueSource::Inherited(p) => format!("herdado de {p}"),
        ValueSource::Default => "padrão".into(),
        ValueSource::Code => "código".into(),
    }
}

fn file_of(m: &MaterialEntry) -> String {
    let star = if m.unsaved { "* " } else { "" };
    match &m.path {
        Some(p) => format!("{star}{p}"),
        None => format!("{star}(código)"),
    }
}

fn short_type(t: &str) -> &str {
    t.rsplit("::").next().unwrap_or(t)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    mut ui: ResMut<InspectorUi>,
    model: Res<InspectorModel>,
    fonts: Res<InspectorFonts>,
    mut tables: Query<(&mut VirtualTable, &mut VirtualTableData)>,
    children: Query<&Children>,
    mut built: Local<Option<(UntypedAssetId, Vec<String>, Option<String>)>>,
    widgets: Query<(Entity, &ParamWidget, Option<&SliderValue>, Has<Pressed>)>,
    mut outcome: Query<&mut Text, With<OutcomeText>>,
    state: Res<prism_inspector_core::InspectorState>,
) {
    let (Some(list), Some(detail)) = (ui.list(Panel::Materials), ui.details(Panel::Materials))
    else {
        return;
    };
    let rows = model
        .materials
        .iter()
        .map(|m| {
            vec![
                m.name.clone(),
                short_type(m.type_name).to_string(),
                file_of(m),
            ]
        })
        .collect();
    fill_list(&mut tables, list, rows);
    if ui.material.is_none() {
        ui.material = model.materials.first().map(|m| m.id);
    }
    let Some(m) = ui
        .material
        .and_then(|id| model.materials.iter().find(|m| m.id == id))
    else {
        return;
    };
    let names: Vec<String> = m
        .params
        .iter()
        .chain(&m.textures)
        .chain(&m.variants)
        .map(|p| format!("{}={}", p.name, source_tag(&p.source)))
        .collect();
    let key = (m.id, names, m.path.as_ref().map(ToString::to_string));
    if built.as_ref() != Some(&key) {
        clear(&mut commands, &children, detail);
        build_detail(&mut commands, &fonts, detail, m);
        *built = Some(key);
        return;
    }
    // Valores do modelo → controles (sem brigar com um arraste em curso).
    for (e, w, slider, pressed) in &widgets {
        if w.material != m.id || pressed {
            continue;
        }
        let Some(p) = m.field(&w.name) else { continue };
        if let Some(s) = slider {
            let v = match (&p.value, w.part) {
                (MatValue::F32(v), Part::Whole) => *v,
                (MatValue::Color(c), Part::Channel(i)) => c.to_f32_array()[i],
                _ => continue,
            };
            if (s.0 - v).abs() > 1e-6 {
                commands.entity(e).insert(SliderValue(v));
            }
        }
    }
    if let Some(o) = state.last_outcome()
        && let Ok(mut t) = outcome.single_mut()
    {
        let s = format!("{} {}", if o.ok { "ok:" } else { "erro:" }, o.message);
        if t.0 != s {
            t.0 = s;
        }
    }
}

fn build_detail(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    m: &MaterialEntry,
) {
    let head = commands.spawn((row(8.0), ChildOf(parent))).id();
    commands.spawn((
        text(fonts, m.name.clone(), TextStyle::Header),
        ChildOf(head),
    ));
    commands.spawn((text(fonts, file_of(m), TextStyle::MonoDim), ChildOf(head)));
    kv(commands, fonts, parent, "tipo", m.type_name);
    kv(commands, fonts, parent, "shader", m.shader.clone());
    if let Some(model) = m.model {
        kv(commands, fonts, parent, "modelo", model.name());
    }
    // Save / salvar como (o `StandardMaterial` não tem `.mat.ron`).
    // Quebra de linha: com o resultado do último save ao lado, o botão "Salvar como <caminho>"
    // encolhia e o texto dele vazava por cima das linhas vizinhas.
    let actions = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                row_gap: Val::Px(4.0),
                ..row(8.0)
            },
            ChildOf(parent),
        ))
        .id();
    if m.type_name == "StandardMaterial" {
        commands.spawn((
            text(
                fonts,
                "material do Bevy: editável, sem save",
                TextStyle::Dim,
            ),
            ChildOf(actions),
        ));
        commands.spawn((
            text(fonts, "", TextStyle::MonoDim),
            OutcomeText,
            ChildOf(actions),
        ));
    }
    if m.type_name != "StandardMaterial" {
        let save_as = m
            .path
            .is_none()
            .then(|| format!("materials/{}_inspector.mat.ron", m.name));
        let label = match &save_as {
            Some(p) => format!("Salvar como {p}"),
            None => "Save".into(),
        };
        button(commands, actions, &label, true)
            .insert(SaveButton {
                material: m.id,
                save_as,
            })
            .observe(on_save);
        commands.spawn((
            text(fonts, "", TextStyle::MonoDim),
            OutcomeText,
            ChildOf(actions),
        ));
    }
    section(commands, fonts, parent, "params");
    for p in &m.params {
        field(commands, fonts, parent, m.id, p);
    }
    if !m.textures.is_empty() {
        section(commands, fonts, parent, "texturas");
        for p in &m.textures {
            field(commands, fonts, parent, m.id, p);
        }
    }
    if !m.variants.is_empty() {
        section(commands, fonts, parent, "variantes");
        for p in &m.variants {
            field(commands, fonts, parent, m.id, p);
        }
    }
    section(commands, fonts, parent, "pipelines");
    if m.pipelines.is_empty() {
        commands.spawn((
            text(
                fonts,
                "(nenhum: o material ainda não foi desenhado)",
                TextStyle::Dim,
            ),
            ChildOf(parent),
        ));
    }
    for p in &m.pipelines {
        let st = match &p.state {
            PipelineStatus::Ok => "ok".to_string(),
            PipelineStatus::Pending => "compilando".to_string(),
            PipelineStatus::Err(e) => format!("erro: {}", e.lines().next().unwrap_or_default()),
        };
        kv(commands, fonts, parent, &p.label, st);
    }
}

fn section(commands: &mut Commands, fonts: &InspectorFonts, parent: Entity, title: &str) {
    commands.spawn((
        Node {
            margin: UiRect::top(Val::Px(6.0)),
            ..default()
        },
        text(fonts, title, TextStyle::Normal),
        ChildOf(parent),
    ));
}

fn field(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    material: UntypedAssetId,
    p: &ParamInfo,
) {
    let line = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                ..row(6.0)
            },
            ChildOf(parent),
        ))
        .id();
    let label = commands
        .spawn((
            Node {
                width: Val::Px(120.0),
                ..column(0.0)
            },
            ChildOf(line),
        ))
        .id();
    commands.spawn((
        text(fonts, p.name.clone(), TextStyle::Normal),
        ChildOf(label),
    ));
    commands.spawn((
        text(fonts, source_tag(&p.source), TextStyle::MonoDim),
        ChildOf(label),
    ));
    let value = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                ..column(2.0)
            },
            ChildOf(line),
        ))
        .id();
    let w = |part| ParamWidget {
        material,
        name: p.name.clone(),
        part,
    };
    match (&p.ty, &p.value) {
        (MatType::F32, MatValue::F32(v)) => match (p.range, p.ui) {
            (Some((a, b)), UiHint::Auto | UiHint::Slider) => {
                slider(commands, value, a as f32, b as f32, *v)
                    .insert(w(Part::Whole))
                    .observe(on_slider);
            }
            _ => {
                number(commands, value, *v)
                    .insert(w(Part::Whole))
                    .observe(on_number);
            }
        },
        (MatType::Color, MatValue::Color(c)) => {
            for (i, ch) in ["R", "G", "B", "A"].iter().enumerate() {
                let r = commands.spawn((row(4.0), ChildOf(value))).id();
                commands.spawn((text(fonts, *ch, TextStyle::MonoDim), ChildOf(r)));
                slider(commands, r, 0.0, 1.0, c.to_f32_array()[i])
                    .insert(w(Part::Channel(i)))
                    .observe(on_slider);
            }
        }
        (MatType::Vec2 | MatType::Vec3 | MatType::Vec4, v) => {
            let (vec, n) = match v {
                MatValue::Vec2(x) => (x.extend(0.0).extend(0.0), 2),
                MatValue::Vec3(x) => (x.extend(0.0), 3),
                MatValue::Vec4(x) => (*x, 4),
                _ => (Vec4::ZERO, 0),
            };
            if n > 0 {
                let e = spawn_vec_input(commands, value, vec, n);
                commands.entity(e).insert(w(Part::Whole)).observe(on_vec);
            }
        }
        (MatType::Bool, MatValue::Bool(b)) => {
            checkbox(commands, value, "", *b)
                .insert(w(Part::Whole))
                .observe(on_check);
        }
        (_, MatValue::Texture(t)) => {
            let s = match t {
                Some(h) => h
                    .path()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| format!("{:?}", h.id())),
                None => "(sem textura)".into(),
            };
            commands.spawn((text(fonts, s, TextStyle::Mono), ChildOf(value)));
        }
        (_, v) => {
            commands.spawn((
                text(fonts, format!("{v:?}"), TextStyle::Mono),
                ChildOf(value),
            ));
        }
    }
    if matches!(p.source, ValueSource::File | ValueSource::Code) && !p.name.is_empty() {
        let name = p.name.clone();
        button(commands, line, "herdar", false).observe(
            move |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
                out.write(InspectorCommand::ResetParam {
                    material,
                    name: name.clone(),
                });
            },
        );
    }
}

fn send(out: &mut MessageWriter<InspectorCommand>, w: &ParamWidget, value: MatValue) {
    let c = match value {
        MatValue::Bool(_) | MatValue::Enum(_) | MatValue::Blend(_) => {
            InspectorCommand::SetVariant {
                material: w.material,
                name: w.name.clone(),
                value,
            }
        }
        _ => InspectorCommand::SetParam {
            material: w.material,
            name: w.name.clone(),
            value,
        },
    };
    out.write(c);
}

fn on_slider(
    ev: On<ValueChange<f32>>,
    widgets: Query<&ParamWidget>,
    model: Res<InspectorModel>,
    mut out: MessageWriter<InspectorCommand>,
    mut commands: Commands,
) {
    let Ok(w) = widgets.get(ev.source) else {
        return;
    };
    commands.entity(ev.source).insert(SliderValue(ev.value));
    let value = match w.part {
        Part::Whole => MatValue::F32(ev.value),
        Part::Channel(i) => {
            let Some(MatValue::Color(c)) = model
                .materials
                .iter()
                .find(|m| m.id == w.material)
                .and_then(|m| m.field(&w.name))
                .map(|p| p.value.clone())
            else {
                return;
            };
            let mut a = c.to_f32_array();
            a[i] = ev.value;
            MatValue::Color(LinearRgba::from_f32_array(a))
        }
    };
    send(&mut out, w, value);
}

fn on_number(
    ev: On<ValueChange<f32>>,
    widgets: Query<&ParamWidget>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if let Ok(w) = widgets.get(ev.source) {
        send(&mut out, w, MatValue::F32(ev.value));
    }
}

fn on_vec(
    ev: On<VecChange>,
    widgets: Query<(&ParamWidget, &crate::widgets::VecInput)>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let Ok((w, vi)) = widgets.get(ev.entity) else {
        return;
    };
    let v = ev.value;
    let value = match vi.n {
        2 => MatValue::Vec2(v.truncate().truncate()),
        3 => MatValue::Vec3(v.truncate()),
        _ => MatValue::Vec4(v),
    };
    send(&mut out, w, value);
}

fn on_check(
    ev: On<ValueChange<bool>>,
    widgets: Query<&ParamWidget>,
    mut out: MessageWriter<InspectorCommand>,
    mut commands: Commands,
) {
    let Ok(w) = widgets.get(ev.source) else {
        return;
    };
    if ev.value {
        commands.entity(ev.source).insert(Checked);
    } else {
        commands.entity(ev.source).remove::<Checked>();
    }
    send(&mut out, w, MatValue::Bool(ev.value));
}

fn on_save(
    ev: On<Activate>,
    buttons: Query<&SaveButton>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let Ok(b) = buttons.get(ev.entity) else {
        return;
    };
    out.write(match &b.save_as {
        Some(path) => InspectorCommand::SaveAs {
            material: b.material,
            path: path.clone(),
        },
        None => InspectorCommand::Save {
            material: b.material,
        },
    });
}
