//! The canvas's small floating cards (session U8): the **rename box** (a node's title, a group's
//! title, a note's text, edited where they are), the **documentation popup** (`F1`, §4.8) and the
//! **shortcuts overlay** (`?`). Each is spawned once, hidden, with the canvas, and rewritten when
//! asked: nothing here spawns or despawns while the author works.
//!
//! The rename box commits with `Enter` (a note: `Ctrl` or `Cmd` + `Enter`, `Enter` is a new line),
//! cancels with `Esc` and commits when the focus leaves it; one commit is one undo step
//! (`SetLabel`, `SetGroup`, `SetComment`).

use bevy::input::keyboard::KeyCode;
use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::events::PointerClick;
use bevy::prelude::*;
use bevy::text::{EditableText, LineHeight, TextCursorStyle, TextEdit};
use bevy::ui_widgets::TextInput;
use prism_asset::NodeLibrary;
use prism_inspector_core::graph::{GraphEditor, NodesPanelCommand, PgraphIndex, edit_env};
use prism_nodes::edit::PaletteItem;

use super::keymap::{self, ACTIONS, Action, KeyMap};
use super::node::{self, Category};
use super::palette::{DocCard, card_of};
use super::{NodeCanvas, RenameTarget, geom, type_color};
use crate::fonts::Icon;
use crate::theme::{PrismTheme, TextRole, token};
use crate::widgets::style::InspectorFonts;

/// Signature rows the docs popup has.
const DOC_ROWS: usize = 9;

/// The pooled entities of the rename box, the docs popup and the shortcuts overlay.
#[derive(Clone, Debug)]
pub struct Overlays {
    /// The rename box's root.
    pub rename_root: Entity,
    /// The text input of the rename box.
    pub rename_input: Entity,
    docs_root: Entity,
    docs_title: Entity,
    docs_chip: Entity,
    docs_chip_text: Entity,
    docs_desc: Entity,
    docs_rows: Vec<[Entity; 5]>,
    docs_outs: Entity,
    docs_source: Entity,
    keys_root: Entity,
    keys_names: [Entity; 5],
    keys_keys: [Entity; 5],
    keys_title: Entity,
}

/// What the rename box is editing now.
#[derive(Component, Default)]
pub struct RenameBox {
    /// The target.
    pub target: Option<RenameTarget>,
    /// The text it had (Esc restores it).
    pub original: String,
    /// A note: Enter is a new line.
    pub multiline: bool,
    /// The box has had the focus (a commit on a lost focus waits for it).
    pub focused_once: bool,
}

fn label(theme: &PrismTheme, s: &str, role: TextRole, color: Color) -> impl Bundle {
    (
        Text::new(s.to_string()),
        theme.text_fixed(role),
        TextColor(color),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        Pickable::IGNORE,
    )
}

fn card_node(width: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        display: Display::None,
        width: Val::Px(width),
        flex_direction: FlexDirection::Column,
        padding: UiRect::all(Val::Px(16.0)),
        row_gap: Val::Px(4.0),
        border: UiRect::all(Val::Px(1.0)),
        border_radius: BorderRadius::all(Val::Px(12.0)),
        ..default()
    }
}

