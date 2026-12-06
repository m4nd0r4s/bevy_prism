//! The error overlay as toasts (`docs/ux-overhaul-proposal.md` §3.6; session U5, prism-az1.38).
//!
//! The old overlay (a stack of five toasts at the top left, 10 s each, drawn with Feathers tokens
//! and read from the [`ErrorLog`]) is gone: every error of the log is now a **toast** of the kit
//! (`widgets::kit::toast`): bottom right above the status bar, at most three at once, the title
//! says what failed, the detail says where and why, the **count** (`×3`) grows when the same
//! error repeats, and it **stays until the error is fixed or dismissed**. `Open` shows it in
//! Problems. The log is collected with the inspector closed, and so are the toasts: the toast
//! host is the only UI that exists then.
//!
//! The toast is a view: the error is still an [`ErrorLog`] entry (the Problems page, the status
//! bar's count) and is also recorded by the notification center.

use std::collections::HashMap;

use bevy::prelude::*;
use prism_inspector_core::{ErrorEntry, ErrorLog, ErrorSource};

use crate::shell::notify::{ToastEffect, ToastEffects};
use crate::widgets::kit::{ShowToast, dismiss_key};

/// How often the count of a repeating error is added to its toast, seconds.
const COUNT_EVERY: f32 = 0.4;

/// What was sent for each error of the log.
#[derive(Resource, Default)]
pub struct ErrorToasts {
    generation: u64,
    /// Key to (count already shown, real time of the last send).
    sent: HashMap<String, (u32, f32)>,
    /// A repeat is waiting for its turn.
    pending: bool,
}

impl ErrorToasts {
    /// The errors that have a toast now (their keys).
    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.sent.keys()
    }
}

/// The key of an error's toast (what repeats is the same toast).
pub fn toast_key(e: &ErrorEntry) -> String {
    format!("error:{:?}:{}:{}", e.source, e.owner, e.message)
}

/// The title of an error's toast: what failed (the detail says which, where and why).
pub fn toast_title(e: &ErrorEntry) -> String {
    let what = match e.source {
        ErrorSource::Shader => "Shader rejected",
        ErrorSource::Pipeline => "Pipeline failed",
        ErrorSource::Gpu => "GPU error",
        ErrorSource::Job => "Job failed",
        ErrorSource::Asset => "Asset failed to load",
    };
    what.to_string()
}

/// The detail: the owner, where, then why, on one line.
pub fn toast_detail(e: &ErrorEntry) -> String {
    let msg = match e.location() {
        Some(l) => format!("{} · {l}: {}", e.owner, e.message),
        None => format!("{}: {}", e.owner, e.message),
    };
    if msg.chars().count() > 110 {
        msg.chars().take(107).collect::<String>() + "…"
    } else {
        msg
    }
}

fn error_toasts(
    log: Res<ErrorLog>,
    time: Res<Time<Real>>,
    mut st: ResMut<ErrorToasts>,
    mut fx: ResMut<ToastEffects>,
    mut commands: Commands,
) {
    if log.generation == st.generation && !st.pending {
        return;
    }
    st.generation = log.generation;
    let now = time.elapsed_secs();
    st.pending = false;
    let mut alive: Vec<String> = Vec::new();
    for (i, e) in log.entries().iter().enumerate() {
        let key = toast_key(e);
        alive.push(key.clone());
        match st.sent.get(&key).copied() {
            None => {
                st.sent.insert(key.clone(), (e.count, now));
                let id = fx.register(ToastEffect::ShowError(i));
                commands.trigger(
                    ShowToast::error(toast_title(e), toast_detail(e))
                        .action(id, "Open")
                        .key(key)
                        .repeats(e.count),
                );
            }
            Some((shown, at)) if e.count > shown => {
                if now - at >= COUNT_EVERY {
                    st.sent.insert(key.clone(), (e.count, now));
                    commands.trigger(
                        ShowToast::error(toast_title(e), toast_detail(e))
                            .key(key)
                            .repeats(e.count - shown),
                    );
                } else {
                    st.pending = true;
                }
            }
            Some(_) => {}
        }
    }
    // An error that is not in the log any more (fixed, or cleared): its toast goes.
    let gone: Vec<String> = st
        .sent
        .keys()
        .filter(|k| !alive.contains(k))
        .cloned()
        .collect();
    for k in gone {
        st.sent.remove(&k);
        commands.queue(move |w: &mut World| dismiss_key(w, &k));
    }
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<ErrorToasts>()
        .add_systems(Update, error_toasts);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_toast_says_what_failed_where_and_why() {
        let e = ErrorEntry {
            source: ErrorSource::Shader,
            owner: "material grass".into(),
            message: "unknown name `unknown_roughness`".into(),
            detail: String::new(),
            file: Some("materials/grass.wesl".into()),
            line: Some(18),
            column: Some(19),
            count: 3,
            first_frame: 1,
            last_frame: 9,
            quarantined: false,
        };
        assert_eq!(toast_title(&e), "Shader rejected");
        assert_eq!(
            toast_detail(&e),
            "material grass · materials/grass.wesl:18:19: unknown name `unknown_roughness`"
        );
    }
}
