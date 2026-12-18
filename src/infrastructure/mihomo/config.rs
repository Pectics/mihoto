use crate::application::ports::UpdateOutcome;
use crate::infrastructure::config_source::fetch_config;
use crate::infrastructure::config_store::{apply_mihomo_override, read_effective_mihomo_config};
use crate::infrastructure::download::{mihomo_user_agent, DETAIL_PREFIX};
use crate::infrastructure::filesystem::try_decode_base64_file_inplace;
use crate::infrastructure::systemctl::Systemctl;

use std::fs;
use std::os::unix::prelude::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use colored::Colorize;
use reqwest::Client;
use tempfile::NamedTempFile;

use super::core::{core_command_output, installed_mihomo_version};
use super::{Mihoto, StageStatus, StagedBinary, SERVICE_HEALTH_DELAY};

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

    pub(super) fn backup_current_config(&self) -> Result<Option<NamedTempFile>> {
        let target = Path::new(&self.mihomo_target_config_path);
        if !target.exists() {
            return Ok(None);
        }
        let backup = NamedTempFile::new_in(&self.mihomo_target_config_root)?;
        fs::copy(target, backup.path())?;
        fs::set_permissions(backup.path(), fs::Permissions::from_mode(0o600))?;
        backup.as_file().sync_all()?;
        Ok(Some(backup))
    }

    pub(super) fn restore_config_backup(&self, backup: Option<NamedTempFile>) -> Result<bool> {
        let target = Path::new(&self.mihomo_target_config_path);
        match backup {
            Some(backup) => {
                super::core::restore_file(Some(backup), target, "old config")?;
                Ok(true)
            }
            None => {
                if target.exists() {
                    fs::remove_file(target)?;
                }
                Ok(false)
            }
        }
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

        assert!(mihoto.backup_current_config().unwrap().is_none());
        fs::write(&mihoto.mihomo_target_config_path, "old config").unwrap();
        let backup = mihoto.backup_current_config().unwrap().unwrap();
        assert_eq!(
            backup.as_file().metadata().unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::write(&mihoto.mihomo_target_config_path, "new config").unwrap();
        assert!(mihoto.restore_config_backup(Some(backup)).unwrap());
        assert_eq!(
            fs::read_to_string(&mihoto.mihomo_target_config_path).unwrap(),
            "old config"
        );

        fs::remove_file(&mihoto.mihomo_target_config_path).unwrap();
        let no_backup = mihoto.backup_current_config().unwrap();
        fs::write(&mihoto.mihomo_target_config_path, "newly created").unwrap();
        assert!(!mihoto.restore_config_backup(no_backup).unwrap());
        assert!(!Path::new(&mihoto.mihomo_target_config_path).exists());
        assert!(!mihoto.restore_config_backup(None).unwrap());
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
        backup: Option<NamedTempFile>,
        systemctl_program: &Path,
        health_delay: Duration,
    ) -> Result<()> {
        let _ = Systemctl::with_program(systemctl_program)
            .stop("mihomo.service")
            .execute();
        let had_previous_config = self.restore_config_backup(backup)?;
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
        // Only --all with a current core can skip an active subscription restart.
        // A missing or invalid previous YAML must not prevent a repair.
        let effective = || read_effective_mihomo_config(&self.mihomo_target_config_root);
        let previous = if was_active && mode == SubscriptionUpdate::WithCurrentCore {
            effective().ok()
        } else {
            None
        };
        let backup = self.backup_current_config()?;
        self.update_config(client).await?;
        if !was_active {
            return Ok(UpdateOutcome::KeptInactive);
        }
        if previous.is_some_and(|old| effective().is_ok_and(|new| old == new)) {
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

    pub(super) fn apply_existing_config_atomically(&self) -> Result<bool> {
        let (staged, changed) = self.stage_existing_config()?;
        self.validate_mihomo_config(staged.path())?;
        let target = Path::new(&self.mihomo_target_config_path);
        if changed {
            self.install_staged_config(staged)?;
        } else {
            fs::set_permissions(target, fs::Permissions::from_mode(0o600))?;
        }
        Ok(changed)
    }

    fn stage_existing_config(&self) -> Result<(NamedTempFile, bool)> {
        self.ensure_config_root_secure()?;
        let target = Path::new(&self.mihomo_target_config_path);
        let staged = NamedTempFile::new_in(&self.mihomo_target_config_root)?;
        fs::copy(target, staged.path())?;
        fs::set_permissions(staged.path(), fs::Permissions::from_mode(0o600))?;
        let changed = apply_mihomo_override(
            staged.path().to_string_lossy().as_ref(),
            &self.config.mihomo_config,
        )?;
        Ok((staged, changed))
    }

    pub(super) async fn stage_downloaded_config(
        &self,
        client: &Client,
        candidate_version: Option<&str>,
    ) -> Result<NamedTempFile> {
        self.ensure_config_root_secure()?;
        let staged = NamedTempFile::new_in(&self.mihomo_target_config_root)?;
        fetch_config(client, &self.config.config_url, staged.path(), || {
            let version = match candidate_version {
                Some(version) => version.to_owned(),
                None => installed_mihomo_version(&self.mihomo_target_binary_path)?
                    .context("installed Mihomo core did not report a version")?,
            };
            Ok(mihomo_user_agent(Some(&version)))
        })
        .await?;
        let staged_path = staged.path().to_string_lossy();
        try_decode_base64_file_inplace(staged_path.as_ref())?;
        apply_mihomo_override(staged_path.as_ref(), &self.config.mihomo_config)?;
        fs::set_permissions(staged.path(), fs::Permissions::from_mode(0o600))?;
        Ok(staged)
    }

    async fn download_and_install_config(&self, client: &Client) -> Result<()> {
        let staged = self.stage_downloaded_config(client, None).await?;
        self.validate_mihomo_config(staged.path())?;
        self.install_staged_config(staged)
    }

    pub(super) fn install_staged_config(&self, staged: NamedTempFile) -> Result<()> {
        staged.as_file().sync_all()?;
        staged
            .persist(&self.mihomo_target_config_path)
            .map_err(|error| error.error)?;
        Ok(())
    }

    /// Fetch subscription YAML from HTTP(S) or a local file and apply TOML overrides.
    /// If the config file already exists and `force` is false, only re-applies overrides.
    pub async fn ensure_remote_config(
        &self,
        client: &Client,
        force: bool,
        staged_binary: Option<&mut StagedBinary>,
    ) -> Result<StageStatus> {
        let config_path = Path::new(&self.mihomo_target_config_path);
        if let Some(binary) = staged_binary {
            // The candidate validates this YAML at install time, after the GeoData step.
            let staged = if !force && config_path.exists() {
                self.stage_existing_config()?.0
            } else {
                self.stage_downloaded_config(client, Some(&binary.version))
                    .await?
            };
            binary.config = Some(staged);
            return Ok(StageStatus::Installed);
        }
        if !force && config_path.exists() {
            // Re-apply TOML overrides onto the cached YAML so user changes take effect.
            let changed = self.apply_existing_config_atomically()?;
            return if changed {
                Ok(StageStatus::Installed)
            } else {
                Ok(StageStatus::Skipped("config already current".to_string()))
            };
        }

        self.download_and_install_config(client).await?;
        Ok(StageStatus::Installed)
    }

    pub async fn update_config(&self, client: &Client) -> Result<StageStatus> {
        self.download_and_install_config(client).await?;
        println!(
            "{} Updated and applied config overrides",
            DETAIL_PREFIX.cyan()
        );
        Ok(StageStatus::Installed)
    }

    pub async fn apply(&self) -> Result<()> {
        self.apply_with_program(Path::new("systemctl"), SERVICE_HEALTH_DELAY)
            .await
    }

    pub(super) async fn apply_with_program(
        &self,
        systemctl_program: &Path,
        health_delay: Duration,
    ) -> Result<()> {
        let backup = self.backup_current_config()?;

        let message = if self.apply_existing_config_atomically()? {
            "Applied mihomo config overrides"
        } else {
            "Mihomo configuration unchanged"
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
