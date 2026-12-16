fn main() {
    let target = std::env::var("TARGET").expect("Cargo provides the target triple");
    assert!(
        target == "aarch64-apple-darwin",
        "teams-mcp requires macOS on Apple Silicon (aarch64-apple-darwin), got {target}"
    );
}
