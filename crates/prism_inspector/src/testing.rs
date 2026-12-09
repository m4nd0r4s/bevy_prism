//! The UI test harness (`docs/ux-overhaul-proposal.md` §7.2, spike (f) of `docs/spikes/ux.md`):
//! [`UiDriver`] renders a UI into an offscreen image on the headless GPU context of `prism_test`
//! and drives it with **synthetic `PointerInput` and `KeyboardInput` messages**, the path a real
//! mouse and keyboard take (picking, the hover map, focus, the text input), addressing controls by
//! [`TestId`] instead of by position.
//!
//! Only compiled with the `testing` feature (a dev-dependency of this crate turns it on for its own
//! tests and examples), so a release build of a game does not carry it.
//!
//! ```ignore
//! let Some(mut ui) = UiDriver::new("kit_button", UiConfig::default(), |app| { /* plugins */ }) else { return };
//! ui.spawn_stage(|commands, stage| { /* spawn the widgets, with `TestId`s */ });
//! ui.wait_frames(4);
//! ui.click("save");
//! ui.expect_text("status", "saved");
//! ui.golden("save_button", Crop::Id("toolbar"), Tolerance::MaxDiff { max: 24, mean: 0.5 });
//! ```
//!
//! What the G0 spike (`docs/spikes/shader-graph.md`) taught it:
//!
//! - **Frames are paced, clicks are not multi-clicks unless asked.** Every `update` advances
//!   `Time` by [`UiConfig::frame`] (50 ms by default, `TimeUpdateStrategy::ManualDuration`), and
//!   `bevy_picking` counts multi-clicks with the *wall clock* (`Instant`, so at 1 ms frames two
//!   clicks were a double click in G0): the driver sets `PickingSettings::multi_click_interval`
//!   to zero, so every click has `count == 1` however fast the test runs, and
//!   [`UiDriver::double_click`] opens the interval for its two clicks.
//! - **The UI renders to an image at scale factor 1** (`ImageRenderTarget`), with the display
//!   scale as `UiScale`: window screenshots are black when the screen is locked, and any other
//!   scale factor on the target gives a black image in 0.20.1. [`UiConfig::dpr`] is that scale.
//! - A **window entity** with `PrimaryWindow` exists (without a native window): `bevy_input_focus`
//!   routes keyboard input through it, and `bevy_picking` writes the cursor icon on it
//!   ([`UiDriver::cursor`]).
//!
//! Goldens use `prism_test`'s machinery (`PRISM_UPDATE_GOLDEN=1` rewrites; files live in
//! `tests/golden/<adapter>/ui/`; macOS and Metal only in practice, so use crops and a small
//! `MaxDiff`).

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::ecs::world::CommandQueue;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput, NativeKeyCode};
use bevy::input::mouse::MouseScrollUnit;
use bevy::input::touch::TouchPhase;
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::PickingSettings;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::{Location, PointerAction, PointerButton, PointerId, PointerInput};
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::text::EditableText;
use bevy::time::TimeUpdateStrategy;
use bevy::ui::{ComputedNode, IsDefaultUiCamera, UiGlobalTransform, UiScale};
use bevy::window::{CursorIcon, PrimaryWindow, SystemCursorIcon};
use prism_gpu::TextureFormat;
use prism_test::{GpuTestConfig, GpuTestContext, Rgba8Image, Tolerance};

/// A stable name for a control (`"materials.rock.moss_amount"`): tests and the command palette
/// address widgets by it, not by position or by tree shape. Insert it on every interactive widget
/// (behind the `testing` feature); two entities with the same id are an error for [`UiDriver`].
#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TestId(pub Cow<'static, str>);

impl TestId {
    /// An id.
    pub fn new(id: impl Into<Cow<'static, str>>) -> Self {
        Self(id.into())
    }
}

/// The stage of a [`UiDriver`]: the logical size of the UI, the display scale and the pacing.
#[derive(Clone, Copy, Debug)]
pub struct UiConfig {
    /// The UI's size in logical UI pixels (what `Val::Px` measures).
    pub size: Vec2,
    /// The display scale (a retina display is 2): `UiScale`, on a target at scale factor 1.
    pub dpr: f32,
    /// How much `Time` advances per frame.
    pub frame: Duration,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            size: Vec2::new(480.0, 320.0),
            dpr: 1.0,
            frame: Duration::from_millis(50),
        }
    }
}

/// What a screenshot or a golden covers.
#[derive(Clone, Copy, Debug)]
pub enum Crop<'a> {
    /// The whole stage.
    All,
    /// The box of the control with this [`TestId`], grown by `pad` logical px.
    Id(&'a str, f32),
    /// A rectangle in logical UI px.
    Rect(Rect),
}

/// The headless UI rig: a `prism_test` GPU context, a camera that renders the UI into an image, a
/// stage node, a fake primary window, and the synthetic pointer and keyboard.
pub struct UiDriver {
    gpu: GpuTestContext,
    cfg: UiConfig,
    target: Handle<Image>,
    stage: Entity,
    pointer: Vec2,
    name: String,
}

