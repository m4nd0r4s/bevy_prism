//! O buffer de debug (um por app) e os sistemas que o escrevem e leem (só com a feature
//! `debug`; `docs/phase-4-design.md` §4.2).
//!
//! - `PostUpdate`: a CPU reescreve o buffer inteiro (cabeçalho com a seleção, atômicos zerados,
//!   `nan_first = 0xffff_ffff`) enquanto algo de debug está ligado. O `ShaderBuffer` tem
//!   `COPY_DST`, então o Bevy reaproveita o buffer da GPU (`write_buffer`) e os bind groups dos
//!   materiais continuam válidos.
//! - Um [`CpuMirror`] (de [`crate::DebugWord`]) lê o buffer todo frame (readback do Prism, tolerante a recovery).
//! - `PreUpdate`: decodifica a leitura mais nova em [`DebugReports`] e loga os `watch_*` de quem
//!   tem [`DebugWatch::log`].

use bevy::asset::RenderAssetUsages;
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use prism_bevy_compat::render::{BufferUsages, ShaderBuffer};
use prism_gpu::{CpuMirror, GpuBuffer};

use crate::layout::{self, FLAG_NAN, FLAG_PIXEL, FLAG_THREAD, header};
use crate::pixel::{PixelReport, decode_record, pick_visible};
use crate::thread::ThreadReport;
use crate::view_modes::{DebugView, NanReport};
use crate::watch::{DebugWatch, decode_watch};
use crate::{
    DebugMaterialNames, DebugReports, DebugSelection, DebugSettings, DebugWord, debug_buffer_handle,
};

/// A entidade com o [`CpuMirror`] do buffer de debug (só enquanto algo está ligado).
#[derive(Resource, Default)]
pub(crate) struct DebugMirror {
    entity: Option<Entity>,
    /// O último cabeçalho escrito (para saber se a leitura ainda é da seleção atual).
    last_flags: u32,
    /// Frame da última leitura decodificada.
    decoded_frame: u32,
    /// O último texto logado (o log só sai quando os valores mudam).
    last_log: String,
}

/// Cria o `ShaderBuffer` de debug no handle estável.
pub(crate) fn create_buffer(world: &mut World) {
    let Some(mut buffers) = world.get_resource_mut::<Assets<ShaderBuffer>>() else {
        return;
    };
    let mut sb = ShaderBuffer::new(
        vec![0u32; layout::BUFFER_WORDS],
        RenderAssetUsages::default(),
    );
    sb.buffer_usage = BufferUsages::STORAGE | BufferUsages::COPY_DST | BufferUsages::COPY_SRC;
    sb.label = "prism_debug".into();
    let _ = buffers.insert(debug_buffer_handle().id(), sb);
    world.init_resource::<DebugMirror>();
}

/// Bits `FLAG_*` pedidos pela seleção e pelos ajustes atuais.
pub fn requested_flags(sel: &DebugSelection, settings: &DebugSettings) -> u32 {
    let mut f = 0;
    match sel {
        DebugSelection::Pixel { .. } => f |= FLAG_PIXEL,
        DebugSelection::Thread { .. } => f |= FLAG_THREAD,
        DebugSelection::None => {}
    }
    if settings.nan_detector || settings.view == DebugView::NanInf {
        f |= FLAG_NAN;
    }
    f
}

