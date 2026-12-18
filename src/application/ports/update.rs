use crate::application::stage::StageStatus;

use std::future::Future;

use anyhow::Result;

/// A successful update includes any required service restart and health check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UpdateOutcome {
    Restarted,
    KeptInactive,
    CoreCurrent(String),
    ConfigUnchanged,
}

/// Operations required by the update workflow, independent from command parsing and output.
pub(crate) trait UpdateOperations {
    fn update_config(&self) -> impl Future<Output = Result<UpdateOutcome>>;
    fn update_geodata(&self) -> impl Future<Output = Result<StageStatus>>;
    fn update_ui(&self) -> impl Future<Output = Result<StageStatus>>;
    fn update_core(&self, arch: Option<&str>) -> impl Future<Output = Result<UpdateOutcome>>;
    fn update_core_and_config(
        &self,
        arch: Option<&str>,
    ) -> impl Future<Output = Result<UpdateOutcome>>;
}