impl UiDriver {
    /// A rig, or `None` without a GPU adapter (the test then skips, as the other GPU tests do).
    /// `plugins` adds what the UI under test needs (the widgets plugin, a spike's plugin, ...)
    /// before the first frame; Feathers and its dark theme are already there.
    pub fn new(name: &str, cfg: UiConfig, plugins: impl FnOnce(&mut App)) -> Option<Self> {
        Self::with_config(name, cfg, GpuTestConfig::default(), plugins)
    }

    /// [`UiDriver::new`] on a GPU context with its own configuration (hot reload for a test that
    /// writes shader files, a window size, ...).
    pub fn with_config(
        name: &str,
        cfg: UiConfig,
        gpu_config: GpuTestConfig,
        plugins: impl FnOnce(&mut App),
    ) -> Option<Self> {
        Self::with_setup(name, cfg, gpu_config, |_| {}, plugins)
    }

    /// [`UiDriver::with_config`] with a step that runs on the context before the plugins are added
    /// (a shader file a material imports has to exist by then).
    pub fn with_setup(
        name: &str,
        cfg: UiConfig,
        gpu_config: GpuTestConfig,
        setup: impl FnOnce(&mut GpuTestContext),
        plugins: impl FnOnce(&mut App),
    ) -> Option<Self> {
        let Some(mut gpu) = GpuTestContext::with_config(gpu_config) else {
            println!("SKIP {name}: no GPU adapter");
            return None;
        };
        setup(&mut gpu);
        let app = gpu.app();
        // Feathers, our theme and the fonts: the same look as the inspector's.
        app.add_plugins(crate::theme::PrismThemePlugin::default())
            .insert_resource(UiScale(cfg.dpr))
            .insert_resource(TimeUpdateStrategy::ManualDuration(cfg.frame))
            // A test never launches the user's editor (`code -g` opened VS Code, which created
            // the asset file it was asked to open).
            .insert_resource(prism_inspector_core::ExternalEditor { enabled: false })
            // The palette's search time differs between runs: no golden depends on it.
            .insert_resource(crate::shell::palette::PaletteTiming(false));
        // The kit (its observers and systems), and a clipboard that stays in the process.
        if !app.is_plugin_added::<crate::widgets::kit::KitPlugin>() {
            app.add_plugins(crate::widgets::kit::KitPlugin);
        }
        app.world_mut()
            .insert_resource(crate::widgets::kit::KitClipboard {
                system: false,
                buffer: String::new(),
            });
        app.world_mut()
            .resource_mut::<PickingSettings>()
            .multi_click_interval = Duration::ZERO;
        plugins(app);
        // The status bar's own cost is a real clock: the rig reports 0, so captures repeat.
        if let Some(mut c) = app.world_mut().get_resource_mut::<crate::shell::UiCost>() {
            c.deterministic = true;
        }
        let px = (cfg.size * cfg.dpr).as_uvec2();
        let target =
            gpu.world_mut()
                .resource_mut::<Assets<Image>>()
                .add(Image::new_target_texture(
                    px.x,
                    px.y,
                    TextureFormat::Rgba8UnormSrgb,
                    None,
                ));
        gpu.spawn((
            Camera2d,
            IsDefaultUiCamera,
            RenderTarget::Image(ImageRenderTarget {
                handle: target.clone(),
                scale_factor: 1.0,
            }),
        ));
        gpu.spawn((Window::default(), PrimaryWindow));
        let stage = gpu.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Px(cfg.size.x),
                height: Val::Px(cfg.size.y),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            bevy::feathers::theme::ThemeBackgroundColor(crate::theme::token::SURFACE_BASE),
            // `Tab` moves between the stage's controls (a tab stop needs a `TabGroup` above it).
            bevy::input_focus::tab_navigation::TabGroup::default(),
        ));
        Some(Self {
            gpu,
            cfg,
            target,
            stage,
            pointer: Vec2::ZERO,
            name: name.to_string(),
        })
    }

    /// The GPU context (the app, the world, assets).
    pub fn gpu(&mut self) -> &mut GpuTestContext {
        &mut self.gpu
    }

    /// The world.
    pub fn world(&self) -> &World {
        self.gpu.world()
    }

    /// The world, mutable.
    pub fn world_mut(&mut self) -> &mut World {
        self.gpu.world_mut()
    }

    /// The image the UI renders into (a scene camera of a test can share it).
    pub fn target(&self) -> &Handle<Image> {
        &self.target
    }

    /// The stage node (a column of the UI's size): the parent of whatever the test builds.
    pub fn stage(&self) -> Entity {
        self.stage
    }

    /// The stage's configuration.
    pub fn config(&self) -> UiConfig {
        self.cfg
    }

    /// Runs `f` with `Commands` and the stage entity (to spawn the widgets under test), applying
    /// the commands at once.
    pub fn spawn_stage<R>(&mut self, f: impl FnOnce(&mut Commands, Entity) -> R) -> R {
        let stage = self.stage;
        let world = self.gpu.world_mut();
        let mut queue = CommandQueue::default();
        let out = {
            let mut commands = Commands::new(&mut queue, world);
            f(&mut commands, stage)
        };
        queue.apply(world);
        out
    }

    // ---- frames ----------------------------------------------------------------------------

    /// Runs `n` frames.
    pub fn wait_frames(&mut self, n: u32) {
        self.gpu.update_n(n);
    }

    /// Runs frames until `done` (a UI that needs some to settle), panicking after `max`.
    pub fn wait_until(&mut self, what: &str, max: u32, done: impl FnMut(&mut World) -> bool) {
        self.gpu.update_until(what, max, done);
    }

    // ---- finding controls -------------------------------------------------------------------

    /// The entity with this [`TestId`]; panics (listing the ids that exist) if there is none or
    /// more than one.
    pub fn find(&mut self, id: &str) -> Entity {
        let world = self.gpu.world_mut();
        let mut q = world.query::<(Entity, &TestId)>();
        let hits: Vec<Entity> = q
            .iter(world)
            .filter(|(_, t)| t.0 == id)
            .map(|(e, _)| e)
            .collect();
        match hits.as_slice() {
            [one] => *one,
            [] => {
                let mut all: Vec<String> = q.iter(world).map(|(_, t)| t.0.to_string()).collect();
                all.sort();
                panic!(
                    "{}: no control with TestId `{id}`; there are {all:?}",
                    self.name
                )
            }
            many => panic!("{}: {} controls share TestId `{id}`", self.name, many.len()),
        }
    }

    /// The box of a node in logical UI px: the bounding box of its four corners through its global
    /// transform (so a node under a scaled canvas reports where it is on screen).
    pub fn rect_of(&self, e: Entity) -> Rect {
        node_rect(self.gpu.world(), e)
    }

    /// The box of the control `id`, in logical UI px.
    pub fn rect(&mut self, id: &str) -> Rect {
        let e = self.find(id);
        self.rect_of(e)
    }

    // ---- pointer ----------------------------------------------------------------------------

    fn pointer_input(&mut self, ui: Vec2, action: PointerAction) {
        input::pointer(self.gpu.world_mut(), ui, action);
    }

    /// Moves the pointer to `ui` (logical UI px) and runs two frames (the hover map updates in
    /// `PreUpdate`, the events fire in the next).
    pub fn move_to(&mut self, ui: Vec2) {
        let delta = ui - self.pointer;
        self.pointer = ui;
        self.pointer_input(ui, PointerAction::Move { delta });
        self.wait_frames(2);
    }

    /// Hovers the center of the control `id`.
    pub fn hover(&mut self, id: &str) {
        let r = self.rect(id);
        self.move_to(r.center());
    }

    /// Hovers the control `id` at `frac` (0 to 1 of its width and height).
    pub fn hover_at(&mut self, id: &str, frac: Vec2) {
        let r = self.rect(id);
        self.move_to(r.min + r.size() * frac);
    }

    /// Presses a button where the pointer is (two frames).
    pub fn press(&mut self, button: PointerButton) {
        self.pointer_input(self.pointer, PointerAction::Press(button));
        self.wait_frames(2);
    }

    /// Releases a button where the pointer is (two frames).
    pub fn release(&mut self, button: PointerButton) {
        self.pointer_input(self.pointer, PointerAction::Release(button));
        self.wait_frames(2);
    }

    /// A primary click on the center of the control `id`.
    pub fn click(&mut self, id: &str) {
        let r = self.rect(id);
        self.click_at(r.center());
    }

    /// A primary click at `ui` (logical UI px).
    pub fn click_at(&mut self, ui: Vec2) {
        self.click_button_at(ui, PointerButton::Primary);
    }

    /// A secondary click (the context menu's trigger) on the center of the control `id`.
    pub fn right_click(&mut self, id: &str) {
        let r = self.rect(id);
        self.click_button_at(r.center(), PointerButton::Secondary);
    }

    /// A click of `button` at `ui`.
    pub fn click_button_at(&mut self, ui: Vec2, button: PointerButton) {
        self.move_to(ui);
        self.press(button);
        self.release(button);
    }

    /// Two quick primary clicks on the center of the control `id` (`count == 2`: a text field
    /// selects the word).
    pub fn double_click(&mut self, id: &str) {
        let r = self.rect(id);
        self.double_click_at(r.center());
    }

    /// Two quick primary clicks at `ui`. The first click runs with the multi-click interval at
    /// zero, which forgets any earlier click (`bevy_picking` keeps the last one until the next
    /// press), so the second one, with the interval open, has `count == 2` and not more.
    pub fn double_click_at(&mut self, ui: Vec2) {
        self.click_at(ui);
        self.set_multi_click(Duration::from_secs(60));
        self.click_at(ui);
        self.set_multi_click(Duration::ZERO);
    }

    fn set_multi_click(&mut self, interval: Duration) {
        self.world_mut()
            .resource_mut::<PickingSettings>()
            .multi_click_interval = interval;
    }

    /// Drags with the primary button from the center of the control `id` by `delta` (logical UI
    /// px), in six steps.
    pub fn drag_by(&mut self, id: &str, delta: Vec2) {
        let from = self.rect(id).center();
        self.drag(from, from + delta);
    }

    /// Drags with the primary button from `from` to `to` in six steps (one frame pair each).
    pub fn drag(&mut self, from: Vec2, to: Vec2) {
        self.move_to(from);
        self.press(PointerButton::Primary);
        for k in 1..=6 {
            self.move_to(from + (to - from) * (k as f32 / 6.0));
        }
        self.release(PointerButton::Primary);
    }

    /// A drag that stops before the release (so a test can look at the state mid-drag); finish
    /// with [`UiDriver::release`].
    pub fn drag_hold(&mut self, from: Vec2, to: Vec2) {
        self.move_to(from);
        self.press(PointerButton::Primary);
        for k in 1..=6 {
            self.move_to(from + (to - from) * (k as f32 / 6.0));
        }
    }

    /// The wheel over the control `id`: `lines` notches (positive scrolls up, as on a mouse).
    pub fn wheel(&mut self, id: &str, lines: f32) {
        let r = self.rect(id);
        self.move_to(r.center());
        input::wheel(self.gpu.world_mut(), self.pointer, lines);
        self.wait_frames(2);
    }

    /// The wheel with modifier keys held (`Ctrl` or `Cmd` steps a number field).
    pub fn wheel_with(&mut self, id: &str, lines: f32, modifiers: &[KeyCode]) {
        self.hold(modifiers);
        self.wheel(id, lines);
        self.release_keys(modifiers);
    }

    /// Holds keys down (modifiers, mostly) until [`UiDriver::release_keys`].
    pub fn hold(&mut self, keys: &[KeyCode]) {
        for k in keys {
            let (key, text) = logical_key(*k);
            self.key_event(*k, key, ButtonState::Pressed, text);
        }
        self.wait_frames(1);
    }

    /// Releases keys held with [`UiDriver::hold`].
    pub fn release_keys(&mut self, keys: &[KeyCode]) {
        for k in keys.iter().rev() {
            let (key, _) = logical_key(*k);
            self.key_event(*k, key, ButtonState::Released, None);
        }
        self.wait_frames(1);
    }

    /// A drag from the center of `id` by `delta` with modifier keys held.
    pub fn drag_by_with(&mut self, id: &str, delta: Vec2, modifiers: &[KeyCode]) {
        let from = self.rect(id).center();
        self.hold(modifiers);
        self.drag(from, from + delta);
        self.release_keys(modifiers);
    }

    /// Opens the context menu of the control `id` from the keyboard (`Shift+F10`).
    pub fn menu_key(&mut self, id: &str) {
        self.focus(id);
        self.key_with(KeyCode::F10, &[KeyCode::ShiftLeft]);
    }

    /// The entities under the pointer, front to back not guaranteed.
    pub fn hovered(&self) -> Vec<Entity> {
        self.gpu
            .world()
            .resource::<HoverMap>()
            .get(&PointerId::Mouse)
            .map(|m| m.keys().copied().collect())
            .unwrap_or_default()
    }

    /// The cursor icon `bevy_picking` last set on the (fake) primary window.
    pub fn cursor(&mut self) -> Option<SystemCursorIcon> {
        let w = self.gpu.world_mut();
        let window = w
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(w)
            .ok()?;
        w.get::<CursorIcon>(window)
            .and_then(|c| c.as_system().copied())
    }

    // ---- keyboard ---------------------------------------------------------------------------

    fn key_event(&mut self, code: KeyCode, key: Key, state: ButtonState, text: Option<&str>) {
        input::key_event(self.gpu.world_mut(), code, key, state, text);
    }

    /// Focuses the control `id` (what a click on a text field does, without the pointer).
    pub fn focus(&mut self, id: &str) {
        let e = self.find(id);
        self.gpu
            .world_mut()
            .resource_mut::<InputFocus>()
            .set(e, FocusCause::Navigated);
        self.wait_frames(1);
    }

    /// One key press and release (a frame in between and after).
    pub fn key(&mut self, code: KeyCode) {
        self.key_with(code, &[]);
    }

    /// A key with modifiers held (`KeyCode::ShiftLeft`, `ControlLeft`, `AltLeft`, `SuperLeft`).
    pub fn key_with(&mut self, code: KeyCode, modifiers: &[KeyCode]) {
        for m in modifiers {
            self.key_event(*m, logical_modifier(*m), ButtonState::Pressed, None);
        }
        let (key, text) = logical_key(code);
        self.key_event(code, key.clone(), ButtonState::Pressed, text);
        self.wait_frames(1);
        self.key_event(code, key, ButtonState::Released, None);
        for m in modifiers.iter().rev() {
            self.key_event(*m, logical_modifier(*m), ButtonState::Released, None);
        }
        self.wait_frames(1);
    }

    /// Types `text` into the focused control, a character per frame (`\n` is the Enter key). A
    /// text input applies queued edits in `PostUpdate`, so each character gets its own frame.
    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            if c == '\n' {
                self.key(KeyCode::Enter);
                continue;
            }
            let s = c.to_string();
            let code = KeyCode::Unidentified(NativeKeyCode::Unidentified);
            self.key_event(
                code,
                Key::Character(s.as_str().into()),
                ButtonState::Pressed,
                Some(&s),
            );
            self.wait_frames(1);
            self.key_event(
                code,
                Key::Character(s.as_str().into()),
                ButtonState::Released,
                None,
            );
        }
        self.wait_frames(1);
    }

    // ---- reading ----------------------------------------------------------------------------

    /// The text of the control `id`: its own `Text` or `EditableText`, else those of its
    /// descendants joined with a space.
    pub fn text(&mut self, id: &str) -> String {
        let e = self.find(id);
        text_of(self.gpu.world(), e)
    }

    /// Panics unless the text of the control `id` is `expected`.
    pub fn expect_text(&mut self, id: &str, expected: &str) {
        let got = self.text(id);
        assert_eq!(got, expected, "{}: text of `{id}`", self.name);
    }

    /// Number of entities in the world, resources aside (a budget check).
    pub fn entity_count(&mut self) -> usize {
        let w = self.gpu.world_mut();
        w.query::<Entity>()
            .iter(w)
            .filter(|e| {
                w.get_entity(*e)
                    .is_ok_and(|e| !e.contains::<bevy::ecs::resource::IsResource>())
            })
            .count()
    }

    // ---- pictures ---------------------------------------------------------------------------

    /// The whole stage as an image, once it has stopped changing.
    pub fn screenshot(&mut self) -> Rgba8Image {
        let target = self.target.clone();
        self.gpu.capture_target(&target)
    }

    /// The stage as it is **now**, without waiting for it to stop changing (an animated UI never
    /// does). Takes the few frames a screenshot needs, so time advances meanwhile.
    pub fn snapshot(&mut self) -> Rgba8Image {
        let slot: Arc<Mutex<Option<Image>>> = Arc::default();
        let sink = slot.clone();
        let target = self.target.clone();
        self.gpu
            .world_mut()
            .spawn(Screenshot::image(target))
            .observe(move |ev: On<ScreenshotCaptured>| {
                *sink.lock().unwrap_or_else(PoisonError::into_inner) = Some(ev.image.clone());
            });
        let done = slot.clone();
        self.gpu
            .update_until("a snapshot of the stage", 120, move |_| {
                done.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .is_some()
            });
        let img = slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .expect("screenshot");
        Rgba8Image::from_image(&img)
    }

    /// A crop of the stage (physical pixels: logical UI px times `dpr`).
    pub fn crop(&mut self, crop: Crop) -> Rgba8Image {
        let full = self.screenshot();
        let rect = match crop {
            Crop::All => return full,
            Crop::Id(id, pad) => self.rect(id).inflate(pad),
            Crop::Rect(r) => r,
        };
        crop_image(&full, rect, self.cfg.dpr)
    }

    /// Compares a crop with the golden `tests/golden/<adapter>/ui/<name>.png` (written when it is
    /// missing, rewritten with `PRISM_UPDATE_GOLDEN=1`).
    pub fn golden(&mut self, name: &str, crop: Crop, tol: Tolerance) {
        let img = self.crop(crop);
        self.gpu.assert_golden(&format!("ui/{name}"), &img, tol);
    }

    /// Writes a crop to `target/prism/ui/<name>.png` (what the spike documents link to) and
    /// returns the path.
    pub fn save(&mut self, name: &str, crop: Crop) -> PathBuf {
        let img = self.crop(crop);
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/prism/ui");
        let path = dir.join(format!("{name}.png"));
        img.save_png(&path)
            .unwrap_or_else(|e| panic!("could not write {}: {e}", path.display()));
        println!("SHOT {}", path.display());
        path
    }
}

