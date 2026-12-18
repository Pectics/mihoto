use crate::application::ports::UpdateOutcome;
use crate::infrastructure::config_source::{check_subscription_source, fetch_config};
use crate::infrastructure::config_store::apply_mihomo_override;
use crate::infrastructure::download::{mihomo_user_agent, DETAIL_PREFIX};
use crate::infrastructure::filesystem::try_decode_base64_file_inplace;
use crate::infrastructure::systemctl::Systemctl;

use std::fs;
use std::os::unix::prelude::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use colored::Colorize;
use reqwest::Client;
use tempfile::NamedTempFile;

use super::core::{core_command_output, installed_mihomo_version, restore_file};
use super::{Mihoto, StageStatus, StagedBinary, SERVICE_HEALTH_DELAY};

/// Keep the decoded subscription separate from the YAML passed to Mihomo.
/// A cache hit only stages the effective file.
pub(super) struct StagedConfig {
    pub(super) effective: NamedTempFile,
    snapshot: Option<NamedTempFile>,
}

/// Prepare private backups and sync both files before stopping the service.
/// Track successful renames so a partial installation only undoes those files.
#[derive(Debug)]
pub(crate) struct ConfigTransaction {
    had_previous_config: bool,
    pending: Vec<(NamedTempFile, FileBackup)>,
    installed: Vec<FileBackup>,
}

#[derive(Debug)]
struct FileBackup {
    target: PathBuf,
    previous: Option<NamedTempFile>,
}

impl ConfigTransaction {
    fn prepare(&mut self, staged: NamedTempFile, target: &Path) -> Result<()> {
        let previous = if target.try_exists()? {
            let file = private_copy(target, target.parent().context("missing config directory")?)?;
            file.as_file().sync_all()?;
            Some(file)
        } else {
            None
        };
        staged.as_file().sync_all()?;
        self.pending.push((
            staged,
            FileBackup {
                target: target.to_path_buf(),
                previous,
            },
        ));
        Ok(())
    }

    pub(super) fn install(&mut self) -> Result<()> {
        for (staged, backup) in self.pending.drain(..) {
            staged
                .persist(&backup.target)
                .map_err(|error| error.error)
                .with_context(|| format!("failed to install {}", backup.target.display()))?;
            self.installed.push(backup);
        }
        Ok(())
    }

    pub(crate) fn restore(self) -> Result<bool> {
        let mut errors = Vec::new();
        for FileBackup { target, previous } in self.installed.into_iter().rev() {
            if let Err(error) = restore_file(previous, &target, "previous config file") {
                errors.push(format!("{}: {error:#}", target.display()));
            }
        }
        anyhow::ensure!(errors.is_empty(), "{}", errors.join("; "));
        Ok(self.had_previous_config)
    }
}

// Copy just the contents so the destination keeps mode 0600 regardless of the source mode.
fn private_copy(source: &Path, root: &Path) -> Result<NamedTempFile> {
    let mut copy = NamedTempFile::new_in(root)?;
    copy.as_file()
        .set_permissions(fs::Permissions::from_mode(0o600))?;
    std::io::copy(&mut fs::File::open(source)?, &mut copy)?;
    Ok(copy)
}

fn same_config(current: &Path, candidate: &Path) -> Result<bool> {
    let current = fs::read(current)?;
    let candidate = fs::read(candidate)?;
    if current == candidate {
        return Ok(true);
    }
    // Preserve comments and formatting on semantic no-ops. A valid
    // subscription can also repair an unreadable YAML document.
    let parse = |bytes: &[u8]| -> serde_yaml::Result<serde_yaml::Value> {
        let mut value: serde_yaml::Value = serde_yaml::from_slice(bytes)?;
        value.apply_merge()?;
        Ok(value)
    };
    let candidate = parse(&candidate)?;
    Ok(parse(&current).is_ok_and(|value| value == candidate))
}

#[derive(PartialEq, Eq)]
pub(super) enum SubscriptionUpdate {
    Standalone,
    WithCurrentCore,
}

impl Mihoto {
    fn ensure_config_root_secure(&self) -> Result<()> {
        fs::create_dir_all(&self.mihomo_target_config_root)?;
        fs::set_permissions(
            &self.mihomo_target_config_root,
            fs::Permissions::from_mode(0o750),
        )?;
        Ok(())
    }

