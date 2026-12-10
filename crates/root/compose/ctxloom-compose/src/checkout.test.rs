//! A checkout's harp: read without minting, minted once, kept.

use super::*;
use crate::fixtures::{fs, root};

/// Reading a checkout's harp never creates one; a never-read tree has none and no file appears.
#[test]
fn a_tree_never_read_has_no_checkout_harp_and_reading_mints_none() {
    let root = root();
    let app = root.root().join(".ctxloom");
    let fs = fs();
    assert_eq!(checkout_harp(fs.as_ref(), &app).unwrap(), None);
    assert!(!fs.exists(&checkout_file(&app)).unwrap());
}

/// The first mint writes the harp to state/checkout, and every later mint or read returns the same one without minting again.
#[test]
fn the_first_read_mints_the_harp_into_state_checkout_and_every_later_one_keeps_it() {
    let root = root();
    let app = root.root().join(".ctxloom");
    let fs = fs();
    let harp = mint_checkout_harp(fs.as_ref(), &app, || "brisk-copper-moth".to_string()).unwrap();
    assert_eq!(harp, "brisk-copper-moth");
    assert_eq!(checkout_file(&app), app.join("state").join("checkout"));
    assert_eq!(
        fs.read_to_string(&checkout_file(&app)).unwrap(),
        "brisk-copper-moth\n"
    );
    let again = mint_checkout_harp(fs.as_ref(), &app, || unreachable!("minted once")).unwrap();
    assert_eq!(again, harp);
    assert_eq!(checkout_harp(fs.as_ref(), &app).unwrap(), Some(harp));
}

/// A checkout file left empty by an interrupted mint counts as none and is minted anew.
#[test]
fn a_mint_cut_short_is_minted_again() {
    let root = root();
    let app = root.root().join(".ctxloom");
    let fs = fs();
    fs.create_dir_all(&app.join("state"), Mode::from_bits(0o755))
        .unwrap();
    fs.write_atomic(
        &checkout_file(&app),
        b"\n",
        Perms::Exact(Mode::from_bits(0o644)),
    )
    .unwrap();
    assert_eq!(checkout_harp(fs.as_ref(), &app).unwrap(), None);
    let harp = mint_checkout_harp(fs.as_ref(), &app, || "calm-amber-fox".to_string()).unwrap();
    assert_eq!(harp, "calm-amber-fox");
    assert_eq!(
        checkout_harp(fs.as_ref(), &app).unwrap().as_deref(),
        Some("calm-amber-fox")
    );
}

/// A checkout file holding something that is no harp is an error on read and on mint, never silently replaced by another name.
#[test]
fn a_checkout_file_that_holds_no_harp_is_a_failure_never_another_name() {
    let root = root();
    let app = root.root().join(".ctxloom");
    let fs = fs();
    fs.create_dir_all(&app.join("state"), Mode::from_bits(0o755))
        .unwrap();
    fs.write_atomic(
        &checkout_file(&app),
        b"a/b\n",
        Perms::Exact(Mode::from_bits(0o644)),
    )
    .unwrap();
    assert!(matches!(
        checkout_harp(fs.as_ref(), &app),
        Err(LibError::Checkout { .. })
    ));
    assert!(matches!(
        mint_checkout_harp(fs.as_ref(), &app, || "calm-amber-fox".to_string()),
        Err(LibError::Checkout { .. })
    ));
}

/// A minted name that is not a valid harp is refused and nothing is written.
#[test]
fn a_minted_name_that_is_no_harp_is_refused_and_nothing_is_written() {
    let root = root();
    let app = root.root().join(".ctxloom");
    let fs = fs();
    assert!(mint_checkout_harp(fs.as_ref(), &app, || "..".to_string()).is_err());
    assert!(!fs.exists(&checkout_file(&app)).unwrap());
}

/// A checkout's library tree is named under its project, and an empty harp is refused.
#[test]
fn a_checkouts_tree_is_named_under_its_project() {
    let project = ProjectName::parse("projects/amber-quiet-heron").unwrap();
    assert_eq!(
        checkout_tree(&project, "brisk-copper-moth")
            .unwrap()
            .to_string(),
        "projects/amber-quiet-heron/checkouts/brisk-copper-moth/library"
    );
    assert!(checkout_tree(&project, "").is_err());
}
