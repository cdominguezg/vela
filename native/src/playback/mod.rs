//! Live channel playback. The state machine and the service are independent of
//! the engine that decodes the stream and of Tauri.

#[cfg(target_os = "macos")]
pub mod display;
#[cfg(target_os = "macos")]
pub mod mpv;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use reqwest::Url;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::iptv::{Channel, ChannelId};

/// Playlists are untrusted: only network streams may reach the engine, which
/// would otherwise also open local files and its own pseudo-protocols.
const STREAM_SCHEMES: [&str; 8] = [
    "http", "https", "rtmp", "rtmps", "rtsp", "rtp", "udp", "srt",
];

/// Waits before each attempt to recover a channel that was playing.
const RECONNECT_DELAYS: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(15),
];

/// Playing this long makes the next interruption a new one, with all its attempts.
/// Without it a stream that always breaks at once would be retried forever.
const STABLE_AFTER: Duration = Duration::from_secs(30);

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

impl PlaybackFailure {
    /// Whether trying again may help. A server in trouble may also answer with
    /// something that is not a stream.
    fn is_transient(self) -> bool {
        matches!(
            self,
            Self::Unreachable | Self::UnsupportedFormat | Self::Ended
        )
    }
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
    /// Was playing, was interrupted and is being recovered.
    Reconnecting {
        channel_id: ChannelId,
    },
    Failed {
        channel_id: ChannelId,
        reason: PlaybackFailure,
    },
}

impl PlaybackState {
    /// Whether the user is watching, or about to.
    pub fn is_active(&self) -> bool {
        !matches!(self, Self::Idle | Self::Failed { .. })
    }

    fn channel_id(&self) -> Option<&ChannelId> {
        match self {
            Self::Idle => None,
            Self::Loading { channel_id }
            | Self::Playing { channel_id }
            | Self::Reconnecting { channel_id }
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
    playing_since: Option<Instant>,
    /// Attempts to recover from the current interruption.
    reconnect_attempts: usize,
}

/// Current playback state and the rules to change it.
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
                playing_since: None,
                reconnect_attempts: 0,
            }),
            on_change: Box::new(on_change),
        }
    }

    pub fn state(&self) -> PlaybackState {
        lock(&self.current).state.clone()
    }

    /// Applies an engine report, unless its request was replaced or stopped.
    /// Returns how long to wait before `begin_reconnect` when the channel was
    /// interrupted and is worth another attempt.
    fn apply(
        &self,
        request: PlaybackRequest,
        event: EngineEvent,
        now: Instant,
    ) -> Option<Duration> {
        let mut current = lock(&self.current);
        if current.request != request {
            return None;
        }
        let channel_id = current.state.channel_id().cloned()?;
        let reason = match event {
            EngineEvent::Started => {
                current.playing_since = Some(now);
                self.replace(&mut current, PlaybackState::Playing { channel_id });
                return None;
            }
            EngineEvent::Failed(reason) => reason,
        };

        let playing_since = current.playing_since.take();
        if playing_since.is_some_and(|since| now.duration_since(since) >= STABLE_AFTER) {
            current.reconnect_attempts = 0;
        }
        // A channel that never played is more likely wrong than interrupted.
        let has_played = playing_since.is_some() || current.reconnect_attempts > 0;
        let delay = RECONNECT_DELAYS
            .get(current.reconnect_attempts)
            .filter(|_| has_played && reason.is_transient());
        let next = match delay {
            Some(_) => {
                current.reconnect_attempts += 1;
                PlaybackState::Reconnecting { channel_id }
            }
            None => PlaybackState::Failed { channel_id, reason },
        };
        self.replace(&mut current, next);
        delay.copied()
    }

    /// Starts a new attempt for `request`, unless the user moved on meanwhile.
    fn begin_reconnect(&self, request: PlaybackRequest) -> Option<PlaybackRequest> {
        let mut current = lock(&self.current);
        let is_waiting = matches!(current.state, PlaybackState::Reconnecting { .. });
        if current.request != request || !is_waiting {
            return None;
        }
        current.request.0 += 1;
        Some(current.request)
    }

    /// Changes the state on behalf of a new request, which outdates earlier ones.
    fn begin(&self, next: PlaybackState) -> PlaybackRequest {
        let mut current = lock(&self.current);
        current.request.0 += 1;
        current.playing_since = None;
        current.reconnect_attempts = 0;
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
    session: PlaybackSession,
    /// Stream of the current channel, to connect to it again.
    stream_url: Mutex<String>,
    /// Keeps state changes and engine requests of concurrent calls in step.
    requests: Mutex<()>,
}

impl PlaybackService {
    pub fn new(engine: Box<dyn PlaybackEngine>, session: PlaybackSession) -> Self {
        Self {
            engine,
            session,
            stream_url: Mutex::new(String::new()),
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
            self.fail(request, PlaybackFailure::UnsupportedUrl);
            return;
        }
        lock(&self.stream_url).clone_from(&channel.stream_url);
        self.load(request, &channel.stream_url);
    }

    /// Takes a report from the engine. Interrupted channels are loaded again after
    /// a while, from another thread.
    pub fn handle_event(self: &Arc<Self>, request: PlaybackRequest, event: EngineEvent) {
        let Some(delay) = self.session.apply(request, event, Instant::now()) else {
            return;
        };
        log::info!("Channel interrupted, reconnecting in {delay:?}");
        let service = Arc::clone(self);
        thread::spawn(move || {
            thread::sleep(delay);
            service.reconnect(request);
        });
    }