/// Synthetic input on a `World`: what [`UiDriver`] sends, usable from the script of a windowed
/// example too (a real window as the pointer's target, or the offscreen image of a rig). Positions
/// are **logical UI px** (what `Val::Px` measures); the functions multiply by `UiScale`, because the
/// pointer's coordinates are the target's logical px.
pub mod input {
    use super::*;

    /// The pointer's `Location` for a point in UI px: the default UI camera's render target.
    pub fn location(world: &mut World, ui: Vec2) -> Location {
        let window = world
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(world)
            .ok();
        let target = {
            let mut q = world.query_filtered::<&RenderTarget, With<IsDefaultUiCamera>>();
            q.iter(world)
                .next()
                .expect("a camera with IsDefaultUiCamera")
                .normalize(window)
                .expect("a normalized render target")
        };
        let scale = world.get_resource::<UiScale>().map_or(1.0, |s| s.0);
        Location {
            target,
            position: ui * scale,
        }
    }

    /// Writes a `PointerInput` for the mouse at `ui`.
    pub fn pointer(world: &mut World, ui: Vec2, action: PointerAction) {
        let location = location(world, ui);
        world.write_message(PointerInput::new(PointerId::Mouse, location, action));
    }

    /// Writes a pointer move from `from` to `to`.
    pub fn move_pointer(world: &mut World, from: Vec2, to: Vec2) {
        pointer(world, to, PointerAction::Move { delta: to - from });
    }

