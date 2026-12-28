use super::*;

fn settings(pings: Pings) -> Config<'static> {
    Config {
        port: 4222,
        store_dir: Path::new("/data/bus/jetstream"),
        log_file: Path::new("/data/bus/nats.log"),
        pings,
    }
}

/// The server listens on the loopback and nowhere else, takes the key as its only credential, and keeps JetStream in the data directory.
#[test]
fn the_server_is_loopback_only_with_the_key_and_jetstream_in_the_data_directory() {
    let key = Token::from_bytes([0x3c; 32]);
    let text = settings(Pings::default()).text(&key);
    assert!(text.contains("host: \"127.0.0.1\"\n"));
    assert!(text.contains("port: 4222\n"));
    assert!(text.contains(&format!("token: \"{}\"", &*key.to_text())));
    assert!(text.contains("store_dir: \"/data/bus/jetstream\""));
    assert!(!text.contains("0.0.0.0") && !text.contains("::"));
}

/// A silent client is dropped within a minute by the defaults: the server asks every `interval`, and drops it at the
/// ask that finds more than `max_outstanding` unanswered.
#[test]
fn the_default_pings_drop_a_frozen_client_within_a_minute() {
    let pings = Pings::default();
    assert!(pings.drops_a_silent_client_within() < Duration::from_secs(60));
    let text = settings(pings).text(&Token::from_bytes([1; 32]));
    assert!(text.contains("ping_interval: \"15000ms\"\n"));
    assert!(text.contains("ping_max: 2\n"));
}

/// A path with a quote or a backslash is a string of the config, not a break out of it.
#[test]
fn a_path_cannot_break_out_of_its_string() {
    let config = Config {
        store_dir: Path::new("/d\"ata\\x\n}"),
        ..settings(Pings::default())
    };
    let text = config.text(&Token::from_bytes([1; 32]));
    assert!(text.contains("store_dir: \"/d\\\"ata\\\\x\\n}\""));
}
