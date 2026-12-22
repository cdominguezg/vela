//! The parts of the mpv client API where `libmpv2` hides playlist entry ids, which
//! are the only reliable link between an event and the stream it is about.

use std::ffi::{CStr, CString};
use std::ops::Range;
use std::slice;

use libmpv2::{Error, Mpv, Result};
use libmpv2_sys as sys;

#[derive(Debug, PartialEq)]
pub enum PlayerEvent {
    StartFile { entry: i64 },
    PlaybackRestart,
    Ended { entry: i64 },
    Failed { entry: i64, error: Error },
    Redirected { entry: i64, entries: Range<i64> },
    Shutdown,
    Other,
}

/// Replaces the current stream and returns the playlist entry of the new one.
pub fn load(player: &Mpv, stream_url: &str) -> Result<i64> {
    let stream_url = CString::new(stream_url)?;
    let mut arguments = [c"loadfile".as_ptr(), stream_url.as_ptr(), std::ptr::null()];
    // SAFETY: a zeroed node is a valid MPV_FORMAT_NONE; the arguments are
    // null-terminated and outlive the call.
    unsafe {
        let mut result: sys::mpv_node = std::mem::zeroed();
        let status = sys::mpv_command_ret(player.ctx.as_ptr(), arguments.as_mut_ptr(), &mut result);
        if status < 0 {
            return Err(Error::Raw(status));
        }
        let entry = map_integer(&result, c"playlist_entry_id");
        sys::mpv_free_node_contents(&mut result);
        entry.ok_or(Error::Null)
    }
}

/// Blocks until the next event. Only one thread may call it.
pub fn wait_event(player: &Mpv) -> PlayerEvent {
    // SAFETY: mpv returns a valid event whose data matches its id and stays
    // alive until the next call.
    unsafe {
        let event = &*sys::mpv_wait_event(player.ctx.as_ptr(), -1.0);
        match event.event_id {
            sys::mpv_event_id_MPV_EVENT_START_FILE => PlayerEvent::StartFile {
                entry: (*event.data.cast::<sys::mpv_event_start_file>()).playlist_entry_id,
            },
            sys::mpv_event_id_MPV_EVENT_END_FILE => {
                end_event(&*event.data.cast::<sys::mpv_event_end_file>())
            }
            sys::mpv_event_id_MPV_EVENT_PLAYBACK_RESTART => PlayerEvent::PlaybackRestart,
            sys::mpv_event_id_MPV_EVENT_SHUTDOWN => PlayerEvent::Shutdown,
            _ => PlayerEvent::Other,
        }
    }
}

fn end_event(end: &sys::mpv_event_end_file) -> PlayerEvent {
    let entry = end.playlist_entry_id;
    match end.reason {
        sys::mpv_end_file_reason_MPV_END_FILE_REASON_EOF => PlayerEvent::Ended { entry },
        sys::mpv_end_file_reason_MPV_END_FILE_REASON_ERROR => PlayerEvent::Failed {
            entry,
            error: Error::Raw(end.error),
        },
        sys::mpv_end_file_reason_MPV_END_FILE_REASON_REDIRECT => PlayerEvent::Redirected {
            entry,
            entries: end.playlist_insert_id
                ..end.playlist_insert_id + i64::from(end.playlist_insert_num_entries),
        },
        _ => PlayerEvent::Other,
    }
}

/// # Safety
/// `node` must be a valid node returned by mpv.
unsafe fn map_integer(node: &sys::mpv_node, key: &CStr) -> Option<i64> {
    if node.format != sys::mpv_format_MPV_FORMAT_NODE_MAP {
        return None;
    }
    // SAFETY: a map node holds `num` keys and values.
    unsafe {
        let list = &*node.u.list;
        let length = usize::try_from(list.num)
            .ok()
            .filter(|length| *length > 0)?;
        let keys = slice::from_raw_parts(list.keys, length);
        let values = slice::from_raw_parts(list.values, length);
        keys.iter()
            .zip(values)
            .find(|(name, value)| {
                CStr::from_ptr(**name) == key && value.format == sys::mpv_format_MPV_FORMAT_INT64
            })
            .map(|(_, value)| value.u.int64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_carry_the_entry_that_load_returned() {
        let player = Mpv::with_initializer(|options| {
            options.set_property("vo", "null")?;
            options.set_property("ao", "null")
        })
        .expect("initialize libmpv");

        let first = load(&player, "/nonexistent/first").expect("load");
        let second = load(&player, "/nonexistent/second").expect("load");

        assert_ne!(first, second);
        let failed = loop {
            match wait_event(&player) {
                PlayerEvent::Failed { entry, error } if entry == second => break error,
                _ => continue,
            }
        };
        assert_eq!(failed, Error::Raw(libmpv2::mpv_error::LoadingFailed));
    }
}
