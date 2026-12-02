//! `LayoutDesc::attributes` (where each field of a layout sits in the hot and cold buffers) agrees
//! with the layout the derive generates: tools that read particles by word (the picker, the NaN
//! check) rely on it. No GPU.

use bevy::prelude::*;
use prism_particles::prelude::*;

/// Every kind of cold field: roles, custom scalars and vectors of each size, and a renderer role
/// in the middle.
#[derive(ParticleLayout, Clone, Copy, Debug, PartialEq)]
struct Mixed {
    #[particle(position)]
    pos: Vec3,
    #[particle(velocity)]
    vel: Vec3,
    #[particle(age)]
    age: f32,
    #[particle(lifetime)]
    life: f32,
    #[particle(color)]
    color: Vec4,
    #[particle(size)]
    size: f32,
    heat: f32,
    jitter: Vec2,
    #[particle(axis)]
    axis: Vec3,
    tag: u32,
    #[particle(cold)]
    spin_rate: f32,
    tint: Vec4,
    #[particle(rotation)]
    rotation: f32,
    pair: Vec2,
}

fn words<T: bytemuck::Pod>(v: &T) -> Vec<u32> {
    bytemuck::cast_slice(bytemuck::bytes_of(v)).to_vec()
}

#[test]
fn attributes_point_at_the_words_the_derive_generates() {
    let p = Mixed {
        pos: Vec3::new(1.0, 2.0, 3.0),
        vel: Vec3::new(4.0, 5.0, 6.0),
        age: 7.0,
        life: 8.0,
        color: Vec4::new(9.0, 10.0, 11.0, 12.0),
        size: 13.0,
        heat: 14.0,
        jitter: Vec2::new(15.0, 16.0),
        axis: Vec3::new(17.0, 18.0, 19.0),
        tag: 20,
        spin_rate: 21.0,
        tint: Vec4::new(22.0, 23.0, 24.0, 25.0),
        rotation: 26.0,
        pair: Vec2::new(27.0, 28.0),
    };
    let (core, cold) = p.to_gpu();
    let (hot_words, cold_words) = (words(&core), words(&cold));
    let attrs = Mixed::desc().attributes();
    assert_eq!(attrs.len(), 14, "every field has a place: {attrs:#?}");
    let want = |a: &str| -> Vec<u32> {
        match a {
            "pos" => vec![1.0f32, 2.0, 3.0],
            "vel" => vec![4.0, 5.0, 6.0],
            "age" => vec![7.0],
            "life" => vec![8.0],
            "color" => vec![9.0, 10.0, 11.0, 12.0],
            "size" => vec![13.0],
            "heat" => vec![14.0],
            "jitter" => vec![15.0, 16.0],
            "axis" => vec![17.0, 18.0, 19.0],
            "spin_rate" => vec![21.0],
            "tint" => vec![22.0, 23.0, 24.0, 25.0],
            "rotation" => vec![26.0],
            "pair" => vec![27.0, 28.0],
            other => panic!("{other}"),
        }
        .into_iter()
        .map(f32::to_bits)
        .collect()
    };
    for a in &attrs {
        let src = if a.hot { &hot_words } else { &cold_words };
        let got = &src[a.word as usize..(a.word + a.words) as usize];
        if a.name == "tag" {
            assert_eq!(got, [20], "tag is a u32 and not a float: {a:?}");
            assert!(!a.float);
        } else {
            assert_eq!(got, want(&a.name).as_slice(), "{a:?}");
            assert!(a.float, "{a:?}");
        }
    }
    // The renderer role the derive located with `offset_of!` is where the table says.
    let axis = attrs.iter().find(|a| a.name == "axis").unwrap();
    assert_eq!(Mixed::desc().role_offsets().axis, axis.word);
}

#[test]
fn the_standard_layout_has_its_fixed_places() {
    let attrs = StdParticle::desc().attributes();
    let at = |n: &str| {
        attrs
            .iter()
            .find(|a| a.name == n)
            .map(|a| (a.hot, a.word, a.words))
    };
    assert_eq!(at("pos"), Some((true, 0, 3)));
    assert_eq!(at("vel"), Some((true, 4, 3)));
    assert_eq!(at("color"), Some((false, 0, 4)));
    assert_eq!(at("size"), Some((false, 4, 1)));
    assert_eq!(at("rotation"), Some((false, 5, 1)));
    assert_eq!(at("custom"), Some((false, 8, 4)));
}
