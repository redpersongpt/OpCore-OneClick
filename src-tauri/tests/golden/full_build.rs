//! Assemble the buildable fixture/target pairs with the pinned release files.

use std::path::{Path, PathBuf};

use app_lib::build::{self, progress::NoProgress, BuildEnv};
use app_lib::contracts::ArtifactStatus;
use app_lib::safety::payload;
use app_lib::services::http::Downloader;
use app_lib::tasks::cancellation::CancellationToken;

use super::support;

#[tokio::test]
#[ignore = "downloads and assembles the full hardware matrix"]
async fn network_fixture_builds() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("installer-matrix");
    let cache = std::env::var_os("OPCORE_MATRIX_CACHE").map(PathBuf::from).unwrap_or_else(|| root.join("cache"));
    let run_dir = root.join(uuid::Uuid::new_v4().simple().to_string());
    let downloader = Downloader::new(cache).unwrap();
    let cancel = CancellationToken::new();
    let env = BuildEnv {
        builds_dir: &run_dir.join("builds"),
        work_dir: &run_dir.join("work"),
        downloader: &downloader,
        progress: &NoProgress,
        cancel: &cancel,
        keep_builds: 1,
    };
    let filter = std::env::var("OPCORE_MATRIX_PROFILE").unwrap_or_default();
    let mut passed = 0;
    let mut failures = Vec::new();
    for fixture in support::fixtures().into_iter().filter(|f| f.name.contains(&filter)) {
        let run = support::run(&fixture);
        for target in run.targets {
            let Ok(plan) = target.plan else { continue };
            let case = format!("{} / {}", run.name, target.target.id());
            let options = support::options(target.target);
            let result = match build::run(&env, &run.profile, &options, plan).await {
                Ok(result) => result,
                Err(e) => {
                    eprintln!("{case}: {} {}", e.code, e.message);
                    failures.push(format!("{case}: {} {}", e.code, e.message));
                    continue;
                }
            };
            let missing: Vec<_> = result.kexts.iter().filter(|k| matches!(k.status, ArtifactStatus::Failed | ArtifactStatus::Skipped))
                .map(|k| format!("{} ({})", k.name, k.error.as_deref().unwrap_or(&k.reason)))
                .chain(result.ssdts.iter().filter(|s| matches!(s.status, ArtifactStatus::Failed | ArtifactStatus::Skipped))
                    .map(|s| format!("{} ({})", s.file_name, s.reason))).collect();
            let validation = &result.validation;
            if !missing.is_empty() || !validation.valid || !validation.ocvalidate_ran {
                let problem = format!("{case}: missing {missing:?}, validation {validation:?}");
                eprintln!("{problem}");
                failures.push(problem);
                continue;
            }
            match payload::inspect_efi(Path::new(&result.efi_path)) {
                Ok(efi) => {
                    passed += 1;
                    eprintln!("{case}: {} files, {} bytes, ocvalidate passed", efi.files.len(), efi.total_bytes);
                }
                Err(e) => failures.push(format!("{case}: {}", e.message)),
            }
        }
    }
    std::fs::remove_dir_all(&run_dir).unwrap();
    assert!(passed > 0, "no fixture produced an EFI for filter {filter:?}");
    assert!(failures.is_empty(), "{passed} passed, {} failed:\n{}", failures.len(), failures.join("\n"));
    eprintln!("Verified {passed} complete installer EFIs");
}
