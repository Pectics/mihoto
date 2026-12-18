use crate::application::ports::{BinaryPlan, InitOperations};
use crate::application::stage::StageStatus;
use crate::infrastructure::mihomo::{ConfigTransaction, CoreInstallBackup, Mihoto, StagedBinary};
use crate::infrastructure::timer;

use std::future::Future;

use anyhow::Result;
use reqwest::Client;

impl InitOperations for (&Mihoto, &Client) {
    type BinaryHandle = StagedBinary;
    type InstallBackup = CoreInstallBackup;
    type ConfigBackup = ConfigTransaction;

    fn prepare_binary(
        &self,
        force: bool,
        arch: Option<&str>,
    ) -> impl Future<Output = Result<BinaryPlan<Self::BinaryHandle>>> {
        self.0.prepare_binary(self.1, force, arch)
    }

    fn install_binary(
        &self,
        handle: Self::BinaryHandle,
    ) -> impl Future<Output = Result<Self::InstallBackup>> {
        self.0.install_binary(handle)
    }

    fn rollback_binary_install(
        &self,
        backup: Self::InstallBackup,
    ) -> impl Future<Output = Result<()>> {
        self.0.rollback_init_install(backup)
    }

    fn ensure_subscription_config(
        &self,
        force: bool,
        binary: Option<&mut Self::BinaryHandle>,
    ) -> impl Future<Output = Result<(StageStatus, Option<ConfigTransaction>)>> {
        self.0.ensure_subscription_config(self.1, force, binary)
    }

    fn rollback_config_install(&self, backup: ConfigTransaction) -> Result<()> {
        backup.restore().map(|_| ())
    }

    fn ensure_geodata(&self, force: bool) -> impl Future<Output = Result<StageStatus>> {
        self.0.ensure_geodata(self.1, force)
    }

    fn ensure_ui(&self, force: bool) -> impl Future<Output = Result<StageStatus>> {
        self.0.ensure_ui(self.1, force)
    }

    fn validate_installed_config(&self) -> Result<StageStatus> {
        self.0.validate_installed_config()
    }

    fn ensure_service(&self) -> impl Future<Output = Result<StageStatus>> {
        self.0.ensure_service()
    }

    fn ensure_service_running(&self) -> impl Future<Output = Result<StageStatus>> {
        self.0.ensure_service_running()
    }

    fn reconcile_timer(&self, config_path: &str) -> Result<StageStatus> {
        timer::reconcile(&self.0.config, config_path)?;
        if self.0.config.auto_update_interval == 0 {
            Ok(StageStatus::Skipped(
                "disabled by auto_update_interval".to_string(),
            ))
        } else {
            Ok(StageStatus::Installed)
        }
    }
}
