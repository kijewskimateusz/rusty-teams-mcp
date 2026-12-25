use clap::{Parser, Subcommand};
use std::process::ExitCode;
use std::time::Duration;
use teams_mcp::{BrowserChoice, OwnerCommand, RunMode};

#[derive(Parser)]
#[command(
    version,
    about = "Local Microsoft Teams MCP server. Use the macOS menu to sign in and manage access."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve MCP requests over stdin and stdout.
    Stdio {
        /// Use synthetic, read-only data without signing in.
        #[arg(long)]
        demo: bool,
    },
    #[command(hide = true)]
    MenuSetup,
    #[command(hide = true)]
    MenuStatus,
    #[command(hide = true)]
    MenuLogin {
        #[arg(long)]
        browser: Option<BrowserChoice>,
    },
    #[command(hide = true)]
    MenuVerify,
    #[command(hide = true)]
    MenuStop,
    #[command(hide = true)]
    MenuServer,
    #[command(hide = true)]
    MenuHttp {
        #[arg(long)]
        port: std::num::NonZeroU16,
    },
    #[command(hide = true)]
    MenuToken {
        #[arg(long)]
        regenerate: bool,
    },
    #[command(hide = true)]
    MenuRemove {
        #[arg(long, required = true)]
        confirm: bool,
    },
    #[command(hide = true)]
    MenuPermissions,
    #[command(hide = true)]
    MenuDirectory,
    #[command(hide = true)]
    MenuReview,
    #[command(hide = true)]
    MenuPreview,
    #[command(hide = true)]
    MenuDecision,
}

async fn execute(command: Command) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mode = match command {
        Command::Stdio { demo: true } => return teams_mcp::serve_demo().await,
        Command::Stdio { demo: false } => RunMode::Stdio,
        Command::MenuSetup => RunMode::Menu,
        Command::MenuLogin { browser } => RunMode::Owner(OwnerCommand::Login { browser }),
        Command::MenuVerify => RunMode::Owner(OwnerCommand::Verify),
        Command::MenuStop => return Ok(teams_mcp::stop().await?),
        Command::MenuRemove { confirm: true } => RunMode::Owner(OwnerCommand::Logout),
        Command::MenuRemove { confirm: false } => {
            return Err(teams_mcp::Failure::InvalidRequest.into());
        }
        Command::MenuHttp { port } => RunMode::Owner(OwnerCommand::Start { port: Some(port) }),
        Command::MenuServer => RunMode::Owner(OwnerCommand::Start { port: None }),
        Command::MenuToken { regenerate } => {
            println!("{}", teams_mcp::menu_token(regenerate).await?);
            return Ok(());
        }
        Command::MenuStatus => {
            println!("{}", serde_json::to_string(&teams_mcp::status().await?)?);
            return Ok(());
        }
        Command::MenuPermissions | Command::MenuDirectory => {
            println!(
                "{}",
                teams_mcp::menu_permissions(matches!(command, Command::MenuDirectory)).await?
            );
            return Ok(());
        }
        Command::MenuReview | Command::MenuPreview | Command::MenuDecision => {
            use teams_mcp::MenuReview;
            let review = match command {
                Command::MenuReview => MenuReview::List,
                Command::MenuPreview => MenuReview::Preview,
                _ => MenuReview::Decision,
            };
            println!("{}", teams_mcp::menu_review(review).await?);
            return Ok(());
        }
    };
    Ok(teams_mcp::run(mode).await?)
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
