//! glTF material remapping (prism-sjr.4, `docs/phase-4-design.md` §2.7).
//!
//! `models/rocks.glb` is generated here ([`rocks_glb`]) and written to the in-memory asset
//! source: 3 spheres with the materials `rock_a` (texture `textures/moss.png`), `rock_b`
//! (`textures/moss_b.png`) and `grass` (color, with `extras: { "prism_material": .. }`).
//!
//! - `gltf_remap_by_name`: `rock*` → `Rock` from `materials/rock.mat.ron` with `moss` taken from
//!   the glTF base texture; `grass` stays a `StandardMaterial`. Golden against the same scene
//!   built in code (`Exact`) and an on-disk golden; the control without the rule differs.
//! - `gltf_remap_extras`: the extras rule swaps only `grass` (for a `Pebble` from a file).
//! - `gltf_map_file_reload`: rules in `gltf_material_map.ron`; changing the file reapplies them.
//! - `rocks_glb_versioned` (prism-sjr.26, no GPU): the `material_lab` demo's
//!   `crates/bevy_prism/assets/models/rocks.glb` is this generator's output, byte for byte, and
//!   the textures it references (`textures/moss*.png`) are this crate's.
//!   `PRISM_UPDATE_GOLDEN=1` rewrites the files.
//!
//!   cargo test -p prism_asset --test gltf_remap

mod common;

use bevy::gltf::{GltfAssetLabel, GltfMaterial};
use bevy::prelude::*;
use common::{Pebble, Rock};
use prism_asset::gltf::{GltfRemap, GltfRemapAppExt, GltfRemapped, GltfTex, MaterialRef};
use prism_test::{
    GpuTestConfig, GpuTestContext, HotAssets, PreviewScene, PreviewSettings, Rgba8Image, Tolerance,
};

const POSITIONS: [[f32; 3]; 3] = [[-1.5, 0.6, 0.0], [0.0, 0.6, 0.6], [1.5, 0.6, 0.0]];

/// A UV sphere of radius 0.6: (positions, normals, uvs, indices).
type SphereData = (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u16>);

fn sphere() -> SphereData {
    let (lat, lon) = (16u16, 24u16);
    let (mut p, mut n, mut uv, mut idx) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for i in 0..=lat {
        let v = i as f32 / lat as f32;
        let th = v * std::f32::consts::PI;
        for j in 0..=lon {
            let u = j as f32 / lon as f32;
            let ph = u * std::f32::consts::TAU;
            let d = [th.sin() * ph.cos(), th.cos(), th.sin() * ph.sin()];
            n.push(d);
            p.push([d[0] * 0.6, d[1] * 0.6, d[2] * 0.6]);
            uv.push([u, v]);
        }
    }
    let w = lon + 1;
    for i in 0..lat {
        for j in 0..lon {
            let a = i * w + j;
            let b = a + w;
            idx.extend_from_slice(&[a, a + 1, b, a + 1, b + 1, b]);
        }
    }
    (p, n, uv, idx)
}

