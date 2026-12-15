//! The minimap (§4.1): 200 by 128 px at the canvas's bottom right, the nodes as rectangles in their
//! category colors, the area the canvas shows as an accent rectangle you drag, a click recenters,
//! the wheel zooms the canvas. It shows **by itself when the graph does not fit** the view;
//! `Ctrl+M` (and the context menu) cycle always and never.
//!
//! The cost is the point (§7.1: at most 0.1 ms, **3 entities, one draw**): the panel, the node that
//! carries the [`MinimapMaterial`], and a label. The rectangles are a storage buffer that is
//! rewritten when the layout changes and never on a pan; the viewport's rectangle is a field of
//! the material's uniform. Above 1,024 nodes the buffer holds clustered cells.

use std::collections::BTreeMap;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::shader::ShaderRef;
use bevy::ui_render::prelude::UiMaterial;
use prism_bevy_compat::material::{AsBindGroup, ShaderBuffer, ShaderType};

use super::NodeCanvas;
use super::geom;
use crate::theme::{PrismTheme, TextRole, token};

/// The panel's size (px).
pub const SIZE: Vec2 = Vec2::new(200.0, 128.0);
/// Its distance from the canvas's right and bottom edges (px).
pub const MARGIN: f32 = 14.0;
/// The most rectangles the buffer holds; a bigger graph is clustered.
pub const MAX_RECTS: usize = 1024;
/// Space around the graph inside the panel (px).
const PAD: f32 = 8.0;

/// When the minimap shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MinimapMode {
    /// When the graph does not fit the view.
    #[default]
    Auto,
    /// Always.
    Always,
    /// Never.
    Never,
}

impl MinimapMode {
    /// The next mode of `Ctrl+M`.
    pub fn next(self) -> Self {
        match self {
            MinimapMode::Auto => MinimapMode::Always,
            MinimapMode::Always => MinimapMode::Never,
            MinimapMode::Never => MinimapMode::Auto,
        }
    }
}

/// The mapping between the canvas and the panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MiniMap {
    /// The canvas point at the panel's `offset`.
    pub origin: Vec2,
    /// Panel px per canvas unit.
    pub scale: f32,
    /// Where `origin` is in the panel.
    pub offset: Vec2,
}

impl MiniMap {
    /// The map of `bounds` (a graph's rectangle) in the panel.
    pub fn of(bounds: Rect) -> Self {
        let size = bounds.size().max(Vec2::splat(1.0));
        let room = SIZE - Vec2::splat(2.0 * PAD);
        let scale = (room.x / size.x).min(room.y / size.y);
        let used = size * scale;
        Self {
            origin: bounds.min,
            scale,
            offset: (SIZE - used) * 0.5,
        }
    }

    /// A canvas point in the panel.
    pub fn to_panel(&self, p: Vec2) -> Vec2 {
        (p - self.origin) * self.scale + self.offset
    }

    /// A panel point in the canvas.
    pub fn to_canvas(&self, p: Vec2) -> Vec2 {
        (p - self.offset) / self.scale + self.origin
    }
}

/// The uniform of the minimap's material.
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub(super) struct MinimapUniform {
    /// Panel size, rectangle count.
    pub panel: Vec4,
    /// The viewport rectangle in the panel.
    pub view: Vec4,
    /// Its color.
    pub accent: Vec4,
}

/// The minimap's draw: one material on one node.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct MinimapMaterial {
    #[uniform(0)]
    pub(super) u: MinimapUniform,
    #[storage(1, read_only, visibility(fragment))]
    pub(super) rects: Handle<ShaderBuffer>,
}

impl UiMaterial for MinimapMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://prism_inspector/widgets/shaders/minimap.wesl".into()
    }
}

/// What the canvas keeps of the minimap.
#[derive(Default)]
pub(crate) struct MinimapSync {
    /// The three entities: the panel, the draw and the label.
    entities: Option<(Entity, Entity, Entity)>,
    material: Option<Handle<MinimapMaterial>>,
    buffer: Option<Handle<ShaderBuffer>>,
    /// The layout the buffer was written for.
    layout_key: Option<u64>,
    /// The viewport rectangle last written.
    view_drawn: Option<Vec4>,
    shown: Option<bool>,
    /// The rectangle of the whole graph and the `infos_gen` it was worked out for (a pass over
    /// every box is not done on every frame).
    bounds: Option<(u64, Option<Rect>)>,
    /// How many rectangles the buffer holds (for the bench and the tests).
    pub(crate) rects: usize,
    /// How many times the buffer was written (a pan never writes it).
    pub(crate) writes: u64,
}

/// The state a canvas has for its minimap.
#[derive(Clone, Debug, Default)]
pub struct MinimapState {
    /// When it shows.
    pub mode: MinimapMode,
    /// The mapping of the graph into the panel (`None` before there is a graph).
    pub map: Option<MiniMap>,
    /// The panel is on screen now.
    pub shown: bool,
}

impl NodeCanvas {
    /// The minimap's panel in view coordinates, when it shows.
    pub fn minimap_rect(&self) -> Option<Rect> {
        self.minimap.shown.then(|| {
            let min = Vec2::new(self.size.x - MARGIN - SIZE.x, self.size.y - MARGIN - SIZE.y);
            Rect::from_corners(min, min + SIZE)
        })
    }

