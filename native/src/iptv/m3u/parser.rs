use std::collections::{HashMap, HashSet};

use crate::iptv::{Channel, ChannelIdAllocator, IptvError, SourceId, UNTITLED_CHANNEL_NAME};

const HEADER: &str = "#EXTM3U";
const ENTRY_PREFIX: &str = "#EXTINF:";
const TVG_ID: &str = "tvg-id";

/// `tvg-id` values playlists use for "no EPG id". Never an identity, even when
/// only one channel carries them; compared case-insensitively.
const PLACEHOLDER_TVG_IDS: [&str; 5] = ["none", "0", "-", "null", "n/a"];

/// Parses an M3U/M3U8 playlist into channels. Entries without a stream URL are
/// dropped and malformed `#EXTINF` lines never abort the whole playlist.
///
/// Channel ids derive from `tvg-id` when it is unique in the playlist, which
/// survives renames and stream URLs that rotate tokens or embed credentials.
/// A shared `tvg-id` is no identity: HD/SD variants share one, and playlists give
/// unrelated channels a placeholder. Shared `tvg-id`s, known placeholders
/// (`PLACEHOLDER_TVG_IDS`) and missing `tvg-id`s fall back to the stream URL.
/// Entries repeating a URL are told apart by playlist order, so removing the
/// first hands its id to the next. An unrecognized placeholder that a single
/// channel carries still acts as its identity: if that channel leaves and
/// another one becomes the only carrier, it inherits the id.
///
/// A channel gets a new id when its `tvg-id` appears, disappears, or starts or
/// stops being unique, and a URL-keyed channel gets one when its URL changes.
pub fn parse_playlist(content: &str, source_id: &SourceId) -> Result<Vec<Channel>, IptvError> {
    let mut lines = content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());

    match lines.next() {
        Some(first) if first.starts_with(HEADER) => {}
        _ => {
            return Err(IptvError::Parsing(
                "playlist does not start with #EXTM3U".to_string(),
            ))
        }
    }

    let mut entries = Vec::new();
    let mut pending: Option<EntryInfo> = None;

    for line in lines {
        if let Some(info) = line.strip_prefix(ENTRY_PREFIX) {
            if pending.is_some() {
                log::debug!("Dropping M3U entry without stream URL");
            }
            pending = Some(EntryInfo::parse(info));
        } else if line.starts_with('#') {
            // Other directives (#EXTVLCOPT, #EXTGRP, ...) are not needed yet.
        } else if let Some(info) = pending.take() {
            entries.push((info, line));
        } else {
            log::debug!("Ignoring M3U stream URL without #EXTINF entry");
        }
    }

    if pending.is_some() {
        log::debug!("Dropping trailing M3U entry without stream URL");
    }

    let mut tvg_id_counts = HashMap::<&str, usize>::new();
    for (info, _) in &entries {
        if let Some(tvg_id) = info
            .attribute(TVG_ID)
            .filter(|tvg_id| !is_placeholder_tvg_id(tvg_id))
        {
            *tvg_id_counts.entry(tvg_id).or_default() += 1;
        }
    }
    let unique_tvg_ids = tvg_id_counts
        .into_iter()
        .filter(|(_, count)| *count == 1)
        .map(|(tvg_id, _)| tvg_id.to_string())
        .collect::<HashSet<_>>();

    let mut ids = ChannelIdAllocator::new(source_id.clone());
    Ok(entries
        .into_iter()
        .map(|(info, stream_url)| {
            info.into_channel(&mut ids, &unique_tvg_ids, source_id, stream_url)
        })
        .collect())
}

struct EntryInfo {
    name: String,
    attributes: HashMap<String, String>,
}

impl EntryInfo {
    /// Parses the payload after `#EXTINF:`, e.g. `-1 tvg-id="a" group-title="B",Name`.
    fn parse(info: &str) -> Self {
        let (attributes_part, name) = split_at_name_separator(info);
        Self {
            name: name.trim().to_string(),
            attributes: parse_attributes(attributes_part),
        }
    }

