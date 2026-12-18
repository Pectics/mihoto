use super::config::SubscriptionUpdate;
use super::*;
use crate::application::ports::UpdateOutcome;
use std::{
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};
use wiremock::{
    matchers::{header, method, path},
    Mock, MockServer, ResponseTemplate,
};

fn fake_systemctl(dir: &Path, query_exit: i32) -> PathBuf {
    let program = dir.join("systemctl");
    let log = dir.join("systemctl.log");
    fs::write(
			&program,
			format!(
				"#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\ncase \"$1\" in\n  is-active|is-enabled) exit {query_exit} ;;\n  show) printf '0\\n'; exit 0 ;;\n  *) exit 0 ;;\nesac\n",
				log.display()
			),
		)
		.unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    program
}

pub(super) fn fake_mihomo(dir: &Path, validation_exit: i32) -> PathBuf {
    let program = dir.join("mihomo");
    let log = dir.join("mihomo.log");
    fs::write(
			&program,
			format!(
				"#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\ncase \"$1\" in\n  -v) printf 'Mihomo Meta v1.19.0\\n' ;;\n  -t) exit {validation_exit} ;;\n  *) exit 0 ;;\nesac\n",
				log.display()
			),
		)
		.unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    program
}

fn fake_unhealthy_then_recovered_systemctl(dir: &Path, fail_on_query: usize) -> PathBuf {
    let program = dir.join("systemctl-health");
    let log = dir.join("systemctl-health.log");
    let state = dir.join("systemctl-health.state");
    fs::write(
			&program,
			format!(
				"#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nif [ \"$1\" = show ]; then printf '0\\n'; exit 0; fi\nif [ \"$1\" = is-active ]; then\n  count=$(cat '{}' 2>/dev/null || printf '0')\n  count=$((count + 1))\n  printf '%s' \"$count\" > '{}'\n  if [ \"$count\" = {fail_on_query} ]; then exit 3; fi\nfi\nexit 0\n",
				log.display(),
				state.display(),
				state.display()
			),
		)
		.unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    program
}

fn fake_restart_loop_then_recovered_systemctl(dir: &Path) -> PathBuf {
    let program = dir.join("systemctl-restarts");
    let log = dir.join("systemctl-restarts.log");
    let state = dir.join("systemctl-restarts.state");
    fs::write(
			&program,
			format!(
				"#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\ncase \"$1\" in\n  is-active) exit 0 ;;\n  show)\n    count=$(cat '{}' 2>/dev/null || printf '0')\n    count=$((count + 1))\n    printf '%s' \"$count\" > '{}'\n    case \"$count\" in\n      1) printf '0\\n' ;;\n      *) printf '4\\n' ;;\n    esac\n    exit 0\n    ;;\n  *) exit 0 ;;\nesac\n",
				log.display(),
				state.display(),
				state.display()
			),
		)
		.unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    program
}

#[test]
fn system_service_has_tun_capabilities() {
    let unit = render_service_string("/usr/local/bin/mihomo", "/etc/mihomo");
    for value in [
        "User=root",
        "Wants=network-online.target",
        "After=network-online.target",
        "CapabilityBoundingSet=CAP_NET_ADMIN",
        "AmbientCapabilities=CAP_NET_ADMIN",
        "ExecStart=/usr/local/bin/mihomo -d /etc/mihomo",
        "ExecReload=",
        "WantedBy=multi-user.target",
    ] {
        assert!(unit.contains(value));
    }
    for forbidden in [
        format!("{}{}", "--", "user"),
        format!("{}{}", "default", ".target"),
        format!("{}/{}", "systemd", "user"),
        format!("{}/{}", "~", ".config"),
    ] {
        assert!(!unit.contains(&forbidden));
    }

    let escaped = render_service_string("/opt/mihomo core", "/etc/mihomo config");
    assert!(escaped.contains("ExecStart=\"/opt/mihomo core\" -d \"/etc/mihomo config\""));
}