pub(super) fn spawn(commands: &mut Commands, t: &InspectorFonts, viewport: Entity) -> Overlays {
    // ---- the rename box -------------------------------------------------------------------
    let rename_root = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                display: Display::None,
                padding: UiRect::axes(Val::Px(6.0), Val::Px(2.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(5.0)),
                ..default()
            },
            BackgroundColor(t.color(token::FIELD_BG_EDIT)),
            BorderColor::all(t.color(token::ACCENT_GRAPH)),
            GlobalZIndex(crate::theme::layer::QUICK_ADD),
            TabGroup::modal(),
            RenameBox::default(),
            ChildOf(viewport),
            Name::new("prism_inspector: rename box"),
        ))
        .id();
    let rename_input = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                min_width: Val::Px(0.0),
                ..default()
            },
            TextInput,
            EditableText {
                visible_lines: Some(1.0),
                ..EditableText::new("")
            },
            TabIndex(0),
            t.text_fixed(TextRole::BodyStrong),
            TextColor(t.color(token::TEXT_PRIMARY)),
            TextCursorStyle {
                color: t.color(token::ACCENT_GRAPH),
                selection_color: t.color(token::SELECTION_FILL),
                unfocused_selection_color: Color::NONE,
                ..default()
            },
            ChildOf(rename_root),
            Name::new("rename field"),
        ))
        .id();

    // ---- the documentation popup ------------------------------------------------------------
    let docs_root = commands
        .spawn((
            Node { ..card_node(440.0) },
            BackgroundColor(t.color(token::SURFACE_FLOAT)),
            BorderColor::all(t.color(token::BORDER_STRONG)),
            BoxShadow::new(
                t.color_a(&token::SHADOW_MODAL, 0.9),
                Val::Px(0.0),
                Val::Px(16.0),
                Val::Px(0.0),
                Val::Px(48.0),
            ),
            GlobalZIndex(crate::theme::layer::QUICK_ADD + 1),
            Pickable::default(),
            ChildOf(viewport),
            Name::new("prism_inspector: node docs"),
        ))
        .observe(|ev: On<PointerClick>, mut c: Query<&mut NodeCanvas>| {
            // A click on the card closes it.
            let _ = ev;
            for mut c in &mut c {
                c.docs_close = true;
            }
        })
        .id();
    let head = commands
        .spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                ..default()
            },
            ChildOf(docs_root),
        ))
        .id();
    commands.spawn((
        t.fonts
            .icon_text(Icon::Book, 16.0, t.color(token::TEXT_TERTIARY)),
        ChildOf(head),
    ));
    let docs_title = commands
        .spawn((
            label(t, "", TextRole::Title, t.color(token::TEXT_PRIMARY)),
            ChildOf(head),
        ))
        .id();
    let docs_chip = commands
        .spawn((
            Node {
                height: Val::Px(18.0),
                padding: UiRect::horizontal(Val::Px(7.0)),
                align_items: AlignItems::Center,
                border_radius: BorderRadius::all(Val::Px(9.0)),
                ..default()
            },
            BackgroundColor(t.color(token::SURFACE_HIGH)),
            ChildOf(head),
        ))
        .id();
    let docs_chip_text = commands
        .spawn((
            label(
                t,
                "",
                TextRole::CaptionStrong,
                t.color(token::TEXT_SECONDARY),
            ),
            ChildOf(docs_chip),
        ))
        .id();
    let docs_desc = commands
        .spawn((
            Text::new(""),
            t.text_fixed(TextRole::Small),
            TextColor(t.color(token::TEXT_SECONDARY)),
            TextLayout {
                linebreak: LineBreak::WordBoundary,
                ..default()
            },
            Node {
                margin: UiRect::vertical(Val::Px(6.0)),
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(docs_root),
        ))
        .id();
    let mut docs_rows = Vec::new();
    for _ in 0..DOC_ROWS {
        let row = commands
            .spawn((
                Node {
                    height: Val::Px(24.0),
                    flex_shrink: 0.0,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(10.0),
                    border: UiRect::top(Val::Px(1.0)),
                    ..default()
                },
                BorderColor::all(t.color(token::BORDER_SUBTLE)),
                ChildOf(docs_root),
            ))
            .id();
        let dot = commands
            .spawn((
                Node {
                    width: Val::Px(9.0),
                    height: Val::Px(9.0),
                    border_radius: BorderRadius::all(Val::Px(5.0)),
                    ..default()
                },
                BackgroundColor(t.color(token::PORT_UNKNOWN)),
                ChildOf(row),
            ))
            .id();
        let name = commands
            .spawn((
                label(t, "", TextRole::Small, t.color(token::TEXT_PRIMARY)),
                Node {
                    width: Val::Px(110.0),
                    ..default()
                },
                ChildOf(row),
            ))
            .id();
        let ty = commands
            .spawn((
                label(t, "", TextRole::MonoSmall, t.color(token::TEXT_SECONDARY)),
                Node {
                    width: Val::Px(90.0),
                    ..default()
                },
                ChildOf(row),
            ))
            .id();
        let default = commands
            .spawn((
                label(t, "", TextRole::MonoSmall, t.color(token::TEXT_TERTIARY)),
                ChildOf(row),
            ))
            .id();
        docs_rows.push([row, dot, name, ty, default]);
    }
    let docs_outs = commands
        .spawn((
            label(t, "", TextRole::Caption, t.color(token::TEXT_TERTIARY)),
            Node {
                margin: UiRect::top(Val::Px(6.0)),
                ..default()
            },
            ChildOf(docs_root),
        ))
        .id();
    let docs_source = commands
        .spawn((
            label(t, "", TextRole::MonoSmall, t.color(token::TEXT_TERTIARY)),
            Node {
                margin: UiRect::top(Val::Px(4.0)),
                ..default()
            },
            ChildOf(docs_root),
        ))
        .id();

    // ---- the shortcuts overlay ----------------------------------------------------------------
    let keys_root = commands
        .spawn((
            Node { ..card_node(560.0) },
            BackgroundColor(t.color(token::SURFACE_FLOAT)),
            BorderColor::all(t.color(token::BORDER_STRONG)),
            BoxShadow::new(
                t.color_a(&token::SHADOW_MODAL, 0.9),
                Val::Px(0.0),
                Val::Px(16.0),
                Val::Px(0.0),
                Val::Px(48.0),
            ),
            GlobalZIndex(crate::theme::layer::QUICK_ADD + 1),
            Pickable::default(),
            ChildOf(viewport),
            Name::new("prism_inspector: shortcuts overlay"),
        ))
        .observe(|_: On<PointerClick>, mut c: Query<&mut NodeCanvas>| {
            for mut c in &mut c {
                c.shortcuts_open = false;
            }
        })
        .id();
    let keys_title = commands
        .spawn((
            label(t, "", TextRole::Title, t.color(token::TEXT_PRIMARY)),
            Node {
                margin: UiRect::bottom(Val::Px(8.0)),
                ..default()
            },
            ChildOf(keys_root),
        ))
        .id();
    let cols = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                column_gap: Val::Px(28.0),
                row_gap: Val::Px(12.0),
                ..default()
            },
            ChildOf(keys_root),
        ))
        .id();
    let mut keys_names = [Entity::PLACEHOLDER; 5];
    let mut keys_keys = [Entity::PLACEHOLDER; 5];
    for i in 0..5 {
        let col = commands
            .spawn((
                Node {
                    flex_direction: FlexDirection::Row,
                    column_gap: Val::Px(10.0),
                    width: Val::Px(244.0),
                    ..default()
                },
                ChildOf(cols),
            ))
            .id();
        keys_names[i] = commands
            .spawn((
                Text::new(""),
                t.text_fixed(TextRole::Small),
                TextColor(t.color(token::TEXT_SECONDARY)),
                LineHeight::Px(18.0),
                Node {
                    flex_grow: 1.0,
                    ..default()
                },
                Pickable::IGNORE,
                ChildOf(col),
            ))
            .id();
        keys_keys[i] = commands
            .spawn((
                Text::new(""),
                t.text_fixed(TextRole::MonoSmall),
                TextColor(t.color(token::TEXT_PRIMARY)),
                LineHeight::Px(18.0),
                TextLayout {
                    justify: Justify::Right,
                    ..default()
                },
                Pickable::IGNORE,
                ChildOf(col),
            ))
            .id();
    }
    Overlays {
        rename_root,
        rename_input,
        docs_root,
        docs_title,
        docs_chip,
        docs_chip_text,
        docs_desc,
        docs_rows,
        docs_outs,
        docs_source,
        keys_root,
        keys_names,
        keys_keys,
        keys_title,
    }
}

