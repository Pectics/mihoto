use crate::application::ports::{BinaryPlan, UpdateOutcome};
use crate::infrastructure::download::{download_file, mihomo_user_agent, DETAIL_PREFIX};
use crate::infrastructure::filesystem::{create_parent_dir, extract_gzip};
use crate::infrastructure::mihomo_release as resolve_mihomo_bin;
use crate::infrastructure::systemctl::Systemctl;

use std::fs;
use std::os::unix::prelude::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use colored::Colorize;
use reqwest::Client;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

use super::config::SubscriptionUpdate;
#[cfg(test)]
use super::StageStatus;
use super::{CoreInstallBackup, Mihoto, ServiceBackup, StagedBinary, SERVICE_HEALTH_DELAY};

#[derive(PartialEq, Eq)]
enum InstallMode {
    Init,
    Update,
}

impl Mihoto {
    pub(crate) fn download_client(&self) -> Result<Client> {
        let version = installed_mihomo_version(&self.mihomo_target_binary_path)
            .ok()
            .flatten();
        Ok(Client::builder()
            .user_agent(mihomo_user_agent(version.as_deref()))
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .build()?)
    }

    /// Resolve, download and stage a core without replacing the installed binary.
    ///
    /// Skips if the binary exists and `force` is false. The returned [`BinaryPlan`] is
    /// handed to [`Mihoto::install_binary`] *after* every other download stage so that
    /// stopping the running mihomo service does not break the user's `https_proxy`
    /// while we still need to reach the network.
    pub async fn prepare_binary(
        &self,
        client: &Client,
        force: bool,
        arch_override: Option<&str>,
    ) -> Result<BinaryPlan<StagedBinary>> {
        let binary_exists = fs::metadata(&self.mihomo_target_binary_path).is_ok();
        if binary_exists && !force {
            return Ok(BinaryPlan::Skip(format!(
                "binary exists at {}",
                self.mihomo_target_binary_path
            )));
        }
        let release =
            resolve_mihomo_bin::resolve_binary(client, &self.config, arch_override, DETAIL_PREFIX)
                .await?;

        Ok(BinaryPlan::Install(
            self.download_core(client, &release).await?,
        ))
    }

    /// Install the staged core and config, retaining backups through init's service setup.
    pub async fn install_binary(&self, binary: StagedBinary) -> Result<CoreInstallBackup> {
        self.install_binary_with_program(
            binary,
            Path::new("systemctl"),
            SERVICE_HEALTH_DELAY,
            InstallMode::Init,
        )
        .await
    }

    pub async fn rollback_init_install(&self, backup: CoreInstallBackup) -> Result<()> {
        self.restore_installation(backup, Path::new("systemctl"), SERVICE_HEALTH_DELAY)
            .await
    }

    async fn download_core(
        &self,
        client: &Client,
        release: &resolve_mihomo_bin::ResolvedBinary,
    ) -> Result<StagedBinary> {
        let archive = NamedTempFile::new()?;
        download_file(client, &release.url, archive.path(), None).await?;
        let mut hasher = Sha256::new();
        std::io::copy(&mut fs::File::open(archive.path())?, &mut hasher)?;
        anyhow::ensure!(
            format!("{:x}", hasher.finalize()) == release.sha256,
            "Mihomo core SHA-256 verification failed"
        );
        self.stage_binary(&archive)
    }

