"""Reject dependencies outside the standalone server workspace on either platform."""

import re
import subprocess
import sys

dependencies = subprocess.check_output([
    "cargo", "tree", "--locked", "--offline", "--workspace", "--all-features",
    "--edges", "normal", "--prefix", "none",
], text=True)
unexpected = re.compile(
    r"(app|app-.*|agents|gpui.*|calling|.*webrtc.*|axum|rrule|chrono-tz|quick-xml|"
    r"keyring|zbus|webview|webview2-.*|windows-sys) v"
)
rejected = [line for line in dependencies.splitlines() if unexpected.match(line)]
if rejected:
    sys.exit("Unexpected dependencies in the server workspace:\n" + "\n".join(rejected))