#[tokio::test]
async fn invalid_remote_config_does_not_replace_existing_config() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/config.yaml"))
        .respond_with(ResponseTemplate::new(200).set_body_string("tun: [invalid"))
        .mount(&server)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let original = "tun:\n  enable: true\nrules:\n  - MATCH,DIRECT\n";
    let config_path = dir.path().join("config.yaml");
    fs::write(&config_path, original).unwrap();

    let config = Config {
        config_url: format!("{}/config.yaml", server.uri()),
        mihomo_binary_path: fake_mihomo(dir.path(), 0).display().to_string(),
        mihomo_config_root: dir.path().display().to_string(),
        ..Config::default()
    };
    let mihoto = Mihoto::from_config(config);
    assert!(mihoto.update_config(&Client::new()).await.is_err());
    assert_eq!(fs::read_to_string(config_path).unwrap(), original);
    assert!(!mihoto.snapshot_path().exists());
}

#[tokio::test]
async fn semantically_invalid_remote_config_does_not_replace_existing_config() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/config.yaml"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            "proxies:\n  - name: broken\n    type: invalid\nrules:\n  - MATCH,broken\n",
        ))
        .mount(&server)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let original = "tun:\n  enable: true\nrules:\n  - MATCH,DIRECT\n";
    let config_path = dir.path().join("config.yaml");
    fs::write(&config_path, original).unwrap();
    let mihomo_binary = fake_mihomo(dir.path(), 1);

    let config = Config {
        config_url: format!("{}/config.yaml", server.uri()),
        mihomo_binary_path: mihomo_binary.display().to_string(),
        mihomo_config_root: dir.path().display().to_string(),
        ..Config::default()
    };
    let mihoto = Mihoto::from_config(config);
    fs::write(mihoto.snapshot_path(), "rules: []\n").unwrap();

    assert!(mihoto.update_config(&Client::new()).await.is_err());
    assert_eq!(fs::read_to_string(config_path).unwrap(), original);
    let calls = fs::read_to_string(dir.path().join("mihomo.log")).unwrap();
    assert!(calls.contains("-t"));
    assert!(calls.contains("-d"));
    assert!(calls.contains("-f"));
    assert_eq!(
        fs::read_to_string(mihoto.snapshot_path()).unwrap(),
        "rules: []\n"
    );
}

#[tokio::test]
async fn unhealthy_restart_restores_previous_config() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/config.yaml"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string("tun:\n  enable: true\nrules:\n  - MATCH,DIRECT\n"),
        )
        .mount(&server)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let original = "tun:\n  enable: false\nrules:\n  - MATCH,DIRECT\n";
    let config_path = dir.path().join("config.yaml");
    fs::write(&config_path, original).unwrap();
    let mihomo_binary = fake_mihomo(dir.path(), 0);
    let systemctl = fake_unhealthy_then_recovered_systemctl(dir.path(), 2);
    let config = Config {
        config_url: format!("{}/config.yaml", server.uri()),
        mihomo_binary_path: mihomo_binary.display().to_string(),
        mihomo_config_root: dir.path().display().to_string(),
        ..Config::default()
    };
    let mihoto = Mihoto::from_config(config);
    fs::write(mihoto.snapshot_path(), "rules: []\n").unwrap();

    assert!(mihoto
        .update_subscription_with_program(
            &Client::new(),
            SubscriptionUpdate::Standalone,
            &systemctl,
            std::time::Duration::ZERO,
        )
        .await
        .is_err());
    assert_eq!(fs::read_to_string(config_path).unwrap(), original);
    let calls = fs::read_to_string(dir.path().join("systemctl-health.log")).unwrap();
    assert!(calls.contains("stop mihomo.service"));
    assert!(calls.contains("reset-failed mihomo.service"));
    assert_eq!(calls.matches("restart mihomo.service").count(), 2);
    assert_eq!(
        fs::read_to_string(mihoto.snapshot_path()).unwrap(),
        "rules: []\n"
    );
}

#[tokio::test]
async fn update_sends_mihomo_user_agent_and_commits_config_on_healthy_restart() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/config.yaml"))
        .and(header("user-agent", "mihomo/v1.19.0"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string("tun:\n  enable: true\nrules:\n  - MATCH,DIRECT\n"),
        )
        .expect(1)
        .mount(&server)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let original = "tun:\n  enable: false\nrules:\n  - MATCH,DIRECT\n";
    let config_path = dir.path().join("config.yaml");
    fs::write(&config_path, original).unwrap();
    let mihomo_binary = fake_mihomo(dir.path(), 0);
    let systemctl = fake_systemctl(dir.path(), 0);
    let config = Config {
        config_url: format!("{}/config.yaml", server.uri()),
        mihomo_binary_path: mihomo_binary.display().to_string(),
        mihomo_config_root: dir.path().display().to_string(),
        ..Config::default()
    };
    let mihoto = Mihoto::from_config(config);

    assert!(matches!(
        mihoto
            .update_subscription_with_program(
                &Client::new(),
                SubscriptionUpdate::Standalone,
                &systemctl,
                std::time::Duration::ZERO,
            )
            .await
            .unwrap(),
        UpdateOutcome::Restarted
    ));
    assert_ne!(fs::read_to_string(config_path).unwrap(), original);
    let calls = fs::read_to_string(dir.path().join("systemctl.log")).unwrap();
    assert_eq!(calls.matches("restart mihomo.service").count(), 1);
    assert!(!calls.contains("stop mihomo.service"));
    assert!(!calls.contains("reset-failed mihomo.service"));
}

