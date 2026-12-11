use crate::sealing::{Sealing, SealingError, TestSealing};

/// A sealed value is not the plaintext, opens only for the project and field it
/// was sealed for, and refuses to open for another field.
#[test]
fn a_value_opens_only_for_the_field_it_was_sealed_for() {
    let sealed = TestSealing.seal("p", "TOKEN", b"sk-secret").unwrap();
    assert_ne!(sealed, b"sk-secret".to_vec());
    assert_eq!(
        TestSealing.open("p", "TOKEN", &sealed).unwrap(),
        b"sk-secret"
    );
    assert!(matches!(
        TestSealing.open("p", "OTHER", &sealed),
        Err(SealingError::Open { .. })
    ));
}
