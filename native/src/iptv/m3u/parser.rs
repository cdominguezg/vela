use std::collections::HashMap;

use crate::iptv::{Channel, ChannelId, IptvError, SourceId};

const HEADER: &str = "#EXTM3U";
const ENTRY_PREFIX: &str = "#EXTINF:";

/// Parses an M3U/M3U8 playlist into channels. Entries without a stream URL are
/// dropped and malformed `#EXTINF` lines never abort the whole playlist.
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

    let mut channels = Vec::new();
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
            channels.push(info.into_channel(source_id, line));
        } else {
            log::debug!("Ignoring M3U stream URL without #EXTINF entry");
        }
    }

    if pending.is_some() {
        log::debug!("Dropping trailing M3U entry without stream URL");
    }

    Ok(channels)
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

    fn into_channel(mut self, source_id: &SourceId, stream_url: &str) -> Channel {
        let external_id = self.take_attribute("tvg-id");
        let logo_url = self.take_attribute("tvg-logo");
        let group_name = self.take_attribute("group-title");
        let name = if self.name.is_empty() {
            self.take_attribute("tvg-name")
                .unwrap_or_else(|| stream_url.to_string())
        } else {
            self.name
        };

        Channel {
            id: ChannelId::generate(),
            source_id: source_id.clone(),
            external_id,
            name,
            logo_url,
            group_name,
            stream_url: stream_url.to_string(),
        }
    }

    fn take_attribute(&mut self, key: &str) -> Option<String> {
        self.attributes
            .remove(key)
            .filter(|value| !value.is_empty())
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
            attributes.insert(key.to_ascii_lowercase(), value.to_string());
        }
        rest = remaining;
    }

    attributes
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(channels[0].name, "http://example.com/garbage");
        assert_eq!(channels[1].name, "http://example.com/broken");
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
    fn falls_back_to_tvg_name_then_url_when_name_is_missing() {
        let channels = parse(concat!(
            "#EXTM3U\n",
            "#EXTINF:-1 tvg-name=\"Named By Attribute\",\nhttp://example.com/attr\n",
            "#EXTINF:-1,\nhttp://example.com/nameless\n",
        ));

        assert_eq!(channels[0].name, "Named By Attribute");
        assert_eq!(channels[1].name, "http://example.com/nameless");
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
