//! Render headless de cenas fixas para golden tests de materiais (`docs/phase-3-design.md` §6.1).
//!
//! [`GpuTestContext::render_preview_with`] monta uma [`PreviewScene`] (chão, caixa ao fundo,
//! luz direcional e luz pontual, ambas com sombra), chama o `spawn` do teste com as
//! [`PreviewAnchors`] (onde pôr os objetos de teste), espera os pipelines ficarem prontos,
//! captura a imagem (`Screenshot` de um `RenderTarget::Image`) e despawna tudo, para o mesmo
//! contexto poder renderizar a variante seguinte (teste diferencial).
//!
//! A espera não usa tempo fixo: roda frames até não haver pipelines na fila do `PipelineCache`
//! por vários frames seguidos, mais [`PreviewSettings::frames`], e só aceita a captura quando
//! duas capturas seguidas são iguais.
//!
//! Pós-processamento (Fase 5 §6.1): [`PreviewSettings::post`] insere componentes na câmera do
//! preview (um efeito do Bevy como `Vignette`, ou um `PostProcessMaterial` do Prism); a cena 2D
//! fica em `preview2d` (feature `2d`).

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use bevy::asset::RenderAssetUsages;
use bevy::camera::RenderTarget;
use bevy::core_pipeline::oit::OrderIndependentTransparencySettings;
use bevy::core_pipeline::prepass::{
    DeferredPrepass, DepthPrepass, MotionVectorPrepass, NormalPrepass,
};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::image::ImageSampler;
use bevy::pbr::{
    DefaultOpaqueRendererMethod, ScreenSpaceAmbientOcclusion, ScreenSpaceTransmission,
};
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use prism_bevy_compat::render::render_resource::CachedPipelineState;
use prism_bevy_compat::render::{Extent3d, PipelineCache, TextureDimension, TextureFormat};
use prism_bevy_compat::schedule::RenderApp;

use crate::GpuTestContext;
use crate::golden::Rgba8Image;

/// Cenas fixas de preview. Todas têm o mesmo cenário (chão 12×12 cinza, caixa verde ao fundo,
/// luz direcional + luz pontual laranja, ambas com sombra, câmera perspectiva olhando para a
/// origem); mudam as âncoras.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PreviewScene {
    /// Uma âncora no centro, `y = 0.6`.
    Sphere,
    /// Três âncoras lado a lado (`x = -1.5, 0, 1.5`; a do meio mais à frente).
    SpheresRow,
    /// Como [`Self::SpheresRow`]; o teste usa [`PreviewAnchors::checker`] como máscara de alpha.
    MaskedChecker,
    /// Três âncoras que se sobrepõem na vista (para transparência/OIT).
    OitStack,
    /// Nenhuma âncora: só o cenário.
    Floor,
}

impl PreviewScene {
    fn anchors(self) -> Vec<Transform> {
        let at = |x, y, z| Transform::from_xyz(x, y, z);
        match self {
            Self::Sphere => vec![at(0.0, 0.6, 0.0)],
            Self::SpheresRow | Self::MaskedChecker => {
                vec![at(-1.5, 0.6, 0.0), at(0.0, 0.6, 0.6), at(1.5, 0.6, 0.0)]
            }
            Self::OitStack => vec![at(-0.45, 0.7, -0.6), at(0.0, 0.6, 0.0), at(0.45, 0.5, 0.6)],
            Self::Floor => vec![],
        }
    }
}

/// Prepasses da câmera do preview.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrepassSet {
    /// `DepthPrepass`.
    pub depth: bool,
    /// `NormalPrepass`.
    pub normal: bool,
    /// `MotionVectorPrepass`.
    pub motion_vector: bool,
    /// `ScreenSpaceAmbientOcclusion` (exige depth + normal e `Msaa::Off`).
    pub ssao: bool,
}

impl PrepassSet {
    /// Sem prepass.
    pub const NONE: Self = Self {
        depth: false,
        normal: false,
        motion_vector: false,
        ssao: false,
    };
    /// Depth + normal prepass + SSAO (o modo `forward` do spike C).
    pub const DEPTH_NORMAL_SSAO: Self = Self {
        depth: true,
        normal: true,
        motion_vector: false,
        ssao: true,
    };
    /// Depth + normal + motion vectors, sem SSAO (o que o `bevy_prism::scene` e o pós leem;
    /// Fase 5 §3.1).
    pub const DEPTH_NORMAL_MOTION: Self = Self {
        depth: true,
        normal: true,
        motion_vector: true,
        ssao: false,
    };
}

