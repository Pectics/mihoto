// Exercise the init coordinator and real download/install/rollback paths without
// pointing any service or timer operation at the machine running cargo test.
use super::*;
use crate::application::{
    init::{self, InitOptions},
    ports::{InitEvents, InitOperations, StageEvents},
    stage::StageEntry,
};
use crate::domain::{config::Config, mihomo_config::GeoxUrl};
use crate::infrastructure::mihomo::ConfigTransaction;
use flate2::{write::GzEncoder, Compression};
use std::{io::Write, path::PathBuf};
use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};

struct Sandbox {
    app: Mihoto,
    client: Client,
    program: PathBuf,
}

impl InitOperations for Sandbox {
    type BinaryHandle = StagedBinary;
    type InstallBackup = CoreInstallBackup;
    type ConfigBackup = ConfigTransaction;

    async fn prepare_binary(
        &self,
        force: bool,
        arch: Option<&str>,
    ) -> Result<BinaryPlan<StagedBinary>> {
        self.app.prepare_binary(&self.client, force, arch).await
    }

    async fn ensure_subscription_config(
        &self,
        force: bool,
        binary: Option<&mut StagedBinary>,
    ) -> Result<(StageStatus, Option<ConfigTransaction>)> {
        self.app
            .ensure_subscription_config(&self.client, force, binary)
            .await
    }

    fn rollback_config_install(&self, backup: ConfigTransaction) -> Result<()> {
        backup.restore().map(|_| ())
    }

    async fn ensure_geodata(&self, force: bool) -> Result<StageStatus> {
        self.app.ensure_geodata(&self.client, force).await
    }

    async fn ensure_ui(&self, force: bool) -> Result<StageStatus> {
        self.app.ensure_ui(&self.client, force).await
    }

    async fn install_binary(&self, binary: StagedBinary) -> Result<CoreInstallBackup> {
        self.app
            .install_binary_with_program(binary, &self.program, Duration::ZERO, InstallMode::Init)
            .await
    }

    async fn rollback_binary_install(&self, backup: CoreInstallBackup) -> Result<()> {
        self.app
            .restore_installation(backup, &self.program, Duration::ZERO)
            .await
    }

    fn validate_installed_config(&self) -> Result<StageStatus> {
        self.app.validate_installed_config()
    }

    async fn ensure_service(&self) -> Result<StageStatus> {
        fs::write(&self.app.mihomo_target_service_path, "replacement unit")?;
        Ok(StageStatus::Installed)
    }

    async fn ensure_service_running(&self) -> Result<StageStatus> {
        Systemctl::with_program(&self.program)
            .enable("mihomo.service")
            .execute()?;
        Ok(StageStatus::Installed)
    }

    fn reconcile_timer(&self, _: &str) -> Result<StageStatus> {
        Ok(StageStatus::Skipped("no timer in sandbox".into()))
    }
}

impl StageEvents for &mut Vec<String> {
    fn begin(&mut self, _: &'static str, _: Option<&str>) {}
    fn summary(&mut self, _: &str, entries: &[StageEntry]) {
        for entry in entries {
            if let StageStatus::Failed(error) = &entry.status {
                self.push(format!("{}: {error:#}", entry.name));
            }
        }
    }
}

impl InitEvents for &mut Vec<String> {
    fn initializing(&mut self) {}
    fn dashboard(&mut self, _: &Config) {}
}

async fn run_init(root: &Path, force: bool) -> (Result<()>, Vec<String>) {
    let server = MockServer::start().await;
    let mut archive = GzEncoder::new(Vec::new(), Compression::default());
    archive
        .write_all(
            br#"#!/bin/sh
set -eu
cd "$(dirname "$0")"
case "$1" in
    -v) echo 'Mihomo Meta v2.0.0' ;;
    -t)
        echo validate >> calls
        test "$2" = -d && test "$4" = -f && test -s "$5" || exit 7
        test "$(cat "$3/country.mmdb")" = database
        test "$0" != "$PWD/mihomo"
        test ! -e mihomo || grep -q 'old core' mihomo ;;
    *) exit 8 ;;
