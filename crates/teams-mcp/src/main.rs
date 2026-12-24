use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, Parser, Subcommand};
use mcp::Access;
use teams_mcp::{ActivityAccess, BrowserChoice, Failure, OwnerCommand, RunMode};

#[derive(Parser)]
#[command(version, about = "Local Microsoft Teams MCP server")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Args, Default)]
#[group(multiple = true)]
#[command(group(clap::ArgGroup::new("chats").args(["chat", "allow_all_chats", "deny_chats"])))]
#[command(group(clap::ArgGroup::new("channels").args(["channel", "allow_all_channels", "deny_channels"])))]
#[command(group(clap::ArgGroup::new("activity").args(["allow_activity", "allow_general_activity", "deny_activity"])))]
struct Permissions {
    /// Allow reading the private saved list within permitted conversations.
    #[arg(long, conflicts_with = "deny_saved")]
    allow_saved: bool,
    /// Revoke access to the private saved list.
    #[arg(long)]
    deny_saved: bool,
    /// Allow Activity entries linked to permitted chats and channels.
    #[arg(long)]
    allow_activity: bool,
    /// Also allow Activity entries with no conversation, such as app alerts.
    #[arg(long)]
    allow_general_activity: bool,
    /// Revoke Activity access.
    #[arg(long)]
    deny_activity: bool,
    /// Allow only these chat IDs. Repeat for more than one chat.
    #[arg(long = "allow-chat")]
    chat: Vec<String>,
    /// Allow reading all chats, excluding channels and service streams.
    #[arg(long)]
    allow_all_chats: bool,
    /// Revoke all chat access.
    #[arg(long)]
    deny_chats: bool,
    /// Allow only these channel IDs. Repeat to select more channels.
    #[arg(long = "allow-channel")]
    channel: Vec<String>,
    /// Allow all channels available to the account.
    #[arg(long)]
    allow_all_channels: bool,
    /// Revoke all channel access.
    #[arg(long)]
    deny_channels: bool,
}

struct AccessChange {
    chats: Option<Access>,
    channels: Option<Access>,
    activity: Option<ActivityAccess>,
    saved: Option<bool>,
}

impl Permissions {
    fn access(self) -> Result<AccessChange, Failure> {
        fn grant(all: bool, deny: bool, ids: Vec<String>) -> Option<Access> {
            if all {
                Some(Access::All)
            } else if deny {
                Some(Access::None)
            } else if !ids.is_empty() {
                Some(Access::Selected(ids.into_iter().collect()))
            } else {
                None
            }
        }
        let chats = grant(self.allow_all_chats, self.deny_chats, self.chat);
        let channels = grant(self.allow_all_channels, self.deny_channels, self.channel);
        teams_mcp::validate_access(
            chats.as_ref().unwrap_or(&Access::None),
            channels.as_ref().unwrap_or(&Access::None),
        )?;
        let activity = if self.allow_activity {
            Some(ActivityAccess::Scoped)
        } else if self.allow_general_activity {
            Some(ActivityAccess::IncludingGeneral)
        } else if self.deny_activity {
            Some(ActivityAccess::None)
        } else {
            None
        };
        let saved = (self.allow_saved || self.deny_saved).then_some(self.allow_saved);
        Ok(AccessChange {
            chats,
            channels,
            activity,
            saved,
        })
    }
}