    /// Writes a press or a release at `at`.
    pub fn button(world: &mut World, at: Vec2, button: PointerButton, press: bool) {
        pointer(
            world,
            at,
            if press {
                PointerAction::Press(button)
            } else {
                PointerAction::Release(button)
            },
        );
    }

    /// Writes a wheel event of `lines` notches at `at` (positive scrolls up).
    pub fn wheel(world: &mut World, at: Vec2, lines: f32) {
        pointer(
            world,
            at,
            PointerAction::Scroll {
                unit: MouseScrollUnit::Line,
                x: 0.0,
                y: lines,
                phase: TouchPhase::Moved,
            },
        );
    }

    /// Writes a sideways wheel event of `lines` notches at `at` (positive scrolls left).
    pub fn wheel_x(world: &mut World, at: Vec2, lines: f32) {
        pointer(
            world,
            at,
            PointerAction::Scroll {
                unit: MouseScrollUnit::Line,
                x: lines,
                y: 0.0,
                phase: TouchPhase::Moved,
            },
        );
    }

    /// Writes one `KeyboardInput` (the window entity is the primary window, or a placeholder).
    pub fn key_event(
        world: &mut World,
        code: KeyCode,
        key: Key,
        state: ButtonState,
        text: Option<&str>,
    ) {
        let window = world
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(world)
            .unwrap_or(Entity::PLACEHOLDER);
        world.write_message(KeyboardInput {
            key_code: code,
            logical_key: key,
            state,
            text: text.map(Into::into),
            repeat: false,
            window,
        });
    }
}