/// The card of a node of the graph: the palette entry of its op when there is one, else its ports.
fn card_of_node(
    node: &prism_nodes::Node,
    items: &[PaletteItem],
    lib: &prism_nodes::NodeLibrary,
    cat: &Category,
) -> DocCard {
    use prism_nodes::{Lit, Op};
    let key = match &node.op {
        Op::Call(p) => format!("call:{p}"),
        Op::Subgraph(p) => format!("sub:{p}"),
        Op::Property(n) => format!("prop:{n}"),
        Op::Input(f) => format!("input:{f}"),
        Op::Const(Lit::F32(_)) => "const:Float".into(),
        Op::Const(Lit::Vec(v)) => format!("const:Vec{}", v.len()),
        Op::Const(Lit::Rgba(_)) => "const:Color".into(),
        Op::Const(Lit::I32(_)) => "const:Int".into(),
        Op::Const(Lit::Bool(_)) => "const:Bool".into(),
        other => format!("op:{}", other.name()),
    };
    match items.iter().find(|i| i.key == key) {
        Some(item) => {
            let mut c = card_of(item, cat);
            c.title = node::node_title(node, lib);
            c
        }
        None => DocCard {
            title: node::node_title(node, lib),
            category: cat.clone(),
            description: "This node has no documentation yet.".into(),
            inputs: node
                .inputs
                .0
                .iter()
                .map(|p| (p.name.clone(), None, "any".into(), None))
                .collect(),
            outs: Vec::new(),
        },
    }
}

