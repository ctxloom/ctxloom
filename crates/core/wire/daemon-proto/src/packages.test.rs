//! The `ctxloom-api` header's grammar: read, rendered, and narrowed.

use super::{Packages, Unreadable};

fn listed(packages: &Packages) -> Vec<&str> {
    packages.iter().collect()
}

/// A `ctxloom-api` header's comma-separated packages are read in the order given.
#[test]
fn a_list_of_packages_reads_in_the_order_given() {
    let read = Packages::read("ctxloom.sessions.v1,ctxloom.v1").unwrap();
    assert_eq!(listed(&read), ["ctxloom.sessions.v1", "ctxloom.v1"]);
}

/// Optional whitespace, including tabs, around the commas is allowed.
#[test]
fn optional_whitespace_around_the_commas_is_allowed() {
    let read = Packages::read(" ctxloom.v1 ,\tctxloom.runs.v2 ").unwrap();
    assert_eq!(listed(&read), ["ctxloom.v1", "ctxloom.runs.v2"]);
}

/// Blank text and empty list elements name no package rather than being an error.
#[test]
fn blank_text_and_empty_elements_name_no_package() {
    assert!(Packages::read("").unwrap().is_empty());
    assert!(Packages::read("  ").unwrap().is_empty());
    let read = Packages::read(",ctxloom.v1,,").unwrap();
    assert_eq!(listed(&read), ["ctxloom.v1"]);
}

/// Naming one family twice with different versions is unreadable.
#[test]
fn a_family_named_twice_does_not_read() {
    let text = "ctxloom.v1,ctxloom.v2";
    assert_eq!(
        Packages::read(text),
        Err(Unreadable {
            text: text.to_string()
        })
    );
}

/// Text that is not a versioned package of a ctxloom family, such as a bad version, another family, wrong case or a separator other than a comma, does not read.
#[test]
fn what_is_not_a_package_of_a_ctxloom_family_does_not_read() {
    for text in [
        "ctxloom",
        "ctxloom.v",
        "ctxloom.vx",
        "ctxloom.v1x",
        "other.v1",
        "ctxloom.Sessions.v1",
        "ctxloom..v1",
        "ctxloom.v1 ctxloom.runs.v1",
        "ctxloom=1-1",
    ] {
        assert!(Packages::read(text).is_err(), "{text:?}");
    }
}

/// Packages render to header text that reads back to the same packages.
#[test]
fn the_text_of_what_was_read_reads_back_the_same() {
    let packages = Packages::of(["ctxloom.v1", "ctxloom.trust.v1"]);
    assert_eq!(packages.text(), "ctxloom.v1,ctxloom.trust.v1");
    assert_eq!(Packages::read(&packages.text()).unwrap(), packages);
}

/// A single family is narrowed out of an offer of several, and a family the offer lacks narrows to nothing.
#[test]
fn a_family_alone_is_narrowed_out_of_an_offer() {
    let offer = Packages::of(["ctxloom.v1", "ctxloom.sessions.v1"]);
    assert_eq!(offer.of_family("ctxloom"), Packages::of(["ctxloom.v1"]));
    assert!(offer.of_family("ctxloom.runs").is_empty());
}

/// An unreadable-header error carries its message and quotes the offending text.
#[test]
fn an_unreadable_text_says_what_it_was() {
    let said = Unreadable {
        text: "x".to_string(),
    }
    .to_string();
    assert!(said.starts_with(super::errmsg::UNREADABLE));
    assert!(said.ends_with("\"x\""));
}