/// Reescreve o buffer (cabeçalho + zeros) enquanto algo está ligado; zera uma vez ao desligar.
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_header(
    mut commands: Commands,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut mirror: ResMut<DebugMirror>,
    sel: Res<DebugSelection>,
    settings: Res<DebugSettings>,
    cameras: Query<&Camera>,
    alive: Query<(), With<CpuMirror<DebugWord>>>,
    frame: Option<Res<FrameCount>>,
) {
    // A entidade do espelho pode ter sido despawnada por fora (ex.: fim de uma cena de teste).
    if mirror.entity.is_some_and(|e| !alive.contains(e)) {
        mirror.entity = None;
    }
    let mut flags = requested_flags(&sel, &settings);
    let mut words = vec![0u32; layout::BUFFER_WORDS];
    match *sel {
        DebugSelection::Pixel { camera, pos } => {
            match cameras
                .get(camera)
                .ok()
                .and_then(Camera::physical_viewport_rect)
            {
                Some(rect) => {
                    words[header::SELECTED] = pos.x;
                    words[header::SELECTED + 1] = pos.y;
                    let vp = [
                        rect.min.x as f32,
                        rect.min.y as f32,
                        rect.width() as f32,
                        rect.height() as f32,
                    ];
                    for (i, v) in vp.iter().enumerate() {
                        words[header::VIEWPORT + i] = v.to_bits();
                    }
                }
                None => flags &= !FLAG_PIXEL,
            }
        }
        DebugSelection::Thread { gid, .. } => {
            words[header::THREAD] = gid.x;
            words[header::THREAD + 1] = gid.y;
            words[header::THREAD + 2] = gid.z;
        }
        DebugSelection::None => {}
    }
    if flags == 0 && mirror.last_flags == 0 {
        return;
    }
    words[header::FLAGS] = flags;
    words[header::FRAME] = frame.map_or(0, |f| f.0);
    words[header::NAN_FIRST] = u32::MAX;
    if let Some(mut sb) = buffers.get_mut(debug_buffer_handle().id())
        && let Some(slice) = sb.cast_slice_mut::<u32>()
        && slice.len() == words.len()
    {
        slice.copy_from_slice(&words);
    }
    mirror.last_flags = flags;
    match (flags != 0, mirror.entity) {
        (true, None) => {
            let buffer = GpuBuffer::<DebugWord>::from_handle(debug_buffer_handle());
            mirror.entity = Some(commands.spawn(CpuMirror::new(&buffer)).id());
        }
        (false, Some(e)) => {
            commands.entity(e).try_despawn();
            mirror.entity = None;
        }
        _ => {}
    }
}

/// Decodifica a leitura mais nova do buffer em [`DebugReports`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn decode(
    mut mirror: ResMut<DebugMirror>,
    mirrors: Query<&CpuMirror<DebugWord>>,
    sel: Res<DebugSelection>,
    names: Res<DebugMaterialNames>,
    mut reports: ResMut<DebugReports>,
    watches: Query<&DebugWatch>,
) {
    let Some(entity) = mirror.entity else {
        return;
    };
    let Some(w) = mirrors.get(entity).ok().and_then(CpuMirror::latest) else {
        return;
    };
    let w = crate::words(w);
    if w.len() < layout::BUFFER_WORDS {
        return;
    }
    let frame = w[header::FRAME];
    if frame <= mirror.decoded_frame {
        return;
    }
    mirror.decoded_frame = frame;
    let flags = w[header::FLAGS];
    let data = &w[layout::HEADER_WORDS..];
    reports.updates += 1;
    if flags & FLAG_NAN != 0 {
        reports.nan = Some(NanReport::from_words(
            frame,
            w[header::NAN_COUNT],
            w[header::NAN_FIRST],
        ));
    }
    match *sel {
        DebugSelection::Pixel { camera, pos }
            if flags & FLAG_PIXEL != 0
                && w[header::SELECTED] == pos.x
                && w[header::SELECTED + 1] == pos.y =>
        {
            let fragments = w[header::COUNT];
            let mut records: Vec<_> = (0..layout::RECORDS.min(fragments as usize))
                .filter_map(|i| {
                    let b = layout::RECORDS_BASE + i * layout::RECORD_WORDS;
                    decode_record(&data[b..b + layout::RECORD_WORDS], &names)
                })
                .collect();
            let visible = pick_visible(&mut records);
            if let Ok(dw) = watches.get(camera)
                && dw.log
                && let Some(r) = visible.and_then(|i| records.get(i))
                && !r.watch.is_empty()
            {
                let text = format!("pixel {pos}: {}", dw.describe(&r.watch));
                if text != mirror.last_log {
                    info!("prism_debug: {text} (frame {frame})");
                    mirror.last_log = text;
                }
            }
            reports.pixel = Some(PixelReport {
                camera,
                pos,
                frame,
                fragments,
                records,
                visible,
            });
        }
        DebugSelection::Thread { job, gid }
            if flags & FLAG_THREAD != 0
                && w[header::THREAD..header::THREAD + 3] == gid.to_array() =>
        {
            let watch = decode_watch(&data[layout::THREAD_WATCH_BASE..]);
            if let Ok(dw) = watches.get(job)
                && dw.log
                && !watch.is_empty()
            {
                let text = format!("thread {gid}: {}", dw.describe(&watch));
                if text != mirror.last_log {
                    info!("prism_debug: {text} (frame {frame})");
                    mirror.last_log = text;
                }
            }
            reports.thread = Some(ThreadReport {
                job,
                gid,
                frame,
                hits: w[header::THREAD_HITS],
                watch,
                bindings: reports.thread_bindings.clone(),
            });
        }
        _ => {}
    }
}
