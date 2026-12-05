//! The node library seam: signatures of the WESL functions a `Call` node may name.
//!
//! In G1 the table is explicit and covers what the samples and the tests use; session G2 replaces
//! its source with the `/// @node` scanner and the `.nodes.ron` sidecars and adds every function
//! of the libraries. The compiler only ever asks [`NodeLibrary::get`], so nothing else changes.
//! A test in `prism_asset` checks every entry of [`NodeLibrary::builtin`] against the real WESL
//! source (names, order and types of the parameters), so the table cannot drift from the library.

use std::collections::BTreeMap;

use crate::lit::Lit;
use crate::ty::{Dim, Ty};

/// Where a node may be used (the chain's stage must allow it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageReq {
    /// Any chain.
    Any,
    /// Fragment only (`textureSample`, derivatives).
    Fragment,
    /// Vertex only.
    Vertex,
}

/// What the contract must provide for a node (§3.4), collected into
/// [`Compiled::requirements`](crate::Compiled).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Requirement {
    /// `reads(depth)`, `reads(normal)`, `reads(color)`.
    Reads(String),
    /// `feature(clearcoat)`.
    Feature(String),
}

/// An input port of a library function. A texture port stands for two WESL parameters (the
/// texture and its sampler).
#[derive(Clone, Debug, PartialEq)]
pub struct CallIn {
    /// The port name (the WESL parameter name).
    pub name: String,
    /// The type.
    pub ty: Ty,
    /// What an unconnected port uses; `None` makes the port required.
    pub default: Option<Lit>,
}

/// An output port: the whole return value, or one member of it.
#[derive(Clone, Debug, PartialEq)]
pub struct CallOut {
    /// The port name.
    pub name: String,
    /// The type.
    pub ty: Ty,
    /// The member read from the return value (`x`, `f1`); `None` for the whole value.
    pub member: Option<String>,
}

/// The signature of one library function.
#[derive(Clone, Debug, PartialEq)]
pub struct CallSig {
    /// The WESL path (`bevy_prism::noise::fbm3`).
    pub path: String,
    /// Input ports, in parameter order.
    pub inputs: Vec<CallIn>,
    /// Output ports.
    pub outputs: Vec<CallOut>,
    /// Where it may be used.
    pub stage: StageReq,
    /// What the contract must provide.
    pub requires: Vec<Requirement>,
}

impl CallSig {
    /// The module (`bevy_prism::noise`) and the function (`fbm3`) of the path.
    pub fn split_path(&self) -> Option<(&str, &str)> {
        self.path.rsplit_once("::")
    }
}

/// The signatures `Call` nodes may name.
#[derive(Clone, Debug, Default)]
pub struct NodeLibrary {
    sigs: BTreeMap<String, CallSig>,
}

impl NodeLibrary {
    /// An empty library: every `Call` is an unknown node.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Adds (or replaces) a signature. The seam of the G2 scanner.
    pub fn insert(&mut self, sig: CallSig) {
        self.sigs.insert(sig.path.clone(), sig);
    }

    /// The signature of `path`.
    pub fn get(&self, path: &str) -> Option<&CallSig> {
        self.sigs.get(path)
    }

    /// Every path, sorted.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.sigs.keys().map(String::as_str)
    }

    /// Every signature, sorted by path.
    pub fn iter(&self) -> impl Iterator<Item = &CallSig> {
        self.sigs.values()
    }

    /// The explicit table of G1: noise, uv, color, math and sdf functions of `bevy_prism::*`.
    pub fn builtin() -> Self {
        let mut lib = Self::empty();
        for s in builtin_sigs() {
            lib.insert(s);
        }
        lib
    }
}