#[tokio::test]
async fn restart_counter_growth_rolls_back_even_while_service_is_active() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/config.yaml"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string("tun:\n  enable: true\nrules:\n  - MATCH,DIRECT\n"),
        )
        .mount(&server)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let original = "tun:\n  enable: false\nrules:\n  - MATCH,DIRECT\n";
    let config_path = dir.path().join("config.yaml");
    fs::write(&config_path, original).unwrap();
    let mihomo_binary = fake_mihomo(dir.path(), 0);
    let systemctl = fake_restart_loop_then_recovered_systemctl(dir.path());
    let config = Config {
        config_url: format!("{}/config.yaml", server.uri()),
        mihomo_binary_path: mihomo_binary.display().to_string(),
        mihomo_config_root: dir.path().display().to_string(),
        ..Config::default()
    };
    let mihoto = Mihoto::from_config(config);

    assert!(mihoto
        .update_subscription_with_program(
            &Client::new(),
            SubscriptionUpdate::Standalone,
            &systemctl,
            std::time::Duration::ZERO,
        )
        .await
        .is_err());
    assert_eq!(fs::read_to_string(config_path).unwrap(), original);
    let calls = fs::read_to_string(dir.path().join("systemctl-restarts.log")).unwrap();
    assert!(calls.contains("reset-failed mihomo.service"));
    assert!(!mihoto.snapshot_path().exists());
}

#[tokio::test]
async fn standalone_subscription_restart_depends_only_on_prior_activity() {
    for active in [false, true] {
        for changed in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let source = dir.path().join("subscription.yaml");
            let target = dir.path().join("config.yaml");
            let original = "rules: []\n";
            let updated = if changed {
                "mixed-port: 7890\n"
            } else {
                original
            };
            fs::write(&source, updated).unwrap();
            fs::write(&target, original).unwrap();
            let systemctl = fake_systemctl(dir.path(), if active { 0 } else { 3 });
            let mihoto = Mihoto::from_config(Config {
                config_url: reqwest::Url::from_file_path(source).unwrap().into(),
                mihomo_binary_path: fake_mihomo(dir.path(), 0).display().to_string(),
                mihomo_config_root: dir.path().display().to_string(),
                ..Config::default()
            });

            let outcome = mihoto
                .update_subscription_with_program(
                    &Client::new(),
                    SubscriptionUpdate::Standalone,
                    &systemctl,
                    Duration::ZERO,
                )
                .await
                .unwrap();
            assert_eq!(fs::read_to_string(target).unwrap(), updated);
            assert!(fs::read_to_string(dir.path().join("mihomo.log"))
                .unwrap()
                .contains("-t -d"));
            let calls = fs::read_to_string(dir.path().join("systemctl.log")).unwrap();
            if active {
                assert_eq!(outcome, UpdateOutcome::Restarted);
                assert_eq!(calls.matches("restart mihomo.service").count(), 1);
                assert_eq!(calls.matches("NRestarts").count(), 2);
            } else {
                assert_eq!(outcome, UpdateOutcome::KeptInactive);
                assert_eq!(calls, "is-active --quiet mihomo.service\n");
            }
        }
    }
}