    fn stage_binary(&self, archive: &NamedTempFile) -> Result<StagedBinary> {
        let target = Path::new(&self.mihomo_target_binary_path);
        create_parent_dir(target)?;
        let parent = target.parent().ok_or_else(|| {
            anyhow!(
                "binary path has no parent: {}",
                self.mihomo_target_binary_path
            )
        })?;
        let staged = NamedTempFile::new_in(parent)?;
        extract_gzip(
            archive.path(),
            staged.path().to_string_lossy().as_ref(),
            DETAIL_PREFIX.cyan(),
        )?;
        staged
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o755))?;
        staged.as_file().sync_all()?;
        // Linux refuses to execute a file while a writable descriptor is still open.
        let staged = staged.into_temp_path();

        let version = installed_mihomo_version(staged.to_string_lossy().as_ref())?
            .context("staged Mihomo core did not report a version")?;
        Ok(StagedBinary {
            path: staged,
            version,
            config: None,
        })
    }

    async fn install_binary_with_program(
        &self,
        binary: StagedBinary,
        systemctl_program: &Path,
        health_delay: Duration,
        mode: InstallMode,
    ) -> Result<CoreInstallBackup> {
        let StagedBinary {
            path: staged,
            config,
            ..
        } = binary;
        let target = Path::new(&self.mihomo_target_binary_path);
        let config_path = config
            .as_ref()
            .map(|config| config.effective.path())
            .unwrap_or_else(|| Path::new(&self.mihomo_target_config_path));
        if config.is_some() || mode == InstallMode::Update || config_path.try_exists()? {
            self.validate_config_with_binary(&staged, config_path)?;
        }

        let (was_active, service) = match mode {
            // A fresh init may have no unit yet. Updates require a known service state.
            InstallMode::Init => (
                Systemctl::is_active_with_program(systemctl_program, "mihomo.service"),
                Some(ServiceBackup {
                    unit: backup_file(Path::new(&self.mihomo_target_service_path))?,
                    was_enabled: Systemctl::is_enabled_with_program(
                        systemctl_program,
                        "mihomo.service",
                    ),
                }),
            ),
            InstallMode::Update => (
                Systemctl::try_is_active_with_program(systemctl_program, "mihomo.service")?,
                None,
            ),
        };
        let mut backup = CoreInstallBackup {
            binary: backup_file(target)?,
            config: config
                .map(|staged| self.prepare_config_install(staged))
                .transpose()?,
            service,
            was_active,
        };

        let outcome: Result<()> = async {
            if was_active {
                Systemctl::with_program(systemctl_program)
                    .stop("mihomo.service")
                    .execute()?;
            }
            staged.persist(target).map_err(|error| error.error)?;
            if let Some(config) = &mut backup.config {
                config.install()?;
            }
            if mode == InstallMode::Update && was_active {
                self.restart_and_verify_with_program(systemctl_program, health_delay)
                    .await?;
            }
            Ok(())
        }
        .await;

        if let Err(install_error) = outcome {
            // Init has not reached unit setup yet.
            backup.service = None;
            return match self.restore_installation(backup, systemctl_program, health_delay).await {
                Ok(()) => Err(anyhow!(
                    "Mihomo installation failed and was rolled back: {install_error:#}"
                )),
                Err(recovery_error) => Err(anyhow!(
                    "Mihomo installation failed ({install_error:#}); rollback recovery also failed: {recovery_error:#}"
                )),
            };
        }
        Ok(backup)
    }

    async fn restore_installation(
        &self,
        backup: CoreInstallBackup,
        systemctl_program: &Path,
        health_delay: Duration,
    ) -> Result<()> {
        // Only init may have started a previously inactive unit during service setup.
        let stop_error = if backup.was_active || backup.service.is_some() {
            Systemctl::with_program(systemctl_program)
                .stop("mihomo.service")
                .execute()
                .err()
        } else {
            None
        };
        let mut errors = Vec::new();
        let binary = restore_file(
            backup.binary,
            Path::new(&self.mihomo_target_binary_path),
            "old core",
        );
        if let Err(error) = binary {
            errors.push(format!("{error:#}"));
        }
        if let Some(config) = backup.config {
            if let Err(error) = config.restore() {
                errors.push(format!("{error:#}"));
            }
        }
        let files_restored = errors.is_empty();
        let unit_ready = backup.service.is_none_or(|service| {
            self.restore_service_backup(service, systemctl_program, &mut errors)
        });
        if backup.was_active && files_restored && unit_ready {
            if let Err(error) = Systemctl::with_program(systemctl_program)
                .reset_failed("mihomo.service")
                .execute()
            {
                errors.push(format!("failed to reset mihomo.service: {error:#}"));
            }
            if let Err(error) = self
                .restart_and_verify_with_program(systemctl_program, health_delay)
                .await
            {
                errors.push(format!("failed to restart mihomo.service: {error:#}"));
            }
        } else if let Some(error) = stop_error {
            errors.push(format!("failed to stop mihomo.service: {error:#}"));
        }
        anyhow::ensure!(errors.is_empty(), "{}", errors.join("; "));
        Ok(())
    }

    async fn prepare_core_update(
        &self,
        client: &Client,
        arch_override: Option<&str>,
    ) -> Result<BinaryPlan<StagedBinary>> {
        // Check if binary exists
        let binary_exists = fs::metadata(&self.mihomo_target_binary_path).is_ok();
        if !binary_exists {
            return Err(anyhow!(
                "Mihomo binary not found at {}. Run `mihoto init` first.",
                self.mihomo_target_binary_path
            ));
        }

        // Resolve binary URL (auto-detect from GitHub or use configured URL)
        let resolved_binary =
            resolve_mihomo_bin::resolve_binary(client, &self.config, arch_override, DETAIL_PREFIX)
                .await?;
        if let Some(latest_version) = resolved_binary.version.as_deref() {
            match installed_mihomo_version(&self.mihomo_target_binary_path) {
                Ok(Some(installed_version)) if installed_version == latest_version => {
                    println!(
                        "{} Mihomo core is already up to date ({})",
                        DETAIL_PREFIX.green(),
                        installed_version.bold()
                    );
                    return Ok(BinaryPlan::Skip(format!("already at {installed_version}")));
                }
                Ok(Some(installed_version)) => {
                    println!(
                        "{} Updating mihomo core: {} -> {}",
                        DETAIL_PREFIX.cyan(),
                        installed_version.bold(),
                        latest_version.bold()
                    );
                }
                Ok(None) => {
                    println!(
                        "{} Could not detect installed mihomo version; downloading latest ({})",
                        DETAIL_PREFIX.yellow(),
                        latest_version.bold()
                    );
                }
                Err(err) => {
                    println!(
                        "{} Could not check installed mihomo version: {:#}",
                        DETAIL_PREFIX.yellow(),
                        err
                    );
                    println!(
                        "{} Downloading latest mihomo core ({})",
                        DETAIL_PREFIX.cyan(),
                        latest_version.bold()
                    );
                }
            }
        }

        Ok(BinaryPlan::Install(
            self.download_core(client, &resolved_binary).await?,
        ))
    }

    pub async fn update_core(
        &self,
        client: &Client,
        arch_override: Option<&str>,
    ) -> Result<UpdateOutcome> {
        let plan = self.prepare_core_update(client, arch_override).await?;
        self.apply_core_update(plan, None, Path::new("systemctl"), SERVICE_HEALTH_DELAY)
            .await
    }

    pub async fn update_core_and_config(
        &self,
        client: &Client,
        arch_override: Option<&str>,
    ) -> Result<UpdateOutcome> {
        let plan = self.prepare_core_update(client, arch_override).await?;
        self.apply_core_update(
            plan,
            Some(client),
            Path::new("systemctl"),
            SERVICE_HEALTH_DELAY,
        )
        .await
    }

    async fn apply_core_update(
        &self,
        plan: BinaryPlan<StagedBinary>,
        subscription_client: Option<&Client>,
        systemctl_program: &Path,
        health_delay: Duration,
    ) -> Result<UpdateOutcome> {
        match plan {
            BinaryPlan::Skip(reason) => match subscription_client {
                None => Ok(UpdateOutcome::CoreCurrent(reason)),
                Some(client) => {
                    self.update_subscription_with_program(
                        client,
                        SubscriptionUpdate::WithCurrentCore,
                        systemctl_program,
                        health_delay,
                    )
                    .await
                }
            },
            BinaryPlan::Install(mut binary) => {
                if let Some(client) = subscription_client {
                    binary.config = Some(
                        self.stage_downloaded_config(client, Some(&binary.version))
                            .await?,
                    );
                }
                let backup = self
                    .install_binary_with_program(
                        binary,
                        systemctl_program,
                        health_delay,
                        InstallMode::Update,
                    )
                    .await?;
                Ok(if backup.was_active {
                    UpdateOutcome::Restarted
                } else {
                    UpdateOutcome::KeptInactive
                })
            }
        }
    }
}