    fn validate_mihomo_config(&self, config_path: &Path) -> Result<()> {
        self.validate_config_with_binary(Path::new(&self.mihomo_target_binary_path), config_path)
    }

    pub(super) fn validate_config_with_binary(
        &self,
        binary_path: &Path,
        config_path: &Path,
    ) -> Result<()> {
        let output = core_command_output(
            Command::new(binary_path)
                .arg("-t")
                .arg("-d")
                .arg(&self.mihomo_target_config_root)
                .arg("-f")
                .arg(config_path),
        )
        .map_err(|error| {
            anyhow!(
                "failed to validate staged Mihomo config with `{}`: {error}",
                binary_path.display()
            )
        })?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            let detail = if stderr.trim().is_empty() {
                stdout.trim()
            } else {
                stderr.trim()
            };
            if detail.is_empty() {
                anyhow::bail!("Mihomo rejected staged config with {}", output.status);
            }
            anyhow::bail!("Mihomo rejected staged config: {detail}");
        }
        Ok(())
    }

    pub fn validate_installed_config(&self) -> Result<StageStatus> {
        self.validate_mihomo_config(Path::new(&self.mihomo_target_config_path))?;
        Ok(StageStatus::Installed)
    }
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod tests {
    use super::*;
    use crate::domain::config::Config;
    use std::os::unix::fs::PermissionsExt;

    fn test_mihoto(dir: &Path) -> Mihoto {
        let config = Config {
            mihomo_config_root: dir.join("config").to_string_lossy().into_owned(),
            mihomo_binary_path: dir.join("mihomo").to_string_lossy().into_owned(),
            ..Config::default()
        };
        Mihoto::from_config(config)
    }

    fn write_executable(path: &Path, body: &str) {
        fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn validation_uses_exact_arguments_and_prefers_stderr_details() {
        let dir = tempfile::tempdir().unwrap();
        let mihoto = test_mihoto(dir.path());
        fs::create_dir_all(&mihoto.mihomo_target_config_root).unwrap();
        fs::write(&mihoto.mihomo_target_config_path, "rules: []\n").unwrap();
        let args_log = dir.path().join("args");
        write_executable(
            Path::new(&mihoto.mihomo_target_binary_path),
            &format!("printf '%s\\n' \"$@\" > '{}'", args_log.display()),
        );
        assert!(matches!(
            mihoto.validate_installed_config().unwrap(),
            StageStatus::Installed
        ));
        assert_eq!(
            fs::read_to_string(&args_log).unwrap(),
            format!(
                "-t\n-d\n{}\n-f\n{}\n",
                mihoto.mihomo_target_config_root, mihoto.mihomo_target_config_path
            )
        );

        write_executable(
            Path::new(&mihoto.mihomo_target_binary_path),
            "printf 'stdout detail'; printf 'stderr detail' >&2; exit 1",
        );
        assert_eq!(
            mihoto.validate_installed_config().unwrap_err().to_string(),
            "Mihomo rejected staged config: stderr detail"
        );

        write_executable(
            Path::new(&mihoto.mihomo_target_binary_path),
            "printf 'stdout detail'; exit 1",
        );
        assert_eq!(
            mihoto.validate_installed_config().unwrap_err().to_string(),
            "Mihomo rejected staged config: stdout detail"
        );

        write_executable(Path::new(&mihoto.mihomo_target_binary_path), "exit 1");
        assert!(mihoto
            .validate_installed_config()
            .unwrap_err()
            .to_string()
            .contains("Mihomo rejected staged config with"));

        fs::remove_file(&mihoto.mihomo_target_binary_path).unwrap();
        assert!(mihoto
            .validate_installed_config()
            .unwrap_err()
            .to_string()
            .contains("failed to validate staged Mihomo config"));
    }

    #[test]
    fn backup_restore_handles_existing_and_new_config_files() {
        let dir = tempfile::tempdir().unwrap();
        let mihoto = test_mihoto(dir.path());
        mihoto.ensure_config_root_secure().unwrap();
        assert_eq!(
            fs::metadata(&mihoto.mihomo_target_config_root)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o750
        );

        let target = Path::new(&mihoto.mihomo_target_config_path);
        let snapshot = mihoto.snapshot_path();
        let source = dir.path().join("source.yaml");
        fs::write(&source, "rules: []\n").unwrap();
        for existing in [false, true] {
            if existing {
                fs::write(target, "port: 1234\n").unwrap();
                fs::write(&snapshot, "port: 123\n").unwrap();
            }
            let staged = mihoto
                .stage_config(Some(private_copy(&source, dir.path()).unwrap()))
                .unwrap();
            let mut backup = mihoto.prepare_config_install(staged).unwrap();
            backup.install().unwrap();
            for file in &backup.installed {
                if let Some(file) = &file.previous {
                    assert_eq!(
                        file.as_file().metadata().unwrap().permissions().mode() & 0o777,
                        0o600
                    );
                }
            }
            assert_eq!(backup.restore().unwrap(), existing);
            if existing {
                assert_eq!(fs::read_to_string(target).unwrap(), "port: 1234\n");
                assert_eq!(fs::read_to_string(&snapshot).unwrap(), "port: 123\n");
            } else {
                assert!(!target.exists());
                assert!(!snapshot.exists());
            }
        }
    }

    #[test]
    fn failed_effective_file_install_rolls_back_the_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let mihoto = test_mihoto(dir.path());
        mihoto.ensure_config_root_secure().unwrap();
        let snapshot = mihoto.snapshot_path();
        fs::write(&snapshot, "port: 123\n").unwrap();
        let raw = NamedTempFile::new_in(dir.path()).unwrap();
        fs::write(raw.path(), "rules: []\n").unwrap();
        let staged = mihoto.stage_config(Some(raw)).unwrap();
        // Simulate a rename failure after committing the first file.
        write_executable(Path::new(&mihoto.mihomo_target_binary_path), "exit 0");
        fs::remove_file(staged.effective.path()).unwrap();
        let error = mihoto.validate_and_install_config(staged).unwrap_err();
        assert!(error.to_string().contains("failed to install"));
        assert_eq!(fs::read_to_string(snapshot).unwrap(), "port: 123\n");
        assert!(!Path::new(&mihoto.mihomo_target_config_path).exists());
    }
}