/// Where a node's source is, for the docs popup's last line (a library function's WESL path).
fn source_of(node: &prism_nodes::Node) -> String {
    use prism_nodes::Op;
    match &node.op {
        Op::Call(p) => format!("source  {p}"),
        Op::Subgraph(p) => format!("source  {p}"),
        other => format!("a built-in node  {}", other.name()),
    }
}

/// Opens, fills and closes the documentation popup and the shortcuts overlay, and runs the rename
/// box. Systems of the canvas, run in `PostUpdate` before the layout.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_overlays_cards(
    editor: Res<GraphEditor>,
    index: Option<Res<PgraphIndex>>,
    library: Option<Res<NodeLibrary>>,
    theme: Option<Res<PrismTheme>>,
    mut canvases: Query<&mut NodeCanvas>,
    mut texts: Query<&mut Text>,
    mut nodes: Query<&mut Node>,
    mut colors: Query<&mut TextColor>,
    mut backgrounds: Query<&mut BackgroundColor>,
    mut boxes: Query<&mut RenameBox>,
    mut inputs: Query<&mut EditableText>,
    mut focus: Option<ResMut<InputFocus>>,
) {
    let Some(theme) = theme else { return };
    for mut c in &mut canvases {
        let Some(ov) = c.overlays.clone() else {
            continue;
        };
        // ---- the docs popup ----
        let mut card: Option<DocCard> = c.docs_card.take();
        let mut source = String::new();
        if let Some(id) = c.docs_request.take()
            && let Some(session) = editor.current()
            && let Some(node) = session.graph.node(&id)
        {
            let default_index = PgraphIndex::default();
            let env = edit_env(
                &editor,
                index.as_deref().unwrap_or(&default_index),
                library.as_deref(),
            );
            let items = session.palette(&env);
            let cat = node::category_of(&node.op, &env.library);
            card = Some(card_of_node(node, &items, &env.library, &cat));
            source = source_of(node);
        }
        if let Some(card) = card {
            c.docs_shown = true;
            fill_docs(
                &ov,
                &card,
                &source,
                &theme,
                &mut texts,
                &mut nodes,
                &mut colors,
                &mut backgrounds,
            );
            c.shortcuts_open = false;
        }
        if std::mem::take(&mut c.docs_close) {
            c.docs_shown = false;
        }
        let size = c.size;
        if let Ok(mut n) = nodes.get_mut(ov.docs_root) {
            let want = if c.docs_shown {
                Display::Flex
            } else {
                Display::None
            };
            if n.display != want {
                n.display = want;
            }
            n.left = Val::Px(((size.x - 440.0) * 0.5).max(8.0));
            n.top = Val::Px(((size.y - 420.0) * 0.4).max(8.0));
        }
        // ---- the shortcuts overlay ----
        if c.shortcuts_open {
            fill_keys(&ov, c.key_map, &theme, &mut texts);
        }
        if let Ok(mut n) = nodes.get_mut(ov.keys_root) {
            let want = if c.shortcuts_open {
                Display::Flex
            } else {
                Display::None
            };
            if n.display != want {
                n.display = want;
            }
            n.left = Val::Px(((size.x - 560.0) * 0.5).max(8.0));
            n.top = Val::Px(((size.y - 300.0) * 0.35).max(8.0));
        }
        // ---- the rename box ----
        let Ok(mut rb) = boxes.get_mut(ov.rename_root) else {
            continue;
        };
        if let Some(target) = c.rename_request.take()
            && let Some(session) = editor.current()
        {
            // What it edits, and where it goes (view coordinates).
            let (text, rect, multiline): (String, Rect, bool) = match &target {
                RenameTarget::Node(id) => {
                    let (Some(b), Some(n)) = (c.node_box(id), session.graph.node(id)) else {
                        continue;
                    };
                    let p = c.to_view(b.pos);
                    let z = c.zoom;
                    (
                        n.label.clone().unwrap_or_default(),
                        Rect::from_corners(
                            p + Vec2::new(26.0 * z, 2.0 * z),
                            p + Vec2::new(geom::NODE_W * z - 6.0 * z, geom::HEADER_H * z - 2.0 * z),
                        ),
                        false,
                    )
                }
                RenameTarget::Group(i) => {
                    let (Some(g), Some(f)) = (
                        session.graph.groups.get(*i),
                        c.groups.iter().find(|f| f.index == *i),
                    ) else {
                        continue;
                    };
                    let r = geom::group_title_rect(f.rect);
                    (
                        g.title.clone(),
                        Rect::from_corners(
                            c.to_view(r.min + Vec2::new(6.0, 2.0)),
                            c.to_view(r.max - Vec2::new(120.0, 2.0)),
                        ),
                        false,
                    )
                }
                RenameTarget::Note(i) => {
                    let (Some(n), Some(r)) = (session.graph.comments.get(*i), c.comments.get(*i))
                    else {
                        continue;
                    };
                    (
                        n.text.clone(),
                        Rect::from_corners(c.to_view(r.min), c.to_view(r.max)),
                        true,
                    )
                }
            };
            rb.target = Some(target);
            rb.original = text.clone();
            rb.multiline = multiline;
            rb.focused_once = false;
            let min_w = 160.0;
            if let Ok(mut n) = nodes.get_mut(ov.rename_root) {
                n.display = Display::Flex;
                n.left = Val::Px(rect.min.x);
                n.top = Val::Px(rect.min.y);
                n.width = Val::Px(rect.width().max(min_w));
                n.height = Val::Px(rect.height().max(22.0));
            }
            if let Ok(mut t) = inputs.get_mut(ov.rename_input) {
                t.allow_newlines = multiline;
                t.visible_lines = Some(if multiline {
                    (rect.height() / 18.0).floor().max(2.0)
                } else {
                    1.0
                });
                t.editor_mut().set_text(&text);
                t.queue_edit(TextEdit::SelectAll);
            }
            if let Some(f) = focus.as_mut() {
                f.set(ov.rename_input, FocusCause::Navigated);
            }
        }
    }
}

