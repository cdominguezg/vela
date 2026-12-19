mod support;

use vela_lib::iptv::sync::SyncState;
use vela_lib::iptv::{IptvError, SourceConfig, SourceRepository, SourceType};

use support::harness::Harness;

fn m3u_config(harness: &Harness, name: &str, path: &str) -> SourceConfig {
    SourceConfig {
        name: name.to_string(),
        source_type: SourceType::M3u,
        url: format!("{}{path}", harness.base_url),
        username: None,
        password: None,
    }
}

fn xtream_config(harness: &Harness, password: Option<&str>) -> SourceConfig {
    SourceConfig {
        name: "Xtream".to_string(),
        source_type: SourceType::Xtream,
        url: harness.base_url.clone(),
        username: Some("alice".to_string()),
        password: password.map(str::to_string),
    }
}

#[tokio::test]
async fn adding_a_valid_source_persists_it_with_its_channels() {
    let harness = Harness::start().await;

    let source = harness
        .service
        .add_source(m3u_config(&harness, "Home", "/list.m3u"))
        .await
        .expect("source added");

    let stored = harness.source(&source.id);
    assert_eq!(stored.name, "Home");
    assert_eq!(stored.last_sync_at, source.last_sync_at);
    assert!(source.last_sync_at.is_some());
    assert_eq!(harness.channels(&source.id).len(), 2);
    assert!(harness
        .channels(&source.id)
        .iter()
        .all(|channel| channel.source_id == source.id));
    assert!(matches!(
        harness.service.state_of(&source.id),
        SyncState::Success {
            channel_count: 2,
            ..
        }
    ));
}

#[tokio::test]
async fn adding_an_unreachable_source_stores_nothing() {
    let harness = Harness::start().await;

    let result = harness
        .service
        .add_source(m3u_config(&harness, "Broken", "/fail.m3u"))
        .await;

    assert!(matches!(result, Err(IptvError::Network(_))));
    assert!(SourceRepository::new(&harness.database)
        .list_sources()
        .expect("list")
        .is_empty());
    assert!(harness.events.lock().expect("events").is_empty());
}

#[tokio::test]
async fn adding_a_source_with_bad_credentials_is_rejected() {
    let harness = Harness::start().await;

    let result = harness
        .service
        .add_source(xtream_config(&harness, Some("wrong")))
        .await;

    assert!(matches!(result, Err(IptvError::Authentication)));
    assert!(SourceRepository::new(&harness.database)
        .list_sources()
        .expect("list")
        .is_empty());
}

#[tokio::test]
async fn adding_an_incomplete_source_fails_before_any_request() {
    let harness = Harness::start().await;

    let missing_password = harness
        .service
        .add_source(xtream_config(&harness, None))
        .await;
    let blank_name = harness
        .service
        .add_source(m3u_config(&harness, "   ", "/list.m3u"))
        .await;

    assert!(matches!(missing_password, Err(IptvError::InvalidSource(_))));
    assert!(matches!(blank_name, Err(IptvError::InvalidSource(_))));
    assert_eq!(harness.hits.0.lock().expect("hits").len(), 0);
}

#[tokio::test]
async fn renaming_a_source_does_not_contact_the_provider() {
    let harness = Harness::start().await;
    let source = harness
        .service
        .add_source(m3u_config(&harness, "Old name", "/list.m3u"))
        .await
        .expect("source added");
    let events_before = harness.events.lock().expect("events").len();

    let updated = harness
        .service
        .update_source(&source.id, m3u_config(&harness, "New name", "/list.m3u"))
        .await
        .expect("renamed");

    assert_eq!(updated.name, "New name");
    assert_eq!(updated.last_sync_at, source.last_sync_at);
    assert_eq!(harness.hits.of("/list.m3u"), 1);
    assert_eq!(harness.events.lock().expect("events").len(), events_before);
}

#[tokio::test]
async fn changing_the_connection_validates_and_replaces_the_cache() {
    let harness = Harness::start().await;
    let source = harness
        .service
        .add_source(m3u_config(&harness, "Home", "/list.m3u"))
        .await
        .expect("source added");
    harness.seed_channels(&source.id, &["Stale"]);

    let updated = harness
        .service
        .update_source(&source.id, m3u_config(&harness, "Home", "/other.m3u"))
        .await
        .expect("updated");

    assert!(updated.url.ends_with("/other.m3u"));
    assert_eq!(harness.hits.of("/other.m3u"), 1);
    assert_eq!(harness.channels(&source.id).len(), 2);
    assert_eq!(harness.source(&source.id).url, updated.url);
    let states = harness.states_for(&source.id);
    assert_eq!(states[states.len() - 2], SyncState::Refreshing);
    assert!(matches!(
        states[states.len() - 1],
        SyncState::Success {
            channel_count: 2,
            ..
        }
    ));
}

