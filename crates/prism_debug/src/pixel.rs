//! Inspetor de pixel (`docs/phase-4-design.md` §4.3): os registros dos fragmentos do pixel
//! escolhido, decodificados do buffer de debug, e a escolha do visível pela profundidade.

use bevy::math::{UVec2, Vec2, Vec3, Vec4};
use bevy::prelude::Entity;

use crate::layout::{RECORD_WATCH, record};
use crate::watch::{WatchValue, decode_watch};

/// `SurfaceInput` lido de um fragmento (contrato `surface@1`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurfaceInputValues {
    /// Posição no mundo.
    pub world_position: Vec3,
    /// Normal geométrica (mundo).
    pub world_normal: Vec3,
    /// Tangente (mundo, `w` = sinal).
    pub world_tangent: Vec4,
    /// UV 0.
    pub uv: Vec2,
    /// UV 1.
    pub uv_b: Vec2,
    /// Cor de vértice.
    pub color: Vec4,
    /// Do fragmento para a câmera.
    pub view_dir: Vec3,
    /// `[0,1]` no viewport.
    pub screen_uv: Vec2,
    /// `@builtin(position)`.
    pub frag_coord: Vec4,
    /// Face da frente.
    pub is_front_facing: bool,
    /// Instância do usuário (`GpuInstances`: a lâmina; mesh comum: 0).
    pub instance_index: u32,
    /// `MeshTag` (ou slot do `#[instance]`).
    pub tag: u32,
    /// `globals.time`.
    pub time: f32,
}

/// `Surface` devolvido pelo `surface()` do material.
#[derive(Clone, Debug, Default, PartialEq)]
#[allow(missing_docs)]
pub struct SurfaceValues {
    pub base_color: Vec3,
    pub alpha: f32,
    pub metallic: f32,
    pub roughness: f32,
    pub reflectance: f32,
    pub normal: Vec3,
    pub normal_space: u32,
    pub emissive: Vec3,
    pub occlusion: f32,
    pub clearcoat: f32,
    pub clearcoat_roughness: f32,
    pub anisotropy: f32,
    pub anisotropy_dir: Vec2,
    pub transmission: f32,
    pub thickness: f32,
    pub ior: f32,
    pub subsurface: f32,
    pub custom: Vec4,
}

impl SurfaceValues {
    /// Nomes dos campos com NaN/Inf (pelos bits do expoente, como no shader).
    pub fn bad_fields(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        let mut check = |name, v: &[f32]| {
            if v.iter().any(|x| is_bad(*x)) {
                out.push(name);
            }
        };
        check("base_color", &self.base_color.to_array());
        check("alpha", &[self.alpha]);
        check("metallic", &[self.metallic]);
        check("roughness", &[self.roughness]);
        check("reflectance", &[self.reflectance]);
        check("normal", &self.normal.to_array());
        check("emissive", &self.emissive.to_array());
        check("occlusion", &[self.occlusion]);
        check("clearcoat", &[self.clearcoat]);
        check("clearcoat_roughness", &[self.clearcoat_roughness]);
        check("anisotropy", &[self.anisotropy]);
        check("anisotropy_dir", &self.anisotropy_dir.to_array());
        check("transmission", &[self.transmission]);
        check("thickness", &[self.thickness]);
        check("ior", &[self.ior]);
        check("subsurface", &[self.subsurface]);
        check("custom", &self.custom.to_array());
        out
    }
}

/// NaN ou ±Inf, pelos bits do expoente (o mesmo teste do `debug::is_bad_f32`).
pub fn is_bad(x: f32) -> bool {
    x.to_bits() & 0x7f80_0000 == 0x7f80_0000
}

/// Pass em que o fragmento foi registrado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordPass {
    /// Main pass (forward, OIT).
    Forward,
    /// G-buffer do deferred: a iluminação sai no pass de luz do Bevy (`lit = n/d`).
    Deferred,
}

/// Um fragmento do pixel escolhido.
#[derive(Clone, Debug, PartialEq)]
pub struct PixelRecord {
    /// Id do material (hash do nome; [`crate::DebugMaterialNames`] dá o nome).
    pub material: u32,
    /// Nome do material, se registrado.
    pub material_name: Option<String>,
    /// Id da variante (hash da chave do pipeline).
    pub variant: u32,
    /// Pass.
    pub pass: RecordPass,
    /// `false`: o fragmento foi descartado (alpha mask) depois do `surface()`.
    pub complete: bool,
    /// `@builtin(position)` (z = profundidade, Z invertido: maior = mais perto).
    pub frag_coord: Vec4,
    /// Entrada do `surface()`.
    pub input: SurfaceInputValues,
    /// Saída do `surface()`.
    pub surface: SurfaceValues,
    /// Normal final usada na luz (`PbrInput.N`).
    pub n: Vec3,
    /// `PbrInput.V`.
    pub v: Vec3,
    /// Oclusão difusa (`Surface.occlusion` com SSAO).
    pub diffuse_occlusion: Vec3,
    /// Cor iluminada antes do pós-processamento; `None` no deferred.
    pub lit: Option<Vec4>,
    /// Cor final do fragmento (no deferred, `None`: vai para o G-buffer).
    pub out: Option<Vec4>,
    /// Valores de `debug::watch_*` deste fragmento.
    pub watch: Vec<(u32, WatchValue)>,
}

/// Relatório do inspetor de pixel (um frame).
#[derive(Clone, Debug, PartialEq)]
pub struct PixelReport {
    /// Câmera escolhida.
    pub camera: Entity,
    /// Pixel (físico, no alvo da câmera).
    pub pos: UVec2,
    /// Frame do main world que pediu a leitura.
    pub frame: u32,
    /// Fragmentos que caíram no pixel (pode passar de [`crate::layout::RECORDS`]).
    pub fragments: u32,
    /// Registros, ordenados do mais perto para o mais longe.
    pub records: Vec<PixelRecord>,
    /// Índice (em `records`) do fragmento visível: o opaco completo de maior z.
    pub visible: Option<usize>,
}

