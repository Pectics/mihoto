use crate::application::ports::{StageEvents, UpdateOperations, UpdateOutcome};
use crate::application::stage::{StageReport, StageStatus};

use anyhow::{bail, Result};

pub(crate) struct UpdateOptions<'a> {
    pub(crate) config: bool,
    pub(crate) core: bool,
    pub(crate) geodata: bool,
    pub(crate) ui: bool,
    pub(crate) all: bool,
    pub(crate) arch: Option<&'a str>,
}

pub(crate) async fn run<O, E>(operations: &O, options: UpdateOptions<'_>, events: E) -> Result<()>
where
    O: UpdateOperations,
    E: StageEvents,
{
    let mut report = StageReport::new(events);

    if options.all {
        report
            .run("geodata", Some("refreshing geodata"), || {
                operations.update_geodata()
            })
            .await;
        report
            .run("ui", Some("refreshing dashboard assets"), || {
                operations.update_ui()
            })
            .await;
        if report.has_failures() {
            report.record(
                "core and config",
                StageStatus::Skipped("skipped due to earlier failures".to_string()),
            );
        } else {
            report.begin(
                "core and config",
                Some("updating the core and subscription together"),
            );
            record_update(
                &mut report,
                "core and config",
                operations.update_core_and_config(options.arch).await,
            );
        }
    } else if options.core {
        report.begin("core", Some("refreshing mihomo core"));
        record_update(
            &mut report,
            "core",
            operations.update_core(options.arch).await,
        );
    } else if options.ui {
        report
            .run("ui", Some("refreshing dashboard assets"), || {
                operations.update_ui()
            })
            .await;
    } else if options.geodata {
        report
            .run("geodata", Some("refreshing geodata"), || {
                operations.update_geodata()
            })
            .await;
    } else if options.config || (!options.core && !options.geodata && !options.ui) {
        report.begin("config", Some("refreshing subscription config"));
        record_update(&mut report, "config", operations.update_config().await);
    }

    report.print("update summary");
    if report.has_failures() {
        bail!("one or more update stages failed - see summary above");
    }
    Ok(())
}

fn record_update(
    report: &mut StageReport<impl StageEvents>,
    name: &'static str,
    outcome: Result<UpdateOutcome>,
) {
    let restart = match outcome {
        Ok(UpdateOutcome::Restarted) => StageStatus::Installed,
        Ok(UpdateOutcome::KeptInactive) => {
            StageStatus::Skipped("mihomo.service was inactive".into())
        }
        Ok(UpdateOutcome::ConfigUnchanged) => {
            StageStatus::Skipped("core and effective config unchanged".into())
        }
        Ok(UpdateOutcome::CoreCurrent(reason)) => {
            report.record(name, StageStatus::Skipped(reason));
            report.record(
                "service restart",
                StageStatus::Skipped("core already up to date".into()),
            );
            return;
        }
        // A failure may include a restart and recovery. Report the transaction error itself.
        Err(error) => {
            report.record(name, StageStatus::Failed(error));
            return;
        }
    };
    report.record(name, StageStatus::Installed);
    report.record("service restart", restart);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::stage::StageEntry;
    use std::{
        cell::RefCell,
        future::{ready, Future},
        rc::Rc,
    };

    struct FakeOperations {
        calls: RefCell<Vec<String>>,
        fail_on: Option<&'static str>,
        outcome: UpdateOutcome,
    }

    impl FakeOperations {
        fn call(&self, name: &'static str) -> Result<()> {
            self.calls.borrow_mut().push(name.to_string());
            if self.fail_on == Some(name) {
                anyhow::bail!("{name} failed");
            }
            Ok(())
        }

        fn transaction(&self, name: &'static str) -> Result<UpdateOutcome> {
            self.call(name)?;
            Ok(self.outcome.clone())
        }
    }

    impl UpdateOperations for FakeOperations {
        fn update_config(&self) -> impl Future<Output = Result<UpdateOutcome>> {
            ready(self.transaction("config"))
        }

        fn update_geodata(&self) -> impl Future<Output = Result<StageStatus>> {
            ready(self.call("geodata").map(|_| StageStatus::Installed))
        }

        fn update_ui(&self) -> impl Future<Output = Result<StageStatus>> {
            ready(self.call("ui").map(|_| StageStatus::Installed))
        }

        fn update_core(&self, arch: Option<&str>) -> impl Future<Output = Result<UpdateOutcome>> {
            self.calls.borrow_mut().push(format!("arch:{arch:?}"));
            ready(self.transaction("core"))
        }

        fn update_core_and_config(
            &self,
            arch: Option<&str>,
        ) -> impl Future<Output = Result<UpdateOutcome>> {
            self.calls.borrow_mut().push(format!("arch:{arch:?}"));
            ready(self.transaction("core and config"))
        }
    }

    #[derive(Default)]
    struct EventLog {
        begins: Vec<&'static str>,
        summaries: Vec<(String, Vec<String>)>,
    }

    struct RecordingEvents(Rc<RefCell<EventLog>>);

    impl StageEvents for RecordingEvents {
        fn begin(&mut self, name: &'static str, _description: Option<&str>) {
            self.0.borrow_mut().begins.push(name);
        }

        fn summary(&mut self, label: &str, entries: &[StageEntry]) {
            self.0.borrow_mut().summaries.push((
                label.to_string(),
                entries
                    .iter()
                    .map(|entry| format!("{}:{:?}", entry.name, entry.status))
                    .collect(),
            ));
        }
    }

    fn operations(fail_on: Option<&'static str>) -> FakeOperations {
        FakeOperations {
            calls: RefCell::new(Vec::new()),
            fail_on,
            outcome: UpdateOutcome::Restarted,
        }
    }

    fn options() -> UpdateOptions<'static> {
        UpdateOptions {
            config: false,
            core: false,
            geodata: false,
            ui: false,
            all: false,
            arch: None,
        }
    }

    fn events() -> (RecordingEvents, Rc<RefCell<EventLog>>) {
        let log = Rc::new(RefCell::new(EventLog::default()));
        (RecordingEvents(log.clone()), log)
    }

    #[tokio::test]
    async fn all_updates_resources_before_one_combined_core_and_config_operation() {
        let operations = operations(None);
        let (events, log) = events();
        run(
            &operations,
            UpdateOptions {
                all: true,
                ..options()
            },
            events,
        )
        .await
        .unwrap();
        assert_eq!(
            *operations.calls.borrow(),
            ["geodata", "ui", "arch:None", "core and config"]
        );
        assert_eq!(log.borrow().begins, ["geodata", "ui", "core and config"]);
    }

    #[tokio::test]
    async fn default_and_explicit_config_report_the_transaction_result() {
        for config in [false, true] {
            let operations = operations(None);
            let (events, log) = events();
            run(
                &operations,
                UpdateOptions {
                    config,
                    ..options()
                },
                events,
            )
            .await
            .unwrap();
            assert_eq!(*operations.calls.borrow(), ["config"]);
            assert_eq!(
                log.borrow().summaries[0].1,
                ["config:Installed", "service restart:Installed"]
            );
        }
    }

    #[tokio::test]
    async fn resource_only_updates_do_not_report_a_service_action() {
        for (ui, name) in [(true, "ui"), (false, "geodata")] {
            let operations = operations(None);
            let (events, log) = events();
            run(
                &operations,
                UpdateOptions {
                    ui,
                    geodata: !ui,
                    ..options()
                },
                events,
            )
            .await
            .unwrap();
            assert_eq!(*operations.calls.borrow(), [name]);
            assert_eq!(log.borrow().summaries[0].1, [format!("{name}:Installed")]);
        }
    }

    #[tokio::test]
    async fn all_reports_unchanged_effective_config_without_a_restart() {
        let operations = FakeOperations {
            outcome: UpdateOutcome::ConfigUnchanged,
            ..operations(None)
        };
        let (events, log) = events();
        run(
            &operations,
            UpdateOptions {
                all: true,
                ..options()
            },
            events,
        )
        .await
        .unwrap();
        assert_eq!(
            log.borrow().summaries[0].1.last().unwrap(),
            r#"service restart:Skipped("core and effective config unchanged")"#
        );
    }

    #[tokio::test]
    async fn all_skips_core_and_config_after_a_resource_failure() {
        let operations = operations(Some("geodata"));
        let (events, log) = events();
        let result = run(
            &operations,
            UpdateOptions {
                all: true,
                ..options()
            },
            events,
        )
        .await;
        assert_eq!(
            result.unwrap_err().to_string(),
            "one or more update stages failed - see summary above"
        );
        assert_eq!(*operations.calls.borrow(), ["geodata", "ui"]);
        assert_eq!(
            log.borrow().summaries[0].1.last().unwrap(),
            "core and config:Skipped(\"skipped due to earlier failures\")"
        );
    }

    #[tokio::test]
    async fn core_reports_restart_or_skip_and_forwards_arch() {
        for (outcome, expected_tail) in [
            (UpdateOutcome::Restarted, "service restart:Installed"),
            (
                UpdateOutcome::KeptInactive,
                r#"service restart:Skipped("mihomo.service was inactive")"#,
            ),
            (
                UpdateOutcome::CoreCurrent("already current".into()),
                r#"service restart:Skipped("core already up to date")"#,
            ),
        ] {
            let operations = FakeOperations {
                outcome,
                ..operations(None)
            };
            let (events, log) = events();
            run(
                &operations,
                UpdateOptions {
                    core: true,
                    arch: Some("arm64"),
                    ..options()
                },
                events,
            )
            .await
            .unwrap();
            assert_eq!(
                *operations.calls.borrow(),
                [r#"arch:Some("arm64")"#, "core"]
            );
            assert_eq!(log.borrow().summaries[0].1.last().unwrap(), expected_tail);
        }
    }

    #[tokio::test]
    async fn transaction_failure_does_not_claim_a_restart_was_skipped() {
        for name in ["config", "core"] {
            let operations = operations(Some(name));
            let (events, log) = events();
            let opts = UpdateOptions {
                core: name == "core",
                ..options()
            };
            assert!(run(&operations, opts, events).await.is_err());
            assert_eq!(
                log.borrow().summaries[0].1,
                [format!("{name}:Failed({name} failed)")]
            );
        }
    }

    #[tokio::test]
    async fn all_reports_combined_update_failure() {
        let operations = operations(Some("core and config"));
        let (events, log) = events();
        let result = run(
            &operations,
            UpdateOptions {
                all: true,
                arch: Some("arm64"),
                ..options()
            },
            events,
        )
        .await;
        assert!(result.is_err());
        assert_eq!(
            *operations.calls.borrow(),
            ["geodata", "ui", "arch:Some(\"arm64\")", "core and config"]
        );
        assert_eq!(
            log.borrow().summaries[0].1.last().unwrap(),
            "core and config:Failed(core and config failed)"
        );
    }
}