type CameraInsert = Arc<dyn Fn(&mut EntityWorldMut) + Send + Sync>;

/// Componentes inseridos na câmera do preview depois dela ser montada (pós-processamento:
/// `Vignette`, `Bloom`, um `PostProcessMaterial`, ..). Montado por [`PreviewSettings::post`].
#[derive(Clone, Default)]
pub struct PreviewPost(Vec<CameraInsert>);

impl PreviewPost {
    /// Nenhum componente.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Insere os componentes em `camera`, na ordem em que foram pedidos.
    pub fn apply(&self, camera: &mut EntityWorldMut) {
        for f in &self.0 {
            f(camera);
        }
    }

    /// Acrescenta `bundle` (clonado a cada preview).
    pub fn push<B: Bundle + Clone>(&mut self, bundle: B) {
        self.0.push(Arc::new(move |e: &mut EntityWorldMut| {
            e.insert(bundle.clone());
        }));
    }
}

impl fmt::Debug for PreviewPost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PreviewPost({} inserções)", self.0.len())
    }
}

/// Configuração do render de preview.
#[derive(Clone, Debug)]
pub struct PreviewSettings {
    /// Tamanho da imagem (padrão 256×256).
    pub size: UVec2,
    /// MSAA da câmera (padrão `Off`).
    pub msaa: Msaa,
    /// Prepasses da câmera.
    pub prepass: PrepassSet,
    /// Deferred: `DepthPrepass` + `DeferredPrepass` na câmera e
    /// `DefaultOpaqueRendererMethod::deferred()`.
    pub deferred: bool,
    /// `OrderIndependentTransparencySettings` na câmera (exige `Msaa::Off`).
    pub oit: bool,
    /// `ScreenSpaceTransmission` na câmera: a transmissão especular refrata a cena (sem ele, só
    /// o environment map).
    pub transmission: bool,
    /// Tonemapping (padrão `None`, para a comparação não depender das LUTs).
    pub tonemapping: Tonemapping,
    /// Frames extras depois de os pipelines estarem prontos (sombras e SSAO estáveis).
    pub frames: u32,
    /// Componentes de pós-processamento na câmera ([`Self::post`]).
    pub post: PreviewPost,
}

impl PreviewSettings {
    /// Acrescenta `bundle` à câmera do preview (efeitos de pós-processamento). Pode ser chamado
    /// várias vezes; os componentes são inseridos na ordem das chamadas.
    ///
    /// ```no_run
    /// use bevy::post_process::effect_stack::Vignette;
    /// use prism_test::PreviewSettings;
    ///
    /// let s = PreviewSettings::default().post(Vignette::default());
    /// assert!(!s.post.is_empty());
    /// ```
    pub fn post<B: Bundle + Clone>(mut self, bundle: B) -> Self {
        self.post.push(bundle);
        self
    }
}

impl Default for PreviewSettings {
    fn default() -> Self {
        Self {
            size: UVec2::new(256, 256),
            msaa: Msaa::Off,
            prepass: PrepassSet::NONE,
            deferred: false,
            oit: false,
            transmission: false,
            tonemapping: Tonemapping::None,
            frames: 3,
            post: PreviewPost::default(),
        }
    }
}

/// O que o `spawn` de [`GpuTestContext::render_preview_with`] recebe.
#[derive(Clone, Debug)]
pub struct PreviewAnchors {
    /// Onde pôr os objetos de teste (dependem da [`PreviewScene`]).
    pub transforms: Vec<Transform>,
    /// Esfera UV de raio 0.6 (64×40).
    pub sphere: Handle<Mesh>,
    /// Textura 8×8 RGBA8 sRGB (filtro nearest): branco com alpha em xadrez (0/255).
    pub checker: Handle<Image>,
}

/// Marca as entidades de um preview (despawnadas no fim).
#[derive(Component)]
pub(crate) struct PreviewEntity;