/// The box of node `e` in logical UI px (see [`UiDriver::rect_of`]): physical px through
/// `ComputedNode::inverse_scale_factor` (which includes `UiScale`).
pub fn node_rect(world: &World, e: Entity) -> Rect {
    let g = world
        .get::<UiGlobalTransform>(e)
        .expect("UiGlobalTransform");
    let node = world.get::<ComputedNode>(e).expect("ComputedNode");
    let half = node.size() * 0.5;
    let corners = [
        Vec2::new(-half.x, -half.y),
        Vec2::new(half.x, -half.y),
        Vec2::new(half.x, half.y),
        Vec2::new(-half.x, half.y),
    ]
    .map(|c| g.affine().transform_point2(c) * node.inverse_scale_factor());
    let min = corners.iter().copied().reduce(Vec2::min).unwrap();
    let max = corners.iter().copied().reduce(Vec2::max).unwrap();
    Rect { min, max }
}

/// The text a control shows (see [`UiDriver::text`]).
pub fn text_of(world: &World, e: Entity) -> String {
    fn own(world: &World, e: Entity) -> Option<String> {
        if let Some(t) = world.get::<EditableText>(e) {
            return Some(t.value().to_string());
        }
        world.get::<Text>(e).map(|t| t.0.clone())
    }
    if let Some(s) = own(world, e) {
        return s;
    }
    let mut out = Vec::new();
    let mut stack = vec![e];
    while let Some(n) = stack.pop() {
        if n != e
            && let Some(s) = own(world, n)
        {
            out.push(s);
            continue;
        }
        if let Some(ch) = world.get::<Children>(n) {
            stack.extend(ch.iter().rev());
        }
    }
    out.join(" ")
}

