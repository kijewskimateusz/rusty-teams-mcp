use std::path::Path;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

pub struct Helper {
    pub child: Child,
}

pub fn cli(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_teams-mcp"));
    command.env("TEAMS_MCP_HOME", root).kill_on_drop(true);
    command
}

impl Helper {
    pub async fn start(root: &Path) -> Self {
        let mut child = cli(root)
            .arg("menu-setup")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut ready = String::new();
        let mut reader = BufReader::new(child.stderr.as_mut().unwrap());
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            reader.read_line(&mut ready),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(ready, "ready\n");
        Self { child }
    }

    pub async fn close(self) {
        let output = self.child.wait_with_output().await.unwrap();
        assert!(output.status.success());
        assert!(output.stdout.is_empty() && output.stderr.is_empty());
    }
}