    fn into_channel(
        mut self,
        ids: &mut ChannelIdAllocator,
        unique_tvg_ids: &HashSet<String>,
        source_id: &SourceId,
        stream_url: &str,
    ) -> Channel {
        let external_id = self.take_attribute(TVG_ID);
        let identity_tvg_id = external_id
            .as_deref()
            .filter(|tvg_id| unique_tvg_ids.contains(*tvg_id));
        let id = ids.allocate(&natural_key(identity_tvg_id, stream_url));
        let logo_url = self.take_attribute("tvg-logo");
        let group_name = self.take_attribute("group-title");
        let name = if self.name.is_empty() {
            self.take_attribute("tvg-name")
                .unwrap_or_else(|| UNTITLED_CHANNEL_NAME.to_string())
        } else {
            self.name
        };

        Channel {
            id,
            source_id: source_id.clone(),
            external_id,
            name,
            logo_url,
            group_name,
            stream_url: stream_url.to_string(),
        }
    }

    fn attribute(&self, key: &str) -> Option<&str> {
        self.attributes
            .get(key)
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    }

    fn take_attribute(&mut self, key: &str) -> Option<String> {
        self.attributes
            .remove(key)
            .filter(|value| !value.is_empty())
    }
}

fn is_placeholder_tvg_id(tvg_id: &str) -> bool {
    PLACEHOLDER_TVG_IDS
        .iter()
        .any(|placeholder| placeholder.eq_ignore_ascii_case(tvg_id))
}

/// Identity of an entry within its playlist. Prefixes keep `tvg-id` and URL keys
/// from ever colliding.
fn natural_key(tvg_id: Option<&str>, stream_url: &str) -> String {
    match tvg_id {
        Some(tvg_id) => format!("tvg-id:{tvg_id}"),
        None => format!("url:{stream_url}"),
    }
}

/// Splits on the last comma that is not inside double quotes. Channel names may
/// themselves contain commas only when they follow the attribute list, so the
/// first unquoted comma after the attributes is the separator.
fn split_at_name_separator(info: &str) -> (&str, &str) {
    let mut is_quoted = false;
    for (index, character) in info.char_indices() {
        match character {
            '"' => is_quoted = !is_quoted,
            ',' if !is_quoted => return (&info[..index], &info[index + 1..]),
            _ => {}
        }
    }
    (info, "")
}

