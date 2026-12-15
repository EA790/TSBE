//! Guards the pivot: the hand-rolled physics and nav modules must not come back.

#[test]
fn the_typescript_era_modules_are_gone() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for gone in ["physics.rs", "nav.rs"] {
        assert!(
            !src.join(gone).exists(),
            "src/{gone} should have moved to its own backend crate"
        );
    }
}
