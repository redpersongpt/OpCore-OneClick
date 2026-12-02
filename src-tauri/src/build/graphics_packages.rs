//! Export the post-install packages separately from the bootable EFI.

use std::path::Path;

use super::staging::StagingDir;
use crate::domain::kext_catalog::Pin;
use crate::error::AppError;
use crate::services::http::Downloader;
use crate::tasks::cancellation::CancellationToken;

pub async fn stage(
    destination: &Path,
    packages: &[Pin],
    downloader: &Downloader,
    cancel: &CancellationToken,
    report: impl Fn(&str, f64) + Send + Sync,
) -> Result<StagingDir, AppError> {
    cancel.check()?;
    if !destination.is_dir() {
        return Err(AppError::new(
            "DESTINATION_NOT_A_FOLDER",
            "Choose an existing folder for the graphics packages",
        )
        .recoverable());
    }
    let folder = format!("OpenCore-Graphics-{}", super::staging::new_build_id());
    let staging = StagingDir::create(destination, &folder)?;
    let mut checksums = String::new();
    for (index, pin) in packages.iter().enumerate() {
        let (_, name) = pin
            .url
            .rsplit_once('/')
            .ok_or_else(|| AppError::new("INVALID_PACKAGE", "Missing package name"))?;
        let progress = |done: u64, total: Option<u64>| {
            let fraction = total
                .filter(|size| *size > 0)
                .map_or(0.0, |size| done as f64 / size as f64);
            report(
                name,
                (index as f64 + fraction.clamp(0.0, 1.0)) / packages.len() as f64,
            );
        };
        progress(0, None);
        let package = downloader
            .fetch_verified(pin.url, Some(pin.sha256), cancel, Some(&progress))
            .await?;
        cancel.check()?;
        tokio::fs::write(staging.path().join(name), package.bytes).await?;
        checksums.push_str(&format!("{}  {name}\n", package.sha256));
    }
    tokio::fs::write(staging.path().join("SHA256SUMS"), checksums).await?;
    cancel.check()?;
    Ok(staging)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::staging::test_dir::TempDir;
    use crate::domain::{gpu_db::ExternalDriver, kext_catalog::graphics_packages};
    use crate::services::http::sha256_hex;

    const FIRST: Pin = Pin {
        version: "1",
        url: "https://example.invalid/first.pkg",
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    };
    const SECOND: Pin = Pin {
        url: "https://example.invalid/second.zip",
        ..FIRST
    };

    #[tokio::test]
    async fn exports_cached_files_and_leaves_old_exports_alone() {
        let root = TempDir::new("graphics");
        let dest = root.path().join("exports");
        std::fs::create_dir(&dest).unwrap();
        let dl = Downloader::new(root.path().join("cache")).unwrap();
        std::fs::write(dl.cache_path(FIRST.sha256).unwrap(), b"abc").unwrap();
        let token = CancellationToken::new();
        let pins = [FIRST, SECOND];
        for count in 1..=2 {
            let dir = stage(&dest, &pins, &dl, &token, |_, _| {})
                .await
                .unwrap()
                .commit()
                .unwrap();
            assert_eq!(std::fs::read(dir.join("first.pkg")).unwrap(), b"abc");
            assert_eq!(std::fs::read(dir.join("second.zip")).unwrap(), b"abc");
            assert_eq!(
                std::fs::read_to_string(dir.join("SHA256SUMS")).unwrap(),
                format!(
                    "{}  first.pkg\n{}  second.zip\n",
                    FIRST.sha256, SECOND.sha256
                )
            );
            assert_eq!(std::fs::read_dir(&dest).unwrap().count(), count);
        }
        assert_eq!(
            stage(&dest.join("missing"), &pins, &dl, &token, |_, _| {})
                .await
                .unwrap_err()
                .code,
            "DESTINATION_NOT_A_FOLDER"
        );
        let cancelled = stage(&dest, &pins, &dl, &token, |name, _| {
            if name == "second.zip" {
                token.cancel();
            }
        })
        .await
        .unwrap_err();
        assert_eq!(cancelled.code, "TASK_CANCELLED");
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 2);
    }

    #[tokio::test]
    async fn discards_the_whole_export_if_a_later_package_fails_integrity() {
        use crate::services::http::test_server::{serve, Reply};

        let root = TempDir::new("graphics-corrupt");
        let dest = root.path().join("exports");
        std::fs::create_dir(&dest).unwrap();
        let dl = Downloader::new(root.path().join("cache")).unwrap();
        std::fs::write(dl.cache_path(FIRST.sha256).unwrap(), b"abc").unwrap();
        let server = serve(|_, _| Reply::ok(b"unexpected bytes")).await;
        let second = Pin {
            url: Box::leak(format!("{}/second.zip", server.base).into_boxed_str()),
            sha256: "0000000000000000000000000000000000000000000000000000000000000000",
            ..SECOND
        };
        let err = stage(&dest, &[FIRST, second], &dl, &CancellationToken::new(), |_, _| {}).await.unwrap_err();
        assert_eq!(err.code, "SHA256_MISMATCH");
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 0);
    }

    #[tokio::test]
    #[ignore = "downloads the graphics release packages"]
    async fn network_graphics_packages() {
        let root = TempDir::new("graphics-network");
        let dl = Downloader::new(root.path().join("cache")).unwrap();
        for driver in [ExternalDriver::NvidiaMetal, ExternalDriver::WhateverXe, ExternalDriver::Radeonized] {
            let pins = graphics_packages(driver);
            let dir = stage(root.path(), pins, &dl, &CancellationToken::new(), |_, _| {})
                .await
                .unwrap()
                .commit()
                .unwrap();
            for pin in pins {
                let name = pin.url.rsplit('/').next().unwrap();
                let bytes = std::fs::read(dir.join(name)).unwrap();
                assert_eq!(sha256_hex(&bytes), pin.sha256);
                println!("{name} {} bytes {}", bytes.len(), pin.sha256);
            }
        }
    }
}