fn set_text(texts: &mut Query<&mut Text>, e: Entity, s: &str) {
    if let Ok(mut t) = texts.get_mut(e)
        && t.0 != s
    {
        t.0 = s.to_string();
    }
}

fn show(nodes: &mut Query<&mut Node>, e: Entity, on: bool) {
    if let Ok(mut n) = nodes.get_mut(e) {
        let want = if on { Display::Flex } else { Display::None };
        if n.display != want {
            n.display = want;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_docs(
    ov: &Overlays,
    card: &DocCard,
    source: &str,
    theme: &PrismTheme,
    texts: &mut Query<&mut Text>,
    nodes: &mut Query<&mut Node>,
    colors: &mut Query<&mut TextColor>,
    backgrounds: &mut Query<&mut BackgroundColor>,
) {
    let cat = theme.color(&card.category.token);
    set_text(texts, ov.docs_title, &card.title);
    set_text(texts, ov.docs_chip_text, &card.category.name);
    if let Ok(mut c) = colors.get_mut(ov.docs_chip_text) {
        c.0 = cat;
    }
    if let Ok(mut b) = backgrounds.get_mut(ov.docs_chip) {
        use bevy::color::Mix;
        b.0 = Color::Srgba(
            theme
                .color(token::SURFACE_HIGH)
                .to_srgba()
                .mix(&cat.to_srgba(), 0.16),
        );
    }
    set_text(
        texts,
        ov.docs_desc,
        if card.description.is_empty() {
            "No description."
        } else {
            &card.description
        },
    );
    for (i, [row, dot, name, ty, default]) in ov.docs_rows.iter().enumerate() {
        let r = card.inputs.get(i);
        show(nodes, *row, r.is_some());
        let Some((n, t, tt, d)) = r else { continue };
        if let Ok(mut b) = backgrounds.get_mut(*dot) {
            b.0 = type_color(theme, *t);
        }
        set_text(texts, *name, n);
        set_text(texts, *ty, tt);
        set_text(
            texts,
            *default,
            &d.as_ref().map_or(String::new(), |d| format!("= {d}")),
        );
    }
    let outs = card
        .outs
        .iter()
        .map(|(n, t)| format!("{n} {t}"))
        .collect::<Vec<_>>()
        .join("   ");
    set_text(
        texts,
        ov.docs_outs,
        &if outs.is_empty() {
            String::new()
        } else {
            format!("outputs  {outs}")
        },
    );
    set_text(texts, ov.docs_source, source);
}

/// The text of the shortcuts overlay for a key map: five columns (Edit, Nodes, Layout, View, and
/// the canvas keys no map changes).
fn fill_keys(ov: &Overlays, map: KeyMap, _theme: &PrismTheme, texts: &mut Query<&mut Text>) {
    set_text(
        texts,
        ov.keys_title,
        &format!("Shortcuts \u{b7} {} keys", map.title()),
    );
    let groups = ["Edit", "Nodes", "Layout", "View", "Help"];
    for (i, g) in groups.iter().enumerate() {
        let mut names = format!("{}\n", g.to_ascii_uppercase());
        let mut keys = "\n".to_string();
        for a in ACTIONS.iter().filter(|a| a.group() == *g) {
            names.push_str(a.title());
            names.push('\n');
            keys.push_str(&keymap::hint(map, *a));
            keys.push('\n');
        }
        if *g == "View" {
            for (n, k) in [
                ("Zoom", "+  -  0"),
                ("Pan", "arrows"),
                ("Minimap", "Ctrl+M"),
                ("Undo", "\u{2318}Z"),
            ] {
                names.push_str(n);
                names.push('\n');
                keys.push_str(k);
                keys.push('\n');
            }
        }
        set_text(texts, ov.keys_names[i], names.trim_end());
        set_text(texts, ov.keys_keys[i], keys.trim_end());
    }
}

/// Commits or cancels the rename box: `Enter` (a note: Ctrl or Cmd + `Enter`) commits, `Esc` cancels,
/// the focus leaving the box commits.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rename_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut canvases: Query<&mut NodeCanvas>,
    mut boxes: Query<&mut RenameBox>,
    mut nodes: Query<&mut Node>,
    inputs: Query<&EditableText>,
    mut focus: Option<ResMut<InputFocus>>,
    mut out: MessageWriter<NodesPanelCommand>,
) {
    for c in &mut canvases {
        let Some(ov) = c.overlays.clone() else {
            continue;
        };
        let Ok(mut rb) = boxes.get_mut(ov.rename_root) else {
            continue;
        };
        let Some(target) = rb.target.clone() else {
            continue;
        };
        let focused = focus.as_ref().and_then(|f| f.get()) == Some(ov.rename_input);
        if focused {
            rb.focused_once = true;
        }
        let cmd = keys.as_ref().is_some_and(|k| {
            k.pressed(KeyCode::ControlLeft)
                || k.pressed(KeyCode::ControlRight)
                || k.pressed(KeyCode::SuperLeft)
                || k.pressed(KeyCode::SuperRight)
        });
        let pressed = |code: KeyCode| keys.as_ref().is_some_and(|k| k.just_pressed(code));
        let enter = pressed(KeyCode::Enter) || pressed(KeyCode::NumpadEnter);
        let commit = (enter && (!rb.multiline || cmd)) || (rb.focused_once && !focused);
        let cancel = pressed(KeyCode::Escape);
        if !(commit || cancel) {
            continue;
        }
        let text = inputs
            .get(ov.rename_input)
            .map(|t| t.value().to_string())
            .unwrap_or_default();
        // A commit that changed nothing sends nothing.
        if commit && !cancel && text != rb.original {
            match target {
                RenameTarget::Node(node) => {
                    out.write(NodesPanelCommand::SetLabel {
                        node,
                        label: Some(text.trim().to_string()),
                    });
                }
                RenameTarget::Group(index) => {
                    let title = text.trim();
                    if !title.is_empty() {
                        out.write(NodesPanelCommand::SetGroup {
                            index,
                            title: Some(title.to_string()),
                            color: None,
                        });
                    }
                }
                RenameTarget::Note(index) => {
                    out.write(NodesPanelCommand::SetComment {
                        index,
                        text: Some(text),
                        at: None,
                        size: None,
                        is_final: true,
                    });
                }
            }
        }
        rb.target = None;
        if let Ok(mut n) = nodes.get_mut(ov.rename_root) {
            n.display = Display::None;
        }
        if let Some(f) = focus.as_mut()
            && f.get() == Some(ov.rename_input)
        {
            f.clear();
        }
    }
}

/// Esc, F1 and the shortcuts key close the cards (the keys act on the canvas only when no card
/// asks for them first).
pub(crate) fn card_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut canvases: Query<&mut NodeCanvas>,
) {
    let Some(keys) = keys else { return };
    for mut c in &mut canvases {
        if keys.just_pressed(KeyCode::Escape) {
            if c.docs_shown {
                c.docs_close = true;
            }
            c.shortcuts_open = false;
        }
        let _ = Action::Docs;
    }
}
