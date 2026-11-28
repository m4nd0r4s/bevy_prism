//! Painéis do inspector (`docs/phase-4-design.md` §5.3, prism-sjr.14): Materials, Compute,
//! Buffers, Textures, Graph e Errors, mais a barra Debug. `F12` mostra/esconde.
//!
//! A UI é uma árvore de entidades atualizada a partir do modelo do `prism_inspector_core`
//! (nunca do render world): listas em [`VirtualTable`](crate::widgets::VirtualTable) (só as
//! linhas visíveis existem) e um painel de detalhes do item escolhido, refeito quando a escolha
//! muda. Os controles mandam `InspectorCommand`s; os testes e os roteiros dos exemplos usam o
//! mesmo caminho ([`InspectorUiCommand`] para abrir painéis e escolher itens).

pub mod buffers;
pub mod compute;
pub mod debug_bar;
pub mod errors;
pub mod graph;
pub mod materials;
pub mod textures;

use bevy::asset::UntypedAssetId;
use bevy::feathers::tokens;
use bevy::prelude::*;
use prism_bevy_compat::render::ShaderBuffer;
use prism_inspector_core::InspectorEnabled;

use crate::widgets::style::{InspectorFonts, TextStyle, bg, column, row, text};
use crate::widgets::tabs::{self, TabChanged};
use crate::widgets::virtual_table::{RowActivated, spawn_virtual_table};

/// Largura do inspector (px lógicos).
pub const WIDTH: f32 = 480.0;
/// Linhas visíveis das listas.
pub const LIST_ROWS: usize = 8;

/// Um painel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Panel {
    /// Materiais (params, texturas, variantes, pipelines, save).
    #[default]
    Materials,
    /// Jobs de compute (estado, timings, pausa, thread).
    Compute,
    /// Buffers (tabela por campo, NaN, histograma).
    Buffers,
    /// Texturas (canais, mip, exposição, valor sob o cursor).
    Textures,
    /// O grafo da GPU.
    Graph,
    /// Erros (shader, pipeline, GPU, jobs).
    Errors,
}

impl Panel {
    /// Todos, na ordem das abas.
    pub const ALL: [Self; 6] = [
        Self::Materials,
        Self::Compute,
        Self::Buffers,
        Self::Textures,
        Self::Graph,
        Self::Errors,
    ];

    /// Título da aba.
    pub fn title(self) -> &'static str {
        match self {
            Self::Materials => "Materials",
            Self::Compute => "Compute",
            Self::Buffers => "Buffers",
            Self::Textures => "Textures",
            Self::Graph => "Graph",
            Self::Errors => "Errors",
        }
    }

    fn index(self) -> usize {
        Self::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }
}

/// Estado da UI (o que está aberto e escolhido).
#[derive(Resource, Debug, Default)]
pub struct InspectorUi {
    /// O inspector está visível.
    pub open: bool,
    /// O painel da aba escolhida.
    pub panel: Panel,
    /// Material escolhido.
    pub material: Option<UntypedAssetId>,
    /// Job escolhido.
    pub job: Option<Entity>,
    /// Buffer escolhido.
    pub buffer: Option<AssetId<ShaderBuffer>>,
    /// Textura escolhida.
    pub texture: Option<AssetId<Image>>,
    /// Erro escolhido (índice na lista do modelo).
    pub error: Option<usize>,
    /// Entidades da UI (montada na primeira abertura).
    pub(crate) ui: Option<UiEntities>,
    /// Buffer com leitura pedida (`ReadBuffer`) pelo painel Buffers e o detalhe montado; `None`
    /// com o painel escondido (prism-0cz.29).
    pub(crate) buffer_read: Option<AssetId<ShaderBuffer>>,
}

/// Entidades fixas da UI.
#[derive(Debug, Clone, Copy)]
pub(crate) struct UiEntities {
    pub root: Entity,
    pub tabs: Entity,
    pub bodies: [Entity; 6],
    pub lists: [Entity; 6],
    pub details: [Entity; 6],
    pub debug_bar: Entity,
}

impl InspectorUi {
    /// A raiz da UI (depois da primeira abertura).
    pub fn root(&self) -> Option<Entity> {
        self.ui.map(|u| u.root)
    }

