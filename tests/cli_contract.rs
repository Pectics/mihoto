use assert_cmd::Command;
use predicates::prelude::*;

#[test]
fn mihoto_help_exposes_only_system_commands() {
    Command::cargo_bin("mihoto")
        .unwrap()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("mihoto"))
        .stdout(predicate::str::contains("timer"))
        .stdout(predicate::str::contains("control"))
        .stdout(predicate::str::contains("proxy").not())
        .stdout(predicate::str::contains("cron").not())
        .stdout(predicate::str::contains("setup").not())
        .stdout(predicate::str::contains("/etc/mihoto.toml"));
}

#[test]
fn removed_commands_are_rejected() {
    for command in ["setup", "proxy", "cron"] {
        Command::cargo_bin("mihoto")
            .unwrap()
            .arg(command)
            .assert()
            .failure();
    }
}

#[test]
fn update_rejects_multiple_component_flags() {
    let components = ["--config", "--ui", "--core", "--geodata", "--all"];
    for (index, first) in components.iter().enumerate() {
        for second in &components[index + 1..] {
            Command::cargo_bin("mihoto")
                .unwrap()
                .args(["update", first, second])
                .assert()
                .failure()
                .stderr(predicate::str::contains("cannot be used with"));
        }
    }
}

#[cfg(unix)]
#[test]
fn read_only_commands_do_not_need_config_or_real_systemd() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let systemctl = dir.path().join("systemctl");
    fs::write(
        &systemctl,
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$CALL_LOG\"\nexit 0\n",
    )
    .unwrap();
    fs::set_permissions(&systemctl, fs::Permissions::from_mode(0o755)).unwrap();
    let log = dir.path().join("calls");
    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").unwrap()
    );
    for args in [
        vec!["--config", "/missing/mihoto.toml", "status"],
        vec!["--config", "/missing/mihoto.toml", "timer", "status"],
    ] {
        Command::cargo_bin("mihoto")
            .unwrap()
            .args(args)
            .env("PATH", &path)
            .env("CALL_LOG", &log)
            .assert()
            .success();
    }
    let calls = fs::read_to_string(&log).unwrap();
    assert!(calls.contains("status mihomo.service"));
    assert!(calls.contains("status mihoto-update.timer"));
    assert!(!calls.contains("--user"));
    Command::cargo_bin("mihoto")
        .unwrap()
        .args(["--config", "/missing/mihoto.toml", "completions", "bash"])
        .assert()
        .success()
        .stdout(predicate::str::contains("mihoto"));

    let legacy_path = dir.path().join("legacy.toml");
    let legacy = "remote_config_url = 'file:///tmp/source.yaml' # keep\n";
    fs::write(&legacy_path, legacy).unwrap();
    for args in [
        vec!["status"],
        vec!["timer", "status"],
        vec!["completions", "bash"],
    ] {
        Command::cargo_bin("mihoto")
            .unwrap()
            .arg("--config")
            .arg(&legacy_path)
            .args(args)
            .env("PATH", &path)
            .env("CALL_LOG", &log)
            .assert()
            .success();
        assert_eq!(fs::read_to_string(&legacy_path).unwrap(), legacy);
    }
}

#[cfg(unix)]
#[test]
fn a_fake_id_command_cannot_bypass_the_root_guard() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    if unsafe { libc::geteuid() } == 0 {
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let id = dir.path().join("id");
    let systemctl = dir.path().join("systemctl");
    let calls = dir.path().join("calls");
    fs::write(&id, "#!/bin/sh\nprintf '0\\n'\n").unwrap();
    fs::write(
        &systemctl,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexit 0\n",
            calls.display()
        ),
    )
    .unwrap();
    for program in [&id, &systemctl] {
        fs::set_permissions(program, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").unwrap()
    );

    Command::cargo_bin("mihoto")
        .unwrap()
        .args(["--config", "/missing/mihoto.toml", "start"])
        .env("PATH", path)
        .assert()
        .failure()
        .stderr(predicate::str::contains("requires root"));
    assert!(!calls.exists());
    assert!(!dir.path().join("mihoto.toml").exists());
}

#[test]
fn timer_requires_an_explicit_subcommand() {
    Command::cargo_bin("mihoto")
        .unwrap()
        .arg("timer")
        .assert()
        .failure()
        .stderr(predicate::str::contains("Usage"));
}

#[test]
fn control_is_reserved_and_leaves_configuration_untouched() {
    Command::cargo_bin("mihoto")
        .unwrap()
        .args(["control", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Reserved for Mihomo external-controller operations",
        ));
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("missing.toml");
    Command::cargo_bin("mihoto")
        .unwrap()
        .arg("--config")
        .arg(&config)
        .arg("control")
        .env("PATH", dir.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "reserved for Mihomo external-controller operations",
        ));
    assert!(!config.exists());
}
