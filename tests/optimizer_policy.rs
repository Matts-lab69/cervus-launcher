use cervus_launcher::infra::{optibep_import as optibep, unreal_optimizer as unreal};
use std::fs;

#[test]
fn public_optimizer_apis_cannot_mutate_fixture_files() {
    let temp = tempfile::tempdir().unwrap();
    let executable = temp.path().join("FortniteClient.exe");
    let config = temp.path().join("GameUserSettings.ini");
    let optibep_journal = temp.path().join(".optibep-install.json");
    let optibep_backup_dir = temp.path().join(".optibep-backup");
    let optibep_backup = optibep_backup_dir.join("fixture.ini");
    let unreal_state = temp.path().join("unreal-state");
    let unreal_backup = unreal_state.join("unreal-optimizer.original");
    let unreal_journal = unreal_state.join("unreal-optimizer.journal");
    fs::create_dir(&optibep_backup_dir).unwrap();
    fs::create_dir(&unreal_state).unwrap();
    let fixtures = [
        (&executable, &b"fake executable"[..]),
        (&config, &b"[ScalabilityGroups]\nsg.ShadowQuality=1\n"[..]),
        (
            &optibep_journal,
            &br#"{"phase":"Installed","files":[]}"#[..],
        ),
        (&optibep_backup, &b"original fixture"[..]),
        (&unreal_backup, &b"original INI"[..]),
        (&unreal_journal, &b"existing transaction"[..]),
    ];
    for (path, bytes) in fixtures {
        fs::write(path, bytes).unwrap();
    }
    assert!(matches!(
        optibep::import_folder(temp.path(), &unreal_state),
        Err(optibep::ImportError::SecureCopyUnavailable)
    ));
    assert!(matches!(
        optibep::install_variant(&executable, temp.path(), optibep::Variant::Mono64, false),
        Err(optibep::ImportError::SecureCopyUnavailable)
    ));
    assert!(matches!(
        optibep::recover_installation(&executable, false),
        Err(optibep::ImportError::UntrustedJournal)
    ));
    assert!(matches!(
        optibep::uninstall(&executable, false),
        Err(optibep::ImportError::UntrustedJournal)
    ));
    let profile = unreal::ScalabilityProfile::HIGH;
    for result in [
        unreal::apply(&config, &unreal_state, profile, false, true),
        unreal::apply_with_read_only(&config, &unreal_state, profile, false, true, true),
        unreal::restore_profile(&config, &unreal_state, false),
        unreal::check_recovery_state(&config, &unreal_state),
    ] {
        assert!(matches!(result, Err(unreal::OptimizerError::Unsafe(_))));
    }
    for (path, bytes) in fixtures {
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
    assert!(!unreal_state.join("unreal-optimizer.journal.tmp").exists());
    assert!(!fs::metadata(config).unwrap().permissions().readonly());
}