fn crop_image(img: &Rgba8Image, rect: Rect, dpr: f32) -> Rgba8Image {
    let x0 = ((rect.min.x * dpr).floor().max(0.0) as u32).min(img.width);
    let y0 = ((rect.min.y * dpr).floor().max(0.0) as u32).min(img.height);
    let x1 = ((rect.max.x * dpr).ceil().max(0.0) as u32).min(img.width);
    let y1 = ((rect.max.y * dpr).ceil().max(0.0) as u32).min(img.height);
    let (w, h) = (x1.saturating_sub(x0), y1.saturating_sub(y0));
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for y in y0..y1 {
        let row = ((y * img.width + x0) * 4) as usize;
        data.extend_from_slice(&img.data[row..row + (w * 4) as usize]);
    }
    Rgba8Image {
        width: w,
        height: h,
        data,
    }
}

fn logical_modifier(code: KeyCode) -> Key {
    match code {
        KeyCode::ShiftLeft | KeyCode::ShiftRight => Key::Shift,
        KeyCode::ControlLeft | KeyCode::ControlRight => Key::Control,
        KeyCode::AltLeft | KeyCode::AltRight => Key::Alt,
        KeyCode::SuperLeft | KeyCode::SuperRight => Key::Super,
        other => panic!("{other:?} is not a modifier"),
    }
}

