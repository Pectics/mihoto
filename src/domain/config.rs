use crate::domain::mihomo_config::MihomoConfig;
use crate::domain::ui::{default_ui, Ui};

use std::path::Path;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

/// Mihomo release channel for automatic binary fetching.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub enum MihomoChannel {
    #[default]
    #[serde(alias = "stable", rename(serialize = "stable"))]
    Stable,
    #[serde(alias = "alpha", rename(serialize = "alpha"))]
    Alpha,
}

/// `mihoto` configurations.
#[derive(Serialize, Deserialize, Debug, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Subscription source: an HTTP(S) URL or a local file URL with an absolute path.
    #[serde(alias = "remote_config_url")]
    pub config_url: String,
    #[serde(default = "default_ui", skip_serializing_if = "Option::is_none")]
    pub ui: Option<Ui>,
    pub mihomo_channel: MihomoChannel,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_mihomo_binary_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_mihomo_binary_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mihomo_arch: Option<String>,
    pub mihoto_binary_path: String,
    pub mihomo_binary_path: String,
    pub mihomo_config_root: String,
    pub auto_update_interval: u16,
    pub strict_config_keys: bool,
    // Parsed separately so the top-level flag applies to this section.
    #[serde(skip)]
    pub mihomo_config: MihomoConfig,
}

// Serde defaults for Config
impl Default for Config {
    fn default() -> Self {
        Config {
            ui: default_ui(),
            remote_mihomo_binary_url: None,
            remote_mihomo_binary_sha256: None,
            mihomo_channel: MihomoChannel::default(),
            mihomo_arch: None,
            config_url: String::from(""),
            mihoto_binary_path: String::from("/usr/local/bin/mihoto"),
            mihomo_binary_path: String::from("/usr/local/bin/mihomo"),
            mihomo_config_root: String::from("/etc/mihomo"),
            auto_update_interval: 12,
            strict_config_keys: true,
            mihomo_config: MihomoConfig::default(),
        }
    }
}

impl Config {
    pub(crate) fn from_toml(raw: &str) -> Result<Self> {
        let mut root: toml::Table = toml::from_str(raw)?;
        let overrides = root.remove("mihomo_config");
        // Older versions wrote this key into the generated configuration.
        root.remove("mihoto_user_agent");
        let mut config: Self = root.try_into()?;
        if let Some(overrides) = overrides {
            config.mihomo_config = MihomoConfig::from_toml(overrides, config.strict_config_keys)?;
        }
        Ok(config)
    }

    pub(crate) fn to_toml(&self) -> Result<String> {
        let mut root = toml::Table::try_from(self)?;
        root.insert("mihomo_config".into(), self.mihomo_config.to_toml()?);
        Ok(toml::to_string(&root)?)
    }
}

pub fn validate_manager_config_path(path: &Path) -> Result<()> {
    if !path.is_absolute() {
        bail!("manager config path must be absolute: {}", path.display());
    }
    if path.file_name().is_none() {
        bail!("manager config path must name a file: {}", path.display());
    }
    Ok(())
}