pub(super) fn backup_file(path: &Path) -> Result<Option<NamedTempFile>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    let parent = path
        .parent()
        .context("backup target has no parent directory")?;
    let backup = NamedTempFile::new_in(parent)?;
    fs::copy(path, backup.path())?;
    backup.as_file().sync_all()?;
    Ok(Some(backup))
}

pub(super) fn restore_file(
    backup: Option<NamedTempFile>,
    target: &Path,
    label: &str,
) -> Result<()> {
    if let Some(backup) = backup {
        backup.persist(target).map_err(|error| {
            let restore_error = error.error;
            match error.file.keep() {
                Ok((_file, path)) => anyhow!(
                    "failed to restore {label} ({restore_error}); backup retained at {}",
                    path.display()
                ),
                Err(keep_error) => anyhow!(
                    "failed to restore {label} ({restore_error}); failed to retain backup: {keep_error}"
                ),
            }
        })?;
    } else if target.exists() {
        fs::remove_file(target)
            .with_context(|| format!("failed to remove {}", target.display()))?;
    }
    Ok(())
}

pub(super) fn installed_mihomo_version(binary_path: &str) -> Result<Option<String>> {
    let output = core_command_output(Command::new(binary_path).arg("-v"))
        .with_context(|| format!("failed to run `{binary_path} -v`"))?;

    if !output.status.success() {
        return Err(anyhow!(
            "`{} -v` exited with {}",
            binary_path,
            output.status
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    Ok(extract_mihomo_version(&format!("{stdout}\n{stderr}")))
}

/// A concurrently forked process may briefly retain a writable descriptor until exec.
/// Retry only that transient Linux error; all other execution failures are immediate.
pub(super) fn core_command_output(command: &mut Command) -> std::io::Result<std::process::Output> {
    let mut retries = 4;
    loop {
        match command.output() {
            Err(error) if error.raw_os_error() == Some(libc::ETXTBSY) && retries > 0 => {
                retries -= 1;
                std::thread::sleep(Duration::from_millis(20));
            }
            result => return result,
        }
    }
}

fn extract_mihomo_version(output: &str) -> Option<String> {
    output
        .split_whitespace()
        .find_map(normalize_mihomo_version_token)
}

fn normalize_mihomo_version_token(token: &str) -> Option<String> {
    let token = token.trim_matches(|c: char| {
        c == ',' || c == ';' || c == ':' || c == '(' || c == ')' || c == '[' || c == ']'
    });

    let is_stable_version = token
        .strip_prefix('v')
        .and_then(|rest| rest.chars().next())
        .is_some_and(|c| c.is_ascii_digit());

    let is_bare_stable_version =
        token.chars().next().is_some_and(|c| c.is_ascii_digit()) && token.contains('.');

    if is_stable_version || token.starts_with("alpha-") {
        Some(token.to_string())
    } else if is_bare_stable_version {
        Some(format!("v{token}"))
    } else {
        None
    }
}

#[cfg(test)]
mod init_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::config::Config;
    use flate2::{write::GzEncoder, Compression};
    use std::{fs, io::Write, os::unix::fs::PermissionsExt};
    use wiremock::{
        matchers::{header, method, path},
        Mock, MockServer, ResponseTemplate,
    };

    fn executable(dir: &Path, body: &str) -> String {
        let path = dir.join("mihomo");
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn version_tokens_accept_supported_formats_and_reject_noise() {
        for (token, expected) in [
            ("v1.19.0", Some("v1.19.0")),
            ("1.19.0", Some("v1.19.0")),
            ("(alpha-abc123),", Some("alpha-abc123")),
            ("version", None),
            ("vnext", None),
            ("123", None),
        ] {
            assert_eq!(normalize_mihomo_version_token(token).as_deref(), expected);
        }
        assert_eq!(
            extract_mihomo_version("Mihomo Meta v1.19.0 linux amd64").as_deref(),
            Some("v1.19.0")
        );
        assert_eq!(extract_mihomo_version("no version here"), None);
    }

    #[test]
    fn installed_version_reads_stdout_and_stderr_and_reports_process_errors() {
        let dir = tempfile::tempdir().unwrap();
        let binary = executable(dir.path(), "printf 'Mihomo Meta 1.2.3\\n'");
        assert_eq!(
            installed_mihomo_version(&binary).unwrap().as_deref(),
            Some("v1.2.3")
        );

        let binary = executable(dir.path(), "printf 'alpha-dev' >&2");
        assert_eq!(
            installed_mihomo_version(&binary).unwrap().as_deref(),
            Some("alpha-dev")
        );

        let binary = executable(dir.path(), "exit 9");
        assert!(installed_mihomo_version(&binary).is_err());
        assert!(installed_mihomo_version(dir.path().join("missing").to_str().unwrap()).is_err());

        let mut busy = NamedTempFile::new_in(dir.path()).unwrap();
        busy.write_all(b"#!/bin/sh\necho 'Mihomo Meta v2.0.0'\n")
            .unwrap();
        busy.as_file()
            .set_permissions(fs::Permissions::from_mode(0o755))
            .unwrap();
        #[cfg(target_os = "linux")]
        {
            let error = installed_mihomo_version(busy.path().to_str().unwrap()).unwrap_err();
            assert_eq!(
                error
                    .downcast_ref::<std::io::Error>()
                    .unwrap()
                    .raw_os_error(),
                Some(libc::ETXTBSY)
            );
        }
        let executable = busy.into_temp_path();
        assert_eq!(
            installed_mihomo_version(executable.to_str().unwrap())
                .unwrap()
                .as_deref(),
            Some("v2.0.0")
        );
    }

    #[tokio::test]
    async fn mismatched_core_digest_is_rejected_before_extraction() {
        let server = MockServer::start().await;
        let archive = archive(&candidate(0));
        Mock::given(path("/mihomo.gz"))
            .respond_with(
                ResponseTemplate::new(200).set_body_bytes(fs::read(archive.path()).unwrap()),
            )
            .expect(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("bin/mihomo");
        let mihoto = Mihoto::from_config(Config {
            mihomo_binary_path: target.display().to_string(),
            remote_mihomo_binary_url: Some(format!("{}/mihomo.gz", server.uri())),
            remote_mihomo_binary_sha256: Some("00".repeat(32)),
            ..Config::default()
        });

        let error = mihoto
            .prepare_binary(&Client::new(), false, None)
            .await
            .err()
            .unwrap();
        assert!(error.to_string().contains("SHA-256 verification failed"));
        assert!(!target.parent().unwrap().exists());
    }

    #[tokio::test]
    async fn fresh_init_sends_staged_core_version_before_installing_binary() {
        let server = MockServer::start().await;
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        let binary = b"#!/bin/sh\nprintf 'Mihomo Meta v2.0.0\\n'\n";
        encoder.write_all(binary).unwrap();
        let body = encoder.finish().unwrap();
        let sha256 = format!("{:x}", Sha256::digest(&body));
        Mock::given(method("GET"))
            .and(path("/mihomo.gz"))
            .and(header("user-agent", "mihomo/unknown"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/config.yaml"))
            .and(header("user-agent", "mihomo/v2.0.0"))
            .respond_with(ResponseTemplate::new(200).set_body_string("rules:\n  - MATCH,DIRECT\n"))
            .expect(1)
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("bin/mihomo");
        let config = Config {
            mihomo_binary_path: target.to_string_lossy().into_owned(),
            remote_mihomo_binary_url: Some(format!("{}/mihomo.gz", server.uri())),
            remote_mihomo_binary_sha256: Some(sha256),
            mihomo_config_root: dir.path().join("config").display().to_string(),
            config_url: format!("{}/config.yaml", server.uri()),
            ..Config::default()
        };
        let mut mihoto = Mihoto::from_config(config);
        mihoto.mihomo_target_service_path = dir.path().join("mihomo.service").display().to_string();
        let client = mihoto.download_client().unwrap();
        let plan = mihoto
            .prepare_binary(&client, false, Some("invalid-but-unused"))
            .await
            .unwrap();
        let BinaryPlan::Install(mut handle) = plan else {
            panic!("missing target should schedule installation");
        };
        assert!(matches!(
            mihoto
                .ensure_subscription_config(&client, false, Some(&mut handle))
                .await
                .unwrap(),
            (StageStatus::Installed, None)
        ));
        assert!(!target.exists());
        assert!(!mihoto.snapshot_path().exists());
        let program = service(dir.path(), false, "");
        mihoto
            .install_binary_with_program(handle, &program, Duration::ZERO, InstallMode::Init)
            .await
            .unwrap();
        assert_eq!(fs::read(&target).unwrap(), binary);
        assert_eq!(
            fs::read_to_string(mihoto.snapshot_path()).unwrap(),
            "rules:\n  - MATCH,DIRECT\n"
        );
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o755
        );

        assert!(matches!(
            mihoto.prepare_binary(&client, false, None).await.unwrap(),
            BinaryPlan::Skip(reason) if reason.contains(target.to_str().unwrap())
        ));
    }

    #[tokio::test]
    async fn update_core_requires_an_installed_binary_before_network_access() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("missing-mihomo");
        let config = Config {
            mihomo_binary_path: target.to_string_lossy().into_owned(),
            ..Config::default()
        };
        let error = Mihoto::from_config(config)
            .update_core(&Client::new(), None)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("Run `mihoto init` first"));
    }

    fn archive(contents: &[u8]) -> NamedTempFile {
        let mut encoder = GzEncoder::new(NamedTempFile::new().unwrap(), Compression::default());
        encoder.write_all(contents).unwrap();
        encoder.finish().unwrap()
    }

    fn candidate(validation_exit: i32) -> Vec<u8> {
        format!(
            "#!/bin/sh\n# new core\ncase \"$1\" in\n-v) echo 'Mihomo Meta v2.0.0' ;;\n-t) test \"$2\" = -d && test \"$4\" = -f && test -f \"$5\" || exit 8; exit {validation_exit} ;;\n*) exit 9 ;;\nesac\n"
        )
        .into_bytes()
    }

    fn installation(dir: &Path, existing: bool) -> Mihoto {
        let config = Config {
            mihomo_binary_path: dir.join("mihomo").display().to_string(),
            mihomo_config_root: dir.display().to_string(),
            ..Config::default()
        };
        if existing {
            executable(dir, "# old core\necho 'Mihomo Meta v1.0.0'");
            fs::set_permissions(dir.join("mihomo"), fs::Permissions::from_mode(0o751)).unwrap();
        }
        fs::write(dir.join("config.yaml"), "rules: []\n").unwrap();
        let mut mihoto = Mihoto::from_config(config);
        mihoto.mihomo_target_service_path = dir.join("mihomo.service").display().to_string();
        mihoto
    }

    // State lives in each case's temp directory; no PATH or process-wide environment changes.
    fn service(dir: &Path, active: bool, failure: &str) -> std::path::PathBuf {
        let program = dir.join("systemctl");
        fs::write(
            &program,
            format!(
                r#"#!/bin/sh
cd '{}'
echo "$*" >> calls
count=$(cat restarts 2>/dev/null || echo 0)
new=false
grep -q 'new core' mihomo 2>/dev/null && new=true
case "$1" in
is-active)
    if [ "$count" = 0 ]; then {}; fi
    if $new && [ '{}' = health ]; then exit 3; fi
    exit 0 ;;
is-enabled) exit 1 ;;
daemon-reload) exit 0 ;;
show)
    if $new && [ '{}' = loop ] && [ "$count" -gt 0 ]; then echo 1; else echo 0; fi ;;
stop)
    if [ '{}' = replace ]; then
        if [ -f mihomo ]; then rm mihomo; mkdir mihomo; fi
        exit 0
    fi
    [ '{}' != stop ] ;;
restart)
    echo $((count + 1)) > restarts
    if $new; then
        case '{}' in restart|recovery) exit 1 ;; esac
    fi ;;
