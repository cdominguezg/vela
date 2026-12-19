mod support;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use vela_lib::iptv::sync::SyncState;
use vela_lib::iptv::{
    IptvError, IptvErrorKind, SourceConfig, SourceId, SourceRepository, SourceType,
};

use support::harness::{now, Harness};

#[tokio::test]
async fn successful_refresh_replaces_cache_and_updates_last_sync() {
    let harness = Harness::start().await;
    let source = harness.add_m3u_source("/list.m3u");
    harness.seed_channels(&source.id, &["Old"]);
    let before = now();

    let outcome = harness
        .service
        .refresh_source(&source.id)
        .await
        .expect("refresh succeeds");

    assert_eq!(outcome.channel_count, 2);
    let names: Vec<_> = harness
        .channels(&source.id)
        .into_iter()
        .map(|channel| channel.name)
        .collect();
    assert_eq!(names, vec!["BBC One", "BBC Two"]);
    let stored = harness.source(&source.id);
    assert_eq!(stored.last_sync_at, Some(outcome.last_sync_at));
    assert!(outcome.last_sync_at >= before);
    assert_eq!(
        harness.service.state_of(&source.id),
        SyncState::Success {
            channel_count: 2,
            last_sync_at: outcome.last_sync_at,
        }
    );
    assert_eq!(
        harness.states_for(&source.id),
        vec![
            SyncState::Refreshing,
            SyncState::Success {
                channel_count: 2,
                last_sync_at: outcome.last_sync_at,
            },
        ]
    );
}

#[tokio::test]
async fn failed_refresh_keeps_old_cache_and_last_sync() {
    let harness = Harness::start().await;
    let source = harness.add_m3u_source("/fail.m3u");
    let old_channels = harness.seed_channels(&source.id, &["Old A", "Old B"]);
    let previous_sync = now() - Duration::from_secs(60 * 60);
    harness.set_last_sync(&source.id, previous_sync);

    let result = harness.service.refresh_source(&source.id).await;

    assert!(matches!(result, Err(IptvError::Network(_))));
    assert_eq!(harness.channels(&source.id), old_channels);
    assert_eq!(harness.source(&source.id).last_sync_at, Some(previous_sync));
    let state = harness.service.state_of(&source.id);
    assert!(!state.is_refreshing());
    assert!(matches!(
        state,
        SyncState::Error {
            kind: IptvErrorKind::Network,
            ..
        }
    ));
    let states = harness.states_for(&source.id);
    assert_eq!(states.len(), 2);
    assert_eq!(states[0], SyncState::Refreshing);
    assert!(matches!(states[1], SyncState::Error { .. }));
}

#[tokio::test]
async fn misconfigured_xtream_source_fails_without_network() {
    let harness = Harness::start().await;
    let source = SourceRepository::new(&harness.database)
        .create_source(SourceConfig {
            name: "No credentials".to_string(),
            source_type: SourceType::Xtream,
            url: harness.base_url.clone(),
            username: None,
            password: None,
        })
        .expect("create source");

    let result = harness.service.refresh_source(&source.id).await;

    assert!(matches!(result, Err(IptvError::InvalidSource(_))));
    assert_eq!(harness.hits.0.lock().expect("hits lock").len(), 0);
}

#[tokio::test]
async fn refreshing_unknown_source_fails_without_state_changes() {
    let harness = Harness::start().await;
    let unknown = SourceId::from("missing".to_string());

    let result = harness.service.refresh_source(&unknown).await;

    assert!(matches!(result, Err(IptvError::SourceNotFound)));
    assert!(harness.states_for(&unknown).is_empty());
    assert_eq!(harness.service.state_of(&unknown), SyncState::Idle);
}

#[tokio::test]
async fn second_refresh_of_same_source_is_rejected_while_in_flight() {
    let harness = Harness::start().await;
    let source = harness.add_m3u_source("/slow.m3u");

    let first = {
        let service = Arc::clone(&harness.service);
        let source_id = source.id.clone();
        tokio::spawn(async move { service.refresh_source(&source_id).await })
    };
    harness.wait_until_refreshing(&source.id).await;

    let second = harness.service.refresh_source(&source.id).await;
    assert!(matches!(second, Err(IptvError::AlreadyRefreshing)));

    let first = first.await.expect("task").expect("first refresh succeeds");
    assert_eq!(first.channel_count, 2);
    assert_eq!(harness.hits.of("/slow.m3u"), 1);
    assert_eq!(
        harness.states_for(&source.id),
        vec![
            SyncState::Refreshing,
            SyncState::Success {
                channel_count: 2,
                last_sync_at: first.last_sync_at,
            },
        ]
    );
}