impl Mihoto {
    pub(super) async fn restart_and_verify_with_program(
        &self,
        systemctl_program: &Path,
        health_delay: Duration,
    ) -> Result<()> {
        let restarts_before =
            Systemctl::property_u64_with_program(systemctl_program, "mihomo.service", "NRestarts")?;
        Systemctl::with_program(systemctl_program)
            .restart("mihomo.service")
            .execute()?;
        self.verify_service_with_program(systemctl_program, health_delay, restarts_before)
            .await
    }

    pub(super) async fn verify_service_with_program(
        &self,
        systemctl_program: &Path,
        health_delay: Duration,
        restarts_before: u64,
    ) -> Result<()> {
        if !health_delay.is_zero() {
            tokio::time::sleep(health_delay).await;
        }
        if !Systemctl::try_is_active_with_program(systemctl_program, "mihomo.service")? {
            anyhow::bail!("mihomo.service did not remain active after starting");
        }
        let restarts_after =
            Systemctl::property_u64_with_program(systemctl_program, "mihomo.service", "NRestarts")?;
        if restarts_after > restarts_before {
            anyhow::bail!(
				"mihomo.service restarted during health verification ({restarts_before} -> {restarts_after})"
			);
        }
        Ok(())
    }

    async fn rollback_config_after_failed_restart(
        &self,
        backup: ConfigTransaction,
        systemctl_program: &Path,
        health_delay: Duration,
    ) -> Result<()> {
        let _ = Systemctl::with_program(systemctl_program)
            .stop("mihomo.service")
            .execute();
        let had_previous_config = backup.restore()?;
        if !had_previous_config {
            return Ok(());
        }
        Systemctl::with_program(systemctl_program)
            .reset_failed("mihomo.service")
            .execute()?;
        self.restart_and_verify_with_program(systemctl_program, health_delay)
            .await
    }

