use crate::infrastructure::download::{download_file, DETAIL_PREFIX};
use crate::infrastructure::ui::install_ui;

use std::{fs, path::Path};

use anyhow::{Context, Result};
use colored::Colorize;
use reqwest::Client;
use tempfile::NamedTempFile;

use super::core::{backup_file, restore_file};
use super::{Mihoto, StageStatus};

impl Mihoto {
    /// Download geodata.  Skips files that already exist (unless `force`).
    pub async fn ensure_geodata(&self, client: &Client, force: bool) -> Result<StageStatus> {
        self.ensure_geodata_with(client, force, |file, path| {
            file.persist(path).map(|_| ()).map_err(|e| e.error)
        })
        .await
    }

    async fn ensure_geodata_with(
        &self,
        client: &Client,
        force: bool,
        mut replace: impl FnMut(NamedTempFile, &Path) -> std::io::Result<()>,
    ) -> Result<StageStatus> {
        let Some(ref geox_url) = self.config.mihomo_config.geox_url else {
            return Ok(StageStatus::Skipped("geox_url not configured".to_string()));
        };

        let geodata_mode = self.config.mihomo_config.geodata_mode.unwrap_or(false);
        let config_root = Path::new(&self.mihomo_target_config_root);

        let assets: &[(&str, &str, Option<&str>)] = if geodata_mode {
            &[
                ("geoip.dat", "geoip", geox_url.geoip.as_deref()),
                ("geosite.dat", "geosite", geox_url.geosite.as_deref()),
            ]
        } else {
            &[("country.mmdb", "mmdb", geox_url.mmdb.as_deref())]
        };

        let mut staged_assets = Vec::new();
        for &(name, setting, url) in assets {
            let target = config_root.join(name);
            if !force && target.exists() {
                continue;
            }
            let url =
                url.with_context(|| format!("`geox_url.{setting}` is required for {name}"))?;
            fs::create_dir_all(config_root)?;
            let staged = NamedTempFile::new_in(config_root)?;
            download_file(client, url, staged.path(), None).await?;
            anyhow::ensure!(
                staged.as_file().metadata()?.len() > 0,
                "downloaded {name} is empty"
            );
            staged.as_file().sync_all()?;
            staged_assets.push((staged, target));
        }
        if staged_assets.is_empty() {
            return Ok(StageStatus::Skipped("geodata present".to_string()));
        }
        // A failed persist leaves its own target untouched. Only earlier files
        // can need rollback, so a single-file update needs no backup.
        let mut backups = Vec::new();
        for (_, target) in &staged_assets[..staged_assets.len() - 1] {
            let backup = backup_file(target)
                .with_context(|| format!("failed to back up GeoData at {}", target.display()))?;
            backups.push((target.clone(), backup));
        }
        for (installed, (staged, target)) in staged_assets.into_iter().enumerate() {
            if let Err(error) = replace(staged, &target) {
                let mut errors = vec![format!(
                    "failed to install GeoData at {}: {error}",
                    target.display()
                )];
                for (path, backup) in backups.into_iter().take(installed).rev() {
                    if let Err(error) = restore_file(backup, &path, "old GeoData") {
                        errors.push(format!("rollback failed for {}: {error:#}", path.display()));
                    }
                }
                anyhow::bail!("{}", errors.join("; "));
            }
        }

        Ok(StageStatus::Installed)
    }

    /// Install the web dashboard.  Skips if the target directory already has an `index.html`
    /// (unless `force`).
    pub async fn ensure_ui(&self, client: &Client, force: bool) -> Result<StageStatus> {
        let Some(ui) = self.config.ui.as_ref() else {
            return Ok(StageStatus::Skipped("UI management disabled".to_string()));
        };
        let Some(target_dir) = self.external_ui_target_dir() else {
            return Ok(StageStatus::Skipped("`external_ui` path unset".to_string()));
        };
        if !force && target_dir.join("index.html").exists() {
            return Ok(StageStatus::Skipped(format!(
                "{} already installed",
                ui.as_config_value()
            )));
        }
        install_ui(client, ui, &target_dir, DETAIL_PREFIX.cyan()).await?;
        Ok(StageStatus::Installed)
    }

    pub async fn update_geodata(&self, client: &Client) -> Result<StageStatus> {
        if self.config.mihomo_config.geox_url.is_none() {
            return Ok(StageStatus::Skipped("`geox_url` undefined".to_string()));
        }
        let status = self.ensure_geodata(client, true).await?;
        println!("{} Downloaded and updated geodata", DETAIL_PREFIX.cyan());
        Ok(status)
    }