esac
"#,
        )
        .unwrap();
    let body = archive.finish().unwrap();
    let digest = format!("{:x}", Sha256::digest(&body));
    for (url, bytes) in [
        ("/core.gz", body),
        ("/config", b"rules: []\n".to_vec()),
        ("/db", b"database".to_vec()),
    ] {
        Mock::given(path(url))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
            .expect(
                if url == "/core.gz" && !force && root.join("mihomo").exists() {
                    0
                } else {
                    1
                },
            )
            .mount(&server)
            .await;
    }
    let mut config = Config {
        config_url: format!("{}/config", server.uri()),
        remote_mihomo_binary_url: Some(format!("{}/core.gz", server.uri())),
        remote_mihomo_binary_sha256: Some(digest),
        mihomo_binary_path: root.join("mihomo").display().to_string(),
        mihomo_config_root: root.join("config").display().to_string(),
        ..Config::default()
    };
    config.mihomo_config.geox_url = Some(GeoxUrl {
        mmdb: Some(format!("{}/db", server.uri())),
        ..GeoxUrl::default()
    });
    let mut app = Mihoto::from_config(config);
    app.mihomo_target_service_path = root.join("mihomo.service").display().to_string();
    let program = root.join("systemctl");
    fs::write(
        &program,
        r#"#!/bin/sh
set -eu
cd "$(dirname "$0")"
echo "$*" >> calls
case "$1" in
    is-active) test -e active ;;
    is-enabled) test -e enabled ;;
    enable) touch enabled; test ! -e fail-enable ;;
    disable)
        if test -e block-restore; then
            rm mihomo.service
            mkdir mihomo.service
        fi
        exit 6 ;;
    daemon-reload) test ! -e block-restore ;;
    show) echo 0 ;;
    stop|restart|reset-failed) exit 0 ;;
    *) exit 9 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let sandbox = Sandbox {
        app,
        client: Client::new(),
        program,
    };
    let mut failures = Vec::new();
    let result = init::run(
        root.join("manager.toml").to_str().unwrap(),
        &sandbox.app.config,
        &sandbox,
        InitOptions { force, arch: None },
        &mut failures,
    )
    .await;
    (result, failures)
}

#[tokio::test]
async fn fresh_init_validates_after_geodata_and_before_install() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (result, failures) = run_init(root, false).await;
    assert!(result.is_ok(), "{failures:?}");
    let calls = fs::read_to_string(root.join("calls")).unwrap();
    assert_eq!(calls.lines().next(), Some("validate"));
    assert_eq!(calls.matches("validate").count(), 1);
    assert!(root.join("mihomo").is_file());
    let raw = fs::read_to_string(root.join("config/.mihoto-subscription.yaml")).unwrap();
    assert_eq!(raw, "rules: []\n");
    assert!(fs::read_to_string(root.join("config/config.yaml"))
        .unwrap()
        .contains("geox-url:"));
}

#[tokio::test]
async fn init_with_an_installed_core_rolls_back_config_on_service_failure() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    crate::infrastructure::mihomo::tests::fake_mihomo(root, 0);
    fs::create_dir(root.join("config")).unwrap();
    let target = root.join("config/config.yaml");
    fs::write(&target, "port: 1234\n").unwrap();
    fs::write(root.join("fail-enable"), "").unwrap();
    let (result, failures) = run_init(root, false).await;
    assert!(result.is_err());
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].starts_with("service start:"), "{failures:?}");
    assert_eq!(fs::read_to_string(target).unwrap(), "port: 1234\n");
    assert!(!root.join("config/.mihoto-subscription.yaml").exists());
}

#[tokio::test]
async fn partial_enable_and_failed_disable_still_restore_the_old_unit() {
    for blocked in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let unit = root.join("mihomo.service");
        fs::write(&unit, "old unit").unwrap();
        fs::write(root.join("mihomo"), "old core").unwrap();
        fs::write(root.join("active"), "").unwrap();
        fs::write(root.join("fail-enable"), "").unwrap();
        if blocked {
            fs::write(root.join("block-restore"), "").unwrap();
        }
        let (result, failures) = run_init(root, true).await;
        assert!(result.is_err());
        assert_eq!(failures.len(), 2, "{failures:?}");
        assert!(failures[0].starts_with("service start:"), "{failures:?}");
        let rollback = &failures[1];
        assert!(
            rollback.starts_with("rollback: failed to disable"),
            "{rollback}"
        );
        let calls = fs::read_to_string(root.join("calls")).unwrap();
        assert!(
            calls.contains("disable --now mihomo.service\ndaemon-reload\n"),
            "{calls}"
        );
        assert_eq!(fs::read_to_string(root.join("mihomo")).unwrap(), "old core");
        assert!(!root.join("config/config.yaml").exists());
        assert!(!root.join("config/.mihoto-subscription.yaml").exists());
        if blocked {
            assert!(rollback.contains("daemon-reload failed"), "{rollback}");
            let (_, retained) = rollback.split_once("backup retained at ").unwrap();
            let path = Path::new(retained.split(';').next().unwrap());
            assert_eq!(path.parent(), Some(root));
            assert_eq!(fs::read_to_string(path).unwrap(), "old unit");
            assert!(!calls.contains("restart mihomo.service"));
        } else {
            assert_eq!(fs::read_to_string(&unit).unwrap(), "old unit");
            assert!(calls.contains("restart mihomo.service"));
        }
    }
}
