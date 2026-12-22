//! Live channel playback. The state machine and the service are independent of
//! the engine that decodes the stream and of Tauri.

#[cfg(target_os = "macos")]
pub mod mpv;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use reqwest::Url;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::iptv::{Channel, ChannelId};

/// Playlists are untrusted: only network streams may reach the engine, which
/// would otherwise also open local files and its own pseudo-protocols.
const STREAM_SCHEMES: [&str; 8] = [
    "http", "https", "rtmp", "rtmps", "rtsp", "rtp", "udp", "srt",
];

/// Why a channel is not playing. Carries no engine text, which may quote the
/// stream URL and the credentials in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackFailure {
    UnsupportedUrl,
    Unreachable,
    UnsupportedFormat,
    Ended,
    Engine,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PlaybackState {
    Idle,
    Loading {
        channel_id: ChannelId,
    },
    Playing {
        channel_id: ChannelId,
    },
    Failed {
        channel_id: ChannelId,
        reason: PlaybackFailure,
    },
}

impl PlaybackState {
    fn channel_id(&self) -> Option<&ChannelId> {
        match self {
            Self::Idle => None,
            Self::Loading { channel_id }
            | Self::Playing { channel_id }
            | Self::Failed { channel_id, .. } => Some(channel_id),
        }
    }
}

/// Identifies one request to play a channel, so that late engine reports about a
/// previous stream are never taken for the current one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaybackRequest(u64);

/// What an engine reports about the stream of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineEvent {
    Started,
    Failed(PlaybackFailure),
}

/// The message is for logs and must never quote the stream URL.
#[derive(Debug, Error)]
#[error("playback engine error: {0}")]
pub struct EngineError(pub String);

/// Area of the window that shows the video, in logical pixels from the top left
/// corner of the web content.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct VideoBounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

pub trait PlaybackEngine: Send + Sync {
    /// Starts loading a stream, replacing the current one. The outcome arrives
    /// later as an `EngineEvent` of `request`.
    fn load(&self, request: PlaybackRequest, stream_url: &str) -> Result<(), EngineError>;
    fn stop(&self) -> Result<(), EngineError>;
    /// Sets the volume from 0 to 100, also for later streams.
    fn set_volume(&self, volume: f64) -> Result<(), EngineError>;
    /// Places the video, or hides it.
    fn set_video_bounds(&self, bounds: Option<VideoBounds>) -> Result<(), EngineError>;
}

/// Engine for platforms without a video surface yet.
pub struct UnsupportedEngine;

impl PlaybackEngine for UnsupportedEngine {
    fn load(&self, _request: PlaybackRequest, _stream_url: &str) -> Result<(), EngineError> {
        Err(EngineError(
            "playback is not supported on this platform yet".to_string(),
        ))
    }

    fn stop(&self) -> Result<(), EngineError> {
        Ok(())
    }

    fn set_volume(&self, _volume: f64) -> Result<(), EngineError> {
        Ok(())
    }

    fn set_video_bounds(&self, _bounds: Option<VideoBounds>) -> Result<(), EngineError> {
        Ok(())
    }
}

type StateListener = Box<dyn Fn(&PlaybackState) + Send + Sync>;

struct CurrentPlayback {
    request: PlaybackRequest,
    state: PlaybackState,
}

/// Current playback state. Shared by the service, which starts and stops
/// channels, and the engine, which reports what became of them.
pub struct PlaybackSession {
    current: Mutex<CurrentPlayback>,
    on_change: StateListener,
}

impl PlaybackSession {
    pub fn new(on_change: impl Fn(&PlaybackState) + Send + Sync + 'static) -> Self {
        Self {
            current: Mutex::new(CurrentPlayback {
                request: PlaybackRequest(0),
                state: PlaybackState::Idle,
            }),
            on_change: Box::new(on_change),
        }
    }

    pub fn state(&self) -> PlaybackState {
        lock(&self.current).state.clone()
    }

    /// Applies an engine report, unless its request was replaced or stopped.
    pub fn apply(&self, request: PlaybackRequest, event: EngineEvent) {
        let mut current = lock(&self.current);
        if current.request != request {
            return;
        }
        let Some(channel_id) = current.state.channel_id().cloned() else {
            return;
        };
        let next = match event {
            EngineEvent::Started => PlaybackState::Playing { channel_id },
            EngineEvent::Failed(reason) => PlaybackState::Failed { channel_id, reason },
        };
        self.replace(&mut current, next);
    }

    /// Changes the state on behalf of a new request, which outdates earlier ones.
    fn begin(&self, next: PlaybackState) -> PlaybackRequest {
        let mut current = lock(&self.current);
        current.request.0 += 1;
        self.replace(&mut current, next);
        current.request
    }

