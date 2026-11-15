use sha2::{Digest, Sha256};
use std::path::{Component, Path};

#[test]
fn local_optibep_assets_match_the_pinned_manifest_when_present() {
    let root = Path::new("assets/optibep");
    if !root.is_dir() {
        return;
    }
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../assets/optibep-manifest.json")).unwrap();
    let variants = manifest["variants"].as_object().unwrap();
    assert_eq!(variants.len(), 4);
    for name in ["mono-x86", "mono-x64", "il2cpp-x86", "il2cpp-x64"] {
        let entries = variants[name].as_array().unwrap();
        assert!(!entries.is_empty());
        for entry in entries {
            let relative = Path::new(entry["path"].as_str().unwrap());
            assert!(relative
                .components()
                .all(|c| matches!(c, Component::Normal(_))));
            let path = root.join(name).join(relative);
            let metadata = std::fs::symlink_metadata(&path).unwrap();
            assert!(metadata.is_file() && !metadata.file_type().is_symlink());
            let bytes = std::fs::read(path).unwrap();
            let actual = format!("{:x}", Sha256::digest(bytes));
            assert_eq!(actual, entry["sha256"].as_str().unwrap());
        }
    }
}
