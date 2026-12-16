use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, Parser, Subcommand};
use mcp::Access;
use teams_mcp::{ActivityAccess, BrowserChoice, Failure, OwnerCommand};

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
    /// Print local server and sign-in states as JSON. Does not contact Microsoft.
    Status {
        /// Limit the result to one profile.
        #[arg(long)]
        profile: Option<String>,
    },
    /// Verify a Teams session online without returning account data.
    Verify {
        #[arg(long)]
        profile: String,
    },
    /// Stop the selected stdio server without logging out or deleting the profile.
    Stop {
        #[arg(long)]
        profile: String,
    },
    /// Serve MCP requests over stdin and stdout.
    Stdio {
        /// Use synthetic, read-only data without signing in.
        #[arg(long, required_unless_present = "profile", conflicts_with = "profile")]
        demo: bool,
        /// Use an isolated Teams Web profile.
        #[arg(long, required_unless_present = "demo")]
        profile: Option<String>,
    },
    /// Sign in interactively. Conversation access starts disabled and is retained on reauthentication.
    Login {
        #[arg(long)]
        profile: String,
        /// Browser for a new profile. Defaults to Google Chrome.
        #[arg(long)]
        browser: Option<BrowserChoice>,
        #[command(flatten)]
        permissions: Permissions,
    },
    /// Replace chat, channel, saved list or Activity access for a signed-in profile, without contacting Microsoft.
    Access {
        #[arg(long)]
        profile: String,
        #[command(flatten)]
        permissions: Permissions,
    },
    /// Change write or directory grants. Writes require terminal review by default.
    Policy {
        #[arg(long)]
        profile: String,
        #[command(flatten)]
        change: teams_mcp::PolicyChange,
    },
    /// Inspect and approve or reject a single proposal in this terminal.
    Review {
        #[arg(long)]
        profile: String,
    },
    /// Close this session and remove its local browser data and permissions.
    Logout {
        #[arg(long)]
        profile: String,
        #[arg(long, required = true)]
        confirm: bool,
    },
}

async fn execute(command: Command) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (profile, command, success) = match command {
        Command::Status { profile } => {
            let profiles = teams_mcp::status(profile.as_deref()).await?;
            println!("{}", serde_json::to_string(&profiles)?);
            return Ok(());
        }
        Command::Verify { profile } => (
            profile,
            Some(OwnerCommand::Verify),
            Some("Teams Web sign-in verified."),
        ),
        Command::Stop { profile } => return Ok(teams_mcp::stop(&profile).await?),
        Command::Stdio { demo: true, .. } => return teams_mcp::serve_demo().await,
        Command::Stdio { profile, .. } => (profile.ok_or(Failure::InvalidProfile)?, None, None),
        Command::Login {
            profile,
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
                profile,
                Some(OwnerCommand::Login {
                    browser,
                    chats,
                    channels,
                    activity,
                    saved,
                }),
                Some("Teams Web sign-in verified."),
            )
        }
        Command::Access {
            profile,
            permissions,
        } => {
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
                profile,
                Some(OwnerCommand::Access {
                    chats,
                    channels,
                    activity,
                    saved,
                }),
                Some("Permissions updated."),
            )
        }
        Command::Policy { profile, change } => (
            profile,
            Some(OwnerCommand::Policy(change)),
            Some("Policy updated."),
        ),
        Command::Review { profile } => return Ok(teams_mcp::review(profile).await?),
        Command::Logout { profile, .. } => (
            profile,
            Some(OwnerCommand::Logout),
            Some("Local profile removed."),
        ),
    };
    teams_mcp::run(profile, command).await?;
    if let Some(message) = success {
        eprintln!("{message}");
    }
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
