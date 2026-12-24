# teams-mcp

The standalone server reads Teams data on demand and supports
[owner-reviewed writes](#review-a-write) for a work or school account. All access
starts disabled. You can try the [offline demo](#run-the-demo) without signing in.

The server requires **macOS on Apple Silicon** (`aarch64-apple-darwin`).
Open the DMG and drag the app into Applications. For the commands below,
put `/Applications/Teams MCP.app/Contents/MacOS` on your PATH or use the
full path to the bundled `teams-mcp` executable.
The browser profile is separate from the desktop app and from your normal browser.

For stdio, the MCP client runs `teams-mcp stdio`. It waits silently for one JSON-RPC message per
line on stdin, reserves stdout for the protocol and sends diagnostics to stderr.
The input limit is 24 MiB per line. Closing stdin stops the server and its
browser. No desktop app, background service or HTTP listener is required.

## Connect a work or school account

Only use an account and device where your organization permits this integration.
The server uses Teams Web in a dedicated browser profile. It needs no separate
Entra application registration. The organization can still restrict sign-in,
session lifetime or individual operations.

Each installation supports one Teams account and one active transport.
Different Macs keep their own sign-in and grants. On one Mac, all connected
clients of one installation share the same session and grants.

**Teams MCP Nightly.app** uses a separate session, grants, operation
journal and HTTP token. It can run alongside **Teams MCP.app**.
Use the menu and CLI from the same app. Updating nightly keeps its own data.

1. Choose [Streamable HTTP](#streamable-http) for a URL and Bearer token,
   or configure one local **stdio** client as shown below.
   In clients supporting `mcpServers`, replace the command below with the
   absolute path to the binary or use **Copy JSON** from the [menu](#menu-bar).

   ```json
   {
     "mcpServers": {
       "teams": {
         "command": "/absolute/path/to/teams-mcp",
         "args": ["stdio"]
       }
     }
   }
   ```

2. Connect the client. `session_status` works offline and initially reports
   `login_required`. In a terminal under the same OS user, run the following
   command to grant access to your own notes only.

   ```sh
   teams-mcp login --allow-chat 48:notes
   ```

   The first login defaults to Chrome. For Chromium, Edge or Brave, add
   `--browser chromium`, `--browser edge` or `--browser brave` to this command.
   The server looks for the selected app in `/Applications` and then
   `~/Applications`. The server remembers the browser.

   Complete sign-in and any MFA in the browser within five minutes. Keep the
   window open until the command reports success. Never provide a password,
   authentication code, cookie or Microsoft access token to the MCP client.

3. Refresh the client's tool list if it did not pick up the change. Try
   `read_messages` with `{"conversation_id":"48:notes","limit":1}`. This works
   even when your notes are absent from the first page of `list_chats`.

When the server is running, the terminal command uses a private, same-user
connection to it. The server minimizes the browser window after sign-in,
keeping the same browser session until the server stops. You can also run `login`
before connecting the client. That closes the browser after verification.
If the session survives closing, the first permitted online request resumes it
silently. Otherwise run `login` again with the client connected.

## Streamable HTTP

Open **MCP Server → Client Setup → Streamable HTTP**. If a server is
active, choose **Stop Server** to change transport or port. Enter a port
from 1 through 65535, choose **Start HTTP** and keep the menu app running.
Use **Copy URL** to fill the server URL and **Copy Token** to fill the
Bearer token field. The eye button reveals the token on demand.
For clients with custom headers, use `Authorization: Bearer <token>`.
Replace `<token>` with the copied value. Never put the token in the URL or
a chat prompt.

For a CLI-only setup, start the server in a terminal.

```sh
teams-mcp http --port 40615
```

The default endpoint is `http://127.0.0.1:40615/mcp` for numbered releases
and `http://127.0.0.1:40616/mcp` for nightly. Omitting `--port`
reuses the saved port. If you see `http_port_in_use`, choose another port.
A failed bind leaves the previous setting intact. In a second terminal,
run `teams-mcp http-token | pbcopy` to copy the token without printing it on
screen. The first HTTP start or token request creates a random 256-bit token.
The server stores it with the port in the private file `p-work.http.json`
(mode 0600). The `status` command can report `http_port` but never the token.

Connect only trusted clients on this Mac. The server checks the Host and
Origin and requires the token on every request to `/mcp`. A local GET of
`/healthz` returns only `ok` without credentials. Each MCP request can carry
up to 24 MiB. All HTTP clients share the account, conversation grants, pending
reviews and temporary review exceptions. Closing a client leaves the HTTP
server running. Use **Stop Server**, `teams-mcp stop` or Ctrl-C in the
foreground server terminal to end the session.

**Regenerate… → Replace Token** or `teams-mcp http-token --regenerate | pbcopy`
disconnects every HTTP client, expires pending reviews and ends temporary
exceptions. Update each client with the new token. An operation already
submitted to Teams may still finish. Stopping and restarting keeps the token.
Local logout stops HTTP and deletes the token and saved port.

## Upgrading from named profiles

Stop the old connections and quit the old menu before upgrading both the app
and CLI. The only session the server uses is the previous `work` session. Its
browser data, settings, grants and operation journal stay in place. If you
never used `work`, the server starts signed out. Files for other names stay
on disk. The server never scans, combines, migrates or deletes them.

Remove `--profile` and its value from client arguments and owner commands.
Old commands fail before taking any action. Only reconnect clients that should
have access to this account and its existing grants. To switch accounts, first
finish any pending writes, then [log out locally](#change-access-or-log-out)
and sign in again. Local logout deletes the current session and its journal.

`teams-mcp status` now returns a single JSON object, for example
`{"server":"inactive","state":"login_required"}`. The MCP tool
`session_status` no longer includes a `profile` field.

## Menu bar

On macOS 14 or later, move `Teams MCP.app` to Applications and open it.
Click the speech bubbles in the menu bar. The panel uses English.
Microsoft controls the language of its sign-in page. The app has no Dock window or chat
history. The offline demo runs independently.

Open **MCP Server → Client Setup** to see the connection settings, even when
the server is inactive. For stdio, use **Copy Path** for the client's command field and
enter `stdio` as the only argument. **Copy JSON** includes the full path to
the executable in this app. If you have other servers configured, add just
the `teams` or `teams-nightly` entry to your existing `mcpServers` object. Copy the path again if
you move the app. Call `session_status` from your client to test the connection.

Choose **Start Server** to start a local server before connecting a client.
Keep the usual `stdio` argument in your client. Use the bundled executable at
`/Applications/Teams MCP.app/Contents/MacOS/teams-mcp` or update your separate
CLI alongside the app. An older `teams-mcp` executable will report
`profile_in_use`. Without a waiting server, the client starts one as usual.

| Control | Effect |
|---|---|
| MCP Server | Active means the server answered on its private local socket. It can be active before a client completes the MCP handshake. |
| Client Setup | Choose stdio or Streamable HTTP. Copy the command, JSON configuration or HTTP connection details. |
| Start HTTP | Listen on the selected loopback port until stopped. |
| Stop Server | Disconnect clients and close the managed browser without signing out. |
| Start Server | Wait for one local stdio client without contacting Microsoft. Disconnecting the client stops the server. |
| Microsoft Teams | Shows the last known session state and verification time when available. |
| Permissions | Set read access and a sending mode for all MCP clients. |
| Message Approvals | Inspect the oldest pending message, post or reply while the server is active. |
| Refresh | Read local status again. The panel takes a snapshot before opening and stays unchanged until you act. |
| Check Session | Verify the account and organization with Microsoft on demand. When the server is inactive, the check briefly runs the isolated browser in headless mode. |
| Sign In… | Open Microsoft sign-in in the browser. The first sign-in uses Chrome by default and grants no conversation access. Reauthentication keeps existing grants. |
| Quit Teams MCP | Stop the server, close its managed browser and quit the menu. The AI client may restart the server. Clicking outside the panel simply hides it. |

The last verification time belongs to the saved account and organization.
A failed check clears the saved timestamp. While running, the server can
still show when verification last succeeded. **Check Session** shows the
immediate result even when the server is stopped. A later local snapshot
of a saved sign-in starts at `unverified` until the next online check.
A confirmed account mismatch remains blocked across restarts.

Stopping preserves the saved session, stored grants and the operation journal.
Temporary grants and pending reviews end with the process. Microsoft may
require another sign-in after the browser closes. Let writes finish before
quitting. After an interrupted write, check its operation status before retrying.

The terminal equivalents are `teams-mcp status` (local JSON), `teams-mcp verify`,
`teams-mcp login` and `teams-mcp stop`. These commands run outside the MCP tool
list. Normal status includes only the pending message count. The panel fetches
message content and recipient details when you open **Message Approvals**.

### Menu permissions

After signing in, open **Permissions**. The settings apply to every local MCP
client, including all clients with the HTTP token. You can edit them while the
server is running or stopped. Opening Permissions reads local settings only.

- **Teams chats** covers private, group and meeting chats, including notes.
  **Teams channels** covers every thread in the allowed channels.
- **Activity** and **Saved messages** follow those conversation limits.
  An existing CLI grant for general Activity alerts is shown separately.
- With the server running, choose **Selected** or **Edit** to browse the Teams
  directory. Search loaded names, team names and IDs, or paste a Teams chat,
  channel or message link to find its conversation. **Load More** fetches
  another page. Browsing leaves client access unchanged.
- Choose up to 100 chats and 100 channels. **Selected only** includes choices
  made in the CLI. Unresolved names appear as IDs, including while the server
  is stopped. A message link selects the entire conversation once checked.
- Choose **Done** to return to the draft, then **Save Changes** to apply it.
  Clear the last checkbox and choose **Turn Off** to revoke access. **All**
  or **Off** replaces the selection on save. Losing read access removes
  dependent grants.

**Send messages** applies to messages, channel posts and replies in the chats
and channels clients can read. Set read access first, then choose a mode.

| Mode | Effect |
|---|---|
| **Off** (default) | Clients cannot send messages, posts or replies. |
| **Require approval** | Review each proposal in [Message Approvals](#review-a-write) or with `teams-mcp review`. It expires after ten minutes. |
| **Send without review** | Choose **Enable Direct Sending** to let every client send immediately. |

If individual send rules already exist, **Keep existing CLI rules** preserves
them. Selecting any of the three modes replaces those rules. Other operations
such as editing, deleting, forwarding, uploading and scheduling have separate
grants.

Choose **Save Changes** for other edits. Changes expire pending reviews and
temporary review exceptions. A write already submitted to Teams may finish.
The server updates its tools immediately. Refresh the client's tool list or
reconnect if it still shows old tools.

Your choice persists across restarts. A chat or channel scope change in the
menu or CLI resets the sending mode to **Off** unless you select a mode for
the new scope in the same save. Setting an individual CLI send rule switches
back to conversation-specific grants. `teams-mcp policy --deny-all` disables
sending. The MCP tool `session_status` reports `send_mode` as `off`, `review`,
`direct` or `custom` (individual grants). The older `direct_send` flag remains
true only for `direct`.

The local owner command `teams-mcp permissions` reports the same categories
and a revision. The helper supplies `--revision` and only the changed flags
when saving. The `--send` flag accepts `off`, `review` or `direct`.
A different account or changed settings invalidate the old
revision. Reload permissions before retrying. MCP clients have no permissions
management tool.

## Live tools

The owner grants chat, channel, Activity and private saved-list access
separately. With all four enabled the client can discover 22 read-only tools.
Directory, file, draft and write grants expand that list to a maximum of 50. Startup, discovery and `session_status`
stay local. An online read verifies the account and organization before the
server releases results. Reading a page sends no read acknowledgement.

| Tool | Example arguments | Result |
|---|---|---|
| `session_status` | `{}` | Local state, time of last verification, browser, access and latest error code |
| `get_me` | `{}` | Account and home organization verified online |
| `list_chats` | `{"limit":10,"unread_only":true}` | Permitted chats, including older pages beyond the first 200 |
| `list_teams` | `{"query":"Platform"}` | Teams containing at least one permitted channel |
| `list_channels` | `{"team_id":"team"}` | Channels, team IDs and membership types |
| `get_conversation` | `{"conversation_id":"48:notes","include_members":true}` | Conversation metadata and optionally up to 200 members |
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
| `login_required` | Sign in from the menu or run `teams-mcp login`. |
| `authenticating` | The owner is signing in. Wait for sign-in to finish. |
| `ready` | The bound account and home organization were verified. |
| `degraded` | A Teams feature timed out or suffered an outage after verification. Other features remain available. |
| `offline` | Verification could not finish, the browser or tab closed, or silent startup timed out. Retry verification when available. |
| `identity_unverified` | Teams replied without establishing one account and home organization. Retry verification. |
| `identity_mismatch` | The verified account or organization changed. Grants are revoked. Log out locally before signing in again. |

Authorized online requests and **Check Session** can silently resume a
saved sign-in. Only one attempt runs at a time. Identical concurrent reads
can share it. A different waiting read checks access again and may start
its own attempt after a recoverable failure. Cancelling the last waiter
closes an unverified browser. There is no background recovery.

A live tool error includes a `code` and a boolean `session_lost`. For example,
`{"code":"offline","session_lost":true}` reports a 503 during identity
verification. A 503 fetching history after verification returns the same
code with `session_lost: false`. The flag belongs to that call even if
another request has already restored the session. A final 429 returns
`rate_limited` and ends the session only during verification.
`sender_name_unavailable` blocks only writes requiring a sender name.

Session loss stops event waits, clears readable pages and cursors, ends
temporary review exceptions and expires unsent operations. Recoverable
failures retain the profile, persistent grants and operation journal.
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

For a read-only check, grant `scheduled-read` on an already readable chat or
channel. Use `schedule` to allow both reading and managing that conversation's
scheduled messages. Every change goes through normal review by default.

```sh
teams-mcp policy --conversation '19:example@thread.tacv2' --allow schedule
```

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
- A temporary review exception covers only schedules due within the window.
  Later deliveries require review. For an unknown result use `get_operation`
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

First allow the conversation. Grant only the operations you need, for example
with your own notes as the destination.

```sh
teams-mcp policy --conversation 48:notes --allow forward,upload,download
```

`forward_messages` requires read access to the source and `forward` on
the destination. Supply one to five distinct IDs. Use `source_thread_root_id`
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

Enable the private saved list separately. It starts disabled even when
all conversations are allowed. The command keeps your existing chat and
channel selection.

```sh
teams-mcp access --allow-saved
```

Check `session_status.saved_access`. Use `--deny-saved` to revoke this read
permission. Microsoft may return a page of the account's entire saved list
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

Activity is off by default.
After granting access to the relevant chats or channels, enable Activity for
that scope with the following command.

```sh
teams-mcp access --allow-activity
```

Use `--allow-general-activity` instead to also allow unlinked app, team and
call alerts. Use `--deny-activity` to revoke both modes. These options work
with `login` and `access`. They leave existing conversation grants intact.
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
The last completion, cancellation or EOF closes the listener. Check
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

## Review a write

Sign in with the read grant for your own notes as above. From the same OS
account, enable sending to those notes. No other write is enabled by this command.

```sh
teams-mcp policy --conversation 48:notes --allow send
```

With the client connected, ask it to call `write_message`. This sample request
will send a real note if you approve it on a live account.

```json
{
  "conversation_id": "48:notes",
  "text": "My test note",
  "idempotency_key": "notes-example-001"
}
```

The result contains `pending_review`, an `operation_id` and a deadline. Keep
the MCP process running.

In the macOS menu, choose **Message Approvals**. The count updates when you
open or refresh the panel. This view shows the oldest pending message, post
or reply, including proposals made under individual CLI send grants. The
icon next to the recipient distinguishes a person, group or channel. Channel
names include the team. The preview shows the outgoing message, including
any subject and first-frame image thumbnails. Use **Show more** to read a
long message and **Show less** to collapse it.

Choose **Approve** to send the message or **Decline** to discard it.
Press Escape or close the panel to leave the proposal pending.
After a decision, read the result before
choosing **Next Message**. If delivery is uncertain, check Teams and the
operation status before trying again.

For any type of write, you can also run the following command in your own
interactive terminal.

```sh
teams-mcp review
```

Check the account, recipients, conversation, thread, proposed text and files.
The terminal shows the oldest pending proposal. For images it displays a small
first-frame preview using terminal colors and a SHA-256 digest. The preview
cannot establish what happens later in an animation. Treat all displayed data
as untrusted. Type `approve` followed by a space and the exact operation ID, or
type `reject`. Enter leaves the proposal pending. Each approval covers one
request for up to ten minutes. A changed roster, target or version prevents
dispatch. The server checks again just before writing. There can still be a
race if Teams changes after that check.

Use `get_operation` with `{"operation_id":"<returned ID>"}` to check the outcome.
Reusing a key with identical arguments returns the existing operation. Different
arguments give `idempotency_conflict`. Use a fresh key for a new intent.

Revoking an unsent operation invalidates its approval immediately, even if
the journal cannot record the change. If you still have access, `get_operation`
and identical retries return `journal_unavailable` until recovery succeeds.
Either call then returns the original operation as `expired` without a restart
or a Teams write.

| State or flag | What to do |
|---|---|
| `pending_review` | Review messages in the menu or any write in the terminal. MCP has no approval tool. |
| `queued` or `executing` | Wait for that operation. Cancelling an MCP reply may leave a submitted write in progress. |
| `succeeded` | Teams acknowledged the request, or the target was already in the requested state (`unchanged`). For a reply, `target_message_id` identifies the original and `message_id` identifies the new reply. |
| `cache_pending: true` | Teams acknowledged the write but a fresh read has yet to confirm it. Use `get_operation` to refresh before editing again. |
| `expired`, `rejected` or `failed` | Check the reason, grants and target before proposing another change. |
| `unknown` | Delivery may have happened. Never resend automatically. `get_operation` checks for the exact saved client ID and author in a recent Chat Service page where supported. Other uncertain writes may remain unknown. |

Proposals live in memory with a combined 48 MiB budget and a limit of 16.
Temporary review exceptions end on server shutdown, HTTP token rotation,
loss of the verified browser session or an access change. Unsent proposals expire without replay. The
server keeps acknowledged writes and marks interrupted deliveries `unknown`.
The local SQLite ledger stores target and receipt IDs, times, states
and hashes of keys and parameters. It excludes text, file contents, images
and credentials. Deduplication is
scoped to this installation, account and organization for seven days, ending at
`deduplicated_until` or earlier on logout. Old records are pruned on use.

### Choose permissions

For conversation grants, use `policy --conversation ID --allow NAME`.
The owner must first grant read access to that exact chat or channel or its
category. A comma-separated list enables several operations together. Each
conversation requires its own write grants unless the owner opts into
[a menu sending mode](#menu-permissions) for messages, posts and replies.
Removing read access also revokes dependent grants.

| CLI grant | Tools and scope |
|---|---|
| `send` | `write_message` for a chat, `post_to_channel` for a channel root, `reply_to_message` for a specific target |
| `forward` | `forward_messages` to this destination from a permitted source |
| `upload` | `upload_file` creates and posts one file to this chat or channel |
| `download` | `download_file` reads a message attachment. This read grant never enables writing or needs a review exception. |
| `react` | `add_reaction` and `remove_reaction` with `emoji` and a message address |
| `edit` | `edit_message` for your own simple message. Only a channel root can change `subject`. |
| `delete` and `restore` | `delete_message` soft-deletes your own message. `restore_message` requests recovery if Teams permits it. |
| `save` | `save_message` and `unsave_message` change the private saved list for one exact target. The `save` grant and `--allow-saved` are independent. |
| `pin` | `pin_message` and `unpin_message` change shared pins for everyone in a chat or channel. Only channel roots can be pinned in channels. |
| `follow` | `follow_thread` and `unfollow_thread` change your preference for a channel root. Pass `conversation_id` and `thread_root_id` at the top level. |
| `scheduled-read` | `list_scheduled` reads your private scheduled messages in this conversation. |
| `schedule` | `list_scheduled`, `schedule_message`, `update_scheduled` and `cancel_scheduled` in one conversation. Independent of `send`. |
| `channel-notifications` | `set_channel_notifications` changes the signed-in user's notification preferences for this channel. |
| `read-state` | `mark_read` for that conversation and `mark_unread` for chats, optionally from a given `message_id` |
| `notification` | `mark_notification_read` for one Activity ID with its conversation grant. Requires Activity access. Unlinked notices require general Activity and a separate grant without `--conversation`. |
| `people` | `search_people` by `query`, up to ten directory candidates. Omit `--conversation`. |
| `create-chat` | `create_chat` with explicit `user_ids` excluding yourself and an optional group topic. Omit `--conversation`. Reuses an existing direct chat where possible. Existing access rules still apply. |

Every write needs an `idempotency_key`. For replies, edits, deletions,
restores, saves and pins, put the address in `target`. Reactions and image reads take address fields at the
top level. Use `conversation_id` and `message_id`. For channels also include
`thread_root_id`, equal to `message_id` when targeting the root itself.
An unavailable quote fails the request. A reply never becomes a new post.

To save a personal note, first grant `teams-mcp policy
--conversation 48:notes --allow save`. Call `save_message` with the actual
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

To suspend per-request review for an already granted conversation operation
in the current process, specify 1 to 480 minutes. The next command would
let any connected client send to your notes for 15 minutes without prompting.

```sh
teams-mcp policy --conversation 48:notes --allow send --without-review --minutes 15
```

A new window replaces the earlier one. `--without-review --permanent` saves
the exception across restarts. Reissue `--allow send` without that flag to
restore mandatory review. To remove permissions, use one of the commands below.

```sh
teams-mcp policy --conversation 48:notes --deny send
teams-mcp policy --deny-all
```

`session_status` exposes grants and temporary exceptions. Owner commands are
outside MCP. A client with the owner's shell or filesystem access shares that
OS account's authority. Separate the client from the owner channel and local session data
if you rely on independent approval. Client-supplied names, session IDs and
requests for an exception have no effect on authorization.

### Change access or log out

An initial sign-in grants no access unless you specify permissions.
Each command replaces only the specified categories. Repeating `login` without
grant options preserves all of them.
For a selection, repeat `--allow-chat ID` or `--allow-channel ID` up to 100
times per category. Replace the sample channel ID below with a real one.

```sh
teams-mcp access --allow-chat 48:notes
teams-mcp access --allow-channel '19:example@thread.tacv2'
teams-mcp access --deny-channels
teams-mcp access --deny-chats
```

`--allow-all-chats` covers supported private, group and meeting chats.
`--allow-all-channels` grants all supported channels visible to the account.
Use these options only if the MCP client should see that full scope.
Use [Permissions](#menu-permissions) or the terminal to select conversations.
Use the terminal to log out. Other programs running as your OS user share that trust boundary.

```sh
teams-mcp logout --confirm
```

Logout revokes permissions, stops the browser and removes the local settings,
operation ledger and browser data. It leaves an empty lock file. Microsoft
sessions in other apps are unaffected. If cleanup is interrupted, the next
start retries it before allowing access.

### Session and troubleshooting

- Each stdio client starts its own process. A second server or stdio client gets
  `profile_in_use`. Disconnect the first client and wait for its process to
  exit. If your client reconnects automatically, disable its connection first.
  You can then use `teams-mcp stop` without signing out.
- Chrome is the default. Select an installed browser at first login with
  `--browser chrome`, `chromium`, `edge` or `brave`. The server remembers
  your choice. There is no automatic switch to another browser, account or
  API. Firefox and guest organizations are outside this stage.
- Teams MCP does not need macOS App Management permission. It starts Google
  Chrome without the temporary app copy that can trigger a system warning.
  If a Chrome update interrupts the managed session, restart the server
  and choose **Check Session**.
- The default directory is `~/Library/Application Support/RustyTeamsMcp`
  or `~/Library/Application Support/RustyTeamsMcpNightly` for nightly.
  If your installation overrides `TEAMS_MCP_HOME`, use the same private,
  absolute data directory for the client, menu and terminal. Finder does not
  inherit shell settings. Only the owner may access this directory. The browser
  can store session and Teams Web data. Local settings include account,
  organization and allowed chat and channel IDs.
- Startup, tool discovery and `session_status` stay local. The server fetches
  pages on demand with no scheduled synchronization or persistent message
  database. The Teams Web page can still generate its own network traffic.
  The MCP client receives tool results and may retain them.
- `unverified` means a saved session awaits its first online check.
  `browser_closed` indicates a lost browser connection. `browser_tab_unavailable`
  means the server could not find the Teams tab. Keep the sign-in window open
  through MFA and wait for confirmation in the terminal.
  For `login_required`, run the suggested command. If Teams may have received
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

On 2026-12-16, an authorized test in Chrome on macOS verified the server
over stdio. The signed-in account permitted reading chats, channels and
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
2.40 seconds over stdio. These are individual observations. Both short waits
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

## Run the demo

Each process uses a fresh in-memory store with synthetic conversations. It
starts no browser and makes no requests to Microsoft.

```sh
teams-mcp stdio --demo
```

For clients that support `mcpServers`, replace the command with the absolute
path to the executable. The client starts the process itself.

```json
{
  "mcpServers": {
    "teams-demo": {
      "command": "/absolute/path/to/teams-mcp",
      "args": ["stdio", "--demo"]
    }
  }
}
```

### Try the six read-only demo tools

| Tool | Example arguments | Expected result |
|---|---|---|
| `list_chats` | `{}` | A private chat with Ada Example and the Planning group |
| `list_channels` | `{}` | The General channel in Platform |
| `read_messages` | `{"conversation_id":"19:channel@thread.tacv2","thread_root_id":"t1"}` | The Release planning post and its reply |
| `recent_messages` | `{"limit":2}` | The newest two messages and a cursor for the next page |
| `search_messages` | `{"query":"budget"}` | Two hits in the allowed conversations |
| `get_image` | `{"conversation_id":"19:alpha@thread.v2","message_id":"m5","image_id":"0-1a2b3c4d"}` | An embedded PNG and its metadata |

Use the chat or channel ID alone with `read_messages` for conversation history.
Use the returned `next_cursor` as `cursor` on the next `recent_messages` call.
Write tools are unavailable even when called directly by name.

## Test locally

From a checkout, use `cargo build --locked` for a debug binary or
`cargo install --locked --path crates/teams-mcp` to install the executable.
See [CI and local verification](../../CI-PLAN.md) for the release criteria
and the [release guide](../../RELEASE-PLAN.md) for packaging.

The [offline suite](../../Taskfile.yml) uses synthetic data and
temporary profiles. It tests stdio over pipes and HTTP on loopback, checks the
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
cargo test --offline --locked -p teams-mcp --test on_demand
```

### Optional Teams Web read check

The [interactive check](../../scripts/check-teams-mcp-reads.py) requires a test
account approved for all-chat and all-channel search. It uses a fresh temporary
profile. Sign in only in the Microsoft window. Microsoft receives the search
term `test`. The script checks two modes, a continuation when available and
two short waits scoped to `48:notes`. It grants no writes, never changes read
state and prints only status codes and timings. It logs out on exit.

```sh
cargo build --locked --release
python3 scripts/check-teams-mcp-reads.py --live target/release/teams-mcp
```

To check the private saved list, chat and channel pins and a thread
preference, use the separate mode below. This requires approval to read
the saved list as well as all chats and channels. It skips search and event
waits and reports when the first pages lack an eligible conversation or post.

```sh
python3 scripts/check-teams-mcp-reads.py --live --collections target/release/teams-mcp
```

To choose a browser explicitly, add the `--browser` option, for example
`--browser chrome`.
