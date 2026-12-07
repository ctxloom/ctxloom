//! remotes.yaml generation 2: a forge is `use:` with its variant blocks. The
//! old shape is written as generation 1 wrote it.

use tidemark_files::{DocPath, Value};

use super::*;

const PATH: &str = "remotes.yaml";

const GEN1: &str = "schema_version: 1\nforges:\n  corp:\n    type: github\n    base_url: https://git.corp.example\n    api_url: https://git.corp.example/api/v3\n    token_env: CORP_TOKEN\n  mirror:\n    base_url: https://mirror.example\n  plain:\n    type: git\n    base_url: https://plain.example\nremotes:\n  origin:\n    url: https://git.corp.example/o/r.git\n    forge: corp\n    note: kept\n";

const GEN2: &str = "schema_version: 2\nforges:\n  corp:\n    use: github\n    base_url: https://git.corp.example\n    github:\n      api_url: https://git.corp.example/api/v3\n      token_env: CORP_TOKEN\nremotes:\n  origin:\n    url: https://git.corp.example/o/r.git\n    forge: corp\n";

fn at(tree: &Value, path: &str) -> Option<String> {
    tree.get(&DocPath::parse(path).unwrap())
        .and_then(Value::text)
}

fn corp(registry: &Registry) -> ForgeEntry {
    registry
        .forges()
        .into_iter()
        .find(|f| f.label == "corp")
        .expect("the corp forge")
}

#[test]
fn test_a_generation_1_forge_lifts_its_type_to_use_and_its_github_keys_into_the_github_block() {
    let tree = upcast(GEN1, PATH).unwrap();
    assert_eq!(at(&tree, "forges.corp.use").as_deref(), Some("github"));
    assert_eq!(
        at(&tree, "forges.corp.base_url").as_deref(),
        Some("https://git.corp.example")
    );
    assert_eq!(
        at(&tree, "forges.corp.github.api_url").as_deref(),
        Some("https://git.corp.example/api/v3")
    );
    assert_eq!(
        at(&tree, "forges.corp.github.token_env").as_deref(),
        Some("CORP_TOKEN")
    );
    assert!(tree
        .get(&DocPath::parse("forges.corp.type").unwrap())
        .is_none());
    assert!(tree
        .get(&DocPath::parse("forges.corp.api_url").unwrap())
        .is_none());
    assert_eq!(at(&tree, "schema_version").as_deref(), Some("2"));
}

#[test]
fn test_a_generation_1_forge_with_no_type_is_use_git() {
    let tree = upcast(GEN1, PATH).unwrap();
    assert_eq!(at(&tree, "forges.mirror.use").as_deref(), Some("git"));
    assert_eq!(at(&tree, "forges.plain.use").as_deref(), Some("git"));
}

#[test]
fn test_the_upcaster_keeps_every_key_it_does_not_name() {
    let tree = upcast(GEN1, PATH).unwrap();
    assert_eq!(at(&tree, "remotes.origin.note").as_deref(), Some("kept"));
    assert_eq!(at(&tree, "remotes.origin.forge").as_deref(), Some("corp"));
}

#[test]
fn test_a_generation_2_file_reads_its_forge_from_use_and_the_github_block() {
    let registry = Registry::decode(GEN2, PATH).unwrap();
    let forge = corp(&registry);
    assert_eq!(forge.kind, "github");
    assert_eq!(forge.api_url, "https://git.corp.example/api/v3");
    assert_eq!(forge.token_env, "CORP_TOKEN");
    assert_eq!(forge.base_url, "https://git.corp.example");
}

#[test]
fn test_a_generation_1_file_reads_to_the_same_forge_it_always_did() {
    let registry = Registry::decode(GEN1, PATH).unwrap();
    let forge = corp(&registry);
    assert_eq!(forge.kind, "github");
    assert_eq!(forge.token_env, "CORP_TOKEN");
}

#[test]
fn test_a_written_registry_is_stamped_generation_2() {
    assert_eq!(VERSION, 2);
    assert_eq!(Registry::empty().encode(), "schema_version: 2\n");
}

// a forge's `use:` names a kind of the adapters; another is refused with the
// code it has today
#[test]
fn test_a_forge_use_that_names_no_adapter_is_refused() {
    let text = "schema_version: 2\nforges:\n  odd:\n    use: ftp\n";
    assert!(matches!(
        Registry::decode(text, PATH),
        Err(DepsError::ForgeType { .. })
    ));
}