#[tokio::test]
async fn subscription_errors_do_not_replace_config_or_start_an_inactive_service() {
    for (status, validation_exit, reason) in [(1, 0, "is-active"), (3, 1, "rejected staged config")]
    {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("subscription.yaml");
        let target = dir.path().join("config.yaml");
        fs::write(&source, "mixed-port: 7890\n").unwrap();
        fs::write(&target, "rules: []\n").unwrap();
        let systemctl = fake_systemctl(dir.path(), status);
        let mihoto = Mihoto::from_config(Config {
            config_url: reqwest::Url::from_file_path(source).unwrap().into(),
            mihomo_binary_path: fake_mihomo(dir.path(), validation_exit)
                .display()
                .to_string(),
            mihomo_config_root: dir.path().display().to_string(),
            ..Config::default()
        });

        let error = mihoto
            .update_subscription_with_program(
                &Client::new(),
                SubscriptionUpdate::Standalone,
                &systemctl,
                Duration::ZERO,
            )
            .await
            .unwrap_err();
        assert!(error.to_string().contains(reason), "{error:#}");
        assert_eq!(fs::read_to_string(target).unwrap(), "rules: []\n");
        assert_eq!(
            fs::read_to_string(dir.path().join("systemctl.log")).unwrap(),
            "is-active --quiet mihomo.service\n"
        );
    }
}

#[tokio::test]
async fn updated_remote_config_is_private() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/config.yaml"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string("tun:\n  enable: true\nrules:\n  - MATCH,DIRECT\n"),
        )
        .mount(&server)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let mihomo_binary = fake_mihomo(dir.path(), 0);
    let config = Config {
        config_url: format!("{}/config.yaml", server.uri()),
        mihomo_binary_path: mihomo_binary.display().to_string(),
        mihomo_config_root: dir.path().display().to_string(),
        ..Config::default()
    };
    let mihoto = Mihoto::from_config(config);
    mihoto.update_config(&Client::new()).await.unwrap();
    for path in [dir.path().join("config.yaml"), mihoto.snapshot_path()] {
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

fn local_install(root: &Path) -> Mihoto {
    Mihoto::from_config(Config {
        config_url: reqwest::Url::from_file_path(root.join("source.yaml"))
            .unwrap()
            .into(),
        mihomo_binary_path: fake_mihomo(root, 0).display().to_string(),
        mihomo_config_root: root.display().to_string(),
        ..Config::default()
    })
}

#[tokio::test]
async fn legacy_apply_requires_explicit_refresh_before_any_side_effects() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mihoto = local_install(root);
    let program = fake_systemctl(root, 0);
    let target = root.join("config.yaml");
    let legacy = "mixed-port: 7890\n";
    fs::write(&target, legacy).unwrap();
    fs::write(root.join("source.yaml"), "rules: []\n").unwrap();
    let original = fs::metadata(&target).unwrap();
    for (manager, command) in [
        ("/etc/mihoto.toml", "mihoto update --config"),
        (
            "/etc/it's custom.toml",
            "mihoto --config '/etc/it'\\''s custom.toml' update --config",
        ),
    ] {
        let error = mihoto
            .apply_with_program(manager, &program, Duration::ZERO)
            .await
            .unwrap_err();
        let message = error.to_string();
        assert!(
            message.contains("unmerged subscription snapshot"),
            "{message}"
        );
        assert!(message.contains(command), "{message}");
        assert!(!mihoto.snapshot_path().exists());
        assert!(!root.join("systemctl.log").exists());
        assert!(!root.join("mihomo.log").exists());
        assert_eq!(fs::read_to_string(&target).unwrap(), legacy);
        let current = fs::metadata(&target).unwrap();
        assert_eq!(
            (current.ino(), current.mode()),
            (original.ino(), original.mode())
        );
    }

    mihoto
        .update_subscription_with_program(
            &Client::new(),
            SubscriptionUpdate::Standalone,
            &program,
            Duration::ZERO,
        )
        .await
        .unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "rules: []\n");
    assert_eq!(
        fs::read_to_string(mihoto.snapshot_path()).unwrap(),
        "rules: []\n"
    );
}

#[tokio::test]
async fn managed_config_cannot_be_promoted_to_a_subscription() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mihoto = local_install(root);
    let target = root.join("config.yaml");
    fs::write(&target, "mixed-port: 7890\n").unwrap();
    std::os::unix::fs::symlink(&target, root.join("source.yaml")).unwrap();
    let error = mihoto.update_config(&Client::new()).await.unwrap_err();
    assert!(error
        .to_string()
        .contains("subscription source must be separate"));
    assert!(!mihoto.snapshot_path().exists());
    assert_eq!(fs::read_to_string(&target).unwrap(), "mixed-port: 7890\n");
    assert!(!root.join("mihomo.log").exists());
}

