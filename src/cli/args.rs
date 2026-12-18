use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "mihoto", author, about, version, arg_required_else_help(true))]
pub struct Args {
    /// Path to mihoto config file
    #[arg(short = 'c', long = "config", default_value = "/etc/mihoto.toml")]
    pub mihoto_config: String,
    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Initialize mihoto and the system Mihomo service
    Init {
        #[arg(long)]
        force: bool,
        #[arg(short = 'y', long)]
        yes: bool,
        #[arg(long)]
        arch: Option<String>,
    },
    /// Update one component (default: subscription) or all components
    Update {
        #[arg(long, group = "update_component")]
        config: bool,
        #[arg(long, group = "update_component")]
        ui: bool,
        #[arg(long, group = "update_component")]
        core: bool,
        #[arg(long, group = "update_component")]
        geodata: bool,
        #[arg(long, group = "update_component")]
        all: bool,
        #[arg(long)]
        arch: Option<String>,
    },
    /// Rebuild the config from the cached subscription and local overrides
    Apply,
    /// Reserved for Mihomo external-controller operations
    Control,
    /// Start mihomo.service
    Start,
    /// Show mihomo.service status
    Status,
    /// Stop mihomo.service
    Stop,
    /// Restart mihomo.service
    Restart,
    /// Follow mihomo.service logs
    #[command(visible_alias = "logs")]
    Log,
    /// Manage the systemd update timer
    Timer {
        #[command(subcommand)]
        timer: TimerCommands,
    },
    /// Remove the Mihomo service and update timer
    Uninstall {
        /// Also delete the binaries, manager configuration, and Mihomo data directory
        #[arg(long)]
        purge: bool,
        /// Skip the confirmation prompt for --purge
        #[arg(short = 'y', long)]
        yes: bool,
    },
    /// Generate shell completions
    Completions {
        #[command(subcommand)]
        shell: Option<ClapShell>,
    },
    /// Upgrade mihoto
    Upgrade {
        #[arg(short = 'y', long)]
        yes: bool,
        #[arg(long)]
        check: bool,
        #[arg(long)]
        target: Option<String>,
    },
}

#[derive(Subcommand)]
#[command(arg_required_else_help(true))]
pub enum TimerCommands {
    Enable,
    Disable,
    Status,
}

#[derive(Subcommand)]
#[command(arg_required_else_help(true))]
pub enum ClapShell {
    Bash,
    Fish,
    Zsh,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn system_cli_contract() {
        let args = Args::parse_from(["mihoto", "--config", "/tmp/a", "timer", "status"]);
        assert_eq!(args.mihoto_config, "/tmp/a");
        assert!(matches!(
            args.command,
            Some(Commands::Timer {
                timer: TimerCommands::Status
            })
        ));
        for removed in ["setup", "proxy", "cron"] {
            assert!(Args::try_parse_from(["mihoto", removed]).is_err());
        }

        let uninstall = Args::parse_from(["mihoto", "uninstall", "--purge", "--yes"]);
        assert!(matches!(
            uninstall.command,
            Some(Commands::Uninstall {
                purge: true,
                yes: true
            })
        ));
        assert!(Args::try_parse_from(["mihoto", "timer"]).is_err());
    }
}
