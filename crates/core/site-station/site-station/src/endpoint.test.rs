use super::EndpointRecord;

/// A record reads back as it was written, for IPv4 and IPv6 loopback.
#[test]
fn a_record_reads_back_as_it_was_written() {
    let v4 = EndpointRecord::loopback(40123);
    assert_eq!(v4.to_text(), "127.0.0.1:40123\n");
    assert_eq!(EndpointRecord::parse(&v4.to_text()), Some(v4));
    let v6 = EndpointRecord {
        host: "::1".to_string(),
        port: 7,
    };
    assert_eq!(v6.to_text(), "[::1]:7\n");
    assert_eq!(EndpointRecord::parse(&v6.to_text()), Some(v6));
}

/// Anything that is not loopback and a port is no record: an exported or garbled file never sends
/// a client off the machine.
#[test]
fn a_record_that_is_not_loopback_and_a_port_is_none() {
    for text in [
        "0.0.0.0:80\n",
        "10.0.0.2:80",
        "example.com:80",
        "127.0.0.1\n",
        "127.0.0.1:0\n",
        "127.0.0.1:99999\n",
        "",
    ] {
        assert_eq!(EndpointRecord::parse(text), None, "{text:?}");
    }
}
