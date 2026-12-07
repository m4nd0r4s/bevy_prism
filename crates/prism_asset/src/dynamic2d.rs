//! `DynamicSurfaceMaterial2d` (`2d` feature, prism-0cz.43): the 2D counterpart of
//! [`DynamicSurfaceMaterial`], a `Mesh2d` material without a Rust type, defined by a `.mat.ron`
//! with `shader:`.
//!
//! It wraps the same definition and values ([`DynamicSurfaceDef`]: params, textures, variants;
//! `prism_generated::<name>` is generated exactly like the derive's `SurfaceMaterial2d`), so
//! `set`/`get`/`read` come through `Deref`. Drawing goes through the type-erased 2D path of
//! [`prism_bevy_compat::dynamic_material2d`]: `MaterialProperties` per asset, so two dynamic 2D
//! materials with different layouts coexist in the same frame. The module has `surface2d()`
//! (and the optional `vertex2d()`) of the `bevy_prism::surface2d@1` contract.
//!
//! ```ron
//! // assets/materials/ripple2d.mat.ron
//! (
//!     shader: "materials/ripple2d.wesl",
//!     blend: AlphaBlend,
//!     depth_bias: 1.0,
//!     params: ( tint: Rgba(0.4, 0.8, 1.0, 0.6), speed: 2.0 ),
//!     textures: ( noise: "textures/noise.png" ),
//!     variants: ( foam: true ),
//! )
//! ```
//!
//! - The root takes `shader`, `name`, `blend` (`Opaque`, `Masked(c)` or `AlphaBlend`),
//!   `depth_bias` and the `params`/`textures`/`variants`/`ui` sections, as in 3D. `model`,
//!   `cull`, `reads_scene_color`, `prepass`, `shadows` and `oit` are errors (2D has no lighting,
//!   culling, scene color or prepass).
//! - Load it as `Handle<DynamicSurfaceMaterial2d>` and draw it with [`DynamicMaterial2d`] on an
//!   entity with a `Mesh2d`.
//! - v0.5.1 limits: no `#[storage]`, `#[instance]`, `globals(..)` or `vertex2d()` `Varyings`; no
//!   pre-warm record; no `SpriteSurface` (prism-0cz.43's follow-up).

use std::ops::{Deref, DerefMut};

use bevy::asset::io::Reader;
use bevy::asset::{AsAssetId, AssetLoader, LoadContext};
use bevy::prelude::*;
use prism_bevy_compat::dynamic_material::{ErasedBinding, SurfaceTextureDim};
use prism_bevy_compat::dynamic_material2d::{
    ErasedSurface2dDesc, ErasedSurface2dPlugin, ErasedSurface2dSource,
};
use prism_bevy_compat::material::{MeshVertexBufferLayoutRef, RenderPipelineDescriptor};
use prism_bevy_compat::material2d::{Mesh2dPipelineKey, alpha_mode_flags};
use prism_material::MaterialKind;
use prism_material::material2d::{
    Surface2dHooks, Template2dKind, Template2dPass, Template2dSpec, fill_2d, register_templates_2d,
    specialize_material_2d, template_2d_handle,
};
use prism_material::plugin::{SurfaceValidation, UserModuleLayout};
use prism_shader::GeneratedModules;

use crate::chain;
use crate::dynamic::{
    DynKey, DynamicAsset, DynamicDefs, DynamicSurfaceDef, DynamicSurfaceMaterial,
    build_dynamic_for, sync_defs,
};
use crate::error::MatError;
use crate::hot::LoadLog;

/// A 2D material defined purely by data (file, inspector); see the [module](self).
#[derive(Asset, TypePath, Clone, Debug)]
pub struct DynamicSurfaceMaterial2d(DynamicSurfaceMaterial);

impl Deref for DynamicSurfaceMaterial2d {
    type Target = DynamicSurfaceMaterial;
    fn deref(&self) -> &DynamicSurfaceMaterial {
        &self.0
    }
}

impl DerefMut for DynamicSurfaceMaterial2d {
    fn deref_mut(&mut self) -> &mut DynamicSurfaceMaterial {
        &mut self.0
    }
}

impl DynamicSurfaceMaterial2d {
    /// Material with zeroed params, `false`/0 variants, no textures and `Opaque` blend. The
    /// definition's `info.sort_bias` is the 2D `depth_bias`; its other 3D options are ignored.
    pub fn new(def: DynamicSurfaceDef) -> Result<Self, MatError> {
        DynamicSurfaceMaterial::new(def).map(Self)
    }

    /// `Material2d::depth_bias` (draw order of transparent objects); stored in `info.sort_bias`,
    /// the field of the 3D `Material::depth_bias`.
    #[allow(clippy::misnamed_getters)]
    pub fn depth_bias(&self) -> f32 {
        self.0.def().info.sort_bias
    }
}