/// `models/rocks.glb` (binary glTF): 3 nodes, one per material.
fn rocks_glb() -> Vec<u8> {
    let (p, n, uv, idx) = sphere();
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut push = |bytes: &[u8], target: u32, bin: &mut Vec<u8>| {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        views.push(format!(
            r#"{{"buffer":0,"byteOffset":{},"byteLength":{},"target":{target}}}"#,
            bin.len(),
            bytes.len()
        ));
        bin.extend_from_slice(bytes);
    };
    push(bytemuck::cast_slice(&p), 34962, &mut bin);
    push(bytemuck::cast_slice(&n), 34962, &mut bin);
    push(bytemuck::cast_slice(&uv), 34962, &mut bin);
    push(bytemuck::cast_slice(&idx), 34963, &mut bin);
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let accessors = format!(
        r#"[{{"bufferView":0,"componentType":5126,"count":{v},"type":"VEC3","min":[-0.6,-0.6,-0.6],"max":[0.6,0.6,0.6]}},
            {{"bufferView":1,"componentType":5126,"count":{v},"type":"VEC3"}},
            {{"bufferView":2,"componentType":5126,"count":{v},"type":"VEC2"}},
            {{"bufferView":3,"componentType":5123,"count":{i},"type":"SCALAR"}}]"#,
        v = p.len(),
        i = idx.len()
    );
    let prim = |m: u32| {
        format!(
            r#"{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":{m}}}]}}"#
        )
    };
    let node = |m: u32, t: [f32; 3]| {
        format!(
            r#"{{"mesh":{m},"translation":[{},{},{}]}}"#,
            t[0], t[1], t[2]
        )
    };
    let json = format!(
        r#"{{
  "asset":{{"version":"2.0"}},
  "scene":0,
  "scenes":[{{"nodes":[0,1,2]}}],
  "nodes":[{},{},{}],
  "meshes":[{},{},{}],
  "materials":[
    {{"name":"rock_a","pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}},"metallicFactor":0.0}}}},
    {{"name":"rock_b","pbrMetallicRoughness":{{"baseColorTexture":{{"index":1}},"metallicFactor":0.0}}}},
    {{"name":"grass","pbrMetallicRoughness":{{"baseColorFactor":[0.2,0.6,0.2,1.0],"metallicFactor":0.0}},
      "extras":{{"prism_material":"materials/grass_pebble.mat.ron"}}}}
  ],
  "textures":[{{"source":0,"sampler":0}},{{"source":1,"sampler":0}}],
  "images":[{{"uri":"../textures/moss.png"}},{{"uri":"../textures/moss_b.png"}}],
  "samplers":[{{"magFilter":9728,"minFilter":9728,"wrapS":10497,"wrapT":10497}}],
  "buffers":[{{"byteLength":{}}}],
  "bufferViews":[{}],
  "accessors":{accessors}
}}"#,
        node(0, POSITIONS[0]),
        node(1, POSITIONS[1]),
        node(2, POSITIONS[2]),
        prim(0),
        prim(1),
        prim(2),
        bin.len(),
        views.join(",")
    );
    let mut json = json.into_bytes();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    out
}

const GRASS_PEBBLE: &str = "( type: \"pebble\", params: ( tint: Rgba(0.1, 0.8, 0.1, 1.0) ) )\n";

fn hot(name: &str, remap: Option<GltfRemap>) -> Option<(GpuTestContext, HotAssets)> {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP {name} (no GPU adapter)");
        return None;
    };
    let fs = gpu.hot_assets().expect("hot_reload").clone();
    fs.write_bytes("models/rocks.glb", rocks_glb());
    fs.write("materials/grass_pebble.mat.ron", GRASS_PEBBLE);
    fs.write(
        "gltf_material_map.ron",
        "( rules: [ ( name: \"rock*\", material: \"materials/rock.mat.ron\", textures: ( moss: \
         BaseColor ) ) ] )\n",
    );
    common::setup(gpu.app());
    if let Some(r) = remap {
        gpu.app().add_gltf_material_remap(r);
    }
    Some((gpu, fs))
}

fn rock_rule() -> GltfRemap {
    GltfRemap::new().by_name(
        "rock*",
        MaterialRef::of::<Rock>("materials/rock.mat.ron")
            .texture_from_gltf("moss", GltfTex::BaseColor),
    )
}

