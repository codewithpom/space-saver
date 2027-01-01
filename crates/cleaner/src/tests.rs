//! Cases the integration tests do not reach. Everything happens in temporary folders.

use super::*;
use contracts::{fake::*, *};
use std::{fs, path::PathBuf, process::Command, sync::Arc};

fn temp() -> (tempfile::TempDir, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let root = paths::plain(&paths::parts(&fs::canonicalize(t.path()).unwrap()).unwrap());
    (t, root)
}

fn guard(root: &std::path::Path) -> Guard {
    Guard::new(GuardConfig {
        drive_roots: vec![root.to_path_buf()],
        windows: root.join("Windows"),
        program_files: vec![],
        profile: root.join(r"Users\dev"),
        app_data: root.join("app"),
    })
}

fn junction(link: &std::path::Path, target: &std::path::Path) {
    let made = Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target).output().unwrap();
    assert!(made.status.success());
}

#[test]
fn junctions_are_refused_as_targets_and_as_steps() {
    let (_t, root) = temp();
    for d in [r"Windows\System32", r"Users\dev\work", r"Users\dev\plain\sub"] {
        fs::create_dir_all(root.join(d)).unwrap();
    }
    for (name, target) in [("to-system", "Windows"), ("to-plain", r"Users\dev\plain")] {
        let link = root.join(r"Users\dev\work").join(name);
        junction(&link, &root.join(target));
        assert!(guard(&root).check(&link).is_err());
        assert!(guard(&root).check(&link.join(if name == "to-plain" { "sub" } else { "System32" })).is_err());
        assert!(WindowsRemover::default().remove_for_good(&link).is_err());
    }
    assert!(root.join(r"Users\dev\plain\sub").exists());
}

#[test]
fn contents_only_keeps_the_folder_and_age_is_checked_again() {
    let (_t, root) = temp();
    let folder = root.join(r"Users\dev\scratch");
    fs::create_dir_all(folder.join("fresh")).unwrap();
    let remover = Arc::new(FakeRemover::default());
    let cleaner = Cleaner::new(Parts {
        guard: guard(&root),
        remover: remover.clone(),
        system: Arc::new(FakeSystem::default()),
        history: Arc::new(FakeHistory::default()),
    });
    let mut recipe = Recipe {
        id: "t".into(), name: "t".into(), summary: "s".into(), tier: Tier::Safe, paths: vec![], folder_names: vec![],
        sibling_files: vec![], contents_only: true, min_age_days: 100_000, command: vec![], restore: "r".into(),
        skip_if_running: vec![], origin: RecipeOrigin::BuiltIn,
    };
    let run = |recipe: &Recipe, path: &PathBuf| {
        cleaner.run_safe(&[SafeJob { recipe: recipe.clone(), paths: vec![(path.clone(), 1)] }], Actor::Claude, &|_| {}).unwrap()
    };
    assert_eq!(run(&recipe, &folder).outcomes[0].status, OutcomeStatus::Skipped);
    recipe.min_age_days = 0;
    run(&recipe, &folder);
    assert_eq!(*remover.removed.lock().unwrap(), [folder.join("fresh")]);

    // A path outside the recipe's own places is not touched.
    recipe.paths = vec![root.join(r"Users\dev\elsewhere").to_string_lossy().into()];
    assert_eq!(run(&recipe, &folder).outcomes[0].status, OutcomeStatus::Skipped);
    assert_eq!(remover.removed.lock().unwrap().len(), 1);
}