#[tokio::test]
async fn rejected_connection_change_keeps_the_working_configuration() {
    let harness = Harness::start().await;
    let source = harness
        .service
        .add_source(m3u_config(&harness, "Home", "/list.m3u"))
        .await
        .expect("source added");
    let cached = harness.channels(&source.id);
    let state_before = harness.service.state_of(&source.id);

    let result = harness
        .service
        .update_source(&source.id, m3u_config(&harness, "Home", "/fail.m3u"))
        .await;

    assert!(matches!(result, Err(IptvError::Network(_))));
    let stored = harness.source(&source.id);
    assert!(stored.url.ends_with("/list.m3u"));
    assert_eq!(stored.last_sync_at, source.last_sync_at);
    assert_eq!(harness.channels(&source.id), cached);
    assert_eq!(harness.service.state_of(&source.id), state_before);
    let states = harness.states_for(&source.id);
    assert_eq!(states[states.len() - 2], SyncState::Refreshing);
    assert_eq!(states[states.len() - 1], state_before);
}

#[tokio::test]
async fn editing_with_an_empty_password_keeps_the_current_one() {
    let harness = Harness::start().await;
    let source = harness
        .service
        .add_source(xtream_config(&harness, Some("s3cret")))
        .await
        .expect("source added");
    let requests_before = harness.hits.0.lock().expect("hits").len();

    let updated = harness
        .service
        .update_source(
            &source.id,
            SourceConfig {
                name: "Renamed".to_string(),
                ..xtream_config(&harness, None)
            },
        )
        .await
        .expect("updated");

    assert_eq!(updated.name, "Renamed");
    assert_eq!(updated.password.as_deref(), Some("s3cret"));
    assert_eq!(harness.hits.0.lock().expect("hits").len(), requests_before);
}

#[tokio::test]
async fn deleting_a_source_removes_it_and_its_channels() {
    let harness = Harness::start().await;
    let source = harness
        .service
        .add_source(m3u_config(&harness, "Home", "/list.m3u"))
        .await
        .expect("source added");

    harness
        .service
        .delete_source(&source.id)
        .await
        .expect("deleted");

    assert!(SourceRepository::new(&harness.database)
        .get_source(&source.id)
        .expect("get")
        .is_none());
    assert!(harness.channels(&source.id).is_empty());
    assert_eq!(harness.service.state_of(&source.id), SyncState::Idle);
    assert!(matches!(
        harness.service.delete_source(&source.id).await,
        Err(IptvError::SourceNotFound)
    ));
}

#[tokio::test]
async fn deleting_a_refreshing_source_is_refused() {
    let harness = Harness::start().await;
    let source = harness.add_m3u_source("/slow.m3u");
    let refresh = {
        let service = std::sync::Arc::clone(&harness.service);
        let source_id = source.id.clone();
        tokio::spawn(async move { service.refresh_source(&source_id).await })
    };
    harness.wait_until_refreshing(&source.id).await;

    let result = harness.service.delete_source(&source.id).await;

    assert!(matches!(result, Err(IptvError::AlreadyRefreshing)));
    refresh.await.expect("task").expect("refresh completes");
    assert!(harness.source(&source.id).last_sync_at.is_some());
}

#[tokio::test]
async fn added_source_keeps_its_channel_ids_on_refresh() {
    let harness = Harness::start().await;
    let source = harness
        .service
        .add_source(xtream_config(&harness, Some("s3cret")))
        .await
        .expect("source added");
    let added = harness.channels(&source.id);

    harness
        .service
        .refresh_source(&source.id)
        .await
        .expect("refresh");

    assert_eq!(added.len(), 1);
    assert_eq!(harness.channels(&source.id), added);
}

#[tokio::test]
async fn changing_xtream_credentials_keeps_channel_ids() {
    let harness = Harness::start().await;
    let source = harness
        .service
        .add_source(xtream_config(&harness, Some("s3cret")))
        .await
        .expect("source added");
    let before = harness.channels(&source.id);

    harness
        .service
        .update_source(&source.id, xtream_config(&harness, Some("rotated")))
        .await
        .expect("credentials changed");

    let after = harness.channels(&source.id);
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].id, before[0].id);
    assert!(before[0].stream_url.contains("/s3cret/"));
    assert!(after[0].stream_url.contains("/rotated/"));
}