    /// A barra Debug.
    pub fn debug_bar(&self) -> Option<Entity> {
        self.ui.map(|u| u.debug_bar)
    }

    /// A barra de abas.
    pub fn tabs(&self) -> Option<Entity> {
        self.ui.map(|u| u.tabs)
    }

    /// A lista (tabela virtual) do painel `p`.
    pub fn list(&self, p: Panel) -> Option<Entity> {
        self.ui.map(|u| u.lists[p.index()])
    }

    /// O contêiner de detalhes do painel `p`.
    pub fn details(&self, p: Panel) -> Option<Entity> {
        self.ui.map(|u| u.details[p.index()])
    }

    /// O corpo do painel `p`.
    pub fn body(&self, p: Panel) -> Option<Entity> {
        self.ui.map(|u| u.bodies[p.index()])
    }
}

/// Pedidos à UI (atalhos, roteiros de teste).
#[derive(Message, Clone, Debug, PartialEq)]
pub enum InspectorUiCommand {
    /// Abre/fecha.
    Open(bool),
    /// Alterna (o `F12`).
    Toggle,
    /// Mostra um painel.
    Show(Panel),
    /// Escolhe um material.
    SelectMaterial(UntypedAssetId),
    /// Escolhe um job.
    SelectJob(Entity),
    /// Escolhe um buffer.
    SelectBuffer(AssetId<ShaderBuffer>),
    /// Escolhe uma textura.
    SelectTexture(AssetId<Image>),
    /// Escolhe um erro.
    SelectError(usize),
}

fn f12(keys: Option<Res<ButtonInput<KeyCode>>>, mut out: MessageWriter<InspectorUiCommand>) {
    if keys.is_some_and(|k| k.just_pressed(KeyCode::F12)) {
        out.write(InspectorUiCommand::Toggle);
    }
}

fn apply_ui_commands(world: &mut World) {
    let cmds: Vec<InspectorUiCommand> = world
        .resource_mut::<Messages<InspectorUiCommand>>()
        .drain()
        .collect();
    for c in cmds {
        match c {
            InspectorUiCommand::Open(o) => set_open(world, o),
            InspectorUiCommand::Toggle => {
                let o = !world.resource::<InspectorUi>().open;
                set_open(world, o);
            }
            InspectorUiCommand::Show(p) => {
                set_open(world, true);
                let tabs = world.resource::<InspectorUi>().ui.map(|u| u.tabs);
                if let Some(t) = tabs {
                    tabs::select(world, t, p.index());
                }
                show_panel(world, p);
            }
            InspectorUiCommand::SelectMaterial(id) => {
                world.resource_mut::<InspectorUi>().material = Some(id)
            }
            InspectorUiCommand::SelectJob(e) => world.resource_mut::<InspectorUi>().job = Some(e),
            InspectorUiCommand::SelectBuffer(b) => {
                world.resource_mut::<InspectorUi>().buffer = Some(b)
            }
            InspectorUiCommand::SelectTexture(t) => {
                world.resource_mut::<InspectorUi>().texture = Some(t)
            }
            InspectorUiCommand::SelectError(i) => {
                world.resource_mut::<InspectorUi>().error = Some(i)
            }
        }
    }
}

fn set_open(world: &mut World, open: bool) {
    if open && world.resource::<InspectorUi>().ui.is_none() {
        build_ui(world);
    }
    let mut ui = world.resource_mut::<InspectorUi>();
    ui.open = open;
    let root = ui.ui.map(|u| u.root);
    world.resource_mut::<InspectorEnabled>().0 = open;
    if let Some(r) = root
        && let Some(mut n) = world.get_mut::<Node>(r)
    {
        n.display = if open { Display::Flex } else { Display::None };
    }
}

fn show_panel(world: &mut World, p: Panel) {
    let Some(ui) = world.resource::<InspectorUi>().ui else {
        return;
    };
    world.resource_mut::<InspectorUi>().panel = p;
    for (i, b) in ui.bodies.iter().enumerate() {
        if let Some(mut n) = world.get_mut::<Node>(*b) {
            n.display = if i == p.index() {
                Display::Flex
            } else {
                Display::None
            };
        }
    }
}

fn on_tab_changed(ev: On<TabChanged>, mut commands: Commands) {
    let p = Panel::ALL[ev.index.min(5)];
    commands.queue(move |w: &mut World| show_panel(w, p));
}