reset-failed)
    [ '{}' != recovery ] ;;
*) exit 9 ;;
esac
"#,
                dir.display(),
                if active { "exit 0" } else { "exit 3" },
                failure,
                failure,
                failure,
                failure,
                failure,
                failure
            ),
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    #[tokio::test]
    async fn preflight_rejects_bad_archives_executables_versions_and_configs_without_mutation() {
        for (contents, compressed, has_config, expected) in [
            (b"invalid gzip".to_vec(), false, true, ""),
            (
                b"#!/missing-mihoto-test-interpreter\n".to_vec(),
                true,
                true,
                "failed to run",
            ),
            (b"#!/bin/sh\nexit 4\n".to_vec(), true, true, "exited with"),
            (
                b"#!/bin/sh\necho unknown\n".to_vec(),
                true,
                true,
                "did not report a version",
            ),
            (candidate(5), true, true, "Mihomo rejected staged config"),
            (candidate(0), true, false, "Mihomo rejected staged config"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mihoto = installation(dir.path(), true);
            if !has_config {
                fs::remove_file(&mihoto.mihomo_target_config_path).unwrap();
            }
            let original = fs::read(&mihoto.mihomo_target_binary_path).unwrap();
            let program = service(dir.path(), true, "");
            let mut download = if compressed {
                archive(&contents)
            } else {
                NamedTempFile::new().unwrap()
            };
            if !compressed {
                download.write_all(&contents).unwrap();
            }
            let result = match mihoto.stage_binary(&download) {
                Ok(staged) => {
                    mihoto
                        .install_binary_with_program(
                            staged,
                            &program,
                            Duration::ZERO,
                            InstallMode::Update,
                        )
                        .await
                }
                Err(error) => Err(error),
            };
            let error = result.unwrap_err();
            assert!(format!("{error:#}").contains(expected), "{error:#}");
            assert_eq!(
                fs::read(&mihoto.mihomo_target_binary_path).unwrap(),
                original
            );
            assert!(!dir.path().join("calls").exists());
        }
    }

    #[tokio::test]
    async fn successful_install_defers_activation_until_init_service_setup() {
        for (existing, active) in [(false, false), (true, false), (true, true)] {
            let dir = tempfile::tempdir().unwrap();
            let mihoto = installation(dir.path(), existing);
            let program = service(dir.path(), active, "");
            // A fresh init can stage a binary before its YAML exists.
            if !existing {
                fs::remove_file(&mihoto.mihomo_target_config_path).unwrap();
            }
            let bytes = candidate(0);
            let staged = mihoto.stage_binary(&archive(&bytes)).unwrap();
            mihoto
                .install_binary_with_program(staged, &program, Duration::ZERO, InstallMode::Init)
                .await
                .unwrap();
            assert_eq!(fs::read(&mihoto.mihomo_target_binary_path).unwrap(), bytes);
            assert_eq!(
                fs::metadata(&mihoto.mihomo_target_binary_path)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o755
            );
            let calls = fs::read_to_string(dir.path().join("calls")).unwrap_or_default();
            assert!(!calls.contains("restart mihomo.service"));
            assert!(!calls.contains("reset-failed"));
        }
    }

    #[tokio::test]
    async fn forced_init_stages_with_the_new_core_and_can_restore_the_previous_installation() {
        let dir = tempfile::tempdir().unwrap();
        let mut mihoto = installation(dir.path(), true);
        executable(
            dir.path(),
            "case \"$1\" in -v) echo 'Mihomo v1.19.30';; *) exit 2;; esac",
        );
        let old_core = fs::read(&mihoto.mihomo_target_binary_path).unwrap();
        fs::write(&mihoto.mihomo_target_service_path, "old unit").unwrap();
        let snapshot = mihoto.snapshot_path();
        fs::write(&snapshot, "# old subscription\nrules: []\n").unwrap();
        let subscription = dir.path().join("subscription.yaml");
        let new_config = "tun:\n  stack: mips\n";
        fs::write(&subscription, new_config).unwrap();
        mihoto.config.config_url = reqwest::Url::from_file_path(&subscription).unwrap().into();

        let mut staged = mihoto.stage_binary(&archive(&candidate(0))).unwrap();
        mihoto
            .ensure_subscription_config(&Client::new(), true, Some(&mut staged))
            .await
            .unwrap();
        assert_eq!(
            fs::read_to_string(&mihoto.mihomo_target_config_path).unwrap(),
            "rules: []\n"
        );
        assert_eq!(
            fs::read_to_string(&snapshot).unwrap(),
            "# old subscription\nrules: []\n"
        );
        let program = service(dir.path(), true, "");
        let backup = mihoto
            .install_binary_with_program(staged, &program, Duration::ZERO, InstallMode::Init)
            .await
            .unwrap();
        assert_eq!(
            fs::read_to_string(&mihoto.mihomo_target_config_path).unwrap(),
            new_config
        );
        assert_eq!(
            fs::read(&mihoto.mihomo_target_binary_path).unwrap(),
            candidate(0)
        );

        assert_eq!(fs::read_to_string(&snapshot).unwrap(), new_config);
        fs::write(&mihoto.mihomo_target_service_path, "replacement unit").unwrap();
        mihoto
            .restore_installation(backup, &program, Duration::ZERO)
            .await
            .unwrap();
        assert_eq!(
            fs::read(&mihoto.mihomo_target_binary_path).unwrap(),
            old_core
        );
        assert_eq!(
            fs::read_to_string(&mihoto.mihomo_target_config_path).unwrap(),
            "rules: []\n"
        );
        assert_eq!(
            fs::read_to_string(&snapshot).unwrap(),
            "# old subscription\nrules: []\n"
        );
        assert_eq!(
            fs::read_to_string(&mihoto.mihomo_target_service_path).unwrap(),
            "old unit"
        );
    }

    #[tokio::test]
    async fn core_only_restarts_exactly_once_for_an_active_install_and_never_for_a_skip() {
        for active in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mihoto = installation(dir.path(), true);
            let program = service(dir.path(), active, "");
            let log = dir.path().join("calls");
            let skip = BinaryPlan::Skip("already at v1.0.0".into());
            let outcome = mihoto
                .apply_core_update(skip, None, &program, Duration::ZERO)
                .await
                .unwrap();
            assert_eq!(
                outcome,
                UpdateOutcome::CoreCurrent("already at v1.0.0".into())
            );
            assert!(!log.exists());

            let staged = mihoto.stage_binary(&archive(&candidate(0))).unwrap();
            let outcome = mihoto
                .apply_core_update(BinaryPlan::Install(staged), None, &program, Duration::ZERO)
                .await
                .unwrap();
            assert_eq!(
                fs::read(&mihoto.mihomo_target_binary_path).unwrap(),
                candidate(0)
            );
            let calls = fs::read_to_string(log).unwrap();
            if active {
                assert_eq!(outcome, UpdateOutcome::Restarted);
                assert_eq!(calls.matches("stop mihomo.service").count(), 1);
                assert_eq!(calls.matches("restart mihomo.service").count(), 1);
                assert_eq!(calls.matches("NRestarts").count(), 2);
            } else {
                assert_eq!(outcome, UpdateOutcome::KeptInactive);
                assert_eq!(calls, "is-active --quiet mihomo.service\n");
            }
        }
    }

    #[tokio::test]
    async fn combined_update_with_current_core_compares_effective_yaml_after_overrides() {
        let client = Client::new();
        for active in [false, true] {
            for changed in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let mut mihoto = installation(dir.path(), true);
                let program = service(dir.path(), active, "");
                let source = dir.path().join("subscription.yaml");
                let installed_port = if changed { 7891 } else { 7890 };
                fs::write(
                    &mihoto.mihomo_target_config_path,
                    format!("# previous\nmixed-port: {installed_port}\nrules: []\n"),
                )
                .unwrap();
                fs::write(&source, "rules: []\nmixed-port: 1111\n").unwrap();
                mihoto.config.config_url = reqwest::Url::from_file_path(source).unwrap().into();
                mihoto.config.mihomo_config.mixed_port = Some(7890);
                let skip = BinaryPlan::Skip("already at v1.0.0".into());
                let outcome = mihoto
                    .apply_core_update(skip, Some(&client), &program, Duration::ZERO)
                    .await
                    .unwrap();
                let installed = fs::read_to_string(&mihoto.mihomo_target_config_path).unwrap();
                assert!(installed.contains("mixed-port: 7890"));
                assert_eq!(installed.contains("# previous"), !changed);
                assert_eq!(
                    fs::read_to_string(mihoto.snapshot_path()).unwrap(),
                    "rules: []\nmixed-port: 1111\n"
                );
                let calls = fs::read_to_string(dir.path().join("calls")).unwrap();
                if active && changed {
                    assert_eq!(outcome, UpdateOutcome::Restarted);
                    assert_eq!(calls.matches("restart mihomo.service").count(), 1);
                    assert_eq!(calls.matches("NRestarts").count(), 2);
                } else {
                    assert_eq!(
                        outcome,
                        if active {
                            UpdateOutcome::ConfigUnchanged
                        } else {
                            UpdateOutcome::KeptInactive
                        }
                    );
                    assert_eq!(calls, "is-active --quiet mihomo.service\n");
                }
            }
        }
    }

    #[tokio::test]
    async fn failed_activity_query_leaves_the_core_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let mihoto = installation(dir.path(), true);
        let original = fs::read(&mihoto.mihomo_target_binary_path).unwrap();
        let program = service(dir.path(), false, "");
        fs::write(&program, "#!/bin/sh\nexit 1\n").unwrap();
        let staged = mihoto.stage_binary(&archive(&candidate(0))).unwrap();
        let error = mihoto
            .apply_core_update(BinaryPlan::Install(staged), None, &program, Duration::ZERO)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("is-active"), "{error:#}");
        assert_eq!(
            fs::read(&mihoto.mihomo_target_binary_path).unwrap(),
            original
        );
    }

    #[tokio::test]
    async fn inactive_combined_install_rolls_back_a_partial_switch_without_service_actions() {
        let dir = tempfile::tempdir().unwrap();
        let mut mihoto = installation(dir.path(), true);
        let original = fs::read(&mihoto.mihomo_target_binary_path).unwrap();
        let source = dir.path().join("subscription.yaml");
        fs::write(&source, "mixed-port: 7890\n").unwrap();
        mihoto.config.config_url = reqwest::Url::from_file_path(source).unwrap().into();
        // A missing effective file needs no content comparison. Remove its staging
        // path after validation to make the rename fail after the core and snapshot switch.
        fs::remove_file(&mihoto.mihomo_target_config_path).unwrap();
        let snapshot = mihoto.snapshot_path();
        fs::write(&snapshot, "rules: []\n").unwrap();
        let binary = br#"#!/bin/sh
case "$1" in
-v) echo 'Mihomo Meta v2.0.0' ;;
-t) rm "$5" ;;
esac
"#;
        let staged = mihoto.stage_binary(&archive(binary)).unwrap();
        let program = service(dir.path(), false, "");
        let error = mihoto
            .apply_core_update(
                BinaryPlan::Install(staged),
                Some(&Client::new()),
                &program,
                Duration::ZERO,
            )
            .await
            .unwrap_err();
        assert!(error.to_string().contains("was rolled back"), "{error:#}");
        assert_eq!(
            fs::read(&mihoto.mihomo_target_binary_path).unwrap(),
            original
        );
        assert!(!Path::new(&mihoto.mihomo_target_config_path).exists());
        assert_eq!(fs::read_to_string(snapshot).unwrap(), "rules: []\n");
        assert_eq!(
            fs::read_to_string(dir.path().join("calls")).unwrap(),
            "is-active --quiet mihomo.service\n"
        );
    }

    #[tokio::test]
    async fn cached_init_with_candidate_validates_before_replacing_effective_yaml() {
        let dir = tempfile::tempdir().unwrap();
        let mihoto = installation(dir.path(), false);
        let program = service(dir.path(), false, "");
        let cached = "tun: {enable: false}\n";
        fs::write(mihoto.snapshot_path(), cached).unwrap();
        for validation_exit in [1, 0] {
            let mut staged = mihoto
                .stage_binary(&archive(&candidate(validation_exit)))
                .unwrap();
            mihoto
                .ensure_subscription_config(&Client::new(), false, Some(&mut staged))
                .await
                .unwrap();
            let result = mihoto
                .install_binary_with_program(staged, &program, Duration::ZERO, InstallMode::Init)
                .await;
            if validation_exit != 0 {
                assert!(result.unwrap_err().to_string().contains("Mihomo rejected"));
                assert!(!dir.path().join("calls").exists());
                assert_eq!(
                    fs::read_to_string(&mihoto.mihomo_target_config_path).unwrap(),
                    "rules: []\n"
                );
            } else {
                result.unwrap();
                assert_eq!(
                    fs::read_to_string(&mihoto.mihomo_target_config_path).unwrap(),
                    cached
                );
            }
            assert_eq!(fs::read_to_string(mihoto.snapshot_path()).unwrap(), cached);
        }
    }

    #[tokio::test]
    async fn combined_update_switches_or_restores_core_config_and_subscription() {
        let server = MockServer::start().await;
        let archive = archive(&candidate(0));
        let body = fs::read(archive.path()).unwrap();
        let digest = format!("{:x}", Sha256::digest(&body));
        Mock::given(path("/mihomo.gz"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
            .expect(3)
            .mount(&server)
            .await;

        for (active, fail) in [(false, false), (true, false), (true, true)] {
            let dir = tempfile::tempdir().unwrap();
            let mut mihoto = installation(dir.path(), true);
            executable(
                dir.path(),
                "case \"$1\" in -v) echo 'Mihomo v1.19.30';; *) exit 2;; esac",
            );
            let old_core = fs::read(&mihoto.mihomo_target_binary_path).unwrap();
            let snapshot = mihoto.snapshot_path();
            let original = "# prior subscription\nrules: []\n";
            fs::write(&snapshot, original).unwrap();
            mihoto.config.mihomo_config.mixed_port = Some(7890);
            let subscription = dir.path().join("subscription.yaml");
            let new_config = "tun:\n  stack: mips\n";
            fs::write(&subscription, new_config).unwrap();
            mihoto.config.config_url = reqwest::Url::from_file_path(&subscription).unwrap().into();
            mihoto.config.remote_mihomo_binary_url = Some(format!("{}/mihomo.gz", server.uri()));
            mihoto.config.remote_mihomo_binary_sha256 = Some(digest.clone());
            let program = service(dir.path(), active, if fail { "restart" } else { "" });

            let client = Client::new();
            let plan = mihoto.prepare_core_update(&client, None).await.unwrap();
            let result = mihoto
                .apply_core_update(plan, Some(&client), &program, Duration::ZERO)
                .await;
            assert_eq!(result.is_err(), fail, "{result:?}");
            assert_eq!(
                fs::read(&mihoto.mihomo_target_binary_path).unwrap(),
                if fail { old_core } else { candidate(0) },
            );
            let installed = fs::read_to_string(&mihoto.mihomo_target_config_path).unwrap();
            if fail {
                assert_eq!(installed, "rules: []\n");
            } else {
                let yaml: serde_yaml::Value = serde_yaml::from_str(&installed).unwrap();
                assert_eq!(yaml["tun"]["stack"], "mips");
                assert_eq!(yaml["mixed-port"], 7890);
            }
            assert_eq!(
                fs::read_to_string(snapshot).unwrap(),
                if fail { original } else { new_config }
            );
            let calls = fs::read_to_string(dir.path().join("calls")).unwrap();
            if active {
                assert_eq!(
                    calls.matches("restart mihomo.service").count(),
                    if fail { 2 } else { 1 }
                );
                if !fail {
                    assert_eq!(result.unwrap(), UpdateOutcome::Restarted);
                }
            } else {
                assert_eq!(result.unwrap(), UpdateOutcome::KeptInactive);
                assert_eq!(calls, "is-active --quiet mihomo.service\n");
            }
        }
    }

    #[tokio::test]
    async fn installation_failures_restore_binary_permissions_and_prior_service_state() {
        for (failure, recovery_failed) in [
            ("restart", false),
            ("health", false),
            ("loop", false),
            ("stop", false),
            ("recovery", true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mihoto = installation(dir.path(), true);
            let original = fs::read(&mihoto.mihomo_target_binary_path).unwrap();
            let program = service(dir.path(), true, failure);
            let staged = mihoto.stage_binary(&archive(&candidate(0))).unwrap();
            let error = mihoto
                .install_binary_with_program(staged, &program, Duration::ZERO, InstallMode::Update)
                .await
                .unwrap_err();
            assert_eq!(
                error.to_string().contains("recovery also failed"),
                recovery_failed,
                "{error:#}"
            );
            assert_eq!(
                fs::read(&mihoto.mihomo_target_binary_path).unwrap(),
                original
            );
            assert_eq!(
                fs::metadata(&mihoto.mihomo_target_binary_path)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o751
            );
            let calls = fs::read_to_string(dir.path().join("calls")).unwrap();
            assert!(calls.contains("reset-failed mihomo.service"));
            assert_eq!(
                calls.matches("restart mihomo.service").count(),
                if failure == "stop" { 1 } else { 2 }
            );
        }
    }

    #[tokio::test]
    async fn failed_binary_restore_retains_old_core_for_manual_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let mihoto = installation(dir.path(), true);
        let original = fs::read(&mihoto.mihomo_target_binary_path).unwrap();
        let program = service(dir.path(), true, "replace");
        let staged = mihoto.stage_binary(&archive(&candidate(0))).unwrap();
        let error = mihoto
            .install_binary_with_program(staged, &program, Duration::ZERO, InstallMode::Update)
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("backup retained at"),
            "{error:#}"
        );
        let backups: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(".tmp"))
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read(backups[0].path()).unwrap(), original);
    }

    #[tokio::test]
    async fn restoring_without_a_previous_binary_cleans_only_the_new_binary() {
        for exists in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mihoto = installation(dir.path(), exists);
            let program = service(dir.path(), false, "");
            mihoto
                .restore_installation(
                    CoreInstallBackup {
                        binary: None,
                        config: None,
                        service: None,
                        was_active: false,
                    },
                    &program,
                    Duration::ZERO,
                )
                .await
                .unwrap();
            assert!(!Path::new(&mihoto.mihomo_target_binary_path).exists());
            assert_eq!(
                fs::read_to_string(&mihoto.mihomo_target_config_path).unwrap(),
                "rules: []\n"
            );
        }
    }
}