#[tokio::test]
async fn offline_apply_removes_deleted_fields_sections_and_the_last_override() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut mihoto = local_install(root);
    let program = fake_systemctl(root, 0);
    let source = root.join("source.yaml");
    let target = root.join("config.yaml");
    let raw = "# upstream\nmixed-port: 123\nbase: &base {stack: system}\ntun: {<<: *base, enable: false}\nrules: [DIRECT]\n";
    fs::write(&source, raw).unwrap();
    fs::write(&target, "secret: stale\n").unwrap();
    mihoto.config.mihomo_config = Config::from_toml(
        r#"
        [mihomo_config]
        mixed_port = 7890
        [mihomo_config.tun]
        enable = true
        stack = "mixed"
        auto_route = true
        [mihomo_config.dns]
        nameserver = ["localhost"]
    "#,
    )
    .unwrap()
    .mihomo_config;
    let client = Client::new();
    mihoto
        .ensure_subscription_config(&client, false, None)
        .await
        .unwrap();
    fs::remove_file(source).unwrap();
    let read = || {
        crate::infrastructure::config_store::read_effective_mihomo_config(root.to_str().unwrap())
            .unwrap()
    };
    let initial = read();
    assert!(initial.get("secret").is_none());
    assert_eq!(initial["tun"]["stack"], "mixed");
    assert_eq!(initial["tun"]["auto-route"], true);
    assert_eq!(initial["dns"]["nameserver"][0], "localhost");
    assert_eq!(fs::read_to_string(mihoto.snapshot_path()).unwrap(), raw);

    mihoto.config.mihomo_config = Config::from_toml("[mihomo_config.tun]\nenable = true")
        .unwrap()
        .mihomo_config;
    mihoto
        .apply_with_program("/etc/mihoto.toml", &program, Duration::ZERO)
        .await
        .unwrap();
    let current = read();
    assert_eq!(current["mixed-port"], 123);
    assert_eq!(current["tun"]["enable"], true);
    assert_eq!(current["tun"]["stack"], "system");
    assert!(current["tun"].get("auto-route").is_none());
    assert!(current.get("dns").is_none());
    assert_eq!(current["rules"], initial["rules"]);

    // Reapplying a nonempty patch still differs from the snapshot, but not from the live file.
    let inode = fs::metadata(&target).unwrap().ino();
    mihoto
        .apply_with_program("/etc/mihoto.toml", &program, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(fs::metadata(&target).unwrap().ino(), inode);
    assert!(matches!(
        mihoto
            .ensure_subscription_config(&client, false, None)
            .await
            .unwrap(),
        (StageStatus::Skipped(_), None)
    ));

    mihoto.config.mihomo_config = Default::default();
    mihoto
        .apply_with_program("/etc/mihoto.toml", &program, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), raw);
    assert_eq!(fs::read_to_string(mihoto.snapshot_path()).unwrap(), raw);
}

#[tokio::test]
async fn refresh_tracks_masked_upstream_changes_without_replacing_effective_yaml() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut mihoto = local_install(root);
    let source = root.join("source.yaml");
    let target = root.join("config.yaml");
    let client = Client::new();
    mihoto.config.mihomo_config.mixed_port = Some(7890);
    fs::write(&source, "mixed-port: 1\n").unwrap();
    mihoto.update_config(&client).await.unwrap();
    let equivalent = "# keep formatting\n{mixed-port: 7890}\n";
    fs::write(&target, equivalent).unwrap();
    let inode = fs::metadata(&target).unwrap().ino();
    fs::write(&source, "mixed-port: 2\n").unwrap();
    mihoto.update_config(&client).await.unwrap();
    assert_eq!(fs::metadata(&target).unwrap().ino(), inode);
    assert_eq!(fs::read_to_string(&target).unwrap(), equivalent);
    fs::remove_file(&source).unwrap();

    mihoto.config.mihomo_config = Default::default();
    let program = fake_unhealthy_then_recovered_systemctl(root, 1);
    assert!(mihoto
        .apply_with_program("/etc/mihoto.toml", &program, Duration::ZERO)
        .await
        .is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), equivalent);
    assert_eq!(
        fs::read_to_string(mihoto.snapshot_path()).unwrap(),
        "mixed-port: 2\n"
    );
    mihoto
        .ensure_subscription_config(&client, false, None)
        .await
        .unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "mixed-port: 2\n");
}

