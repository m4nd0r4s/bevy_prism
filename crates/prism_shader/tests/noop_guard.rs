//! The no-op guard (prism-c9z.26): a `Modified` of a generated shader whose text did not change is
//! not seen by the gate or by the render world's extraction, every other event is seen exactly
//! once (no double delivery, nothing from the previous frame again), and a real edit still goes
//! through.

use bevy::asset::{AssetEventSystems, AssetPlugin};
use bevy::prelude::*;
use prism_shader::*;

const TEXT: &str = "fn f() -> f32 { return 1.0; }\n";
const OTHER: &str = "fn f() -> f32 { return 2.0; }\n";

/// What a reader saw, by kind and path.
#[derive(Resource, Default)]
struct Seen(Vec<(&'static str, String)>);

impl Seen {
    fn count(&self, who: &str, kind: &str, path: &str) -> usize {
        self.0
            .iter()
            .filter(|(w, p)| p == path && w.starts_with(&format!("{who}:{kind}")))
            .count()
    }
}

fn probe<const AFTER: bool>(
    mut events: MessageReader<AssetEvent<Shader>>,
    shaders: Res<Assets<Shader>>,
    mut seen: ResMut<Seen>,
) {
    for e in events.read() {
        let (kind, id) = match e {
            AssetEvent::Added { id } => ("added", id),
            AssetEvent::Modified { id } => ("modified", id),
            AssetEvent::LoadedWithDependencies { id } => ("loaded", id),
            _ => continue,
        };
        if let Some(s) = shaders.get(*id) {
            let who = if AFTER { "after" } else { "before" };
            seen.0.push((
                Box::leak(format!("{who}:{kind}").into_boxed_str()),
                s.path.clone(),
            ));
        }
    }
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Shader>()
        .add_plugins(PrismShaderPlugin)
        .init_resource::<Seen>()
        .add_systems(
            PostUpdate,
            (
                probe::<false>
                    .after(AssetEventSystems)
                    .before(drop_noop_shader_events),
                probe::<true>.after(drop_noop_shader_events),
            ),
        );
    app.world_mut()
        .resource_mut::<GeneratedShaders>()
        .flag_extension("pgraph");
    app
}

fn set(app: &mut App, h: &Handle<Shader>, text: &str, path: &str) {
    let mut a = app.world_mut().resource_mut::<Assets<Shader>>();
    *a.get_mut(h).unwrap() = Shader::from_wesl(text.to_string(), path.to_string());
}

#[test]
fn an_unchanged_generated_shader_is_not_seen_again() {
    let mut app = app();
    let (g, w) = {
        let mut a = app.world_mut().resource_mut::<Assets<Shader>>();
        (
            a.add(Shader::from_wesl(TEXT, "materials/g.pgraph")),
            a.add(Shader::from_wesl(TEXT, "materials/w.wesl")),
        )
    };
    app.update();
    app.update();
    let seen = |app: &App| app.world().resource::<Seen>().0.len();
    // Both are added once, to both readers.
    for who in ["before", "after"] {
        assert_eq!(
            app.world()
                .resource::<Seen>()
                .count(who, "added", "materials/g.pgraph"),
            1
        );
        assert_eq!(
            app.world()
                .resource::<Seen>()
                .count(who, "added", "materials/w.wesl"),
            1
        );
    }

    // The same text again: a graph with a moved node, the echo of an own save.
    set(&mut app, &g, TEXT, "materials/g.pgraph");
    // A hand-written shader with the same text is not generated: the guard leaves it alone.
    set(&mut app, &w, TEXT, "materials/w.wesl");
    app.update();
    let s = app.world().resource::<Seen>();
    assert_eq!(
        s.count("before", "modified", "materials/g.pgraph"),
        1,
        "the original event"
    );
    assert_eq!(
        s.count("after", "modified", "materials/g.pgraph"),
        0,
        "dropped"
    );
    assert_eq!(
        s.count("after", "loaded", "materials/g.pgraph"),
        1,
        "a reload finishing"
    );
    assert_eq!(
        s.count("after", "modified", "materials/w.wesl"),
        1,
        "not flagged"
    );
    assert_eq!(app.world().resource::<NoopGuardStats>().dropped, 1);

    // No double delivery: a few frames later nobody has seen anything again.
    let n = seen(&app);
    for _ in 0..4 {
        app.update();
    }
    assert_eq!(seen(&app), n, "an event was delivered twice");

    // A real edit goes through, once, to both readers.
    set(&mut app, &g, OTHER, "materials/g.pgraph");
    app.update();
    let s = app.world().resource::<Seen>();
    assert_eq!(s.count("after", "modified", "materials/g.pgraph"), 1);
    assert_eq!(s.count("before", "modified", "materials/g.pgraph"), 2);
    assert_eq!(app.world().resource::<NoopGuardStats>().dropped, 1);

    // And the same text after it is dropped again.
    set(&mut app, &g, OTHER, "materials/g.pgraph");
    app.update();
    assert_eq!(app.world().resource::<NoopGuardStats>().dropped, 2);
    assert_eq!(
        app.world()
            .resource::<Seen>()
            .count("after", "modified", "materials/g.pgraph"),
        1
    );
}

#[test]
fn several_events_in_one_frame_keep_their_order_and_count() {
    let mut app = app();
    let hs: Vec<_> = (0..3)
        .map(|i| {
            app.world_mut()
                .resource_mut::<Assets<Shader>>()
                .add(Shader::from_wesl(TEXT, format!("m/{i}.pgraph")))
        })
        .collect();
    app.update();
    // 0: unchanged, 1: changed, 2: unchanged, all in the same frame.
    set(&mut app, &hs[0], TEXT, "m/0.pgraph");
    set(&mut app, &hs[1], OTHER, "m/1.pgraph");
    set(&mut app, &hs[2], TEXT, "m/2.pgraph");
    app.update();
    let s = app.world().resource::<Seen>();
    for (i, want) in [(0, 0), (1, 1), (2, 0)] {
        assert_eq!(
            s.count("after", "modified", &format!("m/{i}.pgraph")),
            want,
            "{i}"
        );
        assert_eq!(
            s.count("before", "modified", &format!("m/{i}.pgraph")),
            1,
            "{i}"
        );
    }
    assert_eq!(app.world().resource::<NoopGuardStats>().dropped, 2);
}

#[test]
fn nothing_flagged_costs_nothing_and_changes_nothing() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Shader>()
        .add_plugins(PrismShaderPlugin)
        .init_resource::<Seen>()
        .add_systems(PostUpdate, probe::<true>.after(drop_noop_shader_events));
    let h = app
        .world_mut()
        .resource_mut::<Assets<Shader>>()
        .add(Shader::from_wesl(TEXT, "materials/g.pgraph"));
    app.update();
    set(&mut app, &h, TEXT, "materials/g.pgraph");
    app.update();
    assert_eq!(
        app.world()
            .resource::<Seen>()
            .count("after", "modified", "materials/g.pgraph"),
        1
    );
    assert_eq!(app.world().resource::<NoopGuardStats>().dropped, 0);
    assert!(GeneratedShaders::default().is_empty());
}

#[test]
fn flags_match_the_extension_only() {
    let mut g = GeneratedShaders::default();
    g.flag_extension(".pgraph");
    g.flag_extension("pgraph");
    assert!(g.is_generated("materials/rock.pgraph"));
    assert!(g.is_generated("embedded://x/rock.pgraph"));
    assert!(!g.is_generated("materials/rock.wesl"));
    assert!(!g.is_generated("materials/rockpgraph"));
    assert!(!g.is_generated("pgraph"));
}