    pub(super) async fn update_subscription_with_program(
        &self,
        client: &Client,
        mode: SubscriptionUpdate,
        systemctl_program: &Path,
        health_delay: Duration,
    ) -> Result<UpdateOutcome> {
        let was_active =
            Systemctl::try_is_active_with_program(systemctl_program, "mihomo.service")?;
        let backup = self.update_config(client).await?;
        if !was_active {
            return Ok(UpdateOutcome::KeptInactive);
        }
        // The snapshot may have changed while overrides kept the effective YAML unchanged.
        if mode == SubscriptionUpdate::WithCurrentCore
            && !backup
                .installed
                .iter()
                .any(|file| file.target == Path::new(&self.mihomo_target_config_path))
        {
            return Ok(UpdateOutcome::ConfigUnchanged);
        }
        if let Err(restart_error) = self
            .restart_and_verify_with_program(systemctl_program, health_delay)
            .await
        {
            return match self
				.rollback_config_after_failed_restart(
					backup,
					systemctl_program,
					health_delay,
				)
				.await
			{
				Ok(()) => Err(anyhow!(
					"updated config failed service health verification and was rolled back: {restart_error:#}"
				)),
				Err(recovery_error) => Err(anyhow!(
					"updated config failed service health verification ({restart_error:#}); rollback recovery also failed: {recovery_error:#}"
				)),
			};
        }
        Ok(UpdateOutcome::Restarted)
    }

    pub async fn update_subscription(&self, client: &Client) -> Result<UpdateOutcome> {
        self.update_subscription_with_program(
            client,
            SubscriptionUpdate::Standalone,
            Path::new("systemctl"),
            SERVICE_HEALTH_DELAY,
        )
        .await
    }

    pub(super) fn snapshot_path(&self) -> PathBuf {
        Path::new(&self.mihomo_target_config_root).join(".mihoto-subscription.yaml")
    }

    fn stage_config(&self, snapshot: Option<NamedTempFile>) -> Result<StagedConfig> {
        let cached = self.snapshot_path();
        let source = if let Some(file) = &snapshot {
            file.path()
        } else {
            let metadata = fs::symlink_metadata(&cached)?;
            anyhow::ensure!(
                metadata.is_file(),
                "subscription snapshot must be a regular file"
            );
            check_subscription_source(&metadata, &[Path::new(&self.mihomo_target_config_path)])?;
            fs::set_permissions(&cached, fs::Permissions::from_mode(0o600))?;
            &cached
        };
        let effective = private_copy(source, Path::new(&self.mihomo_target_config_root))?;
        // Compare the result with the installed YAML even when the last override was removed.
        apply_mihomo_override(
            effective.path().to_string_lossy().as_ref(),
            &self.config.mihomo_config,
        )?;
        Ok(StagedConfig {
            effective,
            snapshot,
        })
    }

    pub(super) async fn stage_downloaded_config(
        &self,
        client: &Client,
        candidate_version: Option<&str>,
    ) -> Result<StagedConfig> {
        self.ensure_config_root_secure()?;
        let snapshot = NamedTempFile::new_in(&self.mihomo_target_config_root)?;
        snapshot
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
        fetch_config(
            client,
            &self.config.config_url,
            snapshot.path(),
            &[
                Path::new(&self.mihomo_target_config_path),
                &self.snapshot_path(),
            ],
            || {
                let version = match candidate_version {
                    Some(version) => version.to_owned(),
                    None => installed_mihomo_version(&self.mihomo_target_binary_path)?
                        .context("installed Mihomo core did not report a version")?,
                };
                Ok(mihomo_user_agent(Some(&version)))
            },
        )
        .await?;
        try_decode_base64_file_inplace(snapshot.path().to_string_lossy().as_ref())?;
        self.stage_config(Some(snapshot))
    }

    fn validate_and_install_config(&self, staged: StagedConfig) -> Result<ConfigTransaction> {
        self.validate_mihomo_config(staged.effective.path())?;
        let mut transaction = self.prepare_config_install(staged)?;
        if let Err(error) = transaction.install() {
            return match transaction.restore() {
                Ok(_) => Err(error),
                Err(recovery) => Err(anyhow!("{error:#}; config rollback failed: {recovery:#}")),
            };
        }
        Ok(transaction)
    }