    fn reconnect(&self, interrupted: PlaybackRequest) {
        let _request = lock(&self.requests);
        if let Some(request) = self.session.begin_reconnect(interrupted) {
            let stream_url = lock(&self.stream_url).clone();
            self.load(request, &stream_url);
        }
    }

    fn load(&self, request: PlaybackRequest, stream_url: &str) {
        if let Err(error) = self.engine.load(request, stream_url) {
            log::error!("Cannot load the channel: {error}");
            self.fail(request, PlaybackFailure::Engine);
        }
    }

    /// Only for failures that are never retried.
    fn fail(&self, request: PlaybackRequest, reason: PlaybackFailure) {
        self.session
            .apply(request, EngineEvent::Failed(reason), Instant::now());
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
        clock: Instant,
        calls: Arc<Mutex<Vec<String>>>,
        requests: Arc<Mutex<Vec<PlaybackRequest>>>,
        changes: Arc<Mutex<Vec<PlaybackState>>>,
    }

    impl Fixture {
        /// Reports an event of the nth stream the engine was asked to load.
        fn report(&self, load: usize, event: EngineEvent) -> Option<Duration> {
            self.report_at(load, event, Duration::ZERO)
        }

        fn report_at(&self, load: usize, event: EngineEvent, at: Duration) -> Option<Duration> {
            let request = lock(&self.requests)[load];
            self.service.session.apply(request, event, self.clock + at)
        }

        /// What happens once the wait after interrupting the nth load is over.
        fn reconnect(&self, load: usize) {
            let request = lock(&self.requests)[load];
            self.service.reconnect(request);
        }
    }

    fn fixture(is_broken: bool) -> Fixture {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let changes = Arc::new(Mutex::new(Vec::new()));
        let session = {
            let changes = Arc::clone(&changes);
            PlaybackSession::new(move |state| lock(&changes).push(state.clone()))
        };
        let engine = FakeEngine {
            calls: Arc::clone(&calls),
            requests: Arc::clone(&requests),
            is_broken,
        };
        Fixture {
            service: PlaybackService::new(Box::new(engine), session),
            clock: Instant::now(),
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
        let retry = fixture.report(0, EngineEvent::Failed(PlaybackFailure::Unreachable));

        assert_eq!(retry, None, "it never played");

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

    const ENDED: EngineEvent = EngineEvent::Failed(PlaybackFailure::Ended);

    #[test]
    fn an_interrupted_channel_is_loaded_again() {
        let fixture = fixture(false);
        let one = channel("One", "http://host.example/1.ts");
        let channel_id = one.id.clone();

        fixture.service.play(&one);
        fixture.report(0, EngineEvent::Started);
        assert_eq!(fixture.report(0, ENDED), Some(RECONNECT_DELAYS[0]));
        fixture.reconnect(0);
        fixture.report(1, EngineEvent::Started);

        assert_eq!(
            lock(&fixture.changes)[1..],
            [
                PlaybackState::Playing {
                    channel_id: channel_id.clone()
                },
                PlaybackState::Reconnecting {
                    channel_id: channel_id.clone()
                },
                PlaybackState::Playing { channel_id },
            ]
        );
        assert_eq!(
            *lock(&fixture.calls),
            vec!["load http://host.example/1.ts"; 2]
        );
    }

    #[test]
    fn reconnecting_gives_up_after_the_last_attempt() {
        let fixture = fixture(false);
        fixture
            .service
            .play(&channel("One", "http://host.example/1.ts"));
        fixture.report(0, EngineEvent::Started);

        for (load, delay) in RECONNECT_DELAYS.into_iter().enumerate() {
            assert_eq!(fixture.report(load, ENDED), Some(delay));
            fixture.reconnect(load);
        }

        assert_eq!(fixture.report(RECONNECT_DELAYS.len(), ENDED), None);
        assert!(matches!(
            fixture.service.state(),
            PlaybackState::Failed {
                reason: PlaybackFailure::Ended,
                ..
            }
        ));
    }

    #[test]
    fn only_stable_playback_renews_the_attempts() {
        let fixture = fixture(false);
        fixture
            .service
            .play(&channel("One", "http://host.example/1.ts"));
        fixture.report(0, EngineEvent::Started);
        fixture.report(0, ENDED);
        fixture.reconnect(0);
        fixture.report(1, EngineEvent::Started);

        let brief = STABLE_AFTER - Duration::from_secs(1);
        assert_eq!(
            fixture.report_at(1, ENDED, brief),
            Some(RECONNECT_DELAYS[1])
        );
        fixture.reconnect(1);
        fixture.report(2, EngineEvent::Started);
        assert_eq!(
            fixture.report_at(2, ENDED, STABLE_AFTER),
            Some(RECONNECT_DELAYS[0])
        );
    }

    #[test]
    fn stopping_or_switching_cancels_the_reconnection() {
        let fixture = fixture(false);
        fixture
            .service
            .play(&channel("One", "http://host.example/1.ts"));
        fixture.report(0, EngineEvent::Started);
        fixture.report(0, ENDED);
        fixture.service.stop();
        fixture.reconnect(0);
        assert_eq!(fixture.service.state(), PlaybackState::Idle);

        fixture
            .service
            .play(&channel("Two", "http://host.example/2.ts"));
        fixture.reconnect(0);
        assert_eq!(lock(&fixture.requests).len(), 2);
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
