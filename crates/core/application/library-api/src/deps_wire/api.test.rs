use super::*;

/// Each item word maps to its wire kind, mcp maps to the MCP-server kind, and an unknown word is unspecified.
#[test]
fn test_each_word_is_its_kind_and_mcp_is_an_mcp_server() {
    let kinds = [
        ("bundle", v1::ItemKind::Bundle),
        ("fragment", v1::ItemKind::Fragment),
        ("command", v1::ItemKind::Command),
        ("skill", v1::ItemKind::Skill),
        ("mcp", v1::ItemKind::McpServer),
        ("profile", v1::ItemKind::Profile),
        ("hook", v1::ItemKind::Hook),
        ("prompt", v1::ItemKind::Unspecified),
    ];
    for (word, kind) in kinds {
        assert_eq!(item_kind(word), kind as i32, "{word}");
    }
}

/// A count too large for the wire's 32 bits saturates at the maximum instead of wrapping.
#[test]
fn test_a_count_saturates_at_the_32_bit_limit() {
    assert_eq!(count(7), 7);
    assert_eq!(count(u64::from(u32::MAX) + 1), u32::MAX);
}