    /// Notifies while holding the lock so listeners see changes in order.
    fn replace(&self, current: &mut CurrentPlayback, next: PlaybackState) {
        if current.state == next {
            return;
        }
        current.state = next;
        (self.on_change)(&current.state);
    }
}

pub struct PlaybackService {
    engine: Box<dyn PlaybackEngine>,
    session: Arc<PlaybackSession>,
    /// Keeps state changes and engine requests of concurrent calls in step.
    requests: Mutex<()>,
}

impl PlaybackService {
    pub fn new(engine: Box<dyn PlaybackEngine>, session: Arc<PlaybackSession>) -> Self {
        Self {
            engine,
            session,
            requests: Mutex::new(()),
        }
    }

    pub fn state(&self) -> PlaybackState {
        self.session.state()
    }

    /// Plays a channel instead of the current one. Failures end up in the state.
    pub fn play(&self, channel: &Channel) {
        let _request = lock(&self.requests);
        let request = self.session.begin(PlaybackState::Loading {
            channel_id: channel.id.clone(),
        });
        if !is_network_stream(&channel.stream_url) {
            log::warn!("Channel {} has an unsupported stream URL", channel.id);
            self.stop_engine();
            self.session.apply(
                request,
                EngineEvent::Failed(PlaybackFailure::UnsupportedUrl),
            );
            return;
        }
        if let Err(error) = self.engine.load(request, &channel.stream_url) {
            log::error!("Cannot play channel {}: {error}", channel.id);
            self.session
                .apply(request, EngineEvent::Failed(PlaybackFailure::Engine));
        }
    }

    pub fn stop(&self) {
        let _request = lock(&self.requests);
        self.session.begin(PlaybackState::Idle);
        self.stop_engine();
    }

    pub fn set_volume(&self, volume: f64) {
        if let Err(error) = self.engine.set_volume(volume.clamp(0.0, 100.0)) {
            log::error!("Cannot change the volume: {error}");
        }
    }

    pub fn set_video_bounds(&self, bounds: Option<VideoBounds>) {
        if let Err(error) = self.engine.set_video_bounds(bounds) {
            log::error!("Cannot place the video: {error}");
        }
    }

    fn stop_engine(&self) {
        if let Err(error) = self.engine.stop() {
            log::error!("Cannot stop playback: {error}");
        }
    }
}

