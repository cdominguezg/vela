//! Playback engine on libmpv, drawing into a native view above the web content.
//!
//! mpv quotes full stream URLs, credentials included, in its log. Never enable
//! `log-file` or forward its log messages.

mod player;
mod surface;
mod trust_store;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use libmpv2::{mpv_error, Error, Mpv};
use tauri::WebviewWindow;

use player::PlayerEvent;

use super::{
    EngineError, EngineEvent, PlaybackEngine, PlaybackFailure, PlaybackRequest, VideoBounds,
};

type EventListener = Arc<dyn Fn(PlaybackRequest, EngineEvent) + Send + Sync>;

/// Playlist entries of the stream loaded last. A stream may turn out to be a
/// playlist itself, which mpv replaces with one entry per item.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LoadedEntries {
    request: PlaybackRequest,
    entries: BTreeSet<i64>,
}

pub struct MpvEngine {
    window: WebviewWindow,
    cache_dir: PathBuf,
    on_event: EventListener,
    /// Created with the first channel and kept for the lifetime of the process.
    player: Mutex<Option<&'static Mpv>>,
    loaded: Arc<Mutex<Option<LoadedEntries>>>,
    volume: Mutex<f64>,
}

impl MpvEngine {
    pub fn new(
        window: WebviewWindow,
        cache_dir: PathBuf,
        on_event: impl Fn(PlaybackRequest, EngineEvent) + Send + Sync + 'static,
    ) -> Self {
        Self {
            window,
            cache_dir,
            on_event: Arc::new(on_event),
            player: Mutex::new(None),
            loaded: Arc::new(Mutex::new(None)),
            volume: Mutex::new(100.0),
        }
    }

    /// Must not run on the main thread, which creates the video surface.
    fn player(&self) -> Result<&'static Mpv, EngineError> {
        let mut player = lock(&self.player);
        if let Some(player) = *player {
            return Ok(player);
        }
        let created = Box::into_raw(Box::new(self.create_player()?));
        // SAFETY: just allocated, and only freed below when nothing kept it.
        let created_ref: &'static Mpv = unsafe { &*created };
        if let Err(error) = self.attach_surface(created_ref) {
            // SAFETY: a failed surface keeps no reference to the player.
            drop(unsafe { Box::from_raw(created) });
            return Err(error);
        }
        let created = created_ref;
        let on_event = Arc::clone(&self.on_event);
        let loaded = Arc::clone(&self.loaded);
        thread::Builder::new()
            .name("mpv-events".to_string())
            .spawn(move || forward_events(created, &loaded, on_event.as_ref()))
            .map_err(|error| EngineError(format!("cannot start event thread: {error}")))?;
        *player = Some(created);
        Ok(created)
    }

    fn create_player(&self) -> Result<Mpv, EngineError> {
        // Mbed TLS cannot read the system trust store. Without a CA file,
        // verification stays on and https streams fail instead of going unverified.
        let ca_file = trust_store::export_system_roots(&self.cache_dir)
            .map_err(|error| log::error!("Cannot export system root certificates: {error}"))
            .ok();
        Mpv::with_initializer(|options| {
            options.set_property("vo", "libmpv")?;
            options.set_property("hwdec", "auto-safe")?;
            // Frames are drawn on the main thread: never wait there for their
            // presentation time.
            options.set_property("video-timing-offset", 0_i64)?;
            options.set_property("volume", *lock(&self.volume))?;
            // A silent server counts as an interruption. The default is a minute.
            options.set_property("network-timeout", 15_i64)?;
            options.set_property("tls-verify", true)?;
            if let Some(ca_file) = ca_file.as_ref().and_then(|path| path.to_str()) {
                options.set_property("tls-ca-file", ca_file)?;
            }
            Ok(())
        })
        .map_err(engine_error)
    }

    fn attach_surface(&self, player: &'static Mpv) -> Result<(), EngineError> {
        let (sender, receiver) = mpsc::channel();
        self.window
            .with_webview(move |webview| {
                // SAFETY: Tauri runs this on the main thread with a live WKWebView.
                let result = unsafe { surface::attach(webview.inner(), player) };
                let _ = sender.send(result);
            })
            .map_err(|error| EngineError(format!("cannot reach the webview: {error}")))?;
        receiver
            .recv()
            .map_err(|_| EngineError("the main thread is gone".to_string()))?
    }
}

impl PlaybackEngine for MpvEngine {
    fn load(&self, request: PlaybackRequest, stream_url: &str) -> Result<(), EngineError> {
        let player = self.player()?;
        // Held until the entry is known, because its events may arrive earlier.
        let mut loaded = lock(&self.loaded);
        let entry = player::load(player, stream_url).map_err(engine_error)?;
        *loaded = Some(LoadedEntries {
            request,
            entries: BTreeSet::from([entry]),
        });
        Ok(())
    }

    fn stop(&self) -> Result<(), EngineError> {
        let player = *lock(&self.player);
        match player {
            Some(player) => player.command("stop", &[]).map_err(engine_error),
            None => Ok(()),
        }
    }

    fn set_volume(&self, volume: f64) -> Result<(), EngineError> {
        // The player lock comes first, as when it is created with this volume.
        let player = lock(&self.player);
        *lock(&self.volume) = volume;
        match *player {
            Some(player) => player.set_property("volume", volume).map_err(engine_error),
            None => Ok(()),
        }
    }