/// Frames seguidos sem pipelines na fila para considerar a cena pronta.
const READY_STREAK: u32 = 4;
/// Frames mínimos antes de testar a fila (o material precisa ser preparado e especializado).
const MIN_FRAMES: u32 = 6;
/// Limite de frames de um preview.
const MAX_FRAMES: u32 = 900;
/// Uma sessão de preview aberta por [`GpuTestContext::preview_begin`].
pub struct PreviewSession {
    target: Handle<Image>,
    frames: u32,
    before: std::collections::HashSet<Entity>,
}

impl PreviewSession {
    /// A imagem alvo da câmera do preview.
    pub fn target(&self) -> &Handle<Image> {
        &self.target
    }
}

/// Capturas extras até duas seguidas serem iguais.
const MAX_CAPTURES: u32 = 6;

impl GpuTestContext {
    /// Renderiza `mat` em cada âncora de `scene` (uma esfera por âncora, o **mesmo** material)
    /// com [`PreviewSettings::default`]. O `MaterialPlugin<M>` tem de estar registrado
    /// (`StandardMaterial` já está).
    pub fn render_material_preview<M: Material>(
        &mut self,
        mat: M,
        scene: PreviewScene,
    ) -> Rgba8Image {
        self.render_preview_with(scene, &PreviewSettings::default(), move |world, anchors| {
            let handle = world.resource_mut::<Assets<M>>().add(mat);
            for t in &anchors.transforms {
                world.spawn((
                    Mesh3d(anchors.sphere.clone()),
                    MeshMaterial3d(handle.clone()),
                    *t,
                ));
            }
        })
    }

    /// Renderiza `scene` com `settings`; `spawn` põe os objetos de teste (tudo o que ele
    /// spawnar é despawnado no fim). Entra em pânico se algum pipeline falhar ou se a cena não
    /// estabilizar.
    pub fn render_preview_with(
        &mut self,
        scene: PreviewScene,
        settings: &PreviewSettings,
        spawn: impl FnOnce(&mut World, &PreviewAnchors),
    ) -> Rgba8Image {
        let target = self.setup_preview(scene, settings, spawn);
        let image = self.capture_stable(&target, settings.frames);
        self.teardown_preview();
        image
    }

    /// Como [`Self::render_preview_with`], mas roda `probe` com a cena ainda montada, depois da
    /// captura (para inspecionar o render world, ex.: contar lotes de desenho).
    pub fn render_preview_probe<R>(
        &mut self,
        scene: PreviewScene,
        settings: &PreviewSettings,
        spawn: impl FnOnce(&mut World, &PreviewAnchors),
        probe: impl FnOnce(&mut GpuTestContext) -> R,
    ) -> (Rgba8Image, R) {
        let target = self.setup_preview(scene, settings, spawn);
        let image = self.capture_stable(&target, settings.frames);
        let r = probe(self);
        self.teardown_preview();
        (image, r)
    }

    /// Como [`Self::render_preview_with`], com duas capturas: a primeira com a cena montada por
    /// `spawn`; depois `between` roda (pode mexer na cena, por exemplo spawnar mais objetos;
    /// tudo o que spawnar é despawnado no fim) e a cena é capturada de novo, quando estabilizar.
    pub fn render_preview_twice(
        &mut self,
        scene: PreviewScene,
        settings: &PreviewSettings,
        spawn: impl FnOnce(&mut World, &PreviewAnchors),
        between: impl FnOnce(&mut GpuTestContext),
    ) -> (Rgba8Image, Rgba8Image) {
        let target = self.setup_preview(scene, settings, spawn);
        let first = self.capture_stable(&target, settings.frames);
        let before: std::collections::HashSet<Entity> =
            self.world().iter_entities().map(|e| e.id()).collect();
        between(self);
        let world = self.world_mut();
        world.flush();
        let new = new_entities(world, &before);
        for e in new {
            world.entity_mut(e).insert(PreviewEntity);
        }
        let second = self.capture_stable(&target, settings.frames);
        self.teardown_preview();
        (first, second)
    }

    /// Abre uma sessão de preview: monta `scene` como [`Self::render_preview_with`], mas deixa
    /// a cena montada para o teste capturar várias vezes ([`Self::preview_capture`],
    /// [`Self::preview_capture_frames`]) enquanto mexe em assets (hot reload, Fase 4). Feche com
    /// [`Self::preview_end`], que despawna a cena e tudo o que foi spawnado depois de aberta.
    pub fn preview_begin(
        &mut self,
        scene: PreviewScene,
        settings: &PreviewSettings,
        spawn: impl FnOnce(&mut World, &PreviewAnchors),
    ) -> PreviewSession {
        let before: std::collections::HashSet<Entity> =
            self.world().iter_entities().map(|e| e.id()).collect();
        let target = self.setup_preview(scene, settings, spawn);
        PreviewSession {
            target,
            frames: settings.frames,
            before,
        }
    }