fn is_network_stream(stream_url: &str) -> bool {
    Url::parse(stream_url).is_ok_and(|url| STREAM_SCHEMES.contains(&url.scheme()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::iptv::SourceId;

    #[derive(Default)]
    struct FakeEngine {
        calls: Arc<Mutex<Vec<String>>>,
        requests: Arc<Mutex<Vec<PlaybackRequest>>>,
        is_broken: bool,
    }

    impl PlaybackEngine for FakeEngine {
        fn load(&self, request: PlaybackRequest, stream_url: &str) -> Result<(), EngineError> {
            lock(&self.requests).push(request);
            lock(&self.calls).push(format!("load {stream_url}"));
            if self.is_broken {
                return Err(EngineError("no video output".to_string()));
            }
            Ok(())
        }

        fn stop(&self) -> Result<(), EngineError> {
            lock(&self.calls).push("stop".to_string());
            Ok(())
        }

        fn set_volume(&self, volume: f64) -> Result<(), EngineError> {
            lock(&self.calls).push(format!("volume {volume}"));
            Ok(())
        }

        fn set_video_bounds(&self, _bounds: Option<VideoBounds>) -> Result<(), EngineError> {
            Ok(())
        }
    }

    struct Fixture {
        service: PlaybackService,
        session: Arc<PlaybackSession>,
        calls: Arc<Mutex<Vec<String>>>,
        requests: Arc<Mutex<Vec<PlaybackRequest>>>,
        changes: Arc<Mutex<Vec<PlaybackState>>>,
    }

    impl Fixture {
        /// Reports an event of the nth stream the engine was asked to load.
        fn report(&self, load: usize, event: EngineEvent) {
            let request = lock(&self.requests)[load];
            self.session.apply(request, event);
        }
    }

    fn fixture(is_broken: bool) -> Fixture {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let changes = Arc::new(Mutex::new(Vec::new()));
        let session = {
            let changes = Arc::clone(&changes);
            Arc::new(PlaybackSession::new(move |state| {
                lock(&changes).push(state.clone())
            }))
        };
        let engine = FakeEngine {
            calls: Arc::clone(&calls),
            requests: Arc::clone(&requests),
            is_broken,
        };
        Fixture {
            service: PlaybackService::new(Box::new(engine), Arc::clone(&session)),
            session,
            calls,
            requests,
            changes,
        }
    }

    fn channel(name: &str, stream_url: &str) -> Channel {
        let source_id = SourceId::from("source-1".to_string());
        Channel {
            id: ChannelId::derive(&source_id, name, 0),
            source_id,
            external_id: None,
            name: name.to_string(),
            logo_url: None,
            group_name: None,
            stream_url: stream_url.to_string(),
        }
    }

    #[test]
    fn playing_a_channel_goes_through_loading_to_playing() {
        let fixture = fixture(false);
        let one = channel("One", "http://host.example/1.ts");

        fixture.service.play(&one);
        fixture.report(0, EngineEvent::Started);

        let channel_id = one.id;
        assert_eq!(
            *lock(&fixture.changes),
            vec![
                PlaybackState::Loading {
                    channel_id: channel_id.clone()
                },
                PlaybackState::Playing { channel_id },
            ]
        );
        assert_eq!(*lock(&fixture.calls), vec!["load http://host.example/1.ts"]);
    }

    #[test]
    fn a_stream_failure_is_reported_for_the_current_channel() {
        let fixture = fixture(false);
        let one = channel("One", "http://host.example/1.ts");

        fixture.service.play(&one);
        fixture.report(0, EngineEvent::Failed(PlaybackFailure::Unreachable));

        assert_eq!(
            fixture.service.state(),
            PlaybackState::Failed {
                channel_id: one.id,
                reason: PlaybackFailure::Unreachable,
            }
        );
    }

    #[test]
    fn late_events_of_the_previous_channel_are_ignored() {
        let fixture = fixture(false);
        let two = channel("Two", "http://host.example/2.ts");

        fixture
            .service
            .play(&channel("One", "http://host.example/1.ts"));
        fixture.service.play(&two);
        fixture.report(0, EngineEvent::Started);
        fixture.report(0, EngineEvent::Failed(PlaybackFailure::Ended));

        assert_eq!(
            fixture.service.state(),
            PlaybackState::Loading {
                channel_id: two.id.clone()
            }
        );
        fixture.report(1, EngineEvent::Started);
        assert_eq!(
            fixture.service.state(),
            PlaybackState::Playing { channel_id: two.id }
        );
    }

    #[test]
    fn engine_events_after_stopping_are_ignored() {
        let fixture = fixture(false);

        fixture
            .service
            .play(&channel("One", "http://host.example/1.ts"));
        fixture.service.stop();
        fixture.report(0, EngineEvent::Started);

        assert_eq!(fixture.service.state(), PlaybackState::Idle);
        assert_eq!(
            lock(&fixture.calls).last().map(String::as_str),
            Some("stop")
        );
    }

    #[test]
    fn a_broken_engine_fails_the_channel() {
        let fixture = fixture(true);
        let one = channel("One", "http://host.example/1.ts");

        fixture.service.play(&one);

        assert_eq!(
            fixture.service.state(),
            PlaybackState::Failed {
                channel_id: one.id,
                reason: PlaybackFailure::Engine,
            }
        );
    }

    #[test]
    fn volume_is_kept_within_range() {
        let fixture = fixture(false);

        fixture.service.set_volume(130.0);
        fixture.service.set_volume(-1.0);

        assert_eq!(*lock(&fixture.calls), vec!["volume 100", "volume 0"]);
    }

    #[test]
    fn only_network_streams_reach_the_engine() {
        for stream_url in [
            "file:///etc/passwd",
            "/etc/passwd",
            "av://lavfi:testsrc",
            "edl://a",
            "",
        ] {
            let fixture = fixture(false);

            fixture.service.play(&channel("Local", stream_url));

            assert!(matches!(
                fixture.service.state(),
                PlaybackState::Failed {
                    reason: PlaybackFailure::UnsupportedUrl,
                    ..
                }
            ));
            assert_eq!(*lock(&fixture.calls), vec!["stop"]);
        }
        assert!(is_network_stream("HTTPS://host.example/live.m3u8"));
        assert!(is_network_stream("udp://@239.0.0.1:1234"));
    }

    #[test]
    fn states_serialize_with_a_status_tag_and_no_url() {
        let one = channel("One", "http://host.example/live/alice/s3cret/1.ts");
        let state = PlaybackState::Failed {
            channel_id: one.id.clone(),
            reason: PlaybackFailure::UnsupportedFormat,
        };

        assert_eq!(
            serde_json::to_value(&state).expect("serialize"),
            serde_json::json!({
                "status": "failed",
                "channel_id": one.id.as_str(),
                "reason": "unsupported_format",
            })
        );
    }
}