#[tokio::test]
async fn different_sources_refresh_concurrently() {
    let harness = Harness::start().await;
    let source_a = harness.add_m3u_source("/slow.m3u");
    let source_b = harness.add_m3u_source("/slow-b.m3u");

    let all = {
        let service = Arc::clone(&harness.service);
        tokio::spawn(async move { service.refresh_all_sources().await })
    };
    // Both sources enter Refreshing while the server holds their responses, so the
    // fetches overlap instead of running one after the other.
    harness.wait_until_refreshing(&source_a.id).await;
    harness.wait_until_refreshing(&source_b.id).await;

    let results = all.await.expect("task").expect("sources listed");
    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|entry| entry.result.is_ok()));
    assert_eq!(harness.hits.of("/slow.m3u"), 1);
    assert_eq!(harness.hits.of("/slow-b.m3u"), 1);
}

#[tokio::test]
async fn refresh_all_isolates_failures_per_source() {
    let harness = Harness::start().await;
    let failing = harness.add_m3u_source("/fail.m3u");
    let working = harness.add_m3u_source("/list.m3u");

    let results = harness
        .service
        .refresh_all_sources()
        .await
        .expect("sources listed");

    let by_id: HashMap<_, _> = results
        .into_iter()
        .map(|entry| (entry.source_id, entry.result))
        .collect();
    assert!(matches!(by_id[&failing.id], Err(IptvError::Network(_))));
    assert_eq!(
        by_id[&working.id].as_ref().expect("working").channel_count,
        2
    );
    assert_eq!(harness.channels(&working.id).len(), 2);
}

#[tokio::test]
async fn startup_refreshes_only_stale_sources() {
    let harness = Harness::start().await;
    let now = now();
    let fresh = harness.add_m3u_source("/a.m3u");
    harness.set_last_sync(&fresh.id, now - Duration::from_secs(2 * 60));
    let stale = harness.add_m3u_source("/b.m3u");
    harness.set_last_sync(&stale.id, now - Duration::from_secs(30 * 60));
    let never_synced = harness.add_m3u_source("/c.m3u");

    harness.service.refresh_stale_sources(now).await;

    assert_eq!(harness.hits.of("/a.m3u"), 0);
    assert_eq!(harness.hits.of("/b.m3u"), 1);
    assert_eq!(harness.hits.of("/c.m3u"), 1);
    assert!(harness.states_for(&fresh.id).is_empty());
    assert_eq!(harness.channels(&stale.id).len(), 2);
    assert_eq!(harness.channels(&never_synced.id).len(), 2);
}

#[tokio::test]
async fn startup_with_no_sources_does_nothing() {
    let harness = Harness::start().await;

    harness.service.refresh_stale_sources(now()).await;

    assert!(harness.events.lock().expect("events lock").is_empty());
}

#[tokio::test]
async fn manual_refresh_ignores_stale_threshold() {
    let harness = Harness::start().await;
    let source = harness.add_m3u_source("/list.m3u");
    harness.set_last_sync(&source.id, now());

    harness
        .service
        .refresh_source(&source.id)
        .await
        .expect("refresh runs anyway");

    assert_eq!(harness.hits.of("/list.m3u"), 1);
}

#[tokio::test]
async fn repeated_refreshes_keep_channel_ids() {
    let harness = Harness::start().await;
    let source = harness.add_m3u_source("/list.m3u");

    harness
        .service
        .refresh_source(&source.id)
        .await
        .expect("first refresh");
    let first = harness.channels(&source.id);
    harness
        .service
        .refresh_source(&source.id)
        .await
        .expect("second refresh");

    assert_eq!(first.len(), 2);
    assert_eq!(harness.channels(&source.id), first);
}

#[tokio::test]
async fn refresh_keeps_ids_of_channels_still_offered_and_drops_the_rest() {
    let harness = Harness::start().await;
    let source = harness.add_m3u_source("/rotating.m3u");
    harness
        .service
        .refresh_source(&source.id)
        .await
        .expect("first refresh");
    let first = harness.channels(&source.id);

    harness
        .service
        .refresh_source(&source.id)
        .await
        .expect("second refresh");
    let second = harness.channels(&source.id);

    let names: Vec<_> = second.iter().map(|channel| channel.name.as_str()).collect();
    assert_eq!(names, vec!["BBC One HD", "BBC Three"]);
    assert_eq!(second[0].id, first[0].id);
    assert!(second[0].stream_url.ends_with("?token=rotated"));
    assert!(second.iter().all(|channel| channel.id != first[1].id));
}
