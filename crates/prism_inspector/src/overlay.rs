//! Overlay de erros no jogo (`docs/fase-4-design.md` §5.4, prism-sjr.15): com o inspector
//! fechado, uma pilha de até [`MAX_TOASTS`] avisos no canto superior esquerdo (tokens do
//! Feathers, sem foco de teclado), com dono ("material rock", "kernel cull_grass"),
//! arquivo:linha, mensagem curta e contagem; cada aviso some [`TOAST_SECS`] s depois da última
//! vez que o erro apareceu. Clique abre o painel Errors nesse erro. Lê o
//! [`ErrorLog`](prism_inspector_core::ErrorLog), coletado mesmo com o inspector fechado.

use std::collections::HashMap;

use bevy::feathers::tokens;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};
use prism_inspector_core::{ErrorEntry, ErrorLog};

use crate::panels::{InspectorUi, InspectorUiCommand, Panel};
use crate::widgets::style::{InspectorFonts, TextStyle, bg, border, column, text};

/// Avisos visíveis ao mesmo tempo.
pub const MAX_TOASTS: usize = 5;
/// Segundos que um aviso fica depois da última ocorrência.
pub const TOAST_SECS: f32 = 10.0;

/// A raiz do overlay.
#[derive(Component)]
pub struct ErrorOverlay;

/// Um aviso (o índice do erro no [`ErrorLog`]).
#[derive(Component, Clone, Copy, Debug)]
pub struct ErrorToast(pub usize);

/// Estado: quando cada erro (índice no log) apareceu pela última vez e o que está na tela.
#[derive(Resource, Default)]
pub struct OverlayState {
    seen: HashMap<usize, (u32, f32)>,
    shown: Vec<(usize, u32)>,
    generation: u64,
}

impl OverlayState {
    /// Os erros (índices no [`ErrorLog`]) na tela agora, do mais novo ao mais velho.
    pub fn shown(&self) -> Vec<usize> {
        self.shown.iter().map(|(i, _)| *i).collect()
    }
}

fn toast_text(e: &ErrorEntry) -> (String, String) {
    let head = match e.location() {
        Some(l) => format!("{} · {l}", e.owner),
        None => e.owner.clone(),
    };
    let mut msg = e.message.clone();
    if msg.chars().count() > 90 {
        msg = msg.chars().take(87).collect::<String>() + "…";
    }
    if e.count > 1 {
        msg.push_str(&format!("  (×{})", e.count));
    }
    (head, msg)
}

#[allow(clippy::too_many_arguments)]
fn update_overlay(
    mut commands: Commands,
    log: Res<ErrorLog>,
    time: Res<Time<Real>>,
    ui: Res<InspectorUi>,
    fonts: Res<InspectorFonts>,
    mut state: ResMut<OverlayState>,
    roots: Query<(Entity, Option<&Children>), With<ErrorOverlay>>,
) {
    let now = time.elapsed_secs();
    if log.generation != state.generation {
        state.generation = log.generation;
        for (i, e) in log.entries().iter().enumerate() {
            let fresh = state
                .seen
                .get(&i)
                .is_none_or(|(count, _)| *count != e.count);
            if fresh {
                state.seen.insert(i, (e.count, now));
            }
        }
        state.seen.retain(|i, _| *i < log.entries().len());
    }
    // Com o inspector aberto, o painel Errors mostra tudo: o overlay fica vazio.
    let mut want: Vec<(usize, u32)> = if ui.open {
        Vec::new()
    } else {
        let mut v: Vec<(usize, u32, f32)> = state
            .seen
            .iter()
            .filter(|(_, (_, t))| now - *t < TOAST_SECS)
            .map(|(i, (c, t))| (*i, *c, *t))
            .collect();
        v.sort_by(|a, b| b.2.total_cmp(&a.2));
        v.into_iter()
            .take(MAX_TOASTS)
            .map(|(i, c, _)| (i, c))
            .collect()
    };
    want.retain(|(i, _)| *i < log.entries().len());
    if want == state.shown {
        return;
    }
    state.shown = want.clone();
    let root = match roots.single() {
        Ok((r, kids)) => {
            if let Some(kids) = kids {
                for k in kids.iter() {
                    commands.entity(k).despawn();
                }
            }
            r
        }
        Err(_) => commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(8.0),
                    top: Val::Px(8.0),
                    max_width: Val::Px(560.0),
                    ..column(4.0)
                },
                GlobalZIndex(2000),
                ErrorOverlay,
                Name::new("prism_inspector: overlay de erros"),
            ))
            .id(),
    };
    for (i, _) in want {
        let e = &log.entries()[i];
        let (head, msg) = toast_text(e);
        commands
            .spawn((
                ErrorToast(i),
                Button,
                Node {
                    padding: UiRect::axes(Val::Px(8.0), Val::Px(5.0)),
                    border: UiRect::left(Val::Px(3.0)),
                    border_radius: BorderRadius::all(Val::Px(4.0)),
                    ..column(1.0)
                },
                bg(tokens::PANE_HEADER_BG),
                border(tokens::BUTTON_PRIMARY_BG),
                ChildOf(root),
            ))
            .with_children(|c| {
                c.spawn(text(&fonts, head, TextStyle::Normal));
                c.spawn(text(&fonts, msg, TextStyle::Mono));
            })
            .observe(
                |ev: On<Activate>,
                 toasts: Query<&ErrorToast>,
                 mut out: MessageWriter<InspectorUiCommand>| {
                    if let Ok(t) = toasts.get(ev.entity) {
                        out.write(InspectorUiCommand::Show(Panel::Errors));
                        out.write(InspectorUiCommand::SelectError(t.0));
                    }
                },
            );
    }
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<OverlayState>()
        .add_systems(Update, update_overlay);
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_inspector_core::ErrorSource;

    #[test]
    fn toast_shows_owner_location_and_count() {
        let e = ErrorEntry {
            source: ErrorSource::Shader,
            owner: "material grass".into(),
            message: "nome desconhecido `rugosidade`".into(),
            detail: String::new(),
            file: Some("materials/grass.wesl".into()),
            line: Some(18),
            column: Some(19),
            count: 3,
            first_frame: 1,
            last_frame: 9,
            quarantined: false,
        };
        let (h, m) = toast_text(&e);
        assert_eq!(h, "material grass · materials/grass.wesl:18:19");
        assert!(m.ends_with("(×3)"), "{m}");
    }
}
