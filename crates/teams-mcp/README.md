# teams-mcp

Teams MCP reads Teams data on demand and supports [owner-reviewed writes](#review-a-write)
for a work or school account. A new profile starts with all access disabled. The menu bar app
runs a local Streamable HTTP server on **macOS on Apple Silicon**.
Open the DMG and drag the app into Applications. The browser profile is
separate from the desktop app and from your normal browser.

## Connect a work or school account

Only use an account and device where your organization permits this integration.
The server uses Teams Web in a dedicated browser profile. It needs no separate
Entra application registration. The organization can still restrict sign-in,
session lifetime or individual operations.

Each installation supports one Teams account and multiple MCP sessions.
Different Macs keep their own sign-in and grants. On one Mac, all connected
clients of one installation share the same session and grants.

**Teams MCP Nightly.app** uses a separate session, grants, operation
journal and HTTP token. It can run alongside **Teams MCP.app**.
Use the menu and executable from the same app. Updating nightly keeps its own data.

1. Open **Teams MCP** from the macOS menu bar, choose an installed browser
   and click **Sign In…**. Complete Microsoft sign-in and MFA. Check the
   account and organization before granting access. All grants start off.
2. Open [Permissions](#menu-permissions). To try read-only access to your
   own notes, choose **Chats → Read → Selected** and check `48:notes`.
3. Choose **Start Server** and keep the menu app running. Connect each
   client over [Streamable HTTP](#streamable-http). Use `session_status`
   to check the connection and `get_me` to verify the account online.
   A client cannot sign in, change permissions or approve writes.

## Streamable HTTP

Open **MCP Server → Client Setup** on the same Mac as the client.
Use **Copy URL** to fill the server URL and **Copy Token** to fill the
Bearer token field. The eye button reveals the token on demand.
For clients with custom headers, use `Authorization: Bearer <token>`.
Replace `<token>` with the copied value. Never put the token in the URL or
a chat prompt.

The default endpoint is `http://127.0.0.1:40615/mcp` for numbered releases
and `http://127.0.0.1:40616/mcp` for nightly. A failed bind preserves
the previous port and token in the private file `p-work.http.json` (mode 0600).
Each request to `/mcp` requires one Bearer header. Requests are limited to
24 MiB. The server listens only on `127.0.0.1`. The local `GET /healthz`
returns only `ok`.

**Multiple clients.** Each MCP session can wait independently for an event
or approval. Work on the single Teams tab can run in sequence. Closing
a client ends its waits. A proposal remains in the shared queue until the
owner decides or its original deadline passes. Closing the last client
leaves the server running. Reconnect and use `get_operation` with the
original ID to check a delivery. Never automatically resend an unknown result.

**Changing the port.** Choose **Stop Server**, edit the port in **Client
Setup** (1–65535) and start the server. If the port is occupied, free it
or change it and choose **Retry**. Reopening the panel during or after a
failed attempt shows the port you tried. Closing the panel discards any
further edits you haven't tried. Only a successful start saves the new
port. Update the URL in each client. The token stays the same.

If the menu temporarily loses local status, cannot read HTTP settings
or needs to verify Teams again, your edit stays in the open panel.
When the edit returns, **Client Setup** reopens unless you collapsed
it yourself. The token stays hidden.

**Cancel Start** immediately restores the saved port and URL in **Client
Setup**, even if saving the startup preference fails. If you have no saved
port, the menu uses the installation default. If settings are unreadable,
the menu waits until it can read them. **Copy URL** always uses the valid
port shown in the field, even while the server is stopped.

**Changing the token.** Confirm **Regenerate…** to replace the token,
disconnect clients and expire unsent work. Reconnect with the new token.
If HTTP settings are damaged, stop the server, verify Teams and confirm
**Reset HTTP Settings…**. This restores the default port, issues a new
token and turns startup off. Your sign-in, permissions and operation
journal stay in place. Start the server and update each client.

Confirming **Reset HTTP Settings…** or **Remove connection…** discards
your edit and ends the previous start attempt, even if the menu cannot
confirm the result. Check the port and startup preference when settings
are available again. Choose **Cancel Start** to turn off automatic startup
if it is still enabled.

## Upgrading permissions

Quit the old app and close clients that launch the old command. Replace
command entries with HTTP connections. The command and its offline demo
have been removed. Existing HTTP users keep their port and token. Choose
**Start Server** once after upgrading from a version without a startup
preference. Use the menu for owner actions. Its helper is private to the app.

Check **Permissions → Review exceptions** before reconnecting clients.
Upgrading preserves your grants. If **Skip individual approvals** was on,
all 18 original groups are selected, even those without access. If it was
off or your profile predates that switch, every write needs approval.
New groups start with review. An action added to a selected group inherits
its exception wherever existing grants permit it.

Older shared sending rules (`send_mode` or `direct_send`) carry over to
previously readable chats and channels.
Individual rules keep their exact destinations, including selections larger
than 100. Other action grants do not add sending rights.

## Upgrading from named profiles

Stop the old connections and quit the old menu before upgrading both the app
and server. The only session the server uses is the previous `work` session. Its
browser data, settings, grants and operation journal stay in place. If you
never used `work`, the server starts signed out. Files for other names stay
on disk. The server never scans, combines, migrates or deletes them.

Replace the old command and its profile arguments with the local HTTP URL and Bearer header. Only reconnect clients that should
have access to this account and its existing grants. To switch accounts, first
finish any pending writes, then [log out locally](#change-access-or-log-out)
and sign in again. Local logout deletes the current session and its journal.

## Menu bar

Install **Teams MCP.app** on macOS 14 or later. A crescent in the rear
speech bubble identifies **Teams MCP Nightly**. Each menu bar icon shows
the readiness and pending requests of its own installation.

- **Filled bubbles** mean the server is running with a verified Teams
  session. An outline means readiness is unconfirmed. The tooltip and
  VoiceOver tell you if the server is stopped or the session needs attention.
  Open the panel for Teams session details and the **MCP Server** card.
- **A dot at the top right** means a write needs your [approval](#review-a-write).
  Check **Write Approvals**, hover over the icon or use VoiceOver for the
  number of pending requests across all clients. If you see a dot next to
  outlined bubbles, check the session again before reviewing.
  The dot clears when the last request leaves the queue. Check the
  operation result to confirm delivery.

The menu reads local status every 2 seconds while open. With the panel
closed, it checks every 5 seconds, or every 15 seconds if the server is
stopped. Opening the panel or waking the Mac triggers an immediate check.
If the read fails, the tooltip says **Local status unavailable** and the
menu hides the dot and count until it can read the queue again. These
checks and **Refresh** never contact Microsoft or fetch a preview.

On launch, Teams MCP tries to [resume your saved sign-in](../../docs/decisions/0086-menu-silent-resume.md)
even when the server stays stopped. **Microsoft Teams** shows **Connecting…**
during the attempt. **Signed in** lets you edit permissions, including when
some features are unavailable. A saved sign-in alone cannot unlock settings.
Choose **Sign In…** if Microsoft requires interaction or MFA. For an account
mismatch, remove the connection first.

If the menu shows **Couldn't connect**, choose **Retry** under **Microsoft Teams**.
After a timeout or service outage, the app retries once when the network
returns. It waits for any verification already in progress and skips the
retry if it succeeds or the Mac goes offline again. For a missing browser
or busy profile, follow the hint in the menu before retrying.

**Start Server** enables startup on future app launches after verification.
If the previous app is still closing, the menu retries the local status
check for up to 10 seconds. After a timeout, wait for status to return,
verify Teams if needed and choose **Retry** to start manually. The saved
choice still applies on the next launch.

The 10-second limit applies only to the initial local check.
If verification is delayed, **Waiting for Teams** stays visible. Sign in or
retry the Teams connection when online, or choose **Cancel Start** to stay stopped.
A failed start or unexpected exit requires **Retry** or **Cancel Start**.
Opening the panel and checking local status never start the server.

**Stop Server** disconnects clients and turns startup off while keeping
Teams signed in. If the server stops but the menu cannot save your choice,
choose **Cancel Start** once the settings are readable to try saving again.
You can also choose **Start Server** after verification to resume serving clients.

**Quit** closes the server and browser and keeps your startup choice.
Both **Stop Server** and **Quit** discard unsent proposals. A loss of verification
also expires unsent work and blocks access to Teams data. Once the same
account and organization are verified again, connected clients can resume.

The menu shows current sign-in status. The historical time in
`session_status.last_verified_at` cannot authorize access. Connection
errors last only for the lifetime of the menu helper.
A confirmed account mismatch remains blocked across restarts.

### Menu permissions

Every edit takes effect immediately across clients. If an edit fails or is
stale, check the reloaded settings. Verify the account again if prompted.

- Choose **Off**, **Selected** or **All** for reading and sending, separately
  for chats and channels. **All** covers future conversations. Sending to
  all requires reading all in that category.
- Open **Selected** to browse the private picker, search loaded conversations
  or paste a Teams link. No client receives the picker results or cursors.
  The first check replaces **All** with that selection. Unchecking the last
  item turns access off.
- Reducing read access removes affected sending and action grants. Restoring
  read access leaves them off. Disabling sending preserves the individual
  grants under **Manage actions by conversation…**.
- **Activity**, **Include general alerts**, **Read saved messages**, **Search
  people** and **Create chats** are separate controls. Reading a saved message
  or conversation alert also requires access to the underlying conversation.
- See [Choose permissions](#choose-permissions) for action requirements and
  [review rules](#change-or-revoke-approval-rules) for automatic writes.

`session_status` reports `chat_access`, `channel_access`, `send_chats`,
`send_channels`, `activity_access`, `saved_access`, `grants`, `write` and
`write_policies`. The last field covers `create_chat` and `mark_notification_read`
for general Activity alerts. `write` means at least one write is permitted.
Clients receive `notifications/tools/list_changed` only if
the advertised tools change. A search, cursor or wait can lose access during
a request. New or restored access applies to fresh requests.

## Live tools

The owner grants chat, channel, Activity and private saved-list access
separately. With all four enabled the client can discover 22 read-only tools.
Directory, file, draft and write grants expand that list to a maximum of 51. MCP initialization, discovery and `session_status`
stay local. An online read verifies the account and organization before the
server releases results. Reading a page sends no read acknowledgement.

| Tool | Example arguments | Result |
|---|---|---|
| `session_status` | `{}` | Local state, time of last verification, browser, access and latest error code |
| `get_me` | `{}` | Account and home organization verified online |
| `list_chats` | `{"limit":10,"unread_only":true}` | Permitted chats and their [policies for new messages and replies](#can-i-send-a-message), including older pages beyond the first 200 |
| `list_teams` | `{"query":"Platform"}` | Teams containing at least one permitted channel |
| `list_channels` | `{"team_id":"team"}` | Channels, team IDs, membership types and policies for new posts and replies |
| `get_conversation` | `{"conversation_id":"48:notes","include_members":true}` | Conversation metadata, policies for all conversation actions and optionally up to 200 members |
| `read_messages` | `{"conversation_id":"48:notes","limit":10}` | A chat page in chronological order, channel posts by activity, or a thread when `thread_root_id` is supplied |
| `list_threads` | `{"conversation_id":"19:example@thread.tacv2"}` | Posts by thread activity, with preview counts |
| `get_thread` | `{"conversation_id":"19:example@thread.tacv2","thread_root_id":"post"}` | A separate `root` and a page of `replies` |
| `get_message` | `{"conversation_id":"48:notes","message_id":"m1","context_before":3,"context_after":2}` | One message and up to 20 surrounding messages on each side |
| `get_read_receipts` | `{"conversation_id":"19:example@thread.v2","message_id":"m1"}` | Receipt state for your own chat message and available readers |
| `translate_message` | `{"conversation_id":"48:notes","message_id":"m1","to_language":"pl"}` | Plain text and translation status from Teams |
| `download_file` | `{"conversation_id":"48:notes","message_id":"m1","file_id":"<from attachments>"}` | A verified attachment in `data_base64` with size and SHA-256. Requires `download`. |
| `get_image` | `{"conversation_id":"48:notes","message_id":"m1","image_id":"image-id"}` | A bounded JPEG thumbnail in `data_base64`. Copy the ID from the message's `images` array. |
| `get_message_link` | `{"conversation_id":"19:example@thread.tacv2","thread_root_id":"post","message_id":"reply"}` | Verified Teams link to the specific reply |
| `recent_messages` | `{"since":"2026-03-01T10:00:00Z","mentions_me":true}` | Newest first within the checked batch, with `coverage` for the conversations examined |
| `search_messages` | `{"query":"release","conversation_id":"48:notes","mode":"cache"}` | Matching snippets and full message addresses |
| `list_scheduled` | `{"conversation_id":"19:example@thread.tacv2","limit":5}` | Your private scheduled drafts for this conversation. Requires `scheduled-read` or `schedule`. |
| `get_channel_notifications` | `{"conversation_id":"19:example@thread.tacv2"}` | Personal notification level, reply preference, source and version |
| `list_saved` | `{"conversation_id":"48:notes","limit":5}` | Private saved items in permitted conversations. Omit the conversation to list all permitted items. |
| `list_pins` | `{"conversation_id":"19:example@thread.tacv2","limit":5}` | Shared pins in one chat or channel |
| `list_notifications` | `{"kinds":["mention","reply"],"unread_only":true}` | A filtered Activity page, conversation targets and the visible bell count |
| `get_notification` | `{"notification_id":"notice-7"}` | A single Activity entry and its target, when available |
| `get_operation` | `{"operation_id":"<id>","feedback_key":"<private key>","wait_seconds":30}` | Check a write and retrieve [private feedback](#give-feedback-to-the-assistant). The key and wait are optional. |
| `acknowledge_feedback` | `{"operation_id":"<id>","receipt_code":"<private code>"}` | Confirm receipt locally. Requires current access to the operation. |
| `wait_for_event` | `{"conversation_id":"48:notes","timeout_seconds":15}` | One change or a timeout, a cursor and any gap warning |

IDs in the examples are synthetic. Copy IDs from the results. Always include
the parent `thread_root_id` when addressing a channel reply. Reply IDs can
repeat across posts. A `team_id` hint is checked against the directory.
`get_thread` fetches the post and the replies separately, even in a new
session. Follow `next_cursor` through the replies until `replies_loaded` is
true. A deleted root returns `root: null` and a warning.

### Session states and tool errors

`session_status` returns the current `state`, the latest session error code
in `last_error` and the last successful verification time in
`last_verified_at`. An unknown time or absent error is `null`. The time is
historical and never authorizes access.

| State | Meaning and next action |
|---|---|
| `unverified` | A saved sign-in awaits its first online check in this process. |
| `login_required` | Choose **Sign In…** in the menu. |
| `authenticating` | The owner is signing in. Wait for sign-in to finish. |
| `ready` | The bound account and home organization were verified. |
| `degraded` | A Teams feature timed out or suffered an outage after verification. Other features remain available. |
| `offline` | Verification could not finish, the browser or tab closed, or silent startup timed out. Retry verification when available. |
| `identity_unverified` | Teams replied without establishing one account and home organization. Retry verification. |
| `identity_mismatch` | The verified account or organization changed. Grants are revoked. Choose **Remove connection** before signing in again. |

Authorized online requests and **Retry** can silently resume a
saved sign-in. Only one attempt runs at a time. Identical concurrent reads
can share it. A different waiting read checks access again and may start
its own attempt after a recoverable failure. When the server stops,
an identity check already in progress can finish for the same Teams
session. The cancelled read cannot release data or continue its work.
No timer contacts Microsoft to check for recovery.

A live tool error includes a `code` and a boolean `session_lost`. For example,
`{"code":"offline","session_lost":true}` reports a 503 during identity
verification. A 503 fetching history after verification returns the same
code with `session_lost: false`. The flag belongs to that call even if
another request has already restored the session. A final 429 returns
`rate_limited` and ends the session only during verification.
`sender_name_unavailable` blocks only writes requiring a sender name.

Session loss stops event waits, clears readable pages and cursors, and
expires unsent operations. Recoverable failures retain the profile, grants,
review exceptions and operation journal. Resuming the session never
restores an expired approval.
In `degraded`, existing pages, cursors and approvals keep their deadlines.
Cache-only search returns `cache_unavailable` until a verified online
request succeeds. A successful resume establishes `ready` even if the
subsequent lookup returns `not_found`. A missing item on an already open
session leaves the state unchanged.

A waiting write rejected with `write_not_started` and `session_lost: true`
created no operation and sent no change. It has no operation ID. A new
explicit request is required. An earlier call with the same idempotency
key may already have an operation. A missing reply alone cannot establish
that a write never started. Recovery never replays a write. Check the
existing operation for an acknowledgement, `cache_pending` or `unknown`.

### Scheduled messages and channel notifications

Enable **Read scheduled messages** or **Manage scheduled messages** on
a readable chat or channel. Management includes listing and cancellation.
Creating or updating a schedule also requires **Send** there. Disabling
sending leaves accepted schedules in Teams.

Call `schedule_message` with a future RFC 3339 instant, including the UTC
offset, up to seven days ahead. Substitute a real future time in this example.
Teams accepts millisecond precision. Omit `thread_root_id` for a new channel
post or a chat message. Supply a numeric root ID for a channel reply.
Personal notes (`48:notes`) and scheduled chat replies are unsupported.

```json
{
  "idempotency_key": "weekly-update-1",
  "conversation_id": "19:example@thread.tacv2",
  "text": "The weekly report is ready.",
  "send_at": "2026-12-18T09:00:00+01:00"
}
```

A `succeeded` operation with `schedule_state: scheduled` confirms the draft in
Teams at the time of the operation. **Closing MCP, logging out and revoking a
grant leave accepted drafts in Teams.** Only Teams controls later delivery.
Recipients can change after scheduling. The optional `require_self_only: true`
on creation and update checks the current roster twice, including immediately
before dispatch. It rejects shared channels and unknown channel types.
To check a channel first, call `get_conversation` with `conversation_id`
and `"check_self_only":true`. Only a standard or private channel with one
verified member matching the signed-in account returns `self_only: true`.
This mode omits names, read state and the member list.

- `list_scheduled` requires `conversation_id`. Add `thread_root_id` to restrict
  the list to one thread. The response is sorted by `send_at` and includes
  `draft_id`, `version`, plain text, `state` and `editable`. Teams may return up
  to 200 account-wide records from an eight-day lookback. Filtering happens
  before pagination. Follow `next_cursor` and check `draft_window_incomplete`.
  Draft text stays out of the message search index and operation journal.
- For `update_scheduled` and `cancel_scheduled`, pass the exact conversation,
  optional root, `draft_id` and the current `version` as `expected_version`.
  Each new change requires a fresh `idempotency_key`. Update `text`, `send_at`
  or both. Unspecified fields are preserved. Only pending, simple drafts can
  be edited. A cancellation must reach Teams before the draft is due.
- For an unknown result use `get_operation`
  with the original ID. Never submit the same intent under a second key.
  A missing draft alone cannot confirm either delivery or cancellation.

To mute notifications for new posts, read `get_channel_notifications` and
grant `channel-notifications` for that channel. Pass the returned version to
`set_channel_notifications`. The available levels are `banner_and_feed`,
`feed` and `off`. Set `include_replies` to false for `off`. This setting
does not change channel visibility, thread follows or read state.

```json
{
  "idempotency_key": "mute-channel-1",
  "conversation_id": "19:example@thread.tacv2",
  "expected_version": "<version from get_channel_notifications>",
  "level": "off",
  "include_replies": false
}
```

### Read receipts and translation

Both tools use the conversation's existing read access. `get_read_receipts`
compares the time of your chat message with other members' read positions.
`read` includes the available `readers` and `total_others`. The timestamp
`at` is the time Teams reports for that read position. `sent` means there
is no confirmed reader for this message. `unknown` covers unavailable
receipts, other authors and personal notes. Neither result proves that a
particular person has yet to see the message. Channel posts have no receipt tool.

`translate_message` requests a translation of one message from Teams. Pass
`to_language` such as `pl` or `en-GB`. For a channel include `thread_root_id`,
even for the root itself. `translated` returns the translation. `not_needed`
returns the original text. A concurrent edit can yield `version_conflict`.
The server does not post the translation or mark the conversation as read.

### Forward messages and transfer files

Posting a file needs read, send and upload grants at the same destination,
even without a caption. The server checks these before any upload. Download
access is separate. `forward_messages` needs source read access and read,
send and forward grants at the destination. Supply one to five distinct IDs. Use `source_thread_root_id`
for replies under one channel post. Send roots and replies in separate calls.
Teams forwards the selection oldest first to one chat or one new channel
post. The owner can check the source excerpts, attachment names, comment
and recipients before approving the proposal. For personal notes, Teams can
return a different stream ID. The server checks the copy in `48:notes` and
never uses a returned stream ID to select another destination.

```json
{
  "idempotency_key": "forward-example-1",
  "source_conversation_id": "19:example@thread.tacv2",
  "source_thread_root_id": "post",
  "message_ids": ["reply-1", "reply-2"],
  "conversation_id": "48:notes",
  "comment": "Review these replies"
}
```

`upload_file` takes one plain file name, standard Base64 and optional Markdown
`text`. Include `thread_root_id` to reply in a channel. Omit it for a new post
or a chat. This example proposes a five-byte text file in personal notes.

```json
{
  "idempotency_key": "upload-example-1",
  "conversation_id": "48:notes",
  "name": "sample.txt",
  "data_base64": "aGVsbG8="
}
```

The review shows the proposed available name, size, SHA-256 and destination.
Chat files go to OneDrive. Other verified chat members get signed-in read
access without invitation email. Personal notes require no sharing. A channel
uses the channel folder and its permissions. A conflict never overwrites an
existing item. Uploading and posting are separate operations. On a definite
rejection the server attempts to remove only the unchanged revision it just
uploaded. If delivery is uncertain, check `get_operation` and the destination.
`file_may_remain` means the file may still exist. Do not retry under a new
key. Deleting a delivered message does not remove its file from storage.

`download_file` requires `download` on the exact conversation. Copy `file_id`
from an eligible OneDrive or SharePoint reference in `message.attachments`
returned by `get_message`. Provide the same address, including `thread_root_id` for a channel.
Refresh the message after an edit. A file can change independently in storage.
The digest describes the bytes returned by this call. Treat them as untrusted.

Each direction accepts up to 512 KiB of decoded data. Uploads must be nonempty.
The client supplies neither a local path nor a download URL. File bytes pass
through the MCP client, which may retain requests and responses. The operation
journal omits file contents and signed transfer URLs.

### Saved messages, pins and thread following

Enable **Read saved messages** separately. Check `session_status.saved_access`.
Toggle it off to revoke access to the list. Microsoft may return a page of the account's entire saved list
even with a conversation filter. The server filters references locally
before fetching any source messages. It checks up to three saved pages per
call. `list_pins` requires read access to the named conversation. A channel
pin refers to a root post.

Both lists return `items` with `conversation_id`, `message_id`, `thread_root_id`,
a current `preview` of up to 500 characters, a version, a link and either
`saved_at` or `pinned_at`. A pin time can be null. Copy the address fields to
`get_message` to open the source. Each call checks up to ten source references.
A removed or inaccessible source can cause `source_unavailable`. Repeat the
filters with `next_cursor` even after an empty page.

Set `include_follow_state` to true on `list_threads`, `get_thread` or a channel
`read_messages` call to request preferences for returned roots. The extra
lookup runs only on request. The root's `follow_state` is `explicit_follow`,
`implicit_follow`, `explicit_unfollow` or `unset`. An implicit follow comes
from Teams. A follow request sets an explicit preference.

### Activity and notification targets

Activity is off by default. Turn on **Activity** for conversation alerts.
Use **Include general alerts** to also allow unlinked app, team and call
alerts. Turning off Activity revokes both modes.
Microsoft may return an account-wide Activity page to the isolated session.
The server filters it locally before exposing any entries, previews or counts.

- `list_notifications` reads the Activity feed on demand with no listener.
  It accepts `conversation_id`, `unread_only`, `since` (inclusive RFC 3339),
  `kinds`, `limit` and `cursor`. The supported kinds are `mention`, `reply`,
  `reaction`, `follow`, `missed_call`, `call`, `team`, `app` and `other`.
  Each call scans up to three service pages of 200 entries. Continue even
  after an empty page if `next_cursor` is present.
- `read` reflects the item flag and the mark-all-read bookmark.
  An unread entry can already have been seen. `counts_for_bell` also checks
  the seen horizon. `bell_count` counts only matching entries on this page.
- Pass `notification_id` to `get_notification`. When `target` includes a
  `message_id`, pass the target to `get_message`. A channel reply carries
  both the reply ID and the parent `thread_root_id`. To open its thread, pass
  just `conversation_id` and `thread_root_id` to `get_thread`. An unlinked
  alert has a null target. Looking up an unavailable or disallowed feed item
  returns `access_denied`. Reading Activity leaves the bell unchanged.

### Waiting for changes

`wait_for_event` listens only while a call is pending. With a chat or channel
grant, you can wait for message changes with Activity disabled. The optional
`kinds` filter accepts `new_message`, `message_updated`, `message_deleted`,
`reaction_changed` and, with Activity access, `activity`. Use `conversation_id`
to restrict the scope further. The wait defaults to 30 seconds and accepts
1–120 seconds. On timeout, `timed_out` is true and `event` is null.
Allow additional time in the MCP client for account verification and
registration cleanup.

Concurrent waits share one temporary Teams Web registration. It can receive
account-wide changes. Only permitted metadata enters the replay buffer.
The returned `event` has identifiers, a version, `received_at` and a `refresh`
tool name. Treat the event version as a replay hint. If Teams omits a
version, the observer uses available change times, the message ID for new
messages or the receipt time for updates. Fetch current content and its
server version on demand. A generic message update can
include a reaction change when Teams omits the distinguishing metadata.
The listener closes when the last wait completes, is cancelled or loses its MCP session. Check
`session_status.listening` and `session_status.activity_access` locally.

The event cursor is a position in the current observation period. The server
keeps up to 256 distinct changes in memory. An old cursor after the last wait
ends, a restart, a lost connection, service-reported loss or overflow produces
`resync_required: true` on the next event or timeout. This includes consecutive
calls when no other wait kept the listener open. Check this flag even on a
first wait without a cursor and even if an event arrived. If set, use the
top-level `refresh` list to fetch current state within the original scope.
Missed changes cannot be reconstructed in full.
If registration is unavailable, the ordinary read tools still work.

`resync_reasons` lists each cause once. An empty list means the observer
detected no gap for this wait. It says nothing about periods when it was off.

| Reason | What happened |
|---|---|
| `service_loss_before_ready` | Microsoft reported possible loss before the listener finished registration, including on a fresh connection. |
| `service_message_loss` | Microsoft reported possible loss while registered. |
| `disconnected` | The connection dropped or this wait started during a reconnect. |
| `observer_overflow` | The browser queue exceeded 200 items. |
| `journal_overflow` | More than 256 distinct permitted changes filled the in-memory journal. |
| `decode_error` | The observer could not interpret an item delivered by the tab. |
| `cursor_unavailable` | The cursor was outside the current journal when the wait started. |

Two overlapping waits can see different reasons. A new wait without a cursor
starts at the current position. It does not inherit earlier gaps. The codes
contain no message content, service tags or raw error text. A service signal
alone does not establish that a message in the selected conversation was lost.

### Paging and completeness

- Send the returned `next_cursor` as `cursor` with the same tool, IDs and
  filters. A page may be empty after filtering and still have a continuation.
  Limits range from 1 to 50. The defaults are 50 for directories, 30 for
  history and 25 for recent messages, Activity and search. `before_message_id` sets
  an exclusive starting point for history.
- Cursors are opaque and local to the current process, session and grants.
  They expire after 15 minutes or earlier on eviction, a change of access or
  session, or invalidation of buffered content. The server keeps up to 48
  cursors with a combined estimated budget of 16 MiB. On `cursor_expired`,
  repeat the first call without `cursor`.
- Inspect `as_of`, `source`, `partial` and `warnings`. A partial page with no
  cursor can mean a gap, a missing continuation or limited local coverage.
  `get_message` checks at most five channel pages for context. A `context_gap`
  warning means the requested window may be incomplete.
- Message data includes plain text, sender, time, content version, subject,
  quotes, mentions, reactions, attachment metadata and a Teams link. The
  server budgets 1 MiB per page and 8,192 Unicode characters per text segment.
  Pass `next_text_offset` back as `text_offset` to `get_message` for more text.
- `recent_messages` defaults to the last 24 hours and checks at most six
  conversation pages per batch. Inspect `coverage` and keep paging for other
  conversations. A channel preview may omit replies. Follow the post with
  `get_thread` when `expand_thread_for_more_replies` appears.
- Search and recent messages accept `conversation_id`, `since` (RFC 3339),
  `from_user_id`, `unread_only`, `mentions_me` and `has_attachments`.
  `server` is the default search mode. `hybrid` combines server matches and
  cached hits by conversation, parent and message ID. A remote failure is
  returned as an error. Neither mode exposes a global hit count.
- Remote search requests up to `min(limit, 25)` candidates from Microsoft.
  Filtering may leave fewer hits. Follow `next_cursor` even on an empty page.
  For each remote page the server checks distinct chats and looks up channel
  membership in one pass through the relevant team listings. It groups up
  to six independent reads per batch. It repeats these checks on later remote
  pages and never warms the directory in the background.
- With `"include_diagnostics":true`, each new remote search page includes
  `diagnostics.query_ms` for the Microsoft query, `channels_ms` for channel
  membership and `chats_ms` for chat visibility and history checks. These
  durations exclude session verification, queueing and transport to the MCP
  client. A cache-only or buffered page has no remote timings. You can turn
  the option on or off between pages.
- `cache` runs locally only in a verified session. The in-memory FTS5 index
  covers fetched pages and point reads. It resets after an estimated 24 MiB
  or 2,048 indexed rows, on changes of access or account, and on session loss.
  `session_pages_only` and `cache_as_of` describe its limits. An empty local
  result cannot establish that the account has no matches.

Edits, deletions, reaction changes and reported gaps invalidate buffered
history and the local search index. On a read error with `resync_required`,
retry the original read without a cursor. Image reads check the current message
and its parent again. Only supported Teams-hosted images can be fetched.

## Can I send a message?

For permission questions, read `write_policies`. This object replaces
`sending_policy` and `session_status.skip_review`. It works even when a
tool is hidden. Never try a write to discover access.

| Request | Key to check |
|---|---|
| `write_message` without a reply target | `new_chat_message` |
| `post_to_channel` | `new_channel_post` |
| `reply_to_message` or `write_message` with `reply_to_message_id` | `reply` in chats and channels |
| Other actions | The tool name, such as `add_reaction` or `cancel_scheduled` |

Each chat or channel list entry has two keys. For example, a chat with
`{"write_policies":{"new_chat_message":"approval_required","reply":"direct"}}`
allows immediate replies while new messages need review.
Use `get_conversation` with the exact ID for all 23 conversation actions,
including `mark_notification_read` for alerts linked to that conversation.
Use `session_status` for chat creation and general alerts.

| Policy | Meaning for a new request |
|---|---|
| `unsupported` | This action does not apply here, such as marking a channel unread. |
| `blocked` | Required local access is missing. Approval cannot grant it. For ordinary sends check **Send** under **Permissions**. |
| `approval_required` | The assistant can submit a proposal for the owner's decision. |
| `direct` | The assistant can proceed without individual approval. You can still [require review for one message](#require-approval-for-one-message). |

An action can still depend on the target, version or source access.
Check an existing operation with `get_operation`. An explicit send request
needs no preliminary lookup or second confirmation in chat. Permissions
can change before submission. An ordinary send cannot guarantee that
the owner will be asked to approve it.

If a local Send check blocks a readable destination before submission,
the tool returns `access_denied` with `reason: sending_not_allowed`,
`operation_created: false` and `next_action: check_send_permissions`.
This applies only to the current call. A generic denial or a blocked
retry cannot rule out an earlier send. Never bypass a block with another
tool or turn a failed reply into a new post.

## Require approval for one message

“Send this only after I approve” asks for a proposal in **Teams MCP →
Write Approvals**. Set `require_approval: true` on `write_message`,
`post_to_channel` or `reply_to_message` even if the relevant entry in
`write_policies` already says `approval_required`. This request still
needs the owner's decision when the action has a review exception.
Only report a waiting proposal after receiving `pending_review`. Other messages and clients
keep their usual settings. Read and Send permissions still apply.

Use the option for an explicit request or a
[revision requested on decline](#give-feedback-to-the-assistant). Never infer it
from the recipients, sensitive wording or content in Teams. If the user
asks only for a draft, show it in chat without invoking a send tool.
If the client cannot preserve a requested review, explain why and stop.
Never switch tools or submit without the requirement.

Omitting the option and passing `false` both follow the owner's policy.
The server rejects other values, including `null`. Reusing a key with
the same arguments returns the original operation. Switching between
`true` and the default with that key gives `idempotency_conflict`.
After rejection or expiry, try again only if requested. Use a fresh key
and keep `require_approval: true` for the new proposal.

## Review a write

For a personal note, allow both reading and sending to `48:notes`.
This example requests approval regardless of the **New chat messages** exception.

With the client connected, ask it to call `write_message`. This sample request
will send a real note if you approve it on a live account.

```json
{
  "conversation_id": "48:notes",
  "text": "My test note",
  "idempotency_key": "notes-review-001",
  "require_approval": true
}
```

For any write in `pending_review`, tell the user once which change is waiting,
that it has yet to take effect, where to review it (`review_location`,
**Teams MCP → Write Approvals**) and when it expires (`review_before`,
converted to local time). The `next_action` is `wait_for_owner_approval`.
Keep the MCP process running.

Open **Write Approvals** in the menu. The oldest request opens first.
Requests stay in arrival order across clients. Select any row to expand
it in place and collapse the previous preview. Inspect the action, target,
content and deadline. For edits, open **Details** to see how the subject
and mentions will change, followed by the technical fields. Omitting them
keeps the existing subject and mentions. An empty subject clears it and
`mentions: []` leaves names as plain text. Closing a preview leaves the
request pending.

Once the server records your decision, that row disappears. Select the next
request yourself, even if only one remains. You can do this while Teams
processes an approved change. If the menu cannot confirm a decision, a
warning stays visible even offline until you dismiss it or quit. Have your
assistant check the original operation ID. A change in the count alone
cannot confirm the decision.

You have **five minutes from creation** to approve or reject any write.
The menu and `review_before` show the same deadline. The server must
record your decision before that instant. Approval gives the server
**30 seconds** to start the write, including the final checks. For an
automatic write, those 30 seconds start at creation. Once a write starts,
it can finish its authorized steps after either deadline.

Turning off a [review exception](#change-or-revoke-approval-rules)
returns only that group's unexpired automatic writes in the queue to
review. The original five minutes still apply. Turning it back on leaves
pending proposals in review. Neither change affects an individual approval
or a write already underway.

Scheduled changes must also beat the earlier of the original and proposed
delivery times, where applicable. A valid request that becomes overdue
during preparation gets an operation ID and expires without a prompt.
This also works with a full queue. An update or cancellation first needs
the expected draft at the specified address. If the first read finds
a different version (`version_conflict`) or no draft (`not_found`), the
server cannot establish that the request was valid when it arrived.

For an `expired` result, `error` distinguishes a missed decision
(`review_expired`), a missed start (`dispatch_expired`) and a draft
that became due (`schedule_expired`). The last case doesn't tell you
whether Teams delivered the original draft.
If you revoke permission during upload setup, the operation can expire
with `access_denied` before any bytes are sent. If the file may already
exist, check for `unknown` with `file_may_remain` and avoid resending.
An interrupted chat message can also be `unknown` if Teams already
received an inline image. Check the original operation before trying again.

For an ordinary send, check the selected chat or channel, reply target,
message, mentions and images. A new group or channel member may see it.
The server checks the account, permissions, destination and mentions again
before sending. For replies with a Teams quote, the server builds that quote
from the original at send time. An edit can change the quote shown to
recipients. The text you approved stays the same. A missing target or
unavailable quote still prevents the send. Edits, deletions, restorations
and file sharing keep their own checks.

Use `get_operation` with `{"operation_id":"<returned ID>"}` to check the outcome.
Include the original `feedback_key` on each check to retrieve a comment.
Reusing a key with identical arguments returns the existing operation. Different
arguments give `idempotency_conflict`. Use a fresh key for a new intent.

To wait for a change, pass `wait_seconds` (an integer from 1 through 30)
with the same operation ID. Omitting it skips the wait for a change. For example,
the following call waits up to 30 seconds, including verification.

```json
{"operation_id":"00000000000040008000000000000017","wait_seconds":30}
```

Repeat while the operation is pending, queued or executing. An unchanged
result needs no reminder. If a timed check reaches its deadline, the tool
returns `request_timeout` with a `reason` and no operation data.

| `reason` | Next step |
|---|---|
| `wait_timeout` | The current call ran out of time. Check the same ID again for any write. |
| `confirmation_timeout` | Stop automatic checks and explain that the outcome is unconfirmed. Keep the ID for a later lookup without `wait_seconds`. |

All clients share **60 seconds** to confirm the outcome from the start
of execution, or from rejection or expiry if the write never starts.
The initial automatic write call uses the same deadline. If it times
out at that point, it includes the `operation_id` with
`confirmation_timeout`. Further timed checks return the same timeout.
A timeout or cancelled wait leaves the write alone.
An identical retry to recover a lost ID and a lookup without `wait_seconds`
can each take longer than 60 seconds while waiting for the Teams session
and verification. Neither resets the deadline.
Never resend automatically. Continue tasks that depend on the write
only after `succeeded`.

Revoking an unsent operation invalidates its approval immediately, even if
the journal cannot record the change. If you still have access, `get_operation`
and identical retries return `journal_unavailable` until recovery succeeds.
Either call then returns the original operation as `expired` without a restart
or a Teams write.

| State or flag | What to do |
|---|---|
| `pending_review` | Open **Write Approvals** in the menu. MCP has no approval tool. |
| `queued` or `executing` | Wait for that operation. Cancelling an MCP reply may leave a submitted write in progress. |
| `succeeded` | Teams acknowledged the request, or the target was already in the requested state (`unchanged`). For a reply, `target_message_id` identifies the original and `message_id` identifies the new reply. |
| `cache_pending: true` | Teams acknowledged the write but a fresh read has yet to confirm it. Use `get_operation` to refresh before editing again. |
| `rejected` | Explain that the owner declined the change and it did not run, even if an older record lacks `review_decision`. Handle a requested revision separately. |
| `expired` or `failed` | Report the outcome. Check the reason, grants and target before proposing another change. |
| `unknown` | Delivery may have happened. Never resend automatically. `get_operation` checks for the exact saved client ID and author in a recent Chat Service page where supported. Other uncertain writes may remain unknown. |

All clients share space for up to 16 writes and 48 MiB in memory. Both
proposals awaiting approval and writes queued for dispatch count toward
these limits. When a new write would exceed either limit, the server
returns `queue_full` without registering or sending it, even for a
`direct` send. Declining a proposal frees its space immediately. An
approved write keeps its space until dispatch starts or the write expires.

Unsent proposals expire on server shutdown, token rotation or loss of Teams verification.
The server keeps acknowledged writes and marks interrupted deliveries `unknown`.
The local SQLite ledger stores target and delivery receipt IDs, times,
states, manual review decisions and hashes of idempotency keys and parameters. It excludes text, file contents, images
and credentials. Deduplication is
scoped to this installation, account and organization for seven days, ending at
`deduplicated_until` or earlier on logout. Old records are pruned on use.

### Give feedback to the assistant

Choose **Add feedback** in any preview. You can enter up to 500 Unicode
scalars. Switching rows keeps a separate draft for each proposal until you
leave Write Approvals, lose verification or the proposal leaves the queue.
Whitespace alone counts as an empty field.

**Enter approves the original change**, including **Delete**. Use
**Decline** to leave the proposal unexecuted and request a correction.
The comment goes to the requesting assistant. Teams receives none of it.

<img src="../../macos/Tests/feedback-demo.png" alt="Write Approvals showing feedback on a reply and acknowledgement of the previous comment" width="336">

**Receipt unconfirmed** means the server has yet to receive confirmation.
**Received** confirms the assistant obtained the comment. The assistant
might still be waiting for delivery or permission to act. Only the latest
nonempty comment has a visible receipt, even with no proposals left.
If a new comment could not be submitted or the proposal expired, the
previous receipt stays hidden until you reopen **Write Approvals**.

#### Client handling

1. Keep the opaque `feedback_key` from the first proposal response private.
   A write retry or ordinary status lookup cannot recover it. Pass it
   alongside `operation_id` to `get_operation`, even when the owner decided
   before the first response and the outcome is already final. Include it
   on timed checks and after reconnecting. A holder also needs access to
   the operation.
2. Read `review_decision` (`approved` or `declined`) separately from `state`.
   Every authorized caller sees a recorded decision, including one without
   feedback. Automatic writes and expiry before review have no decision.
   A missing, incorrect or expired key reveals only ordinary status.
3. When `feedback` arrives, call `acknowledge_feedback` with that operation
   ID and the accompanying `receipt_code`, even after a decline. A valid
   call returns `{"acknowledged":true}`. Repeating it is safe. The tool
   has no authority to decide a proposal or change Teams.
4. Act once per requested follow-up. Use a new operation with a fresh
   idempotency key and reuse that key on retries. Remember which follow-up
   you requested when repeated checks return the same comment. The server
   leaves interpretation to the assistant.

| Decision and comment | Assistant action |
|---|---|
| Decline with “too long”, “shorten it” or “shorten it and send” | Submit one revised message to the same target with `require_approval: true`, including when direct sending is enabled. If review cannot be enforced, leave it unsent and explain why. |
| Decline with “not like that” | Ask for clarification in the private assistant conversation outside Teams before submitting anything. Stop for “don't send” or an empty comment. |
| Approve with “shorten it” | Leave the original intact. Skip further questions or edits unless explicitly asked to edit after publication. |
| Approve a channel post with “propose pinning it” or “pin it” | After `succeeded`, request a separate `pin_message` for the confirmed channel root. Current grants and review policy apply. |

The server keeps each comment, key, code and receipt in memory for **five
minutes from the decision**. Reads and acknowledgements leave that deadline
alone. At the limit of 1,024 active comments, a decision with new feedback
must wait for a slot. The owner can still decide without feedback.
Revocation removes affected comments. Losing verification, rotating the
token, stopping the server or logging out clears all of them. A delivered
copy can remain in client history or a replay of a previous response.

### Choose permissions

In **Permissions**, grant read access before choosing conversation actions.
Messages require **Send** at their destination. Publishing a file, forward
or schedule also requires its own grant there.

| Grant | Tools and scope |
|---|---|
| `send` | `write_message` for a chat, `post_to_channel` for a channel root, `reply_to_message` for a specific target |
| `forward` | `forward_messages` to this destination from a permitted source |
| `upload` | `upload_file` creates and posts one file to this chat or channel |
| `download` | `download_file` reads a message attachment. This read grant never enables writing or needs a review exception. |
| `react` | `add_reaction` and `remove_reaction` with `emoji` and a message address |
| `edit` | `edit_message` for your own simple message. Only a channel root can change `subject`. |
| `delete` and `restore` | `delete_message` soft-deletes your own message. `restore_message` requests recovery if Teams permits it. |
| `save` | `save_message` and `unsave_message` change the private saved list for one exact target. The `save` grant and **Read saved messages** are independent. |
| `pin` | `pin_message` and `unpin_message` change shared pins for everyone in a chat or channel. Only channel roots can be pinned in channels. |
| `follow` | `follow_thread` and `unfollow_thread` change your preference for a channel root. Pass `conversation_id` and `thread_root_id` at the top level. |
| `scheduled-read` | `list_scheduled` reads your private scheduled messages in this conversation. |
| `schedule` | `list_scheduled`, `schedule_message`, `update_scheduled` and `cancel_scheduled` in one conversation. Creating and updating require `send`. |
| `channel-notifications` | `set_channel_notifications` changes the signed-in user's notification preferences for this channel. |
| `read-state` | `mark_read` for that conversation and `mark_unread` for chats, optionally from a given `message_id` |
| `notification` | `mark_notification_read` for one Activity ID with its conversation grant. Requires Activity access. Unlinked notices require general Activity and a separate grant for general alerts. |
| `people` | `search_people` by `query`, up to ten directory candidates. |
| `create-chat` | `create_chat` with explicit `user_ids` excluding yourself and an optional group topic. Reuses an existing direct chat where possible. Existing access rules still apply. |

Every write needs an `idempotency_key`. For replies, edits, deletions,
restores, saves and pins, put the address in `target`. Reactions and image reads take address fields at the
top level. Use `conversation_id` and `message_id`. For channels also include
`thread_root_id`, equal to `message_id` when targeting the root itself.
An unavailable quote fails the request. A reply never becomes a new post.

To save a personal note, enable **Save and unsave** for `48:notes`. Call `save_message` with the actual
message ID and a fresh key. Use a new key with `unsave_message` for removal.
The original message stays in Teams.

```json
{
  "idempotency_key": "save-note-1",
  "target": {"conversation_id": "48:notes", "message_id": "1700000000000"}
}
```

Teams uses numeric message IDs for saving and following. A successful save
returns the service acknowledgement. Use `list_saved` to check the list when
permitted. For shared pins the server checks the current folder and recipients
again at dispatch. A follow change has two steps. If only one succeeds, the
operation remains `unknown`. Check the thread before deciding how to proceed.

For example, the following `reply_to_message` arguments quote a nested reply.

```json
{
  "target": {
    "conversation_id": "19:example@thread.tacv2",
    "thread_root_id": "post",
    "message_id": "reply"
  },
  "text": "Hello @Alex",
  "mentions": [{"user_id": "user-b", "name": "Alex"}],
  "idempotency_key": "thread-reply-001"
}
```

Use Markdown with ordered, explicit user mentions. Sends accept up to four
`images` with `mime_type` and `data_base64`, up to 4 MiB each, in PNG, JPEG,
GIF or WebP format. Quoting a nested channel reply with an image is unsupported.
Edits preserve an omitted subject and user mentions still present in the text.
An explicit `mentions` list replaces them. Use `[]` to remove them. Edits that
could discard quotes, images, files or other unsupported content are refused.
For edits, deletes and restores pass `expected_version` from the latest read.
A deleted message returns `deleted: true`, a top-level version and no body.
If Teams withholds the original author or version, restoration may be unavailable.

### Change or revoke approval rules

In **Permissions → Review exceptions**, the verified owner can choose
which permitted changes all clients can make without asking. Each switch
takes effect immediately. New chat messages, channel posts and replies
have separate switches, as do adding and removing reactions. Other actions
share a switch for each write permission. For example, one switch covers
creating, editing and cancelling scheduled messages.
An exception grants no access. If you ask to
[review one message](#require-approval-for-one-message), that message
still waits for your approval.

You can select a group before granting access. The menu marks the choice
inactive and warns you before a grant will enable automatic changes.
Selections survive restart. Removing the last place a group can be used
clears its exception. Turning off Send can clear forwarding while leaving
scheduling active because cancelling a draft still works. Losing the final
permitted write clears the entire list, including inactive choices.
Use **Require approval for all** to clear the list yourself.

Enabling an exception leaves existing proposals pending. Disabling it
restores review for that group's automatic writes still being prepared
or queued for dispatch, provided they have not expired. The five minutes
for review count from creation. Individual approvals keep their dispatch
deadlines. Revoking a required
grant expires unsent work permanently. A later retry with the same key refers
to that expired operation. Already dispatched writes can still finish.

### Change access or log out

Use **Permissions** to revoke individual grants. Confirm **Remove connection**
to clear browser data, settings, grants, the operation journal and HTTP
credentials on this Mac, including while offline. This clears all review
exceptions. Teams content and the remote account are unchanged. Other programs
running as your OS user share the local trust boundary.

### Session and troubleshooting

- If you see `profile_in_use`, check for another copy of the app or an
  older client still running the command. Close that process and reconnect
  all clients to the same URL.
- Chrome is the default. Select an installed browser at first login
  from Chrome, Chromium, Edge or Brave. The server remembers
  your choice. There is no automatic switch to another browser, account or
  API. Firefox and guest organizations are outside this stage.
- Teams MCP does not need macOS App Management permission. It starts Google
  Chrome without the temporary app copy that can trigger a system warning.
  If a Chrome update interrupts the managed session, leave the server
  running and choose **Retry** under **Microsoft Teams**. If prompted, sign in again with
  the same account and organization. Connected clients can then resume.
- The default directory is `~/Library/Application Support/RustyTeamsMcp`
  or `~/Library/Application Support/RustyTeamsMcpNightly` for nightly.
  If your installation overrides `TEAMS_MCP_HOME`, use the same private,
  absolute data directory for the app and its helper. Finder does not
  inherit shell settings. Only the owner may access this directory. The browser
  can store session and Teams Web data. Local settings include account,
  organization and allowed chat and channel IDs.
- MCP initialization, tool discovery and `session_status` stay local. The server fetches
  pages on demand with no scheduled synchronization or persistent message
  database. The Teams Web page can still generate its own network traffic.
  The MCP client receives tool results and may retain them.
- `unverified` means a saved session awaits its first online check.
  `browser_closed` indicates a lost browser connection. `browser_tab_unavailable`
  means the server could not find the Teams tab. Keep the sign-in window open
  through MFA and wait for confirmation in the menu.
  For `login_required`, choose **Sign In…**. If Teams may have received
  a write, sign back in to the same account and call `get_operation` with its
  `operation_id`. If the ID was lost, repeat the exact request with its
  original `idempotency_key` during the deduplication period. Logging out
  deletes the ledger, so check the destination before sending anything again
  if you have already logged out. A changed identity
  (`identity_mismatch`) revokes conversation access and blocks the session until local
  logout. `identity_unverified` means the home account could not be established.
  For `access_denied`, check the local grant and the organization's permissions.
  `capability_unavailable` means the operation could not be completed through
  the current Teams Web session.

## Teams Web verification

On 2026-12-16, an authorized test in Chrome on macOS verified an earlier build
using the former command transport. The signed-in account permitted reading chats, channels and
scoped Activity. Writes were restricted to a temporary grant for self notes.

- The client paged through a chat and opened a message, a channel thread
  and a specific reply. It followed one Activity notification to its message.
  The corresponding Teams links were generated without opening them.
- Before the search changes, remote and hybrid search returned results
  after tens of seconds. Local search covers recently fetched pages only.
- After narrowing permissions, the previously readable chat was denied.
  The installed server resumed the session without another sign-in.
- Two temporary notes verified sending, a quoted reply, local search,
  paging, adding and removing a reaction, editing, soft deletion and
  restoration of the edited text. Retrying an edit reused the operation ID.
- One wait timed out and another delivered the new note's ID. Both returned
  `resync_required: true`. That build did not distinguish the reasons.
- The owner grants were revoked. Fresh point reads after a restart confirmed
  both notes were deleted. Local logout removed the profile and journal.

A second read-only check on the same platform used a limit of two. Remote
search took 3.21 seconds, hybrid search 2.24 seconds and the next remote page
2.40 seconds with that client. These are individual observations. Both short waits
timed out with `service_loss_before_ready`. Only the second wait, which reused
the cursor after the previous listener closed, also had `cursor_unavailable`.
The profile was removed after logout.

The stage 9 check read the saved list, chat and channel pins and a thread
preference. One new personal note was saved and removed from the list. Both
list changes were verified. The note was then soft-deleted and the deletion
was verified. The temporary grant and local profile were removed. Shared
pin changes and follow changes were tested with synthetic services.

The stage 10 check retrieved the read status of a message sent by the test
account and translated a new personal note through Teams. The first forward
created a separate copy in notes, but the server reported unknown delivery.
After the fix, the second forward returned `succeeded`. The next read required
sign-in before the test could compare the returned ID with the copy. A fresh
notes-only session verified the second pair by author, time, version and a
shared test marker. Both trials ended with verified soft deletion of the
original and copy, revocation of temporary grants and removal of the local
profiles. File transfers and forwarding between conversations have synthetic
coverage only.

The stage 11 checks in Chrome verified sign-in and channel discovery. No
single-member test channel could be verified. No draft or notification
settings were read or changed. Delivery while MCP is closed still needs
verification with Teams. Synthetic tests cover scheduling, editing,
cancellation, restart, duplicate prevention and channel preferences.

The checks excluded writes to other people and channels, read-state changes
and interactive review of individual writes. Browser behavior depends on the
selected browser and tenant policies.

## Test locally

From a checkout, use `cargo build --locked` for a debug helper or
`task package` for the menu app with its bundled helper.
See [CI and local verification](../../CI-PLAN.md) for the release criteria
and the [release guide](../../RELEASE-PLAN.md) for packaging.

The [offline suite](../../Taskfile.yml) uses synthetic data and
temporary profiles. It tests HTTP clients on loopback, checks the
owner channel and simulates Teams at the browser transport boundary. It also
checks that the server dependency tree stays independent of the desktop,
Axum and calendar integrations. Run it from a checkout with Task 3.48+,
a native `aarch64-apple-darwin` Rust toolchain including rustfmt, cached Cargo
dependencies, Node.js 22 and Python 3.11.4+.

```sh
task test
task test TAG=nightly
```

To run just the approval, delivery and recovery cases, use the following tests.

```sh
cargo test --offline --locked -p teams-mcp --lib browser_session::changes::
cargo test --offline --locked -p teams-mcp --lib manager::journal::
cargo test --offline --locked -p teams-mcp --lib browser_session::on_demand::
```

### Optional Teams Web read check

The [interactive check](../../scripts/check-teams-mcp-reads.py) requires a test
account approved for all-chat and all-channel search. It uses a fresh temporary
profile. Sign in only in the Microsoft window. Microsoft receives the search
term `test`. The script checks two modes, a continuation when available and
two short waits scoped to `48:notes`. It grants no writes, never changes read
state and prints only status codes and timings. Use the matching packaged
app. Follow the prompts to grant read access and remove the connection in
the menu for the temporary profile.

```sh
python3 scripts/check-teams-mcp-reads.py --live "/Applications/Teams MCP.app/Contents/MacOS/teams-mcp"
```

To check the private saved list, chat and channel pins and a thread
preference, use the separate mode below. This requires approval to read
the saved list as well as all chats and channels. It skips search and event
waits and reports when the first pages lack an eligible conversation or post.

```sh
python3 scripts/check-teams-mcp-reads.py --live --collections "/Applications/Teams MCP.app/Contents/MacOS/teams-mcp"
```
