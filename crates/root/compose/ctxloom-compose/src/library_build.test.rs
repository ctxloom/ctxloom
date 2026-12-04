use super::{words, words_catalog};

#[test]
fn test_the_compose_catalog_sources_build_into_one_catalog() {
    presentation::Catalog::en_us(&crate::catalog_sources())
        .expect("no source repeats a message of another");
}

#[test]
fn test_the_library_words_catalog_builds() {
    if let Err(e) = words_catalog() {
        panic!("the library words catalog does not build, so every diagnostic falls back to code and args: {e:?}");
    }
}

#[test]
fn test_a_library_diagnostic_is_said_in_english_not_by_code_and_args() {
    let say = words();
    for sample in library_application::diagnostic_samples() {
        assert_ne!(
            say(sample.as_ref()),
            sample.to_string(),
            "{} fell back to code and args",
            sample.code()
        );
    }
}