#[tokio::test]
async fn invalid_controller_stops_init_apply_and_update_before_install_or_restart() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.yaml");
    fs::write(&source, "external-controller: 0.0.0.0:9090\n").unwrap();
    let target = dir.path().join("config.yaml");
    let original = "external-controller: 127.0.0.1:9090\n";
    fs::write(&target, original).unwrap();
    let mut config = Config {
        config_url: reqwest::Url::from_file_path(source).unwrap().into(),
        mihomo_binary_path: fake_mihomo(dir.path(), 0).display().to_string(),
        mihomo_config_root: dir.path().display().to_string(),
        ..Config::default()
    };
    config.mihomo_config.external_controller = Some("if://vpn0:0".into());
    let mihoto = Mihoto::from_config(config);
    fs::write(mihoto.snapshot_path(), original).unwrap();
    let systemctl = fake_systemctl(dir.path(), 0);
    let client = Client::new();

    for error in [
        mihoto
            .ensure_subscription_config(&client, false, None)
            .await
            .unwrap_err(),
        mihoto
            .ensure_subscription_config(&client, true, None)
            .await
            .unwrap_err(),
        mihoto
            .apply_with_program("/etc/mihoto.toml", &systemctl, Duration::ZERO)
            .await
            .unwrap_err(),
        mihoto
            .update_subscription_with_program(
                &client,
                SubscriptionUpdate::Standalone,
                &systemctl,
                Duration::ZERO,
            )
            .await
            .unwrap_err(),
    ] {
        assert!(
            error
                .to_string()
                .contains("mihomo_config.external_controller"),
            "{error}"
        );
    }
    assert_eq!(fs::read_to_string(target).unwrap(), original);
    assert!(!dir.path().join("mihomo.log").exists());
    assert_eq!(
        fs::read_to_string(dir.path().join("systemctl.log")).unwrap(),
        "is-active --quiet mihomo.service\n"
    );
    assert_eq!(
        fs::read_to_string(mihoto.snapshot_path()).unwrap(),
        original
    );
}

#[tokio::test]
async fn local_tun_overrides_apply_to_installed_and_refreshed_subscriptions() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.yaml");
    let original = "mixed-port: 1\nrules:\n  - MATCH,DIRECT\n";
    fs::write(&source, original).unwrap();
    let binary = fake_mihomo(dir.path(), 0);
    let core_root = dir.path().join("core");
    let config_path = dir.path().join("mihoto.toml");
    fs::write(
        &config_path,
        format!(
            "config_url = {:?}\nmihomo_binary_path = {:?}\nmihomo_config_root = {:?}\n\
             strict_config_keys = false\n\
             [mihomo_config.tun]\nenable = true\nstack = \"system\"\nauto_route = true\nauto_rout = false\n",
            reqwest::Url::from_file_path(&source).unwrap().as_str(),
            binary,
            core_root,
        ),
    )
    .unwrap();
    let mihoto = Mihoto::new(config_path.to_str().unwrap()).unwrap();
    let systemctl = fake_systemctl(dir.path(), 0);
    let config_yaml = core_root.join("config.yaml");
    let effective = || fs::read_to_string(&config_yaml).unwrap();

    let client = Client::new();
    mihoto
        .ensure_subscription_config(&client, false, None)
        .await
        .unwrap();
    assert_eq!(
        fs::read_to_string(mihoto.snapshot_path()).unwrap(),
        original
    );
    mihoto
        .apply_with_program(config_path.to_str().unwrap(), &systemctl, Duration::ZERO)
        .await
        .unwrap();
    let value: serde_yaml::Value = serde_yaml::from_str(&effective()).unwrap();
    assert_eq!(value["tun"]["enable"], true);
    assert_eq!(value["tun"]["stack"], "system");
    assert_eq!(value["tun"]["auto-route"], true);
    assert_eq!(value["tun"]["auto-rout"], false);

    fs::remove_file(&config_yaml).unwrap();
    fs::remove_file(&source).unwrap();
    mihoto
        .ensure_subscription_config(&client, false, None)
        .await
        .unwrap();
    let value: serde_yaml::Value = serde_yaml::from_str(&effective()).unwrap();
    assert_eq!(value["mixed-port"], 1);
    assert_eq!(value["tun"]["enable"], true);
    assert_eq!(value["tun"]["auto-rout"], false);
    assert!(!source.exists());

    let updated = "mixed-port: 2\ntun:\n  enable: false\n  device: subscription-device\nrules:\n  - MATCH,DIRECT\n";
    // Base64 input uses the same decoding path as HTTP subscriptions.
    use base64::{engine::general_purpose::STANDARD, Engine};
    let encoded = STANDARD.encode(updated);
    fs::write(&source, &encoded).unwrap();
    mihoto
        .update_subscription_with_program(
            &client,
            SubscriptionUpdate::Standalone,
            &systemctl,
            std::time::Duration::ZERO,
        )
        .await
        .unwrap();
    let working = effective();
    let value: serde_yaml::Value = serde_yaml::from_str(&working).unwrap();
    assert_eq!(value["tun"]["enable"], true);
    assert_eq!(value["tun"]["auto-rout"], false);
    assert_eq!(value["tun"]["device"], "subscription-device");
    assert_eq!(value["mixed-port"], 2);
    assert_eq!(fs::read_to_string(&source).unwrap(), encoded);
    assert_eq!(fs::read_to_string(mihoto.snapshot_path()).unwrap(), updated);
    let calls = fs::read_to_string(dir.path().join("systemctl.log")).unwrap();
    assert_eq!(calls.matches("restart mihomo.service").count(), 2);

    fs::write(&source, "port: [").unwrap();
    assert!(mihoto.update_config(&client).await.is_err());
    assert_eq!(effective(), working);
    assert_eq!(fs::read_to_string(&source).unwrap(), "port: [");
    fs::remove_file(source).unwrap();
    assert!(mihoto.update_config(&client).await.is_err());
    assert_eq!(effective(), working);
    assert_eq!(fs::read_to_string(mihoto.snapshot_path()).unwrap(), updated);
}