    pub async fn update_ui(&self, client: &Client) -> Result<StageStatus> {
        let Some(ui) = self.config.ui.as_ref() else {
            return Ok(StageStatus::Skipped("UI management disabled".to_string()));
        };

        let Some(target_dir) = self.external_ui_target_dir() else {
            return Ok(StageStatus::Skipped("`external_ui` undefined".to_string()));
        };

        install_ui(client, ui, &target_dir, DETAIL_PREFIX.cyan()).await?;
        Ok(StageStatus::Installed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{config::Config, mihomo_config::GeoxUrl};
    use crate::infrastructure::mihomo::tests::fake_mihomo;
    use std::fs;
    use wiremock::{
        matchers::{header, method, path},
        Mock, MockServer, ResponseTemplate,
    };

    fn mihoto_with_root(root: &Path) -> Mihoto {
        let config = Config {
            mihomo_config_root: root.to_string_lossy().into_owned(),
            ..Config::default()
        };
        Mihoto::from_config(config)
    }

    #[tokio::test]
    async fn missing_configuration_and_existing_ui_use_documented_skip_reasons() {
        let dir = tempfile::tempdir().unwrap();
        let client = Client::new();
        let mut mihoto = mihoto_with_root(dir.path());
        mihoto.config.mihomo_config.geox_url = None;
        assert!(matches!(
            mihoto.ensure_geodata(&client, false).await.unwrap(),
            StageStatus::Skipped(reason) if reason == "geox_url not configured"
        ));
        assert!(matches!(
            mihoto.update_geodata(&client).await.unwrap(),
            StageStatus::Skipped(reason) if reason == "`geox_url` undefined"
        ));

        mihoto.config.ui = None;
        assert!(matches!(
            mihoto.ensure_ui(&client, false).await.unwrap(),
            StageStatus::Skipped(reason) if reason == "UI management disabled"
        ));
        assert!(matches!(
            mihoto.update_ui(&client).await.unwrap(),
            StageStatus::Skipped(reason) if reason == "UI management disabled"
        ));

        mihoto.config.ui = Some(crate::domain::ui::Ui::Metacubexd);
        mihoto.config.mihomo_config.external_ui = None;
        assert!(matches!(
            mihoto.ensure_ui(&client, false).await.unwrap(),
            StageStatus::Skipped(reason) if reason == "`external_ui` path unset"
        ));
        assert!(matches!(
            mihoto.update_ui(&client).await.unwrap(),
            StageStatus::Skipped(reason) if reason == "`external_ui` undefined"
        ));

        mihoto.config.mihomo_config.external_ui = Some("dashboard".to_string());
        fs::create_dir_all(dir.path().join("dashboard")).unwrap();
        fs::write(dir.path().join("dashboard/index.html"), "installed").unwrap();
        assert!(matches!(
            mihoto.ensure_ui(&client, false).await.unwrap(),
            StageStatus::Skipped(reason) if reason == "metacubexd already installed"
        ));
    }

    #[tokio::test]
    async fn dat_mode_downloads_only_missing_files_unless_forced() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/geoip.dat"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"geoip"))
            .expect(2)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/geosite.dat"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"geosite"))
            .expect(3)
            .mount(&server)
            .await;

        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("geoip.dat"), "existing").unwrap();
        let mut mihoto = mihoto_with_root(dir.path());
        mihoto.config.mihomo_config.geodata_mode = Some(true);
        mihoto.config.mihomo_config.geox_url = Some(GeoxUrl {
            geoip: Some(format!("{}/geoip.dat", server.uri())),
            geosite: Some(format!("{}/geosite.dat", server.uri())),
            ..GeoxUrl::default()
        });
        let client = Client::new();

        assert!(matches!(
            mihoto.ensure_geodata(&client, false).await.unwrap(),
            StageStatus::Installed
        ));
        assert_eq!(
            fs::read_to_string(dir.path().join("geoip.dat")).unwrap(),
            "existing"
        );
        assert!(matches!(
            mihoto.ensure_geodata(&client, false).await.unwrap(),
            StageStatus::Skipped(reason) if reason == "geodata present"
        ));
        assert!(matches!(
            mihoto.ensure_geodata(&client, true).await.unwrap(),
            StageStatus::Installed
        ));
        assert!(matches!(
            mihoto.update_geodata(&client).await.unwrap(),
            StageStatus::Installed
        ));
        assert_eq!(
            fs::read_to_string(dir.path().join("geoip.dat")).unwrap(),
            "geoip"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("geosite.dat")).unwrap(),
            "geosite"
        );
    }

    #[tokio::test]
    async fn failed_dat_download_preserves_both_installed_files() {
        let server = MockServer::start().await;
        Mock::given(path("/geoip.dat"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"new geoip"))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(path("/geosite.dat"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("geoip.dat"), "old geoip").unwrap();
        fs::write(dir.path().join("geosite.dat"), "old geosite").unwrap();
        let mut mihoto = mihoto_with_root(dir.path());
        mihoto.config.mihomo_config.geodata_mode = Some(true);
        mihoto.config.mihomo_config.geox_url = Some(GeoxUrl {
            geoip: Some(format!("{}/geoip.dat", server.uri())),
            geosite: Some(format!("{}/geosite.dat", server.uri())),
            ..GeoxUrl::default()
        });

        assert!(mihoto.update_geodata(&Client::new()).await.is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join("geoip.dat")).unwrap(),
            "old geoip"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("geosite.dat")).unwrap(),
            "old geosite"
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[tokio::test]
    async fn second_dat_replace_failure_restores_the_previous_pair() {
        let server = MockServer::start().await;
        for (name, contents) in [("/ip", "new ip"), ("/site", "new site")] {
            Mock::given(path(name))
                .respond_with(ResponseTemplate::new(200).set_body_string(contents))
                .expect(2)
                .mount(&server)
                .await;
        }
        for existing_ip in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let ip = dir.path().join("geoip.dat");
            let site = dir.path().join("geosite.dat");
            if existing_ip {
                fs::write(&ip, "old ip").unwrap();
            }
            fs::write(&site, "old site").unwrap();
            let mut app = mihoto_with_root(dir.path());
            app.config.mihomo_config.geodata_mode = Some(true);
            app.config.mihomo_config.geox_url = Some(GeoxUrl {
                geoip: Some(format!("{}/ip", server.uri())),
                geosite: Some(format!("{}/site", server.uri())),
                ..GeoxUrl::default()
            });
            let error = app
                .ensure_geodata_with(&Client::new(), true, |file, target| {
                    if target == ip {
                        file.persist(target)?;
                        return Ok(());
                    }
                    assert_eq!(target, site);
                    assert_eq!(fs::read_to_string(file.path())?, "new site");
                    assert_eq!(fs::read_to_string(&ip)?, "new ip");
                    Err(std::io::Error::from_raw_os_error(libc::EBUSY))
                })
                .await
                .unwrap_err();
            assert!(error.to_string().contains("geosite.dat"), "{error}");
            assert_eq!(fs::read_to_string(&site).unwrap(), "old site");
            if existing_ip {
                assert_eq!(fs::read_to_string(&ip).unwrap(), "old ip");
            } else {
                assert!(!ip.exists());
            }
            assert_eq!(
                fs::read_dir(dir.path()).unwrap().count(),
                1 + usize::from(existing_ip)
            );
        }
    }

    #[tokio::test]
    async fn mmdb_mode_skips_existing_file_and_update_forces_download() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/country.mmdb"))
            .and(header("user-agent", "mihomo/v1.19.0"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(b"new mmdb"))
            .expect(1)
            .mount(&server)
            .await;
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("country.mmdb"), "existing").unwrap();
        let mut mihoto = mihoto_with_root(dir.path());
        mihoto.mihomo_target_binary_path = fake_mihomo(dir.path(), 0).display().to_string();
        mihoto.config.mihomo_config.geodata_mode = Some(false);
        mihoto.config.mihomo_config.geox_url = Some(GeoxUrl {
            mmdb: Some(format!("{}/country.mmdb", server.uri())),
            ..GeoxUrl::default()
        });
        let client = mihoto.download_client().unwrap();

        assert!(matches!(
            mihoto.ensure_geodata(&client, false).await.unwrap(),
            StageStatus::Skipped(reason) if reason == "geodata present"
        ));
        assert!(matches!(
            mihoto.update_geodata(&client).await.unwrap(),
            StageStatus::Installed
        ));
        assert_eq!(
            fs::read_to_string(dir.path().join("country.mmdb")).unwrap(),
            "new mmdb"
        );
    }
}