/// Entity drawn with a [`DynamicSurfaceMaterial2d`] (together with `Mesh2d`).
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component, Default)]
#[require(Transform, Visibility)]
pub struct DynamicMaterial2d(pub Handle<DynamicSurfaceMaterial2d>);

impl AsAssetId for DynamicMaterial2d {
    type Asset = DynamicSurfaceMaterial2d;
    fn as_asset_id(&self) -> AssetId<DynamicSurfaceMaterial2d> {
        self.0.id()
    }
}

/// Registered 2D definitions (the same shape as [`DynamicDefs`], one per kind: a 2D and a 3D
/// material with the same name do not conflict in the registry).
#[derive(Resource, Default)]
pub struct DynamicDefs2d(DynamicDefs);

impl Deref for DynamicDefs2d {
    type Target = DynamicDefs;
    fn deref(&self) -> &DynamicDefs {
        &self.0
    }
}

impl DerefMut for DynamicDefs2d {
    fn deref_mut(&mut self) -> &mut DynamicDefs {
        &mut self.0
    }
}

impl DynamicAsset for DynamicSurfaceMaterial2d {
    const KIND: MaterialKind = MaterialKind::Mesh2d;
    fn material(&self) -> &DynamicSurfaceMaterial {
        &self.0
    }
    fn material_mut(&mut self) -> &mut DynamicSurfaceMaterial {
        &mut self.0
    }
    fn register_def(world: &mut World, def: &DynamicSurfaceDef) {
        register_def_2d(world, def);
    }
    fn defs(world: &mut World) -> Mut<'_, DynamicDefs> {
        world
            .get_resource_or_init::<DynamicDefs2d>()
            .map_unchanged(|d| &mut d.0)
    }
}

impl ErasedSurface2dSource for DynamicSurfaceMaterial2d {
    type Key = DynKey;
    const ALLOCATOR_LABEL: &'static str = "prism_dynamic_material2d";

    fn describe(&self) -> ErasedSurface2dDesc<DynKey> {
        let m = &self.0;
        let def = m.def();
        let alpha_mode = m.blend().alpha_mode_2d();
        let (flags, cutoff) = alpha_mode_flags(alpha_mode);
        let mut bindings = vec![ErasedBinding::Uniform {
            binding: 0,
            bytes: m.uniform_bytes_with_flags(flags, cutoff),
        }];
        for (i, image) in m.texture_ids().enumerate() {
            bindings.push(ErasedBinding::Texture {
                binding: 1 + 2 * i as u32,
                dim: SurfaceTextureDim::D2,
                image,
            });
        }
        if prism_debug::ENABLED {
            // Debug buffer (prism-0cz.42): the same fragment-only binding 127 as the typed 2D
            // materials, in the 2D material group.
            bindings.push(ErasedBinding::FragmentStorage {
                binding: prism_debug::MATERIAL_DEBUG_BINDING,
                buffer: prism_debug::debug_buffer_handle().id(),
            });
        }
        ErasedSurface2dDesc {
            label: format!("{}_material2d", def.module),
            bindings,
            alpha_mode,
            depth_bias: def.info.sort_bias,
            vertex_shader: template_2d_handle(&def.module, Template2dPass::Vertex),
            fragment_shader: template_2d_handle(&def.module, Template2dPass::Fragment),
            key: m.key(),
        }
    }

    fn specialize(
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _mesh_key: Mesh2dPipelineKey,
        key: &DynKey,
    ) -> Result<(), prism_bevy_compat::material::SpecializedMeshPipelineError> {
        specialize_material_2d(descriptor, layout, key.name(), &key.shader_defs())?;
        // Debug variant (prism-0cz.42): the same as the typed 2D materials.
        prism_material::specialize::specialize_debug_2d(
            descriptor,
            &key.debug(),
            key.name(),
            prism_material::specialize::variant_id(key),
        );
        Ok(())
    }
}