/// The logical key (and the text it produces) of the keys tests press.
fn logical_key(code: KeyCode) -> (Key, Option<&'static str>) {
    const LETTERS: [&str; 26] = [
        "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r",
        "s", "t", "u", "v", "w", "x", "y", "z",
    ];
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    let letter = |i: usize| (Key::Character(LETTERS[i].into()), Some(LETTERS[i]));
    let digit = |i: usize| (Key::Character(DIGITS[i].into()), Some(DIGITS[i]));
    match code {
        KeyCode::Enter | KeyCode::NumpadEnter => (Key::Enter, None),
        KeyCode::Escape => (Key::Escape, None),
        KeyCode::Tab => (Key::Tab, None),
        KeyCode::Backspace => (Key::Backspace, None),
        KeyCode::Delete => (Key::Delete, None),
        KeyCode::ArrowLeft => (Key::ArrowLeft, None),
        KeyCode::ArrowRight => (Key::ArrowRight, None),
        KeyCode::ArrowUp => (Key::ArrowUp, None),
        KeyCode::ArrowDown => (Key::ArrowDown, None),
        KeyCode::Home => (Key::Home, None),
        KeyCode::End => (Key::End, None),
        KeyCode::PageUp => (Key::PageUp, None),
        KeyCode::PageDown => (Key::PageDown, None),
        KeyCode::Space => (Key::Space, Some(" ")),
        KeyCode::ContextMenu => (Key::ContextMenu, None),
        KeyCode::F1 => (Key::F1, None),
        KeyCode::F2 => (Key::F2, None),
        KeyCode::F9 => (Key::F9, None),
        KeyCode::F10 => (Key::F10, None),
        KeyCode::F12 => (Key::F12, None),
        KeyCode::Slash => (Key::Character("/".into()), Some("/")),
        KeyCode::Period => (Key::Character(".".into()), Some(".")),
        KeyCode::Minus => (Key::Character("-".into()), Some("-")),
        KeyCode::ShiftLeft | KeyCode::ShiftRight => (Key::Shift, None),
        KeyCode::ControlLeft | KeyCode::ControlRight => (Key::Control, None),
        KeyCode::AltLeft | KeyCode::AltRight => (Key::Alt, None),
        KeyCode::SuperLeft | KeyCode::SuperRight => (Key::Super, None),
        KeyCode::KeyA => letter(0),
        KeyCode::KeyB => letter(1),
        KeyCode::KeyC => letter(2),
        KeyCode::KeyD => letter(3),
        KeyCode::KeyE => letter(4),
        KeyCode::KeyF => letter(5),
        KeyCode::KeyG => letter(6),
        KeyCode::KeyH => letter(7),
        KeyCode::KeyI => letter(8),
        KeyCode::KeyJ => letter(9),
        KeyCode::KeyK => letter(10),
        KeyCode::KeyL => letter(11),
        KeyCode::KeyM => letter(12),
        KeyCode::KeyN => letter(13),
        KeyCode::KeyO => letter(14),
        KeyCode::KeyP => letter(15),
        KeyCode::KeyQ => letter(16),
        KeyCode::KeyR => letter(17),
        KeyCode::KeyS => letter(18),
        KeyCode::KeyT => letter(19),
        KeyCode::KeyU => letter(20),
        KeyCode::KeyV => letter(21),
        KeyCode::KeyW => letter(22),
        KeyCode::KeyX => letter(23),
        KeyCode::KeyY => letter(24),
        KeyCode::KeyZ => letter(25),
        KeyCode::Digit0 => digit(0),
        KeyCode::Digit1 => digit(1),
        KeyCode::Digit2 => digit(2),
        KeyCode::Digit3 => digit(3),
        KeyCode::Digit4 => digit(4),
        KeyCode::Digit5 => digit(5),
        KeyCode::Digit6 => digit(6),
        KeyCode::Digit7 => digit(7),
        KeyCode::Digit8 => digit(8),
        KeyCode::Digit9 => digit(9),
        KeyCode::Backslash => (Key::Character("\\".into()), Some("\\")),
        other => panic!("testing::logical_key: add {other:?}"),
    }
}

/// The layout invariants of `docs/ux-overhaul-proposal.md` §7.2, as a walker over `ComputedNode`
/// and `UiGlobalTransform` after layout:
///
/// - **Hit targets**: an interactive node (a `TestId` that takes the pointer) is at least the
///   density's minimum on its short side. A splitter handle is exempt (a 4 px resize edge, with a
///   keyboard, as in every desktop app): mark such a node [`layout::HitExempt`].
/// - **No clipped text**: a text whose content is bigger than its box, or that sticks out of an
///   ancestor that clips, is a violation.
/// - **No sibling overlap**: two in-flow children of one parent do not cover each other.
pub mod layout {
    use super::*;
    use bevy::ui::Overflow;

    /// Marks an interactive node that is allowed to be smaller than the hit target.
    #[derive(Component, Clone, Copy, Debug, Default)]
    pub struct HitExempt;