    /// The canvas point a view point over the minimap stands for.
    pub fn minimap_to_canvas(&self, view: Vec2) -> Option<Vec2> {
        let r = self.minimap_rect()?;
        let m = self.minimap.map?;
        Some(m.to_canvas(view - r.min))
    }

    /// Centers the view on a canvas point, keeping the zoom.
    pub fn center_on(&mut self, p: Vec2) {
        self.offset = self.size * 0.5 - p * self.zoom;
        self.motion.stop();
    }
}

/// Spawns the three entities under `viewport`.
pub(super) fn spawn(
    commands: &mut Commands,
    theme: &PrismTheme,
    viewport: Entity,
) -> (Entity, Entity, Entity) {
    let panel = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(MARGIN),
                bottom: Val::Px(MARGIN),
                width: Val::Px(SIZE.x),
                height: Val::Px(SIZE.y),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(8.0)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(theme.color(&token::MINIMAP_BG)),
            BorderColor::all(theme.color(&token::BORDER_DEFAULT)),
            ZIndex(4),
            Pickable::IGNORE,
            ChildOf(viewport),
            Name::new("prism_inspector: minimap"),
        ))
        .id();
    let draw = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(panel),
        ))
        .id();
    let label = commands
        .spawn((
            Text::new("MAP"),
            theme.text_fixed(TextRole::Caption),
            TextColor(theme.color(&token::TEXT_TERTIARY)),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(8.0),
                top: Val::Px(5.0),
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(panel),
        ))
        .id();
    (panel, draw, label)
}

/// Whether the graph fits the view.
fn fits(bounds: Rect, view: Rect) -> bool {
    bounds.min.x >= view.min.x
        && bounds.min.y >= view.min.y
        && bounds.max.x <= view.max.x
        && bounds.max.y <= view.max.y
}

/// The rectangles of the buffer: groups (a faint fill), notes, then the nodes in their category
/// colors, in the panel's px. Past [`MAX_RECTS`] the nodes are merged into cells.
fn rect_list(
    c: &NodeCanvas,
    theme: &PrismTheme,
    map: MiniMap,
    category: impl Fn(&str) -> Color,
) -> Vec<[f32; 4]> {
    fn push(out: &mut Vec<[f32; 4]>, map: MiniMap, r: Rect, color: Color, alpha: f32) {
        let (a, b) = (map.to_panel(r.min), map.to_panel(r.max));
        let size = (b - a).max(Vec2::splat(1.5));
        let l = color.to_linear();
        out.push([a.x, a.y, size.x, size.y]);
        out.push([l.red, l.green, l.blue, alpha]);
    }
    let mut out: Vec<[f32; 4]> = Vec::new();
    for g in &c.groups {
        push(
            &mut out,
            map,
            g.rect,
            theme.color(&token::GROUP_DEFAULT),
            0.22,
        );
    }
    for r in &c.comments {
        push(&mut out, map, *r, theme.color(&token::NOTE_BG), 0.7);
    }
    let room = MAX_RECTS.saturating_sub(out.len() / 2);
    if c.boxes.len() <= room {
        for b in &c.boxes {
            push(&mut out, map, b.rect(false), category(&b.id), 0.85);
        }
    } else {
        // Clustered: one rectangle per occupied cell, as many cells as the buffer holds.
        let all = geom::bounds_of(c.boxes.iter(), false).unwrap_or_default();
        let cell = (all.size().max_element() / (room as f32).sqrt().floor().max(1.0)).max(1.0);
        let mut cells: BTreeMap<(i32, i32), (Rect, Color)> = BTreeMap::new();
        for b in &c.boxes {
            let r = b.rect(false);
            let key = (
                ((r.center().x - all.min.x) / cell) as i32,
                ((r.center().y - all.min.y) / cell) as i32,
            );
            cells
                .entry(key)
                .and_modify(|(u, _)| *u = u.union(r))
                .or_insert((r, category(&b.id)));
        }
        for (_, (r, color)) in cells.into_iter().take(room) {
            push(&mut out, map, r, color, 0.8);
        }
    }
    out
}

/// wgpu rejects a zero-size storage binding (a canvas whose boxes went while the minimap was
/// still shown, e.g. a closed session), so an empty list keeps one unused entry: the uniform's
/// count stays 0 and the shader reads none of it.
fn non_empty(list: Vec<[f32; 4]>) -> Vec<[f32; 4]> {
    if list.is_empty() {
        vec![[0.0; 4]; 2]
    } else {
        list
    }
}