/// `(glTF material name, entity material)` for each glTF entity, sorted by name.
fn remapped(gpu: &mut GpuTestContext) -> Vec<(String, &'static str)> {
    let w = gpu.world_mut();
    let mut v: Vec<(String, &'static str)> = w
        .query::<(
            &bevy::gltf::GltfMaterialName,
            Has<GltfRemapped>,
            Has<MeshMaterial3d<Rock>>,
            Has<MeshMaterial3d<Pebble>>,
            Has<MeshMaterial3d<StandardMaterial>>,
        )>()
        .iter(w)
        .map(|(n, r, rock, pebble, std)| {
            let kind = match (r, rock, pebble, std) {
                (true, true, false, false) => "Rock",
                (true, false, true, false) => "Pebble",
                (false, false, false, true) => "std",
                _ => "inconsistent",
            };
            (n.0.clone(), kind)
        })
        .collect();
    v.sort();
    v
}

fn st(v: [(&str, &'static str); 3]) -> Vec<(String, &'static str)> {
    v.iter().map(|(a, b)| (a.to_string(), *b)).collect()
}

/// Waits for the glTF scene and the remaps (`want` remapped entities and the rest without a rule).
fn wait_remap(gpu: &mut GpuTestContext, want: usize) {
    gpu.update_until("the glTF remap", 600, |w| {
        let total = w.query::<&bevy::gltf::GltfMaterialName>().iter(w).count();
        let done = w.query::<&GltfRemapped>().iter(w).count();
        total == 3 && done == want
    });
}

fn scene_root(w: &mut World) {
    let h = w
        .resource::<AssetServer>()
        .load(GltfAssetLabel::Scene(0).from_asset("models/rocks.glb"));
    w.spawn(WorldAssetRoot(h));
}

type Rendered = (GpuTestContext, Rgba8Image, Vec<(String, &'static str)>);

/// Renders the glTF with the `remap` rules (or none); returns the image and the states.
fn render_gltf(name: &str, remap: Option<GltfRemap>, want: usize) -> Option<Rendered> {
    let (mut gpu, _) = hot(name, remap)?;
    let s = gpu.preview_begin(PreviewScene::Floor, &PreviewSettings::default(), |w, _| {
        scene_root(w)
    });
    wait_remap(&mut gpu, want);
    let img = gpu.preview_capture(&s);
    let state = remapped(&mut gpu);
    gpu.preview_end(s);
    Some((gpu, img, state))
}

#[test]
fn gltf_remap_by_name() {
    let Some((mut gpu, img, state)) = render_gltf("gltf_remap_by_name", Some(rock_rule()), 2)
    else {
        return;
    };
    println!("gltf_remap_by_name: {state:?}");
    assert_eq!(
        state,
        st([("grass", "std"), ("rock_a", "Rock"), ("rock_b", "Rock")])
    );

    // The same scene built in code: the glTF meshes, `Rock` with `moss` = the `GltfMaterial` base
    // texture, grass with the glTF's `/std`.
    let want = {
        let server = gpu.world().resource::<AssetServer>().clone();
        let gltf: Handle<bevy::gltf::Gltf> = server.load("models/rocks.glb");
        let id = gltf.id();
        gpu.update_until("the glTF", 600, |w| {
            w.resource::<AssetServer>().is_loaded_with_dependencies(id)
        });
        let (g_materials, g_meshes) = {
            let g = gpu
                .world()
                .resource::<Assets<bevy::gltf::Gltf>>()
                .get(&gltf)
                .unwrap();
            (g.materials.clone(), g.meshes.clone())
        };
        let gm = |i: usize| -> GltfMaterial {
            gpu.world()
                .resource::<Assets<GltfMaterial>>()
                .get(&g_materials[i])
                .unwrap()
                .clone()
        };
        let (ga, gb) = (gm(0), gm(1));
        let rock = |moss: Option<Handle<Image>>| Rock {
            tint: Srgba::new(0.62, 0.58, 0.52, 1.0).into(),
            moss_amount: 0.6,
            uv_scale: Vec2::new(3.0, 2.0),
            moss,
            triplanar: true,
            blend: prism_material::prelude::Blend::Opaque,
        };
        let (ra, rb) = (
            rock(ga.base_color_texture.clone()),
            rock(gb.base_color_texture.clone()),
        );
        let meshes: Vec<Handle<Mesh>> = (0..3)
            .map(|m| {
                let gm: &bevy::gltf::GltfMesh = gpu
                    .world()
                    .resource::<Assets<bevy::gltf::GltfMesh>>()
                    .get(&g_meshes[m])
                    .unwrap();
                gm.primitives[0].mesh.clone()
            })
            .collect();
        let grass: Handle<StandardMaterial> = server.load(format!(
            "models/rocks.glb#{}/std",
            GltfAssetLabel::Material {
                index: 2,
                is_scale_inverted: false
            }
        ));
        let keep = gltf.clone();
        let img = gpu.render_preview_with(
            PreviewScene::Floor,
            &PreviewSettings::default(),
            move |w, _| {
                let (ra, rb) = {
                    let mut a = w.resource_mut::<Assets<Rock>>();
                    (a.add(ra), a.add(rb))
                };
                let at = |i: usize| Transform::from_translation(Vec3::from(POSITIONS[i]));
                w.spawn((Mesh3d(meshes[0].clone()), MeshMaterial3d(ra), at(0)));
                w.spawn((Mesh3d(meshes[1].clone()), MeshMaterial3d(rb), at(1)));
                w.spawn((Mesh3d(meshes[2].clone()), MeshMaterial3d(grass), at(2)));
            },
        );
        drop(keep);
        img
    };
    gpu.assert_images_match(
        "gltf_remap_by_name (glTF × code)",
        &img,
        &want,
        Tolerance::Exact,
    );
    gpu.assert_golden("gltf_remap_by_name", &img, Tolerance::Exact);
    drop(gpu);

    // Control: without the rule, the rocks keep `/std` and the image differs.
    let Some((gpu, control, state)) = render_gltf("gltf_remap_control", None, 0) else {
        return;
    };
    assert_eq!(
        state,
        st([("grass", "std"), ("rock_a", "std"), ("rock_b", "std")])
    );
    gpu.assert_images_differ("gltf without rule × with rule", &control, &img);
}

#[test]
fn gltf_remap_extras() {
    let remap = GltfRemap::new().by_extras("prism_material", MaterialRef::path);
    let Some((_gpu, _img, state)) = render_gltf("gltf_remap_extras", Some(remap), 1) else {
        return;
    };
    println!("gltf_remap_extras: {state:?}");
    assert_eq!(
        state,
        st([("grass", "Pebble"), ("rock_a", "std"), ("rock_b", "std")])
    );
}

#[test]
fn gltf_map_file_reload() {
    let Some((mut gpu, fs)) = hot(
        "gltf_map_file_reload",
        Some(GltfRemap::new().file("gltf_material_map.ron")),
    ) else {
        return;
    };
    let s = gpu.preview_begin(PreviewScene::Floor, &PreviewSettings::default(), |w, _| {
        scene_root(w)
    });
    wait_remap(&mut gpu, 2);
    let both = gpu.preview_capture(&s);
    assert_eq!(
        remapped(&mut gpu),
        st([("grass", "std"), ("rock_a", "Rock"), ("rock_b", "Rock")])
    );
    // Only `rock_a` in the new file: `rock_b` goes back to `/std`.
    fs.modify(
        "gltf_material_map.ron",
        "( rules: [ ( name: \"rock_a\", material: \"materials/rock.mat.ron\", textures: ( moss: \
         BaseColor ) ) ] )\n",
    );
    gpu.update_until("the new rules", 600, |w| {
        w.query::<&GltfRemapped>().iter(w).count() == 1
            && w.query::<&MeshMaterial3d<Rock>>().iter(w).count() == 1
    });
    let one = gpu.preview_capture(&s);
    let state = remapped(&mut gpu);
    println!("gltf_map_file_reload: {state:?}");
    assert_eq!(
        state,
        st([("grass", "std"), ("rock_a", "Rock"), ("rock_b", "std")])
    );
    assert_ne!(both, one, "rock_b went back to StandardMaterial");
    gpu.preview_end(s);
}

/// The `bevy_prism` assets folder (examples).
fn examples_assets() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../bevy_prism/assets")
}

#[test]
fn rocks_glb_versioned() {
    let dir = examples_assets();
    let update = std::env::var(prism_test::golden::UPDATE_GOLDEN_ENV).is_ok_and(|v| v == "1");
    let mine = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let files: Vec<(&str, Vec<u8>)> = vec![
        ("models/rocks.glb", rocks_glb()),
        (
            "textures/moss.png",
            std::fs::read(mine.join("textures/moss.png")).unwrap(),
        ),
        (
            "textures/moss_b.png",
            std::fs::read(mine.join("textures/moss_b.png")).unwrap(),
        ),
    ];
    for (rel, want) in files {
        let path = dir.join(rel);
        if update {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &want).unwrap();
            println!("rocks_glb_versioned: rewrote {}", path.display());
            continue;
        }
        let got = std::fs::read(&path).unwrap_or_else(|e| {
            panic!(
                "{}: {e} (generate with PRISM_UPDATE_GOLDEN=1 cargo test -p prism_asset --test \
                 gltf_remap rocks_glb_versioned)",
                path.display()
            )
        });
        assert!(
            got == want,
            "{} differs from the generator output ({} × {} bytes); rewrite with PRISM_UPDATE_GOLDEN=1",
            path.display(),
            got.len(),
            want.len()
        );
    }
}
