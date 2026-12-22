mod api;

use std::collections::HashMap;

use reqwest::Client;

use super::{
    Channel, ChannelId, ChannelIdAllocator, IptvError, IptvSource, SourceId, UNTITLED_CHANNEL_NAME,
};

use api::{LiveCategory, LiveStream, XtreamClient};

/// Xtream Codes account, limited to Live TV channels.
pub struct XtreamSource {
    source_id: SourceId,
    client: XtreamClient,
}

impl XtreamSource {
    pub fn new(
        source_id: SourceId,
        server_url: &str,
        username: &str,
        password: &str,
        client: Client,
    ) -> Result<Self, IptvError> {
        Ok(Self {
            source_id,
            client: XtreamClient::new(server_url, username, password, client)?,
        })
    }
}

impl IptvSource for XtreamSource {
    async fn fetch_channels(&self) -> Result<Vec<Channel>, IptvError> {
        log::info!("Loading Xtream source {}", self.source_id);

        let categories = self.client.live_categories().await?;
        let streams = self.client.live_streams().await?;
        log::info!(
            "Xtream Live TV loaded for source {}: {} streams in {} categories",
            self.source_id,
            streams.len(),
            categories.len()
        );

        let category_names = category_names_by_id(&categories);
        let mut ids = ChannelIdAllocator::new(self.source_id.clone());
        let channels = streams
            .iter()
            .map(|stream| {
                let stream_url = self.client.live_stream_url(&stream.stream_id)?;
                Ok(map_live_stream(
                    ids.allocate(&live_stream_key(&stream.stream_id)),
                    &self.source_id,
                    stream,
                    &category_names,
                    stream_url,
                ))
            })
            .collect::<Result<Vec<_>, IptvError>>()?;

        log::info!(
            "Imported {} channels from Xtream source {}",
            channels.len(),
            self.source_id
        );
        Ok(channels)
    }
}

fn category_names_by_id(categories: &[LiveCategory]) -> HashMap<&str, &str> {
    categories
        .iter()
        .map(|category| {
            (
                category.category_id.as_str(),
                category.category_name.as_str(),
            )
        })
        .collect()
}

fn channel_name(raw: &str) -> String {
    let name = raw.trim();
    if name.is_empty() {
        UNTITLED_CHANNEL_NAME.to_string()
    } else {
        name.to_string()
    }
}

/// Identity of a live stream: its `stream_id`, which survives renames, category
/// moves, credential changes and server URL changes. The prefix keeps it apart
/// from other Xtream id spaces (VOD, series) that reuse the same numbers.
fn live_stream_key(stream_id: &str) -> String {
    format!("live:{stream_id}")
}

/// `id` derives from `live_stream_key`.
fn map_live_stream(
    id: ChannelId,
    source_id: &SourceId,
    stream: &LiveStream,
    category_names: &HashMap<&str, &str>,
    stream_url: String,
) -> Channel {
    let group_name = stream
        .category_id
        .as_deref()
        .and_then(|category_id| category_names.get(category_id))
        .map(|name| name.to_string());

    Channel {
        id,
        source_id: source_id.clone(),
        external_id: Some(stream.stream_id.clone()),
        name: channel_name(&stream.name),
        logo_url: stream.stream_icon.clone(),
        group_name,
        stream_url,
    }
}

#[cfg(test)]
mod tests {
    use super::api::{parse_live_categories, parse_live_streams};
    use super::*;

