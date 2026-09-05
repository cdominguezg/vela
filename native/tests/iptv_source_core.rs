mod support;

use reqwest::Client;
use vela_lib::db::Database;
use vela_lib::iptv::m3u::M3uSource;
use vela_lib::iptv::xtream::XtreamSource;
use vela_lib::iptv::{
    ChannelRepository, IptvError, IptvSource, SourceConfig, SourceRepository, SourceType,
};

use support::Response;

const PLAYLIST: &str = concat!(
    "#EXTM3U\n",
    "#EXTINF:-1 tvg-id=\"bbc1.uk\" tvg-logo=\"https://example.com/bbc.png\" group-title=\"UK\",BBC One\n",
    "http://provider.example/live/123\n",
    "#EXTINF:-1 group-title=\"UK\",BBC Two\n",
    "http://provider.example/live/124\n",
);

const LIVE_CATEGORIES: &str = r#"[{"category_id": "1", "category_name": "News", "parent_id": 0}]"#;
const LIVE_STREAMS: &str = r#"[
    {"num": 1, "name": "BBC One", "stream_type": "live", "stream_id": 123, "stream_icon": "http://cdn.example/bbc.png", "category_id": "1"},
    {"num": 2, "name": "Local", "stream_type": "live", "stream_id": 124, "stream_icon": "", "category_id": "99"}
]"#;

fn source_config(source_type: SourceType, url: &str) -> SourceConfig {
    SourceConfig {
        name: "Test".to_string(),
        source_type,
        url: url.to_string(),
        username: None,
        password: None,
    }
}

#[tokio::test]
async fn m3u_source_fetches_normalizes_and_persists_channels() {
    let server = support::start(|target| match target {
        "/list.m3u" => Response::ok(PLAYLIST),
        _ => Response::status(404),
    })
    .await;
    let database = Database::open_in_memory().expect("database");
    let playlist_url = format!("{}/list.m3u", server.base_url);
    let source = SourceRepository::new(&database)
        .create_source(source_config(SourceType::M3u, &playlist_url))
        .expect("create source");

    let provider = M3uSource::new(source.id.clone(), &source.url, Client::new()).expect("provider");
    let channels = provider.fetch_channels().await.expect("fetch channels");
    ChannelRepository::new(&database)
        .replace_channels_for_source(&source.id, &channels)
        .expect("replace channels");

    let stored = ChannelRepository::new(&database)
        .list_channels_by_source(&source.id)
        .expect("list channels");
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[0].external_id.as_deref(), Some("bbc1.uk"));
    assert_eq!(stored[0].name, "BBC One");
    assert_eq!(
        stored[0].logo_url.as_deref(),
        Some("https://example.com/bbc.png")
    );
    assert_eq!(stored[0].group_name.as_deref(), Some("UK"));
    assert_eq!(stored[0].stream_url, "http://provider.example/live/123");
    assert_eq!(stored[1].name, "BBC Two");
    assert_eq!(stored, channels);
}

#[tokio::test]
async fn m3u_source_rejects_unsuccessful_responses() {
    let server = support::start(|target| match target {
        "/forbidden.m3u" => Response::status(403),
        _ => Response::status(500),
    })
    .await;
    let source_id = vela_lib::iptv::SourceId::generate();

    let forbidden = M3uSource::new(
        source_id.clone(),
        &format!("{}/forbidden.m3u", server.base_url),
        Client::new(),
    )
    .expect("provider");
    let failing = M3uSource::new(
        source_id,
        &format!("{}/failing.m3u", server.base_url),
        Client::new(),
    )
    .expect("provider");

    assert!(matches!(
        forbidden.fetch_channels().await,
        Err(IptvError::Authentication)
    ));
    assert!(matches!(
        failing.fetch_channels().await,
        Err(IptvError::Network(_))
    ));
}

#[tokio::test]
async fn xtream_source_fetches_normalizes_and_persists_channels() {
    let server = support::start(|target| {
        if !target.starts_with("/player_api.php?") {
            return Response::status(404);
        }
        if !target.contains("username=alice&password=s3cret") {
            return Response::status(401);
        }
        if target.ends_with("action=get_live_categories") {
            return Response::ok(LIVE_CATEGORIES);
        }
        if target.ends_with("action=get_live_streams") {
            return Response::ok(LIVE_STREAMS);
        }
        Response::status(404)
    })
    .await;
    let database = Database::open_in_memory().expect("database");
    let source = SourceRepository::new(&database)
        .create_source(SourceConfig {
            username: Some("alice".to_string()),
            password: Some("s3cret".to_string()),
            ..source_config(SourceType::Xtream, &server.base_url)
        })
        .expect("create source");

    let provider = XtreamSource::new(
        source.id.clone(),
        &source.url,
        source.username.as_deref().unwrap_or_default(),
        source.password.as_deref().unwrap_or_default(),
        Client::new(),
    )
    .expect("provider");
    let channels = provider.fetch_channels().await.expect("fetch channels");
    ChannelRepository::new(&database)
        .replace_channels_for_source(&source.id, &channels)
        .expect("replace channels");

    let stored = ChannelRepository::new(&database)
        .list_channels_by_source(&source.id)
        .expect("list channels");
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[0].external_id.as_deref(), Some("123"));
    assert_eq!(stored[0].name, "BBC One");
    assert_eq!(
        stored[0].logo_url.as_deref(),
        Some("http://cdn.example/bbc.png")
    );
    assert_eq!(stored[0].group_name.as_deref(), Some("News"));
    assert_eq!(
        stored[0].stream_url,
        format!("{}/live/alice/s3cret/123.ts", server.base_url)
    );
    assert_eq!(stored[1].group_name, None);
    assert_eq!(stored[1].logo_url, None);
    assert_eq!(stored, channels);
}

#[tokio::test]
async fn xtream_source_reports_authentication_failures() {
    let server = support::start(|_| Response::status(401)).await;

    let provider = XtreamSource::new(
        vela_lib::iptv::SourceId::generate(),
        &server.base_url,
        "alice",
        "wrong",
        Client::new(),
    )
    .expect("provider");

    assert!(matches!(
        provider.fetch_channels().await,
        Err(IptvError::Authentication)
    ));
}