#[tokio::test]
async fn semantically_invalid_override_does_not_replace_existing_config() {
    let dir = tempfile::tempdir().unwrap();
    let original = "tun:\n  enable: true\nrules:\n  - MATCH,DIRECT\n";
    let config_path = dir.path().join("config.yaml");
    fs::write(&config_path, original).unwrap();
    let mihomo_binary = fake_mihomo(dir.path(), 1);
    let mut config = Config {
        mihomo_binary_path: mihomo_binary.display().to_string(),
        mihomo_config_root: dir.path().display().to_string(),
        ..Config::default()
    };
    config.mihomo_config.mixed_port = Some(17890);
    let mihoto = Mihoto::from_config(config);

    fs::write(mihoto.snapshot_path(), original).unwrap();
    let systemctl = fake_systemctl(dir.path(), 0);
    let error = mihoto
        .apply_with_program("/etc/mihoto.toml", &systemctl, Duration::ZERO)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("Mihomo rejected staged config"));
    assert!(!dir.path().join("systemctl.log").exists());
    assert_eq!(
        fs::read_to_string(mihoto.snapshot_path()).unwrap(),
        original
    );
    assert_eq!(fs::read_to_string(config_path).unwrap(), original);
}

#[tokio::test]
async fn unchanged_service_has_its_permissions_repaired() {
    let dir = tempfile::tempdir().unwrap();
    let service_path = dir.path().join("mihomo.service");
    let config = Config {
        mihomo_binary_path: "/usr/local/bin/mihomo".into(),
        mihomo_config_root: "/etc/mihomo".into(),
        ..Config::default()
    };
    let mut mihoto = Mihoto::from_config(config);
    mihoto.mihomo_target_service_path = service_path.display().to_string();
    fs::write(
        &service_path,
        render_service_string(
            &mihoto.mihomo_target_binary_path,
            &mihoto.mihomo_target_config_root,
        ),
    )
    .unwrap();
    fs::set_permissions(&service_path, fs::Permissions::from_mode(0o600)).unwrap();

    assert!(matches!(
        mihoto.ensure_service().await.unwrap(),
        StageStatus::Skipped(_)
    ));
    assert_eq!(
        fs::metadata(service_path).unwrap().permissions().mode() & 0o777,
        0o644
    );
}