/// Registers the generated module and the 2D templates of `def` (unless already at this
/// `def_id`).
pub(crate) fn register_def_2d(world: &mut World, def: &DynamicSurfaceDef) {
    let mut defs = DynamicSurfaceMaterial2d::defs(world);
    if defs.by_name.get(&def.module) == Some(&def.id()) {
        return;
    }
    if let Some(old) = defs.by_name.insert(def.module.clone(), def.id()) {
        debug!(
            "dynamic 2D material `{}`: new definition (layout/config changed; {old:x} → {:x})",
            def.module,
            def.id()
        );
    }
    let (module, source) = def.generated_module();
    world.init_resource::<GeneratedModules>();
    world.resource_scope(|world, mut modules: Mut<GeneratedModules>| {
        let mut shaders = world.resource_mut::<Assets<Shader>>();
        modules.register(&mut shaders, &module, source);
    });
    // The user module: the file, or a copy that imports this definition's own module when two
    // definitions share the name (prism-c9z.11).
    let (user, user_file) = if def.module == def.name {
        let user = world
            .resource::<AssetServer>()
            .load::<Shader>(def.shader.clone());
        (user, def.shader.clone())
    } else {
        crate::dyn_user::register(world, def)
    };
    let spec = Template2dSpec::new(Template2dKind::Mesh, &def.module, &user_file);
    let already = world.get_resource::<Surface2dHooks>().is_some_and(|h| {
        h.0.iter()
            .any(|(s, _)| s.name == spec.name && s.user_asset == spec.user_asset)
    });
    if !already {
        // Fail early (marker, invalid path): without templates, the material does not draw.
        for &pass in spec.kind.passes() {
            if let Err(e) = fill_2d(pass, &spec) {
                error!("dynamic 2D material `{}`: {e}", def.name);
                return;
            }
        }
        world
            .get_resource_or_init::<prism_material::codegen::SurfaceUserModules>()
            .0
            .push(user.clone());
        // The templates go in when the user module loads (and Bevy's 2D modules are present).
        register_templates_2d(world, spec, user.clone());
    }
    let mut validation = world.get_resource_or_init::<SurfaceValidation>();
    validation.0.retain(|l| l.user != user.id());
    validation.0.push(UserModuleLayout {
        user: user.id(),
        // The name the source writes (`import prism_generated::<name>`), not the module.
        material: crate::dynamic::intern(&def.name),
        file: def.shader.clone(),
        bindings: def.bindings(),
        globals: Vec::new(),
        model: prism_material::ShadingModel::Lit,
    });
}

/// Plugin for [`DynamicSurfaceMaterial2d`]: the asset, the `.mat.ron` loader with `shader:`, the
/// type-erased 2D path of `prism_bevy_compat` and definition registration. Add it after
/// `DefaultPlugins` (with Bevy's 2D); it pulls in `PrismMaterialPlugin` if missing.
pub struct DynamicSurfaceMaterial2dPlugin;

impl Plugin for DynamicSurfaceMaterial2dPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<DynamicMaterial2d>();
        if !app.is_plugin_added::<prism_material::PrismMaterialPlugin>() {
            app.add_plugins(prism_material::PrismMaterialPlugin);
        }
        let log = app.world_mut().get_resource_or_init::<LoadLog>().clone();
        app.init_asset::<DynamicSurfaceMaterial2d>()
            .init_resource::<DynamicDefs2d>()
            .register_asset_loader(DynamicMat2dLoader(Some(log)))
            .add_plugins(ErasedSurface2dPlugin::<
                DynamicSurfaceMaterial2d,
                DynamicMaterial2d,
            >::default())
            .init_resource::<crate::dyn_user::DerivedUserModules>()
            .add_systems(
                PostUpdate,
                (
                    sync_defs::<DynamicSurfaceMaterial2d>
                        .before(bevy::asset::AssetEventSystems)
                        .run_if(resource_changed::<Assets<DynamicSurfaceMaterial2d>>),
                    crate::dyn_user::sync_derived_user_modules
                        .after(prism_shader::ShaderGateSystems)
                        .before(prism_material::plugin::flush_pending_templates),
                ),
            );
        crate::hot::track_material::<DynamicSurfaceMaterial2d>(app);
        // Debug (prism-0cz.42): toggling it re-specializes the dynamic 2D materials too.
        prism_debug::register_touch(
            app,
            prism_material::plugin::touch_materials_of::<DynamicSurfaceMaterial2d>,
        );
    }
}

/// `.mat.ron` loader with `shader:` for [`DynamicSurfaceMaterial2d`] (no extension; picked by
/// the requested type, like the 3D one).
#[derive(TypePath, Default)]
pub struct DynamicMat2dLoader(pub Option<LoadLog>);

impl AssetLoader for DynamicMat2dLoader {
    type Asset = DynamicSurfaceMaterial2d;
    type Settings = ();
    type Error = MatError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        ctx: &mut LoadContext<'_>,
    ) -> Result<DynamicSurfaceMaterial2d, MatError> {
        let path = ctx.path().clone_owned();
        let mut bytes = Vec::new();
        reader
            .read_to_end(&mut bytes)
            .await
            .map_err(|e| MatError::Io {
                file: path.to_string(),
                message: e.to_string(),
            })?;
        let src = String::from_utf8(bytes).map_err(|e| MatError::Io {
            file: path.to_string(),
            message: e.to_string(),
        })?;
        if let Some(log) = &self.0 {
            log.push(&path, &src);
        }
        let chain = chain::read_chain(ctx, path, src).await?;
        build_dynamic_for(&chain, &mut |p| ctx.load(p), MaterialKind::Mesh2d)
            .map(DynamicSurfaceMaterial2d)
    }
}
