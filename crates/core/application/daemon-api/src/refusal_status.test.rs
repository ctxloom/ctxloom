use angzarr_embedded::markup::TypedRefusal;

use super::of_type;

/// A refusal of a listed domain is answered under the status its message declares.
#[test]
fn test_a_listed_domains_refusal_is_answered_under_its_declared_status() {
    let unknown = sessions::SessionUnknown {
        harp: "x".to_string(),
    };
    let packed = TypedRefusal::of(&unknown).packed().clone();
    let declared = <sessions::SessionUnknown as sessions::Refusal>::REFUSAL_STATUS;
    assert_eq!(of_type(&packed.type_url), declared);
}

/// A refusal no listed domain declares is answered the unmet-precondition status.
#[test]
fn test_an_unlisted_refusal_is_answered_unmet_precondition() {
    assert_eq!(
        of_type("/not.a.Refusal"),
        run_ports::Infrastructure::Unmet.status()
    );
}