/// Parses `key="value"` and `key=value` pairs, ignoring the leading duration.
/// Values are trimmed, so a blank value counts as missing.
fn parse_attributes(input: &str) -> HashMap<String, String> {
    let mut attributes = HashMap::new();
    let mut rest = input;

    while let Some(equals_index) = rest.find('=') {
        let key = rest[..equals_index]
            .rsplit(char::is_whitespace)
            .next()
            .unwrap_or_default()
            .trim();
        let after_equals = &rest[equals_index + 1..];

        let (value, remaining) = if let Some(quoted) = after_equals.strip_prefix('"') {
            match quoted.find('"') {
                Some(end) => (&quoted[..end], &quoted[end + 1..]),
                None => (quoted, ""),
            }
        } else {
            match after_equals.find(char::is_whitespace) {
                Some(end) => (&after_equals[..end], &after_equals[end..]),
                None => (after_equals, ""),
            }
        };

        if !key.is_empty() {
            attributes.insert(key.to_ascii_lowercase(), value.trim().to_string());
        }
        rest = remaining;
    }

    attributes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::iptv::ChannelId;

    fn parse(content: &str) -> Vec<Channel> {
        parse_playlist(content, &SourceId::from("source-1".to_string())).expect("valid playlist")
    }

    #[test]
    fn parses_basic_playlist() {
        let channels = parse("#EXTM3U\n#EXTINF:-1,BBC One\nhttp://example.com/bbc\n");

        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].name, "BBC One");
        assert_eq!(channels[0].stream_url, "http://example.com/bbc");
        assert_eq!(channels[0].source_id.as_str(), "source-1");
        assert_eq!(channels[0].external_id, None);
        assert_eq!(channels[0].logo_url, None);
        assert_eq!(channels[0].group_name, None);
    }

    #[test]
    fn parses_full_metadata() {
        let channels = parse(concat!(
            "#EXTM3U\n\n",
            "#EXTINF:-1 tvg-id=\"bbc1.uk\" tvg-logo=\"https://example.com/bbc.png\" group-title=\"UK\",BBC One\n",
            "http://provider.example/live/123\n",
        ));

        assert_eq!(channels.len(), 1);
        let channel = &channels[0];
        assert_eq!(channel.external_id.as_deref(), Some("bbc1.uk"));
        assert_eq!(channel.name, "BBC One");
        assert_eq!(
            channel.logo_url.as_deref(),
            Some("https://example.com/bbc.png")
        );
        assert_eq!(channel.group_name.as_deref(), Some("UK"));
        assert_eq!(channel.stream_url, "http://provider.example/live/123");
    }

    #[test]
    fn tolerates_missing_optional_metadata() {
        let channels = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"\" tvg-logo=\"\",Plain Channel\n",
            "http://example.com/plain\n",
        ));

        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].name, "Plain Channel");
        assert_eq!(channels[0].external_id, None);
        assert_eq!(channels[0].logo_url, None);
        assert_eq!(channels[0].group_name, None);
    }

    #[test]
    fn extracts_multiple_groups() {
        let channels = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 group-title=\"News\",Channel A\nhttp://example.com/a\n",
            "#EXTINF:-1 group-title=\"Sports\",Channel B\nhttp://example.com/b\n",
            "#EXTINF:-1 group-title=\"News\",Channel C\nhttp://example.com/c\n",
        ));

        let groups: Vec<_> = channels.iter().map(|c| c.group_name.as_deref()).collect();
        assert_eq!(groups, vec![Some("News"), Some("Sports"), Some("News")]);
    }

    #[test]
    fn keeps_commas_and_quotes_in_names_and_attributes() {
        let channels = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-name=\"News, 24h\" group-title=\"UK, Ireland\",BBC News, 24h\n",
            "http://example.com/news\n",
        ));

        assert_eq!(channels[0].name, "BBC News, 24h");
        assert_eq!(channels[0].group_name.as_deref(), Some("UK, Ireland"));
    }

    #[test]
    fn malformed_entry_does_not_break_the_playlist() {
        let channels = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:garbage without separator\nhttp://example.com/garbage\n",
            "#EXTINF:-1 tvg-id=\"unterminated,Broken\nhttp://example.com/broken\n",
            "#EXTINF:-1,Valid\nhttp://example.com/valid\n",
        ));

        assert_eq!(channels.len(), 3);
        assert_eq!(channels[0].name, UNTITLED_CHANNEL_NAME);
        assert_eq!(channels[1].name, UNTITLED_CHANNEL_NAME);
        assert_eq!(channels[2].name, "Valid");
        assert_eq!(channels[2].stream_url, "http://example.com/valid");
    }

    #[test]
    fn drops_entries_without_stream_url() {
        let channels = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1,Orphan Without URL\n",
            "#EXTINF:-1,Second\nhttp://example.com/second\n",
            "#EXTINF:-1,Trailing Orphan\n",
        ));

        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].name, "Second");
    }

    #[test]
    fn ignores_urls_and_directives_without_entry() {
        let channels = parse(concat!(
            "#EXTM3U url-tvg=\"http://example.com/epg.xml\"\n",
            "http://example.com/stray\n",
            "#EXTVLCOPT:http-user-agent=Vela\n",
            "#EXTINF:-1,Only\nhttp://example.com/only\n",
        ));

        assert_eq!(channels.len(), 1);
        assert_eq!(channels[0].name, "Only");
    }

    #[test]
    fn falls_back_to_tvg_name_then_placeholder_when_name_is_missing() {
        let channels = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-name=\"Named By Attribute\",\nhttp://example.com/attr\n",
            "#EXTINF:-1,\nhttp://example.com/nameless\n",
        ));

        assert_eq!(channels[0].name, "Named By Attribute");
        assert_eq!(channels[1].name, UNTITLED_CHANNEL_NAME);
    }

    #[test]
    fn untitled_channel_name_never_exposes_the_stream_url() {
        let channels =
            parse("#EXTM3U\n#EXTINF:-1,\nhttp://host.example/live/alice/s3cret/123.ts\n");

        assert_eq!(channels[0].name, UNTITLED_CHANNEL_NAME);
        assert!(!channels[0].name.contains("s3cret"));
    }

    fn ids(channels: &[Channel]) -> Vec<&str> {
        channels.iter().map(|channel| channel.id.as_str()).collect()
    }

    fn source_1() -> SourceId {
        SourceId::from("source-1".to_string())
    }

    #[test]
    fn channel_ids_are_stable_across_parses() {
        let playlist = concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"bbc1.uk\",BBC One\nhttp://example.com/bbc1\n",
            "#EXTINF:-1,BBC Two\nhttp://example.com/bbc2\n",
        );

        let first = parse(playlist);

        assert_eq!(ids(&first), ids(&parse(playlist)));
        assert_ne!(first[0].id, first[1].id);
    }

    #[test]
    fn channel_ids_derive_from_tvg_id_then_stream_url() {
        let channels = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"bbc1.uk\",BBC One\nhttp://example.com/bbc1\n",
            "#EXTINF:-1,BBC Two\nhttp://example.com/bbc2\n",
        ));

        assert_eq!(
            channels[0].id,
            ChannelId::derive(&source_1(), "tvg-id:bbc1.uk", 0)
        );
        assert_eq!(
            channels[1].id,
            ChannelId::derive(&source_1(), "url:http://example.com/bbc2", 0)
        );
    }

    #[test]
    fn tvg_id_keeps_the_id_when_name_group_and_url_change() {
        let before = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"bbc1.uk\" group-title=\"UK\",BBC One\n",
            "http://example.com/u/old-pass/1.ts?token=a\n",
        ));
        let after = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1,New Channel\nhttp://example.com/new\n",
            "#EXTINF:-1 tvg-id=\"bbc1.uk\" group-title=\"News\",BBC One HD\n",
            "http://mirror.example/u/new-pass/1.ts?token=b\n",
        ));

        assert_eq!(after[1].id, before[0].id);
    }

    #[test]
    fn url_keyed_channels_keep_their_id_when_metadata_changes() {
        let before =
            parse("#EXTM3U\n#EXTINF:-1 group-title=\"UK\",BBC Two\nhttp://example.com/bbc2\n");
        let after =
            parse("#EXTM3U\n#EXTINF:-1 group-title=\"News\",BBC Two HD\nhttp://example.com/bbc2\n");

        assert_eq!(after[0].id, before[0].id);
    }

    #[test]
    fn tvg_id_and_url_keys_never_collide() {
        let channels = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"http://example.com/a\",By tvg-id\nhttp://example.com/b\n",
            "#EXTINF:-1,By URL\nhttp://example.com/a\n",
        ));

        assert_ne!(channels[0].id, channels[1].id);
    }

    #[test]
    fn channels_sharing_a_tvg_id_or_url_get_distinct_ids() {
        let channels = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"bbc1.uk\",BBC One HD\nhttp://example.com/bbc1-hd\n",
            "#EXTINF:-1 tvg-id=\"bbc1.uk\",BBC One SD\nhttp://example.com/bbc1-sd\n",
            "#EXTINF:-1 group-title=\"News\",BBC News\nhttp://example.com/news\n",
            "#EXTINF:-1 group-title=\"UK\",BBC News\nhttp://example.com/news\n",
        ));

        assert_ne!(channels[0].id, channels[1].id);
        assert_ne!(channels[2].id, channels[3].id);
    }

    #[test]
    fn shared_placeholder_tvg_ids_fall_back_to_the_stream_url() {
        let before = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"none\",Channel A\nhttp://example.com/a\n",
            "#EXTINF:-1 tvg-id=\"none\",Channel B\nhttp://example.com/b\n",
            "#EXTINF:-1 tvg-id=\"none\",Channel C\nhttp://example.com/c\n",
        ));
        let after = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"none\",Channel B\nhttp://example.com/b\n",
            "#EXTINF:-1 tvg-id=\"none\",Channel C\nhttp://example.com/c\n",
        ));

        assert_eq!(
            before[1].id,
            ChannelId::derive(&source_1(), "url:http://example.com/b", 0)
        );
        assert_eq!(ids(&after), ids(&before[1..]));
        assert_eq!(after[0].external_id.as_deref(), Some("none"));
    }

    #[test]
    fn placeholder_tvg_id_is_no_identity_even_when_unique() {
        let channels = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"None\",Channel A\nhttp://example.com/a\n",
            "#EXTINF:-1,Channel B\nhttp://example.com/b\n",
        ));

        assert_eq!(channels[0].external_id.as_deref(), Some("None"));
        assert_eq!(
            channels[0].id,
            ChannelId::derive(&source_1(), "url:http://example.com/a", 0)
        );
    }

    #[test]
    fn tvg_id_that_stops_being_unique_falls_back_to_the_stream_url() {
        let before =
            parse("#EXTM3U\n#EXTINF:-1 tvg-id=\"bbc1.uk\",BBC One\nhttp://example.com/bbc1\n");
        let after = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\"bbc1.uk\",BBC One\nhttp://example.com/bbc1\n",
            "#EXTINF:-1 tvg-id=\"bbc1.uk\",BBC One HD\nhttp://example.com/bbc1-hd\n",
        ));

        assert_eq!(
            after[0].id,
            ChannelId::derive(&source_1(), "url:http://example.com/bbc1", 0)
        );
        assert_ne!(after[0].id, before[0].id);
    }

    #[test]
    fn blank_tvg_id_falls_back_to_the_stream_url() {
        let channels = parse("#EXTM3U\n#EXTINF:-1 tvg-id=\"  \",Blank\nhttp://example.com/blank\n");

        assert_eq!(channels[0].external_id, None);
        assert_eq!(
            channels[0].id,
            ChannelId::derive(&source_1(), "url:http://example.com/blank", 0)
        );
    }

    #[test]
    fn trims_attribute_values() {
        let channels = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-id=\" bbc1.uk \" tvg-logo=\" https://example.com/bbc.png \" group-title=\" UK \",BBC One\n",
            "http://example.com/bbc1\n",
        ));

        assert_eq!(channels[0].external_id.as_deref(), Some("bbc1.uk"));
        assert_eq!(
            channels[0].logo_url.as_deref(),
            Some("https://example.com/bbc.png")
        );
        assert_eq!(channels[0].group_name.as_deref(), Some("UK"));
    }

    /// Entries repeating a stream URL are numbered by playlist order, so removing
    /// the first one hands its id to the next. Intended: they are the same stream.
    #[test]
    fn removing_the_first_repeated_url_hands_its_id_to_the_next() {
        let before = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 group-title=\"News\",BBC News\nhttp://example.com/news\n",
            "#EXTINF:-1 group-title=\"UK\",BBC News\nhttp://example.com/news\n",
        ));
        let after =
            parse("#EXTM3U\n#EXTINF:-1 group-title=\"UK\",BBC News\nhttp://example.com/news\n");

        assert_eq!(after[0].id, before[0].id);
        assert_ne!(after[0].id, before[1].id);
    }

    #[test]
    fn channel_ids_differ_between_sources() {
        let playlist = "#EXTM3U\n#EXTINF:-1,BBC One\nhttp://example.com/bbc1\n";

        let first = parse_playlist(playlist, &SourceId::from("a".to_string())).expect("valid");
        let second = parse_playlist(playlist, &SourceId::from("b".to_string())).expect("valid");

        assert_ne!(first[0].id, second[0].id);
    }

    #[test]
    fn rejects_content_without_header() {
        let result = parse_playlist(
            "#EXTINF:-1,BBC One\nhttp://example.com/bbc\n",
            &SourceId::from("source-1".to_string()),
        );

        assert!(matches!(result, Err(IptvError::Parsing(_))));
    }
}
