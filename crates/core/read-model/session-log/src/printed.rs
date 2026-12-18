//! What a transcript's lines print as.

/// The size of one entry as it prints: its JSON and its newline.
pub fn printed_len(entry: &daemon_proto::v1::LogEntry) -> u64 {
    serde_json::to_string(entry).map_or(0, |json| json.len() as u64 + 1)
}