#[test]
fn uninstall_disables_timer_first_and_retains_data_without_purge() {
    let dir = tempfile::tempdir().unwrap();
    let manager_config = dir.path().join("mihoto.toml");
    let config_root = dir.path().join("mihomo");
    let mihomo_binary = dir.path().join("mihomo-bin");
    let mihoto_binary = dir.path().join("mihoto-bin");
    let service = dir.path().join("mihomo.service");
    let timer_service = dir.path().join("mihoto-update.service");
    let timer = dir.path().join("mihoto-update.timer");
    fs::create_dir(&config_root).unwrap();
    for path in [
        &manager_config,
        &mihomo_binary,
        &mihoto_binary,
        &service,
        &timer_service,
        &timer,
    ] {
        fs::write(path, "fixture").unwrap();
    }
    let systemctl = fake_systemctl(dir.path(), 0);
    let config = Config {
        mihoto_binary_path: mihoto_binary.display().to_string(),
        mihomo_binary_path: mihomo_binary.display().to_string(),
        mihomo_config_root: config_root.display().to_string(),
        ..Config::default()
    };
    let mut mihoto = Mihoto::from_config(config);
    mihoto.mihomo_target_service_path = service.display().to_string();

    mihoto
        .uninstall_with_paths(false, &manager_config, &timer_service, &timer, &systemctl)
        .unwrap();

    assert!(!service.exists());
    assert!(!timer_service.exists());
    assert!(!timer.exists());
    assert!(manager_config.exists());
    assert!(config_root.exists());
    assert!(mihomo_binary.exists());
    assert!(mihoto_binary.exists());
    let calls = fs::read_to_string(dir.path().join("systemctl.log")).unwrap();
    let timer_disable = calls.find("disable --now mihoto-update.timer").unwrap();
    let service_disable = calls.find("disable --now mihomo.service").unwrap();
    assert!(timer_disable < service_disable);
    assert!(
        !calls.lines().any(|call| call == "reset-failed"),
        "uninstall must not reset unrelated failed units"
    );
}

#[test]
fn purge_removes_all_managed_system_data_and_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let manager_config = dir.path().join("mihoto.toml");
    let config_root = dir.path().join("mihomo");
    let mihomo_binary = dir.path().join("mihomo-bin");
    let mihoto_binary = dir.path().join("mihoto-bin");
    let service = dir.path().join("mihomo.service");
    let timer_service = dir.path().join("mihoto-update.service");
    let timer = dir.path().join("mihoto-update.timer");
    fs::create_dir(&config_root).unwrap();
    for path in [
        &manager_config,
        &mihomo_binary,
        &mihoto_binary,
        &service,
        &timer_service,
        &timer,
    ] {
        fs::write(path, "fixture").unwrap();
    }
    let systemctl = fake_systemctl(dir.path(), 1);
    let config = Config {
        mihoto_binary_path: mihoto_binary.display().to_string(),
        mihomo_binary_path: mihomo_binary.display().to_string(),
        mihomo_config_root: config_root.display().to_string(),
        ..Config::default()
    };
    let mut mihoto = Mihoto::from_config(config);
    mihoto.mihomo_target_service_path = service.display().to_string();

    for _ in 0..2 {
        mihoto
            .uninstall_with_paths(true, &manager_config, &timer_service, &timer, &systemctl)
            .unwrap();
    }

    for path in [
        &manager_config,
        &config_root,
        &mihomo_binary,
        &mihoto_binary,
        &service,
        &timer_service,
        &timer,
    ] {
        assert!(!path.exists(), "{} should be removed", path.display());
    }
}

#[test]
fn purge_rejects_dangerous_directory_targets() {
    let dir = tempfile::tempdir().unwrap();
    let systemctl = fake_systemctl(dir.path(), 1);
    let config = Config {
        mihomo_config_root: "/".into(),
        ..Config::default()
    };
    let mihoto = Mihoto::from_config(config);
    assert!(mihoto
        .uninstall_with_paths(
            true,
            &dir.path().join("mihoto.toml"),
            &dir.path().join("update.service"),
            &dir.path().join("update.timer"),
            &systemctl,
        )
        .is_err());
}

#[test]
fn purge_rejects_targets_that_do_not_look_mihoto_managed() {
    for (label, target) in [
        ("mihomo config root", "/home/pectics"),
        ("mihomo config root", "/var/lib"),
        ("mihomo binary", "/usr/bin/bash"),
        ("mihoto binary", "/usr/bin/curl"),
        ("manager config", "/etc/passwd"),
    ] {
        assert!(
            validate_safe_purge_target(label, Path::new(target)).is_err(),
            "{target} must not be accepted as a {label} purge target"
        );
    }
}
