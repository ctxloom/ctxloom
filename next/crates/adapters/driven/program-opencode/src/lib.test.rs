use super::*;

#[test]
fn test_the_image_is_the_layer_of_the_shared_engine_and_the_command_that_tries_the_version() {
    let image = image();
    assert_eq!(image.name, "opencode");
    assert!(image.layer.contains("ARG OPENCODE_VERSION="));
    assert!(image.layer.contains("FROM ${BASE_IMAGE}\n"));
    assert_eq!(image.version_command, ["opencode", "--version"]);
}
