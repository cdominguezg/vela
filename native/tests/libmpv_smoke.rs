//! Verifies that the linked libmpv loads, initializes and decodes the codecs
//! IPTV streams commonly use.

use libmpv2::Mpv;

#[test]
fn libmpv_initializes_and_reports_its_version() {
    let mpv = Mpv::new().expect("initialize libmpv");

    let version: String = mpv.get_property("mpv-version").expect("mpv-version");

    assert!(version.starts_with("mpv "), "unexpected version: {version}");
}

#[test]
fn libmpv_provides_the_iptv_decoders() {
    let mpv = Mpv::new().expect("initialize libmpv");
    let decoders: String = mpv.get_property("decoder-list").expect("decoder-list");

    for codec in ["h264", "hevc", "mpeg2video", "aac", "ac3", "eac3", "mp2"] {
        assert!(
            decoders.contains(&format!("\"codec\":\"{codec}\"")),
            "missing {codec} decoder"
        );
    }
}