#[derive(Subcommand)]
enum Command {
    /// Print local server and sign-in status as JSON without contacting Microsoft.
    Status,
    /// Verify the Teams session online without returning account data.
    Verify {
        #[arg(long, hide = true)]
        menu: bool,
    },
    /// Stop the active server without signing out.
    Stop,
    /// Wait for a stdio client while the menu holds stdin open.
    #[command(hide = true)]
    MenuServer,
    /// Serve MCP over Streamable HTTP on 127.0.0.1 with Bearer authentication.
    Http {
        #[cfg_attr(
            feature = "nightly",
            doc = "Listening port (default 40616). A successful start saves this port."
        )]
        #[cfg_attr(
            not(feature = "nightly"),
            doc = "Listening port (default 40615). A successful start saves this port."
        )]
        #[arg(long)]
        port: Option<std::num::NonZeroU16>,
        #[arg(long, hide = true)]
        menu: bool,
    },
    /// Print the local Bearer token, creating one if needed. Keep it private.
    HttpToken {
        /// Replace the token and disconnect existing HTTP clients.
        #[arg(long)]
        regenerate: bool,
    },
    /// Serve MCP requests over stdin and stdout.
    Stdio {
        /// Use synthetic, read-only data without signing in.
        #[arg(long)]
        demo: bool,
    },
    /// Sign in interactively. Conversation access starts disabled and is retained on reauthentication.
    Login {
        /// Browser for the first sign-in. Defaults to Google Chrome.
        #[arg(long)]
        browser: Option<BrowserChoice>,
        #[command(flatten)]
        permissions: Permissions,
    },
    /// Show local menu permissions as JSON, or apply changes against a known revision.
    Permissions(teams_mcp::PermissionChange),
    /// Update chat, channel, saved list or Activity access without contacting Microsoft.
    Access {
        #[command(flatten)]
        permissions: Permissions,
    },
    /// Change write or directory grants. Writes require owner review by default.
    Policy {
        #[command(flatten)]
        change: teams_mcp::PolicyChange,
    },
    /// Inspect and approve or reject a single proposal in this terminal.
    Review,
    #[command(hide = true)]
    MenuReview,
    #[command(hide = true)]
    MenuPermissions,
    #[command(hide = true)]
    MenuDirectory,
    #[command(hide = true)]
    MenuDecision,
    /// Close this session and remove its local browser data and permissions.
    Logout {
        #[arg(long, required = true)]
        confirm: bool,
    },
}

async fn execute(command: Command) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (command, success) = match command {
        Command::Status => {
            println!("{}", serde_json::to_string(&teams_mcp::status().await?)?);
            return Ok(());
        }
        Command::Verify { menu: true } => {
            println!(
                "{}",
                serde_json::to_string(&teams_mcp::menu_verify().await?)?
            );
            return Ok(());
        }
        Command::Verify { menu: false } => (OwnerCommand::Verify, "Teams Web sign-in verified."),
        Command::Stop => return Ok(teams_mcp::stop().await?),
        Command::Stdio { demo: true } => return teams_mcp::serve_demo().await,
        Command::Http { port, menu } => {
            return Ok(teams_mcp::run(RunMode::Http { port, menu }).await?);
        }
        Command::HttpToken { regenerate } => {
            println!("{}", teams_mcp::http_token(regenerate).await?);
            return Ok(());
        }
        Command::MenuServer => return Ok(teams_mcp::run(RunMode::Menu).await?),
        Command::Stdio { demo: false } => return Ok(teams_mcp::run(RunMode::Stdio).await?),
        Command::Login {
            browser,
            permissions,
        } => {
            let AccessChange {
                chats,
                channels,
                activity,
                saved,
            } = permissions.access()?;
            (
                OwnerCommand::Login {
                    browser,
                    chats,
                    channels,
                    activity,
                    saved,
                },
                "Teams Web sign-in verified.",
            )
        }
        Command::Permissions(change) => {
            println!(
                "{}",
                serde_json::to_string(&teams_mcp::permissions(change).await?)?
            );
            return Ok(());
        }
        Command::Access { permissions } => {
            let AccessChange {
                chats,
                channels,
                activity,
                saved,
            } = permissions.access()?;
            if chats.is_none() && channels.is_none() && activity.is_none() && saved.is_none() {
                return Err(Failure::InvalidRequest.into());
            }
            (
                OwnerCommand::Access {
                    chats,
                    channels,
                    activity,
                    saved,
                },
                "Permissions updated.",
            )
        }
        Command::Policy { change } => (OwnerCommand::Policy(change), "Policy updated."),
        Command::MenuPermissions | Command::MenuDirectory => {
            println!(
                "{}",
                teams_mcp::menu_permissions(matches!(command, Command::MenuDirectory)).await?
            );
            return Ok(());
        }
        Command::MenuReview | Command::MenuDecision => {
            println!(
                "{}",
                teams_mcp::menu_review(matches!(command, Command::MenuDecision)).await?
            );
            return Ok(());
        }
        Command::Review => return Ok(teams_mcp::review().await?),
        Command::Logout { .. } => (OwnerCommand::Logout, "Local session removed."),
    };
    teams_mcp::run(RunMode::Owner(command)).await?;
    eprintln!("{success}");
    Ok(())
}

fn main() -> ExitCode {
    let command = Cli::parse().command;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("Tokio runtime");
    let result = runtime.block_on(execute(command));
    // Tokio's stdin worker can still be waiting for a line after SIGTERM.
    runtime.shutdown_timeout(Duration::from_millis(200));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("teams-mcp: {error}");
            ExitCode::FAILURE
        }
    }
}