/// Keeps the minimap in step with the canvas: shown when the graph does not fit (or always),
/// its buffer rewritten when the layout changes, its viewport rectangle on every pan.
pub(crate) fn sync_minimap(
    mut commands: Commands,
    theme: Option<Res<PrismTheme>>,
    mut canvases: Query<(Entity, &mut NodeCanvas)>,
    mut nodes: Query<&mut Node>,
    mut materials: ResMut<Assets<MinimapMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    let Some(theme) = theme else { return };
    for (viewport, mut c) in &mut canvases {
        if !c.active {
            if c.minimap.shown {
                c.minimap.shown = false;
            }
            continue;
        }
        if c.minimap.mode == MinimapMode::Never && c.sync.minimap.shown != Some(true) {
            c.minimap.shown = false;
            continue;
        }
        let bounds = match c.sync.minimap.bounds {
            Some((g, b)) if g == c.sync.infos_gen => b,
            _ => {
                let b = geom::bounds_of(c.boxes.iter(), false);
                c.sync.minimap.bounds = Some((c.sync.infos_gen, b));
                b
            }
        };
        let view = geom::visible(c.size, c.zoom, c.offset);
        let want = match (c.minimap.mode, bounds) {
            (_, None) | (MinimapMode::Never, _) => false,
            (MinimapMode::Always, Some(_)) => true,
            (MinimapMode::Auto, Some(b)) => !fits(b, view),
        };
        c.minimap.shown = want;
        if c.sync.minimap.shown != Some(want) {
            c.sync.minimap.shown = Some(want);
            if let Some((panel, ..)) = c.sync.minimap.entities
                && let Ok(mut n) = nodes.get_mut(panel)
            {
                n.display = if want { Display::Flex } else { Display::None };
            }
        }
        if !want {
            continue;
        }
        // The three entities, once.
        if c.sync.minimap.entities.is_none() {
            let e = spawn(&mut commands, &theme, viewport);
            c.sync.minimap.entities = Some(e);
            c.sync.minimap.layout_key = None;
        }
        let Some(bounds) = bounds else { continue };
        // The graph's rectangle, padded a tenth so a node at the edge is not on the border.
        let padded = Rect::from_corners(
            bounds.min - bounds.size() * 0.05,
            bounds.max + bounds.size() * 0.05,
        );
        let map = MiniMap::of(padded);
        c.minimap.map = Some(map);
        // The layout's signature: the boxes are rebuilt (and `infos_gen` grows) whenever a node
        // moves, changes or goes, so it is that and the frames and notes, not a pass over the
        // boxes on every frame.
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            c.sync.infos_gen.hash(&mut h);
            for g in &c.groups {
                (g.rect.min.x.to_bits(), g.rect.max.y.to_bits(), g.index).hash(&mut h);
            }
            for r in &c.comments {
                (r.min.x.to_bits(), r.min.y.to_bits(), r.max.x.to_bits()).hash(&mut h);
            }
            h.finish()
        };
        if c.sync.minimap.layout_key != Some(key) {
            c.sync.minimap.layout_key = Some(key);
            let list = {
                let infos = &c.sync;
                rect_list(&c, &theme, map, |id| {
                    infos
                        .category_of(id)
                        .map_or_else(|| theme.color(&token::CATEGORY_MATH), |t| theme.color(t))
                })
            };
            c.sync.minimap.rects = list.len() / 2;
            c.sync.minimap.writes += 1;
            let list = non_empty(list);
            match c.sync.minimap.buffer.clone() {
                Some(h) => {
                    if let Some(mut b) = buffers.get_mut(&h) {
                        *b = ShaderBuffer::new(list, RenderAssetUsages::default());
                    }
                }
                None => {
                    let h = buffers.add(ShaderBuffer::new(list, RenderAssetUsages::default()));
                    c.sync.minimap.buffer = Some(h);
                }
            }
            // A buffer that changed size needs a new bind group: touch the material.
            c.sync.minimap.view_drawn = None;
        }
        // The viewport's rectangle: the only thing a pan writes.
        let (a, b) = (map.to_panel(view.min), map.to_panel(view.max));
        let v = Vec4::new(a.x, a.y, b.x - a.x, b.y - a.y);
        if c.sync.minimap.view_drawn != Some(v) {
            c.sync.minimap.view_drawn = Some(v);
            let u = MinimapUniform {
                panel: Vec4::new(SIZE.x - 2.0, SIZE.y - 2.0, c.sync.minimap.rects as f32, 0.0),
                view: v,
                accent: {
                    let l = theme.color(&token::MINIMAP_VIEW).to_linear();
                    Vec4::new(l.red, l.green, l.blue, 0.95)
                },
            };
            match (
                c.sync.minimap.material.clone(),
                c.sync.minimap.buffer.clone(),
            ) {
                (Some(h), Some(buf)) => {
                    if let Some(mut m) = materials.get_mut(&h) {
                        m.u = u;
                        m.rects = buf;
                    }
                }
                (None, Some(buf)) => {
                    let h = materials.add(MinimapMaterial { u, rects: buf });
                    if let Some((_, draw, _)) = c.sync.minimap.entities {
                        commands.entity(draw).insert(MaterialNode(h.clone()));
                    }
                    c.sync.minimap.material = Some(h);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::non_empty;

    #[test]
    fn an_empty_rect_list_never_makes_a_zero_size_buffer() {
        assert_eq!(non_empty(Vec::new()).len(), 2);
        let one = vec![[1.0; 4], [2.0; 4]];
        assert_eq!(non_empty(one.clone()), one);
    }
}
