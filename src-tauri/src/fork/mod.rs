#[cfg(test)]
mod tests {
    use base64::Engine;

    #[test]
    fn the_app_replaces_the_official_one_and_updates_only_from_our_feed_with_our_key() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        assert_eq!(config["identifier"], "io.spoolr.trove");
        assert_eq!(config["productName"], "Trove");
        assert!(config.get("mainBinaryName").is_none());
        let updater = &config["plugins"]["updater"];
        assert_eq!(updater["endpoints"], serde_json::json!(["https://releases.kayzel.com/trove/stable/latest.json"]));
        let key = base64::engine::general_purpose::STANDARD.decode(updater["pubkey"].as_str().unwrap()).unwrap();
        assert!(String::from_utf8(key).unwrap().contains("minisign public key: 7820AD8A27688B07"));
    }
}