    /// Captura estável da sessão (espera os pipelines e duas capturas iguais; entra em pânico
    /// se algum pipeline estiver com erro).
    pub fn preview_capture(&mut self, session: &PreviewSession) -> Rgba8Image {
        self.capture_stable(&session.target, session.frames)
    }

    /// Uma captura **por frame**, durante `frames` frames seguidos (sem esperar estabilizar):
    /// para afirmar que nenhum frame ficou sem desenho. Entra em pânico se um pipeline ficar
    /// com erro em algum desses frames.
    pub fn preview_capture_frames(
        &mut self,
        session: &PreviewSession,
        frames: u32,
    ) -> Vec<Rgba8Image> {
        let mut n = 0;
        self.preview_capture_until(session, frames, 0, |_| {
            n += 1;
            n >= frames
        })
    }

    /// Uma captura por frame até `done(world)` (verificado depois de cada frame) e mais
    /// `extra` frames; no máximo `max_frames`. Entra em pânico se um pipeline ficar com erro
    /// ou se `done` não acontecer.
    pub fn preview_capture_until(
        &mut self,
        session: &PreviewSession,
        max_frames: u32,
        extra: u32,
        mut done: impl FnMut(&mut World) -> bool,
    ) -> Vec<Rgba8Image> {
        let slots: Arc<Mutex<Vec<Option<Image>>>> = Arc::default();
        let mut remaining: Option<u32> = None;
        let mut frames = 0;
        loop {
            let i = {
                let mut s = slots.lock().unwrap_or_else(PoisonError::into_inner);
                s.push(None);
                s.len() - 1
            };
            let sink = slots.clone();
            self.world_mut()
                .spawn(Screenshot::image(session.target.clone()))
                .observe(move |ev: On<ScreenshotCaptured>| {
                    sink.lock().unwrap_or_else(PoisonError::into_inner)[i] = Some(ev.image.clone());
                });
            self.update();
            frames += 1;
            self.waiting_pipelines();
            if remaining.is_none() && done(self.world_mut()) {
                remaining = Some(extra);
            }
            match remaining.as_mut() {
                Some(0) => break,
                Some(r) => *r -= 1,
                None => assert!(
                    frames < max_frames,
                    "prism_test: a condição das capturas por frame não aconteceu em {max_frames} frames"
                ),
            }
        }
        self.update_until("as capturas por frame do preview", 240, |_| {
            slots
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .all(Option::is_some)
        });
        slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|i| Rgba8Image::from_image(i.as_ref().expect("captura")))
            .collect()
    }

    /// Fecha a sessão: despawna a cena e tudo o que foi spawnado depois de
    /// [`Self::preview_begin`].
    pub fn preview_end(&mut self, session: PreviewSession) {
        let world = self.world_mut();
        let new = new_entities(world, &session.before);
        for e in new {
            if let Ok(mut e) = world.get_entity_mut(e) {
                e.insert(PreviewEntity);
            }
        }
        self.teardown_preview();
    }

    fn setup_preview(
        &mut self,
        scene: PreviewScene,
        settings: &PreviewSettings,
        spawn: impl FnOnce(&mut World, &PreviewAnchors),
    ) -> Handle<Image> {
        let world = self.world_mut();
        world.insert_resource(if settings.deferred {
            DefaultOpaqueRendererMethod::deferred()
        } else {
            DefaultOpaqueRendererMethod::forward()
        });

        let (target, checker) = {
            let mut images = world.resource_mut::<Assets<Image>>();
            let target = images.add(Image::new_target_texture(
                settings.size.x,
                settings.size.y,
                TextureFormat::Rgba8UnormSrgb,
                None,
            ));
            (target, images.add(checker_image()))
        };
        let (sphere, floor, wall) = {
            let mut meshes = world.resource_mut::<Assets<Mesh>>();
            (
                meshes.add(Sphere::new(0.6).mesh().uv(64, 40)),
                meshes.add(Plane3d::default().mesh().size(12.0, 12.0)),
                meshes.add(Cuboid::new(5.0, 1.2, 0.3)),
            )
        };
        let (floor_mat, wall_mat) = {
            let mut mats = world.resource_mut::<Assets<StandardMaterial>>();
            (
                mats.add(StandardMaterial {
                    base_color: Color::srgb(0.75, 0.75, 0.72),
                    perceptual_roughness: 0.9,
                    ..default()
                }),
                mats.add(StandardMaterial {
                    base_color: Color::srgb(0.2, 0.5, 0.3),
                    ..default()
                }),
            )
        };
        world.spawn((PreviewEntity, Mesh3d(floor), MeshMaterial3d(floor_mat)));
        world.spawn((
            PreviewEntity,
            Mesh3d(wall),
            MeshMaterial3d(wall_mat),
            Transform::from_xyz(0.0, 0.6, -1.6),
        ));
        world.spawn((
            PreviewEntity,
            DirectionalLight {
                illuminance: 6000.0,
                shadow_maps_enabled: true,
                ..default()
            },
            Transform::from_xyz(3.0, 6.0, 2.0).looking_at(Vec3::ZERO, Vec3::Y),
        ));
        world.spawn((
            PreviewEntity,
            PointLight {
                intensity: 600_000.0,
                color: Color::srgb(1.0, 0.75, 0.5),
                range: 20.0,
                shadow_maps_enabled: true,
                ..default()
            },
            Transform::from_xyz(-2.5, 2.5, 1.5),
        ));
        let mut cam = world.spawn((
            PreviewEntity,
            Camera3d::default(),
            RenderTarget::Image(target.clone().into()),
            settings.tonemapping,
            DebandDither::Disabled,
            settings.msaa,
            Projection::Perspective(PerspectiveProjection {
                fov: 0.7,
                ..default()
            }),
            Transform::from_xyz(0.0, 2.6, 6.0).looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y),
        ));
        let p = settings.prepass;
        if p.depth || settings.deferred {
            cam.insert(DepthPrepass);
        }
        if p.normal {
            cam.insert(NormalPrepass);
        }
        if p.motion_vector {
            cam.insert(MotionVectorPrepass);
        }
        if p.ssao {
            cam.insert(ScreenSpaceAmbientOcclusion::default());
        }
        if settings.deferred {
            cam.insert(DeferredPrepass);
        }
        if settings.oit {
            cam.insert(OrderIndependentTransparencySettings::default());
        }
        if settings.transmission {
            cam.insert(ScreenSpaceTransmission::default());
        }
        settings.post.apply(&mut cam);

        let anchors = PreviewAnchors {
            transforms: scene.anchors(),
            sphere,
            checker,
        };
        // Tudo o que o `spawn` do teste criar também é do preview.
        let before: std::collections::HashSet<Entity> =
            world.iter_entities().map(|e| e.id()).collect();
        spawn(world, &anchors);
        world.flush();
        let new = new_entities(world, &before);
        for e in new {
            world.entity_mut(e).insert(PreviewEntity);
        }
        target
    }

    pub(crate) fn teardown_preview(&mut self) {
        let world = self.world_mut();
        let ents: Vec<Entity> = world
            .query_filtered::<Entity, With<PreviewEntity>>()
            .iter(world)
            .collect();
        for e in ents {
            if let Ok(e) = world.get_entity_mut(e) {
                e.despawn();
            }
        }
        // Um frame para o render world esquecer as entidades.
        self.update();
    }

    /// Pipelines na fila do `PipelineCache` (e erros, que entram em pânico).
    fn waiting_pipelines(&mut self) -> usize {
        let render = self
            .app()
            .get_sub_app(RenderApp)
            .expect("GpuTestContext sem render world");
        let cache = render.world().resource::<PipelineCache>();
        let errors: Vec<String> = cache
            .pipelines()
            .filter_map(|p| match &p.state {
                CachedPipelineState::Err(e) => Some(format!("{e}")),
                _ => None,
            })
            .collect();
        assert!(
            errors.is_empty(),
            "prism_test: pipeline com erro no preview:\n{}",
            errors.join("\n---\n")
        );
        cache.waiting_pipelines().count()
    }

    /// Captura estável de qualquer imagem alvo de câmera (espera os pipelines e duas capturas
    /// iguais; entra em pânico se algum pipeline estiver com erro). Para câmeras montadas pelo
    /// próprio teste (ex.: UI num `RenderTarget::Image`).
    pub fn capture_target(&mut self, target: &Handle<Image>) -> Rgba8Image {
        self.capture_stable(target, 2)
    }

    fn capture(&mut self, target: &Handle<Image>) -> Rgba8Image {
        let slot: Arc<Mutex<Option<Image>>> = Arc::default();
        let sink = slot.clone();
        self.world_mut()
            .spawn(Screenshot::image(target.clone()))
            .observe(move |ev: On<ScreenshotCaptured>| {
                *sink.lock().unwrap_or_else(PoisonError::into_inner) = Some(ev.image.clone());
            });
        self.update_until("o screenshot do preview", 120, |_| {
            slot.lock()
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

    pub(crate) fn capture_stable(
        &mut self,
        target: &Handle<Image>,
        extra_frames: u32,
    ) -> Rgba8Image {
        let mut streak = 0;
        let mut frames = 0;
        while streak < READY_STREAK {
            self.update();
            frames += 1;
            assert!(
                frames < MAX_FRAMES,
                "prism_test: o preview não estabilizou (pipelines na fila depois de {MAX_FRAMES} frames)"
            );
            if frames >= MIN_FRAMES && self.waiting_pipelines() == 0 {
                streak += 1;
            } else {
                streak = 0;
            }
        }
        self.update_n(extra_frames);
        let mut last = self.capture(target);
        for _ in 0..MAX_CAPTURES {
            self.update_n(2);
            let next = self.capture(target);
            if next == last {
                return next;
            }
            last = next;
        }
        panic!("prism_test: o preview não estabilizou ({MAX_CAPTURES} capturas diferentes)");
    }
}

/// Entidades que não estão em `before`, sem as entidades de recurso (no Bevy 0.20 os recursos
/// são entidades; um recurso inserido durante o preview não é da cena).
pub(crate) fn new_entities(
    world: &World,
    before: &std::collections::HashSet<Entity>,
) -> Vec<Entity> {
    world
        .iter_entities()
        .filter(|e| !e.contains::<bevy::ecs::resource::IsResource>())
        .map(|e| e.id())
        .filter(|e| !before.contains(e))
        .collect()
}

/// Os três `StandardMaterial` de referência das cenas [`PreviewScene::SpheresRow`],
/// [`PreviewScene::MaskedChecker`] e [`PreviewScene::OitStack`] (os do spike C): vermelho
/// dielétrico, dourado metálico e azul áspero com emissivo. `alpha` multiplica a cor base.
pub fn row_materials(
    alpha_mode: AlphaMode,
    alpha: f32,
    texture: Option<Handle<Image>>,
) -> [StandardMaterial; 3] {
    [
        StandardMaterial {
            base_color: Color::srgba(0.8, 0.1, 0.08, alpha),
            perceptual_roughness: 0.5,
            metallic: 0.0,
            alpha_mode,
            base_color_texture: texture.clone(),
            ..default()
        },
        StandardMaterial {
            base_color: Color::srgba(1.0, 0.78, 0.34, alpha),
            perceptual_roughness: 0.3,
            metallic: 1.0,
            alpha_mode,
            base_color_texture: texture.clone(),
            ..default()
        },
        StandardMaterial {
            base_color: Color::srgba(0.1, 0.25, 0.85, alpha),
            perceptual_roughness: 0.8,
            reflectance: 0.3,
            emissive: LinearRgba::rgb(0.0, 0.05, 0.2),
            alpha_mode,
            base_color_texture: texture,
            ..default()
        },
    ]
}

/// Textura 8×8 branca com alpha em xadrez (0/255), nearest.
fn checker_image() -> Image {
    let mut texels = Vec::with_capacity(8 * 8 * 4);
    for y in 0..8u32 {
        for x in 0..8u32 {
            let a = if (x + y) & 1 == 1 { 0 } else { 255 };
            texels.extend_from_slice(&[255, 255, 255, a]);
        }
    }
    let mut img = Image::new(
        Extent3d {
            width: 8,
            height: 8,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        texels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    img.sampler = ImageSampler::nearest();
    img
}
