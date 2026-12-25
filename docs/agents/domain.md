# Domain documentation

The menu and MCP tools share one vocabulary. Read the relevant terms
in [GLOSSARY.md](../../GLOSSARY.md) before naming a behavior in an issue,
test or interface. For example, a grant to send can outlive many one-use
approvals. Specify which one changes when describing a permissions bug.

## Find the current behavior

1. Check [GUARDRAILS.md](../../GUARDRAILS.md) for Teams compatibility and
   account safety, then [ROADMAP.md](../../ROADMAP.md) for the fork's scope.
2. Read the relevant section of the [server guide](../../crates/teams-mcp/README.md)
   and check its examples against the implementation and synthetic tests.
3. Use the [decision index](../decisions/README.md) to understand the trade-offs.
   Records before 0043 describe the upstream desktop client. Check the status
   and later records before applying an earlier decision to the server.

| Question | Start here |
|---|---|
| Which session does an HTTP client use? | [Independent MCP sessions](../decisions/0082-http-only.md) share [one Teams session](../decisions/0059-single-session.md). |
| When does the app start HTTP? | [Startup and recovery](../decisions/0083-server-startup.md) and [loopback authentication](../decisions/0061-streamable-http.md) |
| How is a reply addressed? | [Conversation history and thread roots](../decisions/0046-mcp-history.md) |
| Who can send, approve or retry a write? | [Write approvals](../../crates/teams-mcp/README.md#review-a-write) and [delivery checks](../decisions/0048-mcp-reviewed-writes.md) |
| What changes when the owner edits a selection? | [Menu permissions](../../crates/teams-mcp/README.md#menu-permissions) and [private picker](../decisions/0065-conversation-picker.md) |

## Record a decision

- Use `grill-with-docs` for unsettled design questions. It combines
  `grilling` with `domain-modeling`. Check facts in the repo first. If the
  proposed behavior conflicts with a decision, name the record and explain
  what would change.
- Put agreed terms in the root glossary. Define each in one or two sentences
  and distinguish easily confused concepts. Keep implementation details,
  open questions and acceptance criteria in the relevant guide or
  [issue](issue-tracker.md).
- For a choice future contributors would otherwise have to guess, follow
  the [local ADR rules](../decisions/README.md) and
  [template](../decisions/0000-template.md). Add the next numbered record
  as `proposed` and update the index. When replacing a decision, mark the
  earlier one `superseded` and set `superseded-by`. Preserve its rationale.
  These rules replace the skills' ADR format and deletion instructions.
- For copied Teams behavior, identify the source in the PR. Keep research
  notes local under `docs/research/`. Only the
  [internal endpoint inventory](../research/internal-endpoints.md) goes into
  Git there. If evidence is missing, raise the question in the issue.

## Test the behavior

For `tdd` and `diagnosing-bugs`, start with one observable outcome and a
synthetic example. Pick the closest public interface that can reproduce it.

| Behavior | Focused offline check |
|---|---|
| Local tool discovery and validation | `cargo test --locked --offline -p teams-mcp --lib browser_session::on_demand::` |
| Access changes and stale menu edits | `cargo test --locked --offline -p teams-mcp --test permissions` |
| HTTP authentication, concurrent clients and rotation | `cargo test --locked --offline -p teams-mcp --lib browser_session::menu::` |
| Startup settings and installation isolation | `cargo test --locked --offline -p teams-mcp --test http` |
| Approval, dispatch and recovery with simulated Teams responses | `cargo test --locked --offline -p teams-mcp --lib browser_session::changes::` |
| Swift menu and Rust helper together | [Offline suite](../../Taskfile.yml) |

Build fixtures from documented behavior using invented data. If a failure
only occurs on a live account, ask for synthetic steps and a sanitized error
code. Keep any live check separate under the
[real-account rules](../../GUARDRAILS.md#testing-with-a-real-account).