/// Colunas e larguras da lista de cada painel.
fn list_columns(p: Panel) -> (&'static [&'static str], &'static [f32]) {
    match p {
        Panel::Materials => (&["material", "tipo", "arquivo"], &[110.0, 120.0]),
        Panel::Compute => (&["job", "estado", "estágio", "ms"], &[150.0, 70.0, 110.0]),
        Panel::Buffers => (
            &["buffer", "elemento", "len", "usado por"],
            &[110.0, 80.0, 70.0],
        ),
        Panel::Textures => (&["textura", "tamanho", "formato"], &[170.0, 90.0]),
        Panel::Graph => (&["nó", "tipo", "estágio", "#"], &[170.0, 70.0, 110.0]),
        Panel::Errors => (&["origem", "dono", "mensagem", "n"], &[60.0, 110.0, 220.0]),
    }
}

/// Monta a UI (na primeira abertura).
fn build_ui(world: &mut World) {
    let fonts = world.resource::<InspectorFonts>().clone();
    let mut queue = bevy::ecs::world::CommandQueue::default();
    let ents = {
        let mut c = Commands::new(&mut queue, world);
        let root = c
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    right: Val::Px(0.0),
                    top: Val::Px(0.0),
                    bottom: Val::Px(0.0),
                    width: Val::Px(WIDTH),
                    display: Display::None,
                    ..column(0.0)
                },
                bg(tokens::WINDOW_BG),
                GlobalZIndex(1000),
                Name::new("prism_inspector: raiz"),
            ))
            .id();
        let header = c
            .spawn((
                Node {
                    padding: UiRect::axes(Val::Px(8.0), Val::Px(6.0)),
                    justify_content: JustifyContent::SpaceBetween,
                    ..row(8.0)
                },
                bg(tokens::PANE_HEADER_BG),
                ChildOf(root),
            ))
            .id();
        c.spawn((
            text(&fonts, "Prism inspector", TextStyle::Header),
            ChildOf(header),
        ));
        c.spawn((
            text(&fonts, "F12 fecha · F5 modo", TextStyle::Dim),
            ChildOf(header),
        ));
        let titles: Vec<&str> = Panel::ALL.iter().map(|p| p.title()).collect();
        let tabs = tabs::spawn_tabs(&mut c, &fonts, root, &titles, 0);
        c.entity(tabs).observe(on_tab_changed);
        let main = c
            .spawn((
                Node {
                    flex_grow: 1.0,
                    overflow: Overflow::clip(),
                    ..column(0.0)
                },
                ChildOf(root),
            ))
            .id();
        let mut bodies = [Entity::PLACEHOLDER; 6];
        let mut lists = [Entity::PLACEHOLDER; 6];
        let mut details = [Entity::PLACEHOLDER; 6];
        for (i, p) in Panel::ALL.iter().enumerate() {
            let body = c
                .spawn((
                    Node {
                        display: if i == 0 { Display::Flex } else { Display::None },
                        flex_grow: 1.0,
                        padding: UiRect::all(Val::Px(6.0)),
                        overflow: Overflow::clip(),
                        ..column(6.0)
                    },
                    ChildOf(main),
                    Name::new(format!("prism_inspector: painel {}", p.title())),
                ))
                .id();
            let (cols, widths) = list_columns(*p);
            let rows = if *p == Panel::Graph { 4 } else { LIST_ROWS };
            let list = spawn_virtual_table(&mut c, &fonts, body, cols, widths, 0, rows);
            let panel = *p;
            c.entity(list)
                .observe(move |ev: On<RowActivated>, mut commands: Commands| {
                    let row = ev.row;
                    commands.queue(move |w: &mut World| select_row(w, panel, row));
                });
            let detail = c
                .spawn((
                    Node {
                        flex_grow: 1.0,
                        overflow: Overflow::scroll_y(),
                        ..column(4.0)
                    },
                    ChildOf(body),
                ))
                .id();
            bodies[i] = body;
            lists[i] = list;
            details[i] = detail;
        }
        let debug_bar = debug_bar::spawn(&mut c, &fonts, root);
        UiEntities {
            root,
            tabs,
            bodies,
            lists,
            details,
            debug_bar,
        }
    };
    queue.apply(world);
    world.resource_mut::<InspectorUi>().ui = Some(ents);
    graph::attach(world);
}