    fn set_video_bounds(&self, bounds: Option<VideoBounds>) -> Result<(), EngineError> {
        self.window
            .run_on_main_thread(move || surface::set_bounds(bounds))
            .map_err(|error| EngineError(format!("cannot reach the main thread: {error}")))
    }
}

fn forward_events(
    player: &Mpv,
    loaded: &Mutex<Option<LoadedEntries>>,
    on_event: &(dyn Fn(PlaybackRequest, EngineEvent) + Send + Sync),
) {
    let mut playing_entry = None;
    loop {
        let event = player::wait_event(player);
        if event == PlayerEvent::Shutdown {
            return;
        }
        let report = interpret(&event, &mut playing_entry, lock(loaded).as_mut());
        if let Some((request, event)) = report {
            on_event(request, event);
        }
    }
}

/// Translates a player event into a report about the stream loaded last, or
/// nothing when it concerns an earlier one.
fn interpret(
    event: &PlayerEvent,
    playing_entry: &mut Option<i64>,
    loaded: Option<&mut LoadedEntries>,
) -> Option<(PlaybackRequest, EngineEvent)> {
    if let PlayerEvent::StartFile { entry } = event {
        *playing_entry = Some(*entry);
    }
    let loaded = loaded?;
    let report = match event {
        // The first frame is ready, or the audio of an audio-only stream.
        PlayerEvent::PlaybackRestart if loaded.entries.contains(&(*playing_entry)?) => {
            EngineEvent::Started
        }
        PlayerEvent::Redirected { entry, entries } if loaded.entries.contains(entry) => {
            loaded.entries.remove(entry);
            loaded.entries.extend(entries.clone());
            if !loaded.entries.is_empty() {
                return None;
            }
            // An empty playlist: nothing else will be reported.
            EngineEvent::Failed(PlaybackFailure::UnsupportedFormat)
        }
        PlayerEvent::Ended { entry } if loaded.entries.contains(entry) => {
            EngineEvent::Failed(PlaybackFailure::Ended)
        }
        PlayerEvent::Failed { entry, error } if loaded.entries.contains(entry) => {
            EngineEvent::Failed(failure_from(error))
        }
        _ => return None,
    };
    Some((loaded.request, report))
}

fn failure_from(error: &Error) -> PlaybackFailure {
    match error {
        Error::Raw(mpv_error::LoadingFailed) => PlaybackFailure::Unreachable,
        Error::Raw(
            mpv_error::UnknownFormat | mpv_error::NothingToPlay | mpv_error::Unsupported,
        ) => PlaybackFailure::UnsupportedFormat,
        _ => PlaybackFailure::Engine,
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn engine_error(error: Error) -> EngineError {
    EngineError(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded(request: u64, entry: i64) -> LoadedEntries {
        LoadedEntries {
            request: PlaybackRequest(request),
            entries: BTreeSet::from([entry]),
        }
    }

    #[test]
    fn events_of_an_earlier_entry_are_dropped() {
        let mut playing = None;
        let mut second = loaded(2, 11);
        let mut interpret = |event| interpret(&event, &mut playing, Some(&mut second));

        assert_eq!(interpret(PlayerEvent::StartFile { entry: 10 }), None);
        assert_eq!(interpret(PlayerEvent::PlaybackRestart), None);
        assert_eq!(interpret(PlayerEvent::Ended { entry: 10 }), None);
        assert_eq!(interpret(PlayerEvent::StartFile { entry: 11 }), None);
        assert_eq!(
            interpret(PlayerEvent::PlaybackRestart),
            Some((PlaybackRequest(2), EngineEvent::Started))
        );
    }

    #[test]
    fn a_stream_that_is_a_playlist_is_followed() {
        let mut playing = None;
        let mut current = loaded(1, 1);
        let mut interpret = |event| interpret(&event, &mut playing, Some(&mut current));

        interpret(PlayerEvent::StartFile { entry: 1 });
        interpret(PlayerEvent::Redirected {
            entry: 1,
            entries: 2..4,
        });
        // An item may be a playlist too; its siblings still count.
        interpret(PlayerEvent::Redirected {
            entry: 2,
            entries: 4..5,
        });
        interpret(PlayerEvent::StartFile { entry: 3 });

        assert_eq!(
            interpret(PlayerEvent::PlaybackRestart),
            Some((PlaybackRequest(1), EngineEvent::Started))
        );
    }

    #[test]
    fn an_empty_playlist_fails() {
        let mut current = loaded(1, 1);
        let event = PlayerEvent::Redirected {
            entry: 1,
            entries: 0..0,
        };

        assert_eq!(
            interpret(&event, &mut None, Some(&mut current)),
            Some((
                PlaybackRequest(1),
                EngineEvent::Failed(PlaybackFailure::UnsupportedFormat)
            ))
        );
    }

    #[test]
    fn stream_errors_map_to_user_facing_failures() {
        assert_eq!(
            failure_from(&Error::Raw(mpv_error::LoadingFailed)),
            PlaybackFailure::Unreachable
        );
        assert_eq!(
            failure_from(&Error::Raw(mpv_error::UnknownFormat)),
            PlaybackFailure::UnsupportedFormat
        );
        assert_eq!(
            failure_from(&Error::Raw(mpv_error::VoInitFailed)),
            PlaybackFailure::Engine
        );
    }
}
