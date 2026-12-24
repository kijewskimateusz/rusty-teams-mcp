fn main() {
    let target = std::env::var("TARGET").expect("Cargo provides the target triple");
    // Cargo builds a normal executable for CARGO_BIN_EXE_teams-mcp.
    // cfg(test) alone would therefore exclude all process tests.
    println!("cargo:rerun-if-env-changed=TEAMS_MCP_LINUX_TESTS");
    let linux_tests = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
        && std::env::var("PROFILE").as_deref() == Ok("debug")
        && std::env::var("TEAMS_MCP_LINUX_TESTS").as_deref() == Ok("1");
    assert!(
        target == "aarch64-apple-darwin" || linux_tests,
        "teams-mcp requires macOS on Apple Silicon (aarch64-apple-darwin), got {target}"
    );
}
