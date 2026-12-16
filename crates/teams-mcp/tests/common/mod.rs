use std::path::Path;
use std::process::Stdio;

use rmcp::model::{CallToolRequestParams, ClientConfig};
use rmcp::service::RunningService;
use rmcp::{RoleClient, ServiceExt};
use serde_json::Value;
use tokio::process::{Child, Command};

pub struct Server {
    pub client: RunningService<RoleClient, ClientConfig>,
    pub child: Child,
}

pub fn cli(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_teams-mcp"));
    command.env("TEAMS_MCP_HOME", root).kill_on_drop(true);
    command
}

impl Server {
    pub async fn start(root: &Path) -> Self {
        Self::start_profile(root, "work").await
    }

    pub async fn start_profile(root: &Path, profile: &str) -> Self {
        let mut child = cli(root)
            .args(["stdio", "--profile", profile])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let transport = (child.stdout.take().unwrap(), child.stdin.take().unwrap());
        let client = ClientConfig::default().serve(transport).await.unwrap();
        Self { client, child }
    }

    pub async fn call(&self, name: &'static str, args: Value, error: bool) -> Value {
        let request =
            CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone());
        let result = self.client.call_tool(request).await.unwrap();
        assert_eq!(result.is_error, Some(error), "{result:?}");
        result.structured_content.unwrap()
    }

    pub async fn close(mut self) {
        self.client.close().await.unwrap();
        let output = self.child.wait_with_output().await.unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
    }
}