/// `(name, type, default)`.
type In = (&'static str, Ty, Option<Lit>);

fn sig(path: &str, inputs: &[In], out: Ty, stage: StageReq) -> CallSig {
    CallSig {
        path: path.to_string(),
        inputs: inputs
            .iter()
            .map(|(n, t, d)| CallIn {
                name: (*n).to_string(),
                ty: *t,
                default: d.clone(),
            })
            .collect(),
        outputs: vec![CallOut {
            name: "out".into(),
            ty: out,
            member: None,
        }],
        stage,
        requires: Vec::new(),
    }
}

fn req(n: &'static str, t: Ty) -> In {
    (n, t, None)
}

fn def(n: &'static str, t: Ty, d: Lit) -> In {
    (n, t, Some(d))
}

fn builtin_sigs() -> Vec<CallSig> {
    use StageReq::{Any, Fragment};
    let tex = Ty::Texture(Dim::D2);
    let (f, v2, v3, v4) = (Ty::F32, Ty::VEC2, Ty::VEC3, Ty::VEC4);
    let octaves = || {
        [
            def("octaves", Ty::I32, Lit::I32(4)),
            def("lacunarity", f, Lit::F32(2.0)),
            def("gain", f, Lit::F32(0.5)),
        ]
    };
    let mut v = Vec::new();
    // bevy_prism::noise
    for (name, p) in [
        ("value2", v2),
        ("value3", v3),
        ("perlin2", v2),
        ("perlin3", v3),
        ("perlin4", v4),
        ("simplex2", v2),
        ("simplex3", v3),
        ("simplex4", v4),
    ] {
        v.push(sig(
            &format!("bevy_prism::noise::{name}"),
            &[req("p", p)],
            f,
            Any,
        ));
    }
    for (name, p) in [("worley2", v2), ("worley3", v3)] {
        let mut s = sig(
            &format!("bevy_prism::noise::{name}"),
            &[req("p", p)],
            v2,
            Any,
        );
        s.outputs = vec![
            CallOut {
                name: "f1".into(),
                ty: f,
                member: Some("x".into()),
            },
            CallOut {
                name: "f2".into(),
                ty: f,
                member: Some("y".into()),
            },
        ];
        v.push(s);
    }
    for (name, p) in [("fbm2", v2), ("fbm3", v3), ("ridged2", v2), ("ridged3", v3)] {
        let mut ins = vec![req("p", p)];
        ins.extend(octaves());
        v.push(sig(&format!("bevy_prism::noise::{name}"), &ins, f, Any));
    }
    v.push(sig("bevy_prism::noise::curl2", &[req("p", v2)], v2, Any));
    v.push(sig("bevy_prism::noise::curl3", &[req("p", v3)], v3, Any));
    v.push(sig(
        "bevy_prism::noise::domain_warp2",
        &[req("p", v2), def("amount", f, Lit::F32(0.1))],
        v2,
        Any,
    ));
    // bevy_prism::uv
    let sharp = || def("sharpness", f, Lit::F32(4.0));
    v.push(sig(
        "bevy_prism::uv::triplanar_sample",
        &[req("t", tex), req("p", v3), req("n", v3), sharp()],
        v4,
        Fragment,
    ));
    v.push(sig(
        "bevy_prism::uv::triplanar_sample_level",
        &[
            req("t", tex),
            req("p", v3),
            req("n", v3),
            sharp(),
            req("level", f),
        ],
        v4,
        Any,
    ));
    v.push(sig(
        "bevy_prism::uv::triplanar_normal",
        &[req("t", tex), req("p", v3), req("n", v3), sharp()],
        v3,
        Fragment,
    ));
    v.push(sig(
        "bevy_prism::uv::triplanar_weights",
        &[req("n", v3), sharp()],
        v3,
        Any,
    ));
    v.push(sig(
        "bevy_prism::uv::polar",
        &[req("uv", v2), def("center", v2, Lit::Vec(vec![0.5, 0.5]))],
        v2,
        Any,
    ));
    v.push(sig(
        "bevy_prism::uv::rotate_uv",
        &[
            req("uv", v2),
            def("center", v2, Lit::Vec(vec![0.5, 0.5])),
            req("angle", f),
        ],
        v2,
        Any,
    ));
    v.push(sig(
        "bevy_prism::uv::tile_uv",
        &[req("uv", v2), def("tiles", v2, Lit::Vec(vec![2.0, 2.0]))],
        v2,
        Any,
    ));
    // bevy_prism::color
    for name in [
        "srgb_to_linear",
        "linear_to_srgb",
        "linear_to_oklab",
        "oklab_to_linear",
    ] {
        v.push(sig(
            &format!("bevy_prism::color::{name}"),
            &[req("c", v3)],
            v3,
            Any,
        ));
    }
    v.push(sig(
        "bevy_prism::color::rgb_to_hsv",
        &[req("c", v3)],
        v3,
        Any,
    ));
    v.push(sig(
        "bevy_prism::color::hsv_to_rgb",
        &[req("hsv", v3)],
        v3,
        Any,
    ));
    v.push(sig("bevy_prism::color::luminance", &[req("c", v3)], f, Any));
    v.push(sig(
        "bevy_prism::color::blackbody",
        &[def("kelvin", f, Lit::F32(6500.0))],
        v3,
        Any,
    ));
    // bevy_prism::math
    v.push(sig(
        "bevy_prism::math::remap",
        &[
            req("x", f),
            def("a0", f, Lit::F32(0.0)),
            def("a1", f, Lit::F32(1.0)),
            def("b0", f, Lit::F32(0.0)),
            def("b1", f, Lit::F32(1.0)),
        ],
        f,
        Any,
    ));
    v.push(sig(
        "bevy_prism::math::remap01",
        &[
            req("x", f),
            def("a0", f, Lit::F32(0.0)),
            def("a1", f, Lit::F32(1.0)),
        ],
        f,
        Any,
    ));
    v.push(sig(
        "bevy_prism::math::inverse_lerp",
        &[
            def("a", f, Lit::F32(0.0)),
            def("b", f, Lit::F32(1.0)),
            req("x", f),
        ],
        f,
        Any,
    ));
    v.push(sig(
        "bevy_prism::math::smootherstep",
        &[
            def("e0", f, Lit::F32(0.0)),
            def("e1", f, Lit::F32(1.0)),
            req("x", f),
        ],
        f,
        Any,
    ));
    v.push(sig(
        "bevy_prism::math::rotate2",
        &[req("p", v2), req("a", f)],
        v2,
        Any,
    ));
    for name in ["rotate_x", "rotate_y", "rotate_z"] {
        v.push(sig(
            &format!("bevy_prism::math::{name}"),
            &[req("p", v3), req("a", f)],
            v3,
            Any,
        ));
    }
    // bevy_prism::sdf
    v.push(sig(
        "bevy_prism::sdf::sd_circle",
        &[req("p", v2), def("r", f, Lit::F32(0.5))],
        f,
        Any,
    ));
    v.push(sig(
        "bevy_prism::sdf::sd_box2",
        &[req("p", v2), def("b", v2, Lit::Vec(vec![0.5, 0.5]))],
        f,
        Any,
    ));
    v.push(sig(
        "bevy_prism::sdf::sd_sphere",
        &[req("p", v3), def("r", f, Lit::F32(0.5))],
        f,
        Any,
    ));
    v.push(sig(
        "bevy_prism::sdf::sd_box",
        &[req("p", v3), def("b", v3, Lit::Vec(vec![0.5, 0.5, 0.5]))],
        f,
        Any,
    ));
    for name in ["op_union", "op_subtract", "op_intersect"] {
        v.push(sig(
            &format!("bevy_prism::sdf::{name}"),
            &[req("a", f), req("b", f)],
            f,
            Any,
        ));
    }
    v.push(sig(
        "bevy_prism::sdf::op_smooth_union",
        &[req("a", f), req("b", f), def("k", f, Lit::F32(0.1))],
        f,
        Any,
    ));
    // bevy_prism::random
    v.push(sig("bevy_prism::random::hash21", &[req("p", v2)], f, Any));
    v.push(sig("bevy_prism::random::hash22", &[req("p", v2)], v2, Any));
    v.push(sig("bevy_prism::random::hash33", &[req("p", v3)], v3, Any));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_samples_functions_are_there() {
        let lib = NodeLibrary::builtin();
        let fbm = lib.get("bevy_prism::noise::fbm3").unwrap();
        assert_eq!(fbm.inputs.len(), 4);
        assert_eq!(fbm.inputs[1].default, Some(Lit::I32(4)));
        let tri = lib.get("bevy_prism::uv::triplanar_sample").unwrap();
        assert_eq!(tri.inputs[0].ty, Ty::Texture(Dim::D2));
        assert_eq!(tri.stage, StageReq::Fragment);
        assert_eq!(
            tri.split_path(),
            Some(("bevy_prism::uv", "triplanar_sample"))
        );
        let w = lib.get("bevy_prism::noise::worley2").unwrap();
        assert_eq!(w.outputs[1].member.as_deref(), Some("y"));
        assert!(lib.get("bevy_prism::noise::nope").is_none());
    }
}