/// Validate that required config fields are non-empty.
pub fn validate_config(config: &Config) -> Result<()> {
    let required_fields = [
        ("config_url", &config.config_url),
        ("mihomo_binary_path", &config.mihomo_binary_path),
        ("mihomo_config_root", &config.mihomo_config_root),
        ("mihoto_binary_path", &config.mihoto_binary_path),
    ];
    for (field, value) in required_fields.iter() {
        if value.is_empty() {
            bail!("`{field}` undefined");
        }
    }
    for (field, value) in [
        ("mihoto_binary_path", &config.mihoto_binary_path),
        ("mihomo_binary_path", &config.mihomo_binary_path),
        ("mihomo_config_root", &config.mihomo_config_root),
    ] {
        if !Path::new(value).is_absolute() {
            bail!("`{field}` must be an absolute path");
        }
    }
    if config.auto_update_interval > 24 {
        bail!("`auto_update_interval` must be between 0 and 24 hours");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::mihomo_config::merge_mihomo_override;

    #[test]
    fn config_url_reads_legacy_name_and_writes_only_the_canonical_name() {
        for url in [
            "https://example.com/config.yaml",
            "file:///etc/mihoto-nodes.yaml",
        ] {
            for key in ["config_url", "remote_config_url"] {
                let config = Config::from_toml(&format!("{key} = {url:?}")).unwrap();
                assert_eq!(config.config_url, url);
                validate_config(&config).unwrap();
                let serialized = config.to_toml().unwrap();
                let value: toml::Value = toml::from_str(&serialized).unwrap();
                assert_eq!(value["config_url"].as_str(), Some(url));
                assert!(value.get("remote_config_url").is_none());
            }
        }
        let error = Config::from_toml(
            "config_url = 'file:///etc/new.yaml'\nremote_config_url = 'file:///etc/old.yaml'\n",
        )
        .unwrap_err();
        assert!(error.to_string().contains("duplicate field `config_url`"));
    }

    #[test]
    fn system_defaults_and_validation() {
        let config = Config::default();
        assert_eq!(config.mihoto_binary_path, "/usr/local/bin/mihoto");
        assert_eq!(config.mihomo_binary_path, "/usr/local/bin/mihomo");
        assert_eq!(config.mihomo_config_root, "/etc/mihomo");
        assert_eq!(config.auto_update_interval, 12);
        assert!(config.strict_config_keys);
        assert!(config.mihomo_config.external_controller.is_none());
        let mut relative = config.clone();
        relative.mihomo_config_root = "relative".into();
        assert!(validate_config(&relative).is_err());
        let mut too_long = config;
        too_long.auto_update_interval = 25;
        assert!(validate_config(&too_long).is_err());
    }

    #[test]
    fn legacy_user_agent_is_accepted_but_omitted_from_serialized_config() {
        let config = Config::from_toml(
            "mihoto_user_agent = 'custom'\nconfig_url = 'file:///tmp/config.yaml'",
        )
        .unwrap();
        assert_eq!(config.config_url, "file:///tmp/config.yaml");
        assert!(!config.to_toml().unwrap().contains("mihoto_user_agent"));
    }

    #[test]
    fn old_fields_are_rejected() {
        assert!(Config::from_toml(&format!("{}{} = '/tmp'", "user_", "systemd_root")).is_err());
    }

    #[test]
    fn strict_config_accepts_and_merges_mips_tun_settings() {
        let config = Config::from_toml(
            r#"
            [mihomo_config.tun]
            stack = "mips"
            dns_mode = "hijack"
            congestion_controller = "bbr"
            "#,
        )
        .unwrap();
        assert!(config.strict_config_keys);

        let rendered = merge_mihomo_override(
            "tun:\n  enable: true\n  stack: mixed\n",
            &config.mihomo_config,
        )
        .unwrap()
        .unwrap();
        let yaml: serde_yaml::Value = serde_yaml::from_str(&rendered).unwrap();
        assert_eq!(yaml["tun"]["enable"], true);
        assert_eq!(yaml["tun"]["stack"], "mips");
        assert_eq!(yaml["tun"]["dns-mode"], "hijack");
        assert_eq!(yaml["tun"]["congestion-controller"], "bbr");
    }

    #[test]
    fn strict_config_keys_rejects_unknown_fields_at_their_paths() {
        for (raw, field) in [
            (
                "[mihomo_config.tun]\nauto_rout = true",
                "mihomo_config.tun.auto_rout",
            ),
            (
                "[mihomo_config.extra]\nnew_field = true",
                "mihomo_config.extra",
            ),
            (
                "strict_config_keys = true\n[[mihomo_config.listeners]]\nnew_field = true",
                "mihomo_config.listeners[0].new_field",
            ),
        ] {
            let error = Config::from_toml(raw).unwrap_err().to_string();
            assert_eq!(error, format!("unknown field `{field}`"));
        }
    }

    #[test]
    fn relaxed_config_keys_preserves_unmodeled_fields_in_toml_and_yaml() {
        let config = Config::from_toml(
            r#"
            strict_config_keys = false

            [mihomo_config]
            future_setting = { check_interval = 10 }

            [mihomo_config.tun]
            stack = "System"
            auto_route = true
            auto_rout = false

            [mihomo_config.dns]
            future_dns_key = ["1.1.1.1"]

            [[mihomo_config.listeners]]
            name = "first"

            [[mihomo_config.listeners]]
            name = "second"
            future_listener_key = { allow_private_network = true }
            "#,
        )
        .unwrap();
        let saved = config.to_toml().unwrap();
        let config = Config::from_toml(&saved).unwrap();
        let rendered = merge_mihomo_override("rules: []\n", &config.mihomo_config)
            .unwrap()
            .unwrap();
        let yaml: serde_yaml::Value = serde_yaml::from_str(&rendered).unwrap();
        assert!(!config.strict_config_keys);
        assert_eq!(yaml["future-setting"]["check-interval"], 10);
        assert_eq!(yaml["tun"]["stack"], "system");
        assert_eq!(yaml["tun"]["auto-route"], true);
        assert_eq!(yaml["tun"]["auto-rout"], false);
        assert_eq!(yaml["dns"]["future-dns-key"][0], "1.1.1.1");
        assert!(yaml["listeners"][0].get("future-listener-key").is_none());
        assert_eq!(
            yaml["listeners"][1]["future-listener-key"]["allow-private-network"],
            true
        );
    }

    #[test]
    fn relaxed_config_keys_still_rejects_invalid_types_and_yaml_key_collisions() {
        for raw in [
            "strict_config_keys = false\nunknown_manager_key = true",
            "strict_config_keys = false\n[mihomo_config.tun]\nauto_route = 'true'",
        ] {
            assert!(Config::from_toml(raw).is_err(), "{raw}");
        }
        let config = Config::from_toml(
            "strict_config_keys = false\n[mihomo_config.tun]\nauto_route = true\nauto-route = false",
        )
        .unwrap();
        assert_eq!(
            merge_mihomo_override("rules: []\n", &config.mihomo_config)
                .unwrap_err()
                .to_string(),
            "multiple TOML fields in `mihomo_config.tun` map to the YAML key `auto-route`"
        );
    }

    #[test]
    fn manager_config_path_must_be_absolute() {
        assert!(validate_manager_config_path(Path::new("/etc/mihoto.toml")).is_ok());
        assert!(validate_manager_config_path(Path::new("mihoto.toml")).is_err());
        assert!(validate_manager_config_path(Path::new("")).is_err());
    }

    #[test]
    fn every_required_field_and_path_constraint_is_validated() {
        let valid = Config {
            config_url: "https://example.com/config.yaml".to_string(),
            ..Config::default()
        };
        assert!(validate_config(&valid).is_ok());

        let required_cases: [(&str, fn(&mut Config)); 4] = [
            ("config_url", |config: &mut Config| {
                config.config_url.clear()
            }),
            ("mihomo_binary_path", |config: &mut Config| {
                config.mihomo_binary_path.clear()
            }),
            ("mihomo_config_root", |config: &mut Config| {
                config.mihomo_config_root.clear()
            }),
            ("mihoto_binary_path", |config: &mut Config| {
                config.mihoto_binary_path.clear()
            }),
        ];
        for (field, mutate) in required_cases {
            let mut config = valid.clone();
            mutate(&mut config);
            assert_eq!(
                validate_config(&config).unwrap_err().to_string(),
                format!("`{field}` undefined")
            );
        }

        let relative_path_cases: [(&str, fn(&mut Config)); 3] = [
            ("mihoto_binary_path", |config: &mut Config| {
                config.mihoto_binary_path = "bin/mihoto".to_string()
            }),
            ("mihomo_binary_path", |config: &mut Config| {
                config.mihomo_binary_path = "bin/mihomo".to_string()
            }),
            ("mihomo_config_root", |config: &mut Config| {
                config.mihomo_config_root = "etc/mihomo".to_string()
            }),
        ];
        for (field, mutate) in relative_path_cases {
            let mut config = valid.clone();
            mutate(&mut config);
            assert_eq!(
                validate_config(&config).unwrap_err().to_string(),
                format!("`{field}` must be an absolute path")
            );
        }

        for interval in [0, 24] {
            let mut config = valid.clone();
            config.auto_update_interval = interval;
            validate_config(&config).unwrap();
        }
    }

    #[test]
    fn manager_config_path_requires_a_file_component() {
        let error = validate_manager_config_path(Path::new("/")).unwrap_err();
        assert_eq!(error.to_string(), "manager config path must name a file: /");
    }

    #[test]
    fn release_channel_aliases_roundtrip_to_canonical_values() {
        for (raw, expected, rendered) in [
            ("stable", MihomoChannel::Stable, "stable"),
            ("alpha", MihomoChannel::Alpha, "alpha"),
        ] {
            let channel: MihomoChannel = serde_yaml::from_str(raw).unwrap();
            assert_eq!(channel, expected);
            assert_eq!(serde_yaml::to_string(&channel).unwrap().trim(), rendered);
        }
    }
}
