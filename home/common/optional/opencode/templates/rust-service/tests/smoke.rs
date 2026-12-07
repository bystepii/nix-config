/// The scaffolded package keeps its name and version.
#[test]
fn package_metadata_is_set() {
    assert!(!env!("CARGO_PKG_NAME").is_empty());
    assert_eq!(env!("CARGO_PKG_VERSION"), "0.1.0");
}