impl PixelReport {
    /// O registro visível.
    pub fn visible_record(&self) -> Option<&PixelRecord> {
        self.visible.and_then(|i| self.records.get(i))
    }
}

fn f(w: &[u32], i: usize) -> f32 {
    f32::from_bits(w[i])
}
fn v2(w: &[u32], i: usize) -> Vec2 {
    Vec2::new(f(w, i), f(w, i + 1))
}
fn v3(w: &[u32], i: usize) -> Vec3 {
    Vec3::new(f(w, i), f(w, i + 1), f(w, i + 2))
}
fn v4(w: &[u32], i: usize) -> Vec4 {
    Vec4::new(f(w, i), f(w, i + 1), f(w, i + 2), f(w, i + 3))
}

/// Decodifica um registro (`w` = as palavras do registro). `None` se vazio.
pub fn decode_record(w: &[u32], names: &crate::DebugMaterialNames) -> Option<PixelRecord> {
    let state = w[record::STATE];
    if state == 0 {
        return None;
    }
    let i = record::INPUT;
    let s = record::SURFACE;
    let flags = w[record::FLAGS];
    let deferred = w[record::PASS] == 1;
    let complete = state == 2;
    let lit_valid = complete && flags & 2 != 0;
    Some(PixelRecord {
        material: w[record::MATERIAL],
        material_name: names.get(w[record::MATERIAL]).map(str::to_string),
        variant: w[record::VARIANT],
        pass: if deferred {
            RecordPass::Deferred
        } else {
            RecordPass::Forward
        },
        complete,
        frag_coord: v4(w, record::FRAG_COORD),
        input: SurfaceInputValues {
            world_position: v3(w, i),
            world_normal: v3(w, i + 3),
            world_tangent: v4(w, i + 6),
            uv: v2(w, i + 10),
            uv_b: v2(w, i + 12),
            color: v4(w, i + 14),
            view_dir: v3(w, i + 18),
            screen_uv: v2(w, i + 21),
            frag_coord: v4(w, i + 23),
            is_front_facing: w[i + 27] != 0,
            instance_index: w[i + 28],
            tag: w[i + 29],
            time: f(w, i + 30),
        },
        surface: SurfaceValues {
            base_color: v3(w, s),
            alpha: f(w, s + 3),
            metallic: f(w, s + 4),
            roughness: f(w, s + 5),
            reflectance: f(w, s + 6),
            normal: v3(w, s + 7),
            normal_space: w[s + 10],
            emissive: v3(w, s + 11),
            occlusion: f(w, s + 14),
            clearcoat: f(w, s + 15),
            clearcoat_roughness: f(w, s + 16),
            anisotropy: f(w, s + 17),
            anisotropy_dir: v2(w, s + 18),
            transmission: f(w, s + 20),
            thickness: f(w, s + 21),
            ior: f(w, s + 22),
            subsurface: f(w, s + 23),
            custom: v4(w, s + 24),
        },
        n: v3(w, record::N),
        v: v3(w, record::V),
        diffuse_occlusion: v3(w, record::DIFFUSE_OCCLUSION),
        lit: lit_valid.then(|| v4(w, record::LIT)),
        out: (complete && !deferred).then(|| v4(w, record::OUT)),
        watch: decode_watch(&w[RECORD_WATCH..]),
    })
}

/// Ordena do mais perto (maior z, Z invertido) para o mais longe e escolhe o visível: o primeiro
/// completo e opaco (`alpha >= 1`, ou deferred). Transparentes ficam na lista, na ordem.
pub fn pick_visible(records: &mut [PixelRecord]) -> Option<usize> {
    records.sort_by(|a, b| b.frag_coord.z.total_cmp(&a.frag_coord.z));
    records
        .iter()
        .position(|r| r.complete && (r.surface.alpha >= 1.0 || r.pass == RecordPass::Deferred))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(z: f32, alpha: f32, complete: bool) -> PixelRecord {
        PixelRecord {
            material: 1,
            material_name: None,
            variant: 0,
            pass: RecordPass::Forward,
            complete,
            frag_coord: Vec4::new(0.5, 0.5, z, 1.0),
            input: Default::default(),
            surface: SurfaceValues {
                alpha,
                ..Default::default()
            },
            n: Vec3::ZERO,
            v: Vec3::ZERO,
            diffuse_occlusion: Vec3::ZERO,
            lit: None,
            out: None,
            watch: Vec::new(),
        }
    }

    #[test]
    fn visible_is_the_nearest_complete_opaque() {
        let mut r = vec![
            rec(0.02, 1.0, true),
            rec(0.05, 0.5, true),
            rec(0.04, 1.0, true),
            rec(0.06, 1.0, false),
        ];
        let v = pick_visible(&mut r).unwrap();
        assert_eq!(r[0].frag_coord.z, 0.06);
        assert_eq!(r[v].frag_coord.z, 0.04);
    }

    #[test]
    fn bad_bits() {
        assert!(is_bad(f32::NAN) && is_bad(f32::INFINITY) && is_bad(f32::NEG_INFINITY));
        assert!(!is_bad(f32::MAX) && !is_bad(0.0) && !is_bad(-1.0e-40));
        let s = SurfaceValues {
            roughness: f32::NAN,
            emissive: Vec3::new(0.0, f32::INFINITY, 0.0),
            ..Default::default()
        };
        assert_eq!(s.bad_fields(), ["roughness", "emissive"]);
    }
}