    pub(super) fn prepare_config_install(&self, staged: StagedConfig) -> Result<ConfigTransaction> {
        let target = Path::new(&self.mihomo_target_config_path);
        let mut transaction = ConfigTransaction {
            had_previous_config: target.try_exists()?,
            pending: Vec::new(),
            installed: Vec::new(),
        };
        // A changed upstream value may be hidden by an override today and
        // become visible on a later apply. Always commit a fresh snapshot.
        if let Some(snapshot) = staged.snapshot {
            transaction.prepare(snapshot, &self.snapshot_path())?;
        }
        if transaction.had_previous_config && same_config(target, staged.effective.path())? {
            fs::set_permissions(target, fs::Permissions::from_mode(0o600))?;
        } else {
            transaction.prepare(staged.effective, target)?;
        }
        Ok(transaction)
    }

    /// Reuse the subscription snapshot unless it is missing or init was forced.
    pub async fn ensure_subscription_config(
        &self,
        client: &Client,
        force: bool,
        staged_binary: Option<&mut StagedBinary>,
    ) -> Result<(StageStatus, Option<ConfigTransaction>)> {
        let staged = if !force && self.snapshot_path().try_exists()? {
            self.ensure_config_root_secure()?;
            self.stage_config(None)?
        } else {
            let version = staged_binary.as_ref().map(|binary| binary.version.as_str());
            self.stage_downloaded_config(client, version).await?
        };
        if let Some(binary) = staged_binary {
            // The candidate validates this YAML at install time, after the GeoData step.
            binary.config = Some(staged);
            return Ok((StageStatus::Installed, None));
        }
        let backup = self.validate_and_install_config(staged)?;
        if backup.installed.is_empty() {
            Ok((
                StageStatus::Skipped("config already current".to_string()),
                None,
            ))
        } else {
            Ok((StageStatus::Installed, Some(backup)))
        }
    }

    pub(super) async fn update_config(&self, client: &Client) -> Result<ConfigTransaction> {
        let staged = self.stage_downloaded_config(client, None).await?;
        let backup = self.validate_and_install_config(staged)?;
        println!(
            "{} Refreshed the subscription and rebuilt the Mihomo configuration",
            DETAIL_PREFIX.cyan()
        );
        Ok(backup)
    }

    pub async fn apply(&self, manager_config_path: &str) -> Result<()> {
        self.apply_with_program(
            manager_config_path,
            Path::new("systemctl"),
            SERVICE_HEALTH_DELAY,
        )
        .await
    }

    pub(super) async fn apply_with_program(
        &self,
        manager_config_path: &str,
        systemctl_program: &Path,
        health_delay: Duration,
    ) -> Result<()> {
        if !self.snapshot_path().try_exists()? {
            let command = if manager_config_path == "/etc/mihoto.toml" {
                "mihoto update --config".to_string()
            } else {
                let path = manager_config_path.replace('\'', "'\\''");
                format!("mihoto --config '{path}' update --config")
            };
            anyhow::bail!("missing unmerged subscription snapshot; run `{command}` first");
        }
        self.ensure_config_root_secure()?;
        let backup = self.validate_and_install_config(self.stage_config(None)?)?;
        let message = if backup.installed.is_empty() {
            "Mihomo configuration unchanged"
        } else {
            "Rebuilt the Mihomo configuration from the cached subscription"
        };
        println!("{} {message}", self.prefix.green().bold());

        // Restart Mihomo and restore the previous config if the service does not stay healthy.
        if let Err(restart_error) = self
            .restart_and_verify_with_program(systemctl_program, health_delay)
            .await
        {
            return match self
					.rollback_config_after_failed_restart(backup, systemctl_program, health_delay)
				.await
			{
				Ok(()) => Err(anyhow!(
					"applied config failed service health verification and was rolled back: {restart_error:#}"
				)),
				Err(recovery_error) => Err(anyhow!(
					"applied config failed service health verification ({restart_error:#}); rollback recovery also failed: {recovery_error:#}"
				)),
			};
        }
        println!("{} Restarted mihomo.service", self.prefix.green().bold());
        Ok(())
    }
}