    const CATEGORIES: &str = r#"[
        {"category_id": "5", "category_name": "News", "parent_id": 0},
        {"category_id": 7, "category_name": "Sports", "parent_id": 0}
    ]"#;

    const STREAMS: &str = r#"[
        {"num": 1, "name": "BBC One", "stream_type": "live", "stream_id": 123,
         "stream_icon": "http://cdn.example/bbc.png", "epg_channel_id": "bbc1.uk",
         "category_id": "5", "tv_archive": 0, "direct_source": ""},
        {"num": 2, "name": "Sky Sports", "stream_type": "live", "stream_id": "456",
         "stream_icon": "", "epg_channel_id": null, "category_id": 7},
        {"num": 3, "name": "Uncategorized", "stream_type": "live", "stream_id": 789,
         "stream_icon": null, "category_id": null}
    ]"#;

    fn client() -> XtreamClient {
        XtreamClient::new(
            "http://xtream.example:8080",
            "alice",
            "s3cret",
            Client::new(),
        )
        .expect("valid configuration")
    }

    fn mapped_channels() -> Vec<Channel> {
        let source_id = SourceId::from("source-x".to_string());
        let categories = parse_live_categories(CATEGORIES).expect("valid categories");
        let streams = parse_live_streams(STREAMS).expect("valid streams");
        let client = client();
        let names = category_names_by_id(&categories);
        let mut ids = ChannelIdAllocator::new(source_id.clone());
        streams
            .iter()
            .map(|stream| {
                let url = client.live_stream_url(&stream.stream_id).expect("url");
                map_live_stream(
                    ids.allocate(&live_stream_key(&stream.stream_id)),
                    &source_id,
                    stream,
                    &names,
                    url,
                )
            })
            .collect()
    }

    #[test]
    fn blank_stream_names_become_untitled_channels() {
        let source_id = SourceId::from("source-x".to_string());
        let streams = parse_live_streams(
            r#"[{"name": "  ", "stream_id": 1}, {"name": " BBC One ", "stream_id": 2}]"#,
        )
        .expect("valid streams");
        let client = client();
        let names = category_names_by_id(&[]);

        let channels = streams
            .iter()
            .map(|stream| {
                let url = client.live_stream_url(&stream.stream_id).expect("url");
                map_live_stream(
                    ChannelId::derive(&source_id, &stream.stream_id, 0),
                    &source_id,
                    stream,
                    &names,
                    url,
                )
            })
            .collect::<Vec<_>>();

        assert_eq!(channels[0].name, UNTITLED_CHANNEL_NAME);
        assert_eq!(channels[1].name, "BBC One");
    }

    #[test]
    fn channel_ids_derive_from_stream_id() {
        let channels = mapped_channels();
        let source_id = SourceId::from("source-x".to_string());

        assert_eq!(channels[0].id, ChannelId::derive(&source_id, "live:123", 0));
        assert_eq!(channels[1].id, ChannelId::derive(&source_id, "live:456", 0));
    }

    #[test]
    fn maps_stream_id_name_logo_and_group() {
        let channels = mapped_channels();

        assert_eq!(channels.len(), 3);
        let bbc = &channels[0];
        assert_eq!(bbc.source_id.as_str(), "source-x");
        assert_eq!(bbc.external_id.as_deref(), Some("123"));
        assert_eq!(bbc.name, "BBC One");
        assert_eq!(bbc.logo_url.as_deref(), Some("http://cdn.example/bbc.png"));
        assert_eq!(bbc.group_name.as_deref(), Some("News"));
    }

    #[test]
    fn accepts_numeric_and_string_identifiers() {
        let channels = mapped_channels();

        assert_eq!(channels[1].external_id.as_deref(), Some("456"));
        assert_eq!(channels[1].group_name.as_deref(), Some("Sports"));
        assert_eq!(channels[1].logo_url, None);
    }

    #[test]
    fn leaves_group_empty_when_category_is_unknown() {
        let channels = mapped_channels();

        assert_eq!(channels[2].group_name, None);
        assert_eq!(channels[2].logo_url, None);
    }

    #[test]
    fn generates_live_stream_url_from_configuration() {
        let channels = mapped_channels();

        assert_eq!(
            channels[0].stream_url,
            "http://xtream.example:8080/live/alice/s3cret/123.ts"
        );
    }

    #[test]
    fn stream_url_respects_server_base_path() {
        let client = XtreamClient::new("https://host.example/iptv", "u", "p", Client::new())
            .expect("valid configuration");

        assert_eq!(
            client.live_stream_url("1").expect("url"),
            "https://host.example/iptv/live/u/p/1.ts"
        );
    }

    #[test]
    fn treats_user_info_payload_as_authentication_failure() {
        let result = parse_live_streams(r#"{"user_info": {"auth": 0}}"#);

        assert!(matches!(result, Err(IptvError::Authentication)));
    }

    #[test]
    fn reports_unexpected_payloads_as_parsing_errors() {
        assert!(matches!(
            parse_live_streams("not json"),
            Err(IptvError::Parsing(_))
        ));
        assert!(matches!(
            parse_live_streams(r#"[{"name": "missing id"}]"#),
            Err(IptvError::Parsing(_))
        ));
    }

    #[test]
    fn rejects_invalid_configuration() {
        let http = Client::new();
        assert!(matches!(
            XtreamClient::new("not a url", "u", "p", http.clone()),
            Err(IptvError::InvalidSource(_))
        ));
        assert!(matches!(
            XtreamClient::new("ftp://host.example", "u", "p", http.clone()),
            Err(IptvError::InvalidSource(_))
        ));
        assert!(matches!(
            XtreamClient::new("http://host.example", "", "p", http),
            Err(IptvError::InvalidSource(_))
        ));
    }
}