    /// What a [`Violation`] breaks.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Kind {
        /// An interactive node under the density's minimum.
        HitTarget,
        /// A text that does not fit its box or its clipping ancestor.
        ClippedText,
        /// Two siblings that overlap.
        Overlap,
    }

    /// One broken invariant.
    #[derive(Clone, Debug)]
    pub struct Violation {
        /// Which rule.
        pub kind: Kind,
        /// The node.
        pub entity: Entity,
        /// Its `TestId` or `Name`, else the entity.
        pub what: String,
        /// The numbers.
        pub detail: String,
    }

    impl std::fmt::Display for Violation {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "{:?} `{}`: {}", self.kind, self.what, self.detail)
        }
    }

    fn label(world: &World, e: Entity) -> String {
        world
            .get::<TestId>(e)
            .map(|t| t.0.to_string())
            .or_else(|| world.get::<Name>(e).map(|n| n.to_string()))
            .or_else(|| {
                world.get::<Text>(e).map(|t| {
                    let s: String = t.0.chars().take(48).collect();
                    format!("{e:?} “{s}”")
                })
            })
            .unwrap_or_else(|| format!("{e:?}"))
    }

    fn shown(world: &World, e: Entity) -> bool {
        // (A node that is `Visibility::Hidden` draws nothing: a tab that did not fit the strip.)
        world
            .get::<Visibility>(e)
            .is_none_or(|v| *v != Visibility::Hidden)
            && world
                .get::<Node>(e)
                .is_some_and(|n| n.display != Display::None)
            && world
                .get::<ComputedNode>(e)
                .is_some_and(|c| c.size().x > 0.0 && c.size().y > 0.0)
    }

    /// Every violation under `root` (inclusive), for a display of minimum hit target `hit` (UI px).
    pub fn check(world: &mut World, root: Entity, hit: f32) -> Vec<Violation> {
        let mut out = Vec::new();
        let mut stack = vec![root];
        let mut visited = Vec::new();
        while let Some(e) = stack.pop() {
            if !shown(world, e) {
                continue;
            }
            visited.push(e);
            if let Some(ch) = world.get::<Children>(e) {
                stack.extend(ch.iter());
            }
        }
        for &e in &visited {
            let r = node_rect(world, e);
            // Hit targets.
            if world.get::<TestId>(e).is_some()
                && world.get::<HitExempt>(e).is_none()
                && world
                    .get::<Pickable>(e)
                    .is_none_or(|p| p.is_hoverable || p.should_block_lower)
                && world.get::<bevy::ui::widget::Text>(e).is_none()
                && world.get::<Children>(e).is_none_or(|c| !c.is_empty())
                && is_interactive(world, e)
            {
                let short = r.width().min(r.height());
                if short + 0.5 < hit {
                    out.push(Violation {
                        kind: Kind::HitTarget,
                        entity: e,
                        what: label(world, e),
                        detail: format!(
                            "{:.1} x {:.1} px under the {hit} px minimum",
                            r.width(),
                            r.height()
                        ),
                    });
                }
            }
            // Clipped text.
            let is_text = world.get::<Text>(e).is_some() || world.get::<EditableText>(e).is_some();
            if is_text && world.get::<EditableText>(e).is_none() {
                let c = world.get::<ComputedNode>(e).expect("ComputedNode");
                let (size, content) = (
                    c.size() * c.inverse_scale_factor(),
                    c.content_size() * c.inverse_scale_factor(),
                );
                // A text that wraps can end its longest line with a hanging space that `bevy_text`
                // counts in the content width (3 px at the 13 px body): that is not clipping.
                let wraps = world
                    .get::<TextLayout>(e)
                    .is_some_and(|l| l.linebreak != LineBreak::NoWrap);
                let slack_x = if wraps { 4.0 } else { 1.0 };
                if content.x > size.x + slack_x || content.y > size.y + 1.0 {
                    out.push(Violation {
                        kind: Kind::ClippedText,
                        entity: e,
                        what: label(world, e),
                        detail: format!(
                            "content {:.1} x {:.1} in a box of {:.1} x {:.1}",
                            content.x, content.y, size.x, size.y
                        ),
                    });
                }
                // Out of a clipping ancestor.
                let mut a = world.get::<ChildOf>(e).map(ChildOf::parent);
                while let Some(anc) = a {
                    if let (Some(n), true) = (
                        world.get::<Node>(anc),
                        world.get::<ComputedNode>(anc).is_some(),
                    ) {
                        // A scroll area hides what is scrolled out on purpose.
                        let clips = |o: bevy::ui::OverflowAxis| {
                            matches!(
                                o,
                                bevy::ui::OverflowAxis::Clip | bevy::ui::OverflowAxis::Hidden
                            )
                        };
                        let Overflow { x, y } = n.overflow;
                        // (`ScrollPosition` is on every `Node`: the marker of a scroll area is
                        // `ScrollArea`.)
                        let scrolls = world.get::<bevy::ui_widgets::ScrollArea>(anc).is_some()
                            || x == bevy::ui::OverflowAxis::Scroll
                            || y == bevy::ui::OverflowAxis::Scroll;
                        if scrolls {
                            // What is scrolled out of a scroll area is hidden on purpose, by it and
                            // by whatever clips above it.
                            break;
                        }
                        if clips(x) || clips(y) {
                            let ar = node_rect(world, anc);
                            let out_x =
                                clips(x) && (r.min.x < ar.min.x - 1.0 || r.max.x > ar.max.x + 1.0);
                            let out_y =
                                clips(y) && (r.min.y < ar.min.y - 1.0 || r.max.y > ar.max.y + 1.0);
                            if out_x || out_y {
                                out.push(Violation {
                                    kind: Kind::ClippedText,
                                    entity: e,
                                    what: label(world, e),
                                    detail: format!(
                                        "{r:?} sticks out of `{}` {ar:?}",
                                        label(world, anc)
                                    ),
                                });
                                break;
                            }
                        }
                    }
                    a = world.get::<ChildOf>(anc).map(ChildOf::parent);
                }
            }
            // Sibling overlap.
            if let Some(ch) = world.get::<Children>(e) {
                let kids: Vec<Entity> = ch
                    .iter()
                    .filter(|k| {
                        shown(world, *k)
                            && world
                                .get::<Node>(*k)
                                .is_some_and(|n| n.position_type == PositionType::Relative)
                    })
                    .collect();
                for (i, a) in kids.iter().enumerate() {
                    for b in &kids[i + 1..] {
                        let (ra, rb) = (node_rect(world, *a), node_rect(world, *b));
                        let o = ra.intersect(rb);
                        if o.width() > 1.0 && o.height() > 1.0 {
                            out.push(Violation {
                                kind: Kind::Overlap,
                                entity: *a,
                                what: format!("{} and {}", label(world, *a), label(world, *b)),
                                detail: format!("{ra:?} overlaps {rb:?}"),
                            });
                        }
                    }
                }
            }
        }
        out
    }

    /// An interactive node: it can take focus or it reacts to the pointer (`Hovered`).
    fn is_interactive(world: &World, e: Entity) -> bool {
        world
            .get::<bevy::input_focus::tab_navigation::TabIndex>(e)
            .is_some()
            || world.get::<bevy::picking::hover::Hovered>(e).is_some()
    }
}
