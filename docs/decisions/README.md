# Decisions

Short notes for choices that are easy to re-argue once more people (and agents) touch the repo. `ROADMAP.md` says what we are building. `GUARDRAILS.md` says where we must match Teams. A decision record says why we picked one reasonable path over another.

Write one when a future contributor would otherwise have to guess. Skip one for a bugfix, a refactor, or anything `GUARDRAILS.md` already settles.

## How to add one

1. Copy `0000-template.md` to `NNNN-short-title.md`. Numbers start at `0001` and only go up.
2. Fill the frontmatter: `status`, `date` (YYYY-MM-DD). `status` starts as `proposed`. It becomes `accepted` when the pull request that introduces it is merged, unless the discussion says otherwise.
3. One decision per file. If a later change replaces it, add a new ADR and set the old one to `status: superseded` and `superseded-by: NNNN-new-title.md`. Leave `superseded-by` empty or out otherwise. Do not rewrite history in place.

Statuses: `proposed`, `accepted`, `superseded`.

## Records

Records 0001–0042 describe the original [Rusty Teams source tree](https://github.com/danieldaeschle/rusty-teams/tree/7210e57d4a73c4ba59b8cefe916f139445c51531).
Paths inside those records refer to that revision. Records from 0043 onwards
describe this fork. [ADR 0056](0056-apple-silicon-only.md) updated the platform
scope of 0045, 0049, 0054 and 0055. [ADR 0067](0067-portable-ci.md) retains
Apple Silicon as the sole supported platform and moves portable checks to
Ubuntu. [ADR 0068](0068-local-release.md) moves native release verification
from GitHub Actions to a local Mac.

| | Decision |
|---|---|
| [0001](0001-dedicated-call-window.md) | Calls and meetings open in their own window |
| [0002](0002-optional-calendars-beside-outlook.md) | Optional calendars beside Outlook |
| [0003](0003-sign-in-through-a-browser-session.md) | Sign-in through a browser session |
| [0004](0004-match-teams-behavior-use-the-os-mechanism.md) | Match Teams behavior, use the OS mechanism |
| [0005](0005-screen-share-uses-the-system-picker.md) | Screen share uses the system picker |
| [0006](0006-mic-path-matches-browser-teams.md) | The mic path matches Teams in the browser |
| [0007](0007-local-agent-clis-beside-copilot.md) | Local agent CLIs sit beside Copilot |
| [0008](0008-product-ui-locale-en-de.md) | Product UI is English and German |
| [0009](0009-bundled-google-oauth-client.md) | Bundled Google OAuth Desktop client |
| [0010](0010-preferred-external-browser.md) | Preferred browser for links and Google OAuth |
| [0011](0011-calendar-event-peek.md) | Calendar events open as a Teams-like peek |
| [0012](0012-linux-close-to-tray-closes-the-window.md) | On Linux, close to tray closes the main window |
| [0013](0013-local-diagnostic-data-and-upstream-issues.md) | Local diagnostic data layout and upstream issues |
| [0014](0014-linux-installs-and-updates-itself.md) | The Linux binary installs and updates itself |
| [0015](0015-linux-desktop-toasts-use-freedesktop-notifications.md) | Linux desktop toasts use freedesktop Notifications |
| [0016](0016-calendar-week-start-and-time-scale-stay-local.md) | Calendar work hours go to the mailbox, week start and time scale stay local |
| [0017](0017-guest-orgs-switch-by-restart.md) | Guest orgs, one org per window, switch by restart |
| [0018](0018-regional-format-is-separate-from-the-app-language.md) | Regional format is separate from the app language |
| [0019](0019-caldav-app-password-and-keyring.md) | CalDAV with app password and OS keyring |
| [0020](0020-macos-tray-and-close-to-tray.md) | macOS tray and close-to-tray match Linux |
| [0021](0021-linux-packages.md) | Linux releases also ship an AppImage, a deb and an rpm |
| [0022](0022-linux-parks-the-idle-teams-tab.md) | Linux parks the idle Teams tab in a Chromium browser |
| [0023](0023-calendar-slot-selection-for-new-meetings.md) | Picking empty calendar slots for a new meeting |
| [0024](0024-google-oauth-client-in-settings.md) | A saved Google OAuth client in Settings overrides the built-in client |
| [0025](0025-personal-teams-path.md) | Refuse personal accounts on the work path until Teams Free (#169) |
| [0026](0026-linux-withdraws-notifications-of-read-chats.md) | Linux withdraws the notifications of a read chat from the desktop history |
| [0027](0027-mic-gain-and-noise-suppression-are-separate.md) | Mic gain and noise suppression are separate switches |
| [0028](0028-linux-sign-in-uses-the-identity-broker.md) | Linux sign-in uses the identity broker for the account it holds |
| [0029](0029-sign-out-removes-the-account-on-restart.md) | Sign out removes the account from the device on the next start |
| [0030](0030-accounts-run-side-by-side.md) | Accounts run side by side, one process per account |
| [0031](0031-teams-free-path.md) | Separate personal Teams Free path on teams.live.com (#169) |
| [0032](0032-data-folder-rustyteams.md) | The data folder is named RustyTeams; old folders move at start |
| [0034](0034-os-sso-retry-after-consumer-refusal.md) | A refused consumer token retries OS single sign-on off once |
| [0035](0035-linux-windows-ask-for-client-decorations.md) | Linux windows ask for client decorations, call cards use the layer shell |
| [0036](0036-linux-tray-icon-is-a-symbolic-glyph.md) | The Linux tray icon is a symbolic glyph |
| [0037](0037-linux-call-follows-the-system-microphone-switch.md) | On Linux a call follows the system microphone switch |
| [0038](0038-in-app-video-clips-use-libmpv.md) | In-app video clips use libmpv, loaded at runtime |
| [0040](0040-chat-list-resync-follows-live-updates.md) | The chat list resync follows live updates |
| [0042](0042-macos-parks-the-idle-teams-tab.md) | macOS parks the idle Teams tab too |
| [0043](0043-standalone-teams-mcp.md) | Stdio startup superseded by [0082](0082-http-only.md), verification extended by [0086](0086-menu-silent-resume.md) — Run Teams MCP on demand over stdio |
| [0044](0044-mcp-browser-session.md) | Client-bound browser lifetime superseded by [0082](0082-http-only.md) — Use the signed-in Teams Web tab for MCP requests |
| [0045](0045-isolated-browser-control.md) | Separate client profiles superseded by [0082](0082-http-only.md) — Keep browser control private to the MCP process |
| [0046](0046-mcp-history.md) | Proposed for this fork — Read Teams history on demand and scope replies to their post |
| [0047](0047-mcp-activity-and-events.md) | EOF handling superseded by [0082](0082-http-only.md) — Read Activity on demand and share a temporary listener |
| [0048](0048-mcp-reviewed-writes.md) | Review Teams writes outside MCP and reconcile interrupted delivery — [0081](0081-message-approval-scope.md) narrows the dispatch comparison for ordinary sends. Other writes keep their checks. [0087](0087-explicit-message-review.md) keeps explicitly requested message review in force under direct sending and includes it in retry matching. Ordinary request digests stay unchanged. [0092](0092-feedback-access.md) adds manual decisions to the journal and keeps feedback private. [0095](0095-review-exceptions.md) replaces temporary exceptions and keeps one-use approvals and journal recovery. |
| [0049](0049-server-workspace-and-packaging.md) | Stdio and demo superseded by [0082](0082-http-only.md) — Build and distribute the standalone server |
| [0050](0050-mcp-search-and-event-diagnostics.md) | Proposed for this fork — Bound search checks per page and explain gaps per wait |
| [0051](0051-mcp-saved-pins-and-follow.md) | Proposed for this fork — Separate private saved items from shared pins |
| [0052](0052-mcp-message-transfers.md) | Bind forwards and file transfers to reviewed destinations — [0095](0095-review-exceptions.md) limits invalidation to revoked access and keeps transfer checks. |
| [0053](0053-mcp-scheduled-messages.md) | Keep scheduled delivery in Teams and scope channel notifications. [0094](0094-write-deadlines.md) caps review and dispatch and covers expiry during preparation. Draft checks still apply. [0095](0095-review-exceptions.md) replaces timed exceptions. Delivery and draft checks stay the same. |
| [0054](0054-server-source-boundary.md) | Proposed for this fork — Keep the server source tree self-contained |
| [0055](0055-release-approval.md) | Superseded by [0068](0068-local-release.md) — Prepare tested release drafts on demand |
| [0056](0056-apple-silicon-only.md) | Superseded by [0067](0067-portable-ci.md) — Support only macOS on Apple Silicon |
| [0057](0057-release-draft-verification.md) | Superseded by [0068](0068-local-release.md) — Verify the tested archive before handing over a release draft |
| [0058](0058-menu-bar.md) | Refresh policy superseded by [0076](0076-menu-bar-readiness.md), optional menu by [0082](0082-http-only.md) and verification by [0083](0083-server-startup.md) and [0086](0086-menu-silent-resume.md) — Manage a local profile from the macOS menu bar |
| [0059](0059-single-session.md) | Single-client limit superseded by [0082](0082-http-only.md) — Use one Teams session per installation |
| [0060](0060-menu-server-start.md) | Refresh policy superseded by [0076](0076-menu-bar-readiness.md), stdio attachment by [0082](0082-http-only.md) and date display by [0085](0085-menu-teams-session.md) — Start one stdio session from the menu |
| [0061](0061-streamable-http.md) | Transport choice superseded by [0082](0082-http-only.md) and manual startup by [0083](0083-server-startup.md) — Offer Streamable HTTP on loopback |
| [0062](0062-menu-permissions.md) | Manage access and direct sending from the menu. [0087](0087-explicit-message-review.md) lets a user require approval for one message while direct sending stays enabled. Grants stay unchanged. [0095](0095-review-exceptions.md) splits the send exception, narrows resets and preserves private, revision-checked edits and unrelated work. |
| [0063](0063-menu-message-review.md) | Review deadline superseded by [0075](0075-wait-for-operation.md) and pending count by [0076](0076-menu-bar-readiness.md) — [0079](0079-choose-a-proposal.md) keeps private menu review and lets the owner choose any request and continue on acknowledgement. [0095](0095-review-exceptions.md) splits the sending mode and narrows resets on scope changes. [0096](0096-review-exception-migration.md) preserves grants and migrates only the global exception. |
| [0064](0064-chrome-launch.md) | Proposed for this fork — Skip the temporary app clone for managed Google Chrome |
| [0065](0065-conversation-picker.md) | Select individual conversations in the macOS menu — [0095](0095-review-exceptions.md) narrows resets on scope changes. The picker remains private. |
| [0066](0066-project-skills.md) | Proposed for this fork — Keep agent skills and project rules separate |
| [0067](0067-portable-ci.md) | Required checks superseded by [0071](0071-pr-checks.md) and stdio tests by [0084](0084-offline-transport-checks.md) — Require portable checks on Ubuntu and run native tests locally |
| [0068](0068-local-release.md) | Proposed for this fork — Publish from a local Apple Silicon Mac with one command |
| [0069](0069-release-dmg.md) | Offline MCP startup check superseded by [0084](0084-offline-transport-checks.md) — Distribute the app and bundled server in one disk image |
| [0070](0070-nightly-installation.md) | Proposed for this fork — Install nightly builds separately from numbered releases |
| [0071](0071-pr-checks.md) | Proposed for this fork — Require separate results for code and pull request validation |
| [0072](0072-pr-issue-references.md) | Superseded by [0073](0073-local-issue-guidance.md) — Declare which issues a pull request completes |
| [0073](0073-local-issue-guidance.md) | Reference format superseded by [0077](0077-commit-and-pr-references.md) — Guide issue linking in the pull request workflow |
| [0074](0074-message-sending-policy.md) | Distinguish sending policy from the outcome of a message. [0080](0080-pending-review-guidance.md) extends review guidance to all writes. Sending policy stays specific to messages. [0087](0087-explicit-message-review.md) allows review of one message without changing that policy. [0091](0091-review-feedback.md) requires review of revisions requested on decline. [0095](0095-review-exceptions.md) separates new messages from replies. [0097](0097-write-policies.md) replaces `sending_policy` with `write_policies`, adds `unsupported` and keeps blocked-send guidance specific to messages. |
| [0075](0075-wait-for-operation.md) | Wait for a message outcome by operation ID. [0080](0080-pending-review-guidance.md) extends review guidance and [0081](0081-message-approval-scope.md) clarifies approval scope. [0091](0091-review-feedback.md) adds review decisions to status checks. [0094](0094-write-deadlines.md) replaces the deadlines and keeps individual status checks. |
| [0076](0076-menu-bar-readiness.md) | Proposed for this fork — Show readiness and pending reviews in the macOS menu bar. [0093](0093-feedback-receipt.md) reuses the refresh interval and keeps the indicator unchanged. |
| [0077](0077-commit-and-pr-references.md) | Superseded by [0078](0078-commit-issue-references.md) — Carry issue references from commits into pull requests |
| [0078](0078-commit-issue-references.md) | Proposed for this fork — Reference GitHub issues in commit messages |
| [0079](0079-choose-a-proposal.md) | Proposed for this fork — Let the owner choose which Teams change to review. [0091](0091-review-feedback.md) adds optional feedback to the selected preview. [0093](0093-feedback-receipt.md) shows one temporary receipt and preserves queue behavior. |
| [0080](0080-pending-review-guidance.md) | Tell assistants where to review any pending Teams change. [0091](0091-review-feedback.md) requires approval for revisions after a decline. Dependent work still requires success. [0094](0094-write-deadlines.md) replaces the retry rule and keeps the review prompt. [0097](0097-write-policies.md) adds checks before submission. Pending guidance still follows the operation's state. |
| [0081](0081-message-approval-scope.md) | Proposed for this fork — Bind message approval to the conversation and authored content |
| [0082](0082-http-only.md) | Proposed for this fork — Use local Streamable HTTP for every MCP client. [0092](0092-feedback-access.md) limits feedback access and keeps ordinary status shared. |
| [0083](0083-server-startup.md) | Remember the owner's choice to start the server — [0086](0086-menu-silent-resume.md) extends verification. [0090](0090-cancel-start-port.md) clarifies when the menu discards port edits and ends a start attempt. The startup preference rules still apply. |
| [0084](0084-offline-transport-checks.md) | Proposed for this fork — Test MCP over HTTP separately from the packaged app |
| [0085](0085-menu-teams-session.md) | Proposed for this fork — Keep the Teams session open when the owner stops MCP |
| [0086](0086-menu-silent-resume.md) | Proposed for this fork — Resume the saved Teams sign-in when the menu app launches |
| [0087](0087-explicit-message-review.md) | Require owner approval for a single message. [0091](0091-review-feedback.md) extends the requirement to revisions requested on decline. [0094](0094-write-deadlines.md) updates the deadlines. Ordinary sends and retry matching stay the same. [0095](0095-review-exceptions.md) changes the default by group. [0097](0097-write-policies.md) exposes those defaults without changing explicit review. |
| [0090](0090-cancel-start-port.md) | Proposed for this fork — Keep port edits in the open panel and restore the saved port on cancellation |
| [0091](0091-review-feedback.md) | Proposed for this fork — Report the owner's review decision separately from the Teams outcome. [0092](0092-feedback-access.md) limits comment access. [0093](0093-feedback-receipt.md) adds a separate receipt for the latest comment. |
| [0092](0092-feedback-access.md) | Proposed for this fork — Limit private feedback to the requesting assistant for five minutes. [0093](0093-feedback-receipt.md) adds a receipt with the same expiry. |
| [0093](0093-feedback-receipt.md) | Proposed for this fork — Show the assistant's acknowledgement of the latest comment |
| [0094](0094-write-deadlines.md) | Proposed for this fork — Separate the owner's decision from dispatch and confirmation. [0095](0095-review-exceptions.md) limits the return to review to the affected group and keeps these deadlines. |
| [0095](0095-review-exceptions.md) | Proposed for this fork — Choose which Teams actions can skip individual approval. [0096](0096-review-exception-migration.md) covers upgrades. [0097](0097-write-policies.md) shows clients the result for each action and keeps edits private. |
| [0096](0096-review-exception-migration.md) | Proposed for this fork — Carry the global review exception over to existing action groups |
| [0097](0097-write-policies.md) | Proposed for this fork — Report the write policy for each action |

Records `0001` to `0021` are the decisions already shipped. `0024` to `0031` are proposed. `0027` supersedes `0006`. `0032` replaces the "no rename" line of `0013`. `0042` extends `0022` to macOS. `0001` follows Daniel's call-window note in `GUARDRAILS.md`. `0025` and `0031` are proposed for [#169](https://github.com/danieldaeschle/rusty-teams/issues/169).