/// Linha `row` da lista do painel `p` ativada: escolhe o item.
fn select_row(world: &mut World, p: Panel, row: u64) {
    let model = world.resource::<prism_inspector_core::InspectorModel>();
    let i = row as usize;
    let cmd = match p {
        Panel::Materials => model
            .materials
            .get(i)
            .map(|m| InspectorUiCommand::SelectMaterial(m.id)),
        Panel::Compute => model
            .jobs
            .get(i)
            .map(|j| InspectorUiCommand::SelectJob(j.entity)),
        Panel::Buffers => model
            .buffers
            .get(i)
            .map(|b| InspectorUiCommand::SelectBuffer(b.id)),
        Panel::Textures => model
            .textures
            .get(i)
            .map(|t| InspectorUiCommand::SelectTexture(t.id)),
        Panel::Errors => (i < model.errors.len()).then_some(InspectorUiCommand::SelectError(i)),
        Panel::Graph => None,
    };
    if let Some(c) = cmd {
        world.write_message(c);
    }
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<InspectorUi>()
        .add_message::<InspectorUiCommand>()
        .add_systems(
            Update,
            (f12, apply_ui_commands)
                .chain()
                .before(prism_inspector_core::InspectorSystems::Commands),
        )
        .add_systems(
            Update,
            (
                materials::update,
                compute::update,
                buffers::update,
                textures::update,
                graph::update,
                errors::update,
                debug_bar::update,
            )
                .after(apply_ui_commands)
                .run_if(|ui: Res<InspectorUi>| ui.open && ui.ui.is_some()),
        )
        // prism-0cz.29: sem leitura de buffer com a aba Buffers escondida (ou o inspector fechado).
        .add_systems(
            Update,
            buffers::stop_when_hidden
                .after(apply_ui_commands)
                .before(prism_inspector_core::InspectorSystems::Commands),
        );
    debug_bar::build(app);
    textures::build(app);
    // `PRISM_INSPECTOR=1` (ou `=<painel>`) abre o inspector no começo.
    if let Ok(v) = std::env::var("PRISM_INSPECTOR") {
        app.add_systems(
            Startup,
            move |mut out: MessageWriter<InspectorUiCommand>| {
                let panel = Panel::ALL
                    .into_iter()
                    .find(|p| p.title().eq_ignore_ascii_case(&v));
                out.write(match panel {
                    Some(p) => InspectorUiCommand::Show(p),
                    None => InspectorUiCommand::Open(v != "0"),
                });
            },
        );
    }
}

/// Escreve as linhas da lista do painel `p` (só a janela visível).
pub(crate) fn fill_list(
    tables: &mut Query<(
        &mut crate::widgets::VirtualTable,
        &mut crate::widgets::VirtualTableData,
    )>,
    list: Entity,
    rows: Vec<Vec<String>>,
) {
    let Ok((mut t, mut data)) = tables.get_mut(list) else {
        return;
    };
    let n = rows.len() as u64;
    if t.rows != n {
        t.rows = n;
        if t.first > t.max_first() {
            t.first = t.max_first();
        }
    }
    let w = t.window();
    let cells: Vec<Vec<String>> = rows
        .into_iter()
        .skip(w.start as usize)
        .take((w.end - w.start) as usize)
        .collect();
    let new = crate::widgets::VirtualTableData {
        first: w.start,
        cells,
    };
    if *data != new {
        *data = new;
    }
}

/// Apaga os filhos de `e`.
pub(crate) fn clear(commands: &mut Commands, children: &Query<&Children>, e: Entity) {
    if let Ok(kids) = children.get(e) {
        for k in kids.iter() {
            commands.entity(k).despawn();
        }
    }
}

/// Um rótulo seguido de um valor, numa linha, filho de `parent`.
pub(crate) fn kv(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    k: &str,
    v: impl Into<String>,
) -> Entity {
    let r = commands.spawn((row(8.0), ChildOf(parent))).id();
    commands.spawn((text(fonts, k, TextStyle::Dim), ChildOf(r)));
    commands
        .spawn((text(fonts, v, TextStyle::Mono), ChildOf(r)))
        .id()
}
