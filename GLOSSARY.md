# Teams MCP

The server gives local clients access to one work or school account. The
same terms apply in the macOS menu and the MCP tools.

## Language

### Identity and access

- **Owner** — The local user who controls sign-in, permissions and write decisions through the macOS menu. Avoid “team owner” for this role.
- **MCP client** — An application that calls the server's tools. A client can request a write but cannot grant itself access or approve a write through MCP.
- **Teams session** — The isolated Teams Web sign-in for one account and organization. All connected **MCP clients** share it.
- **Profile** — The installation's private local data for the **Teams session**, including browser data, settings, grants and the **operation journal**. It survives server stops and app restarts until the **owner** confirms **Remove connection…**.
- **Saved sign-in** — Sign-in information retained in the **profile** for the same account and home organization. It can support a **silent resume** but cannot establish a **verified session** on its own.
- **Silent resume** — Restoring a **Teams session** from its **profile** by verifying the same account and home organization without asking the **owner** to sign in again.
- **MCP session** — A protocol session between an **MCP client** and the server. Several independent MCP sessions can share one **Teams session** and the same **grants**.
- **Conversation scope** — The chats and channels the **owner** lets clients read. Each category can include none, a selection or all available conversations.
- **Grant** — Permission from the **owner** to read data or perform a particular action within its scope. A grant can cover many requests, each of which may still require **approval**.
- **Sending scope** — The readable chats and channels where clients may publish. Forwarding, posting files and creating or updating scheduled messages each need an additional grant at the destination.
- **Write policy** — Whether the requested action is supported for the destination and how the **owner**'s current **grants** and **review exceptions** apply to a new request. A supported action can be blocked, require individual **approval** or proceed directly.
- **Sending policy** — The default **write policy** for a new chat message, channel post or reply in a readable **conversation**. A reply can have a different policy from a new message in the same conversation.
- **Verified session** — A running session that has checked the account and home organization and is ready or operating with limited features. A saved timestamp alone cannot unlock settings.
- **Server startup preference** — The **owner**'s saved choice to start the server after Teams verification on each app launch or to leave it stopped. The preference can be on while the server is still waiting for a **verified session**.
- **HTTP settings** — The local port, client token and **server startup preference** for one installation. The **owner** can reset them while keeping the **Teams session**, **grants** and **operation journal**.
- **Saved port** — The local port in an installation's **HTTP settings**. It can differ from the **attempted port** and from the number the **owner** is editing.
- **Attempted port** — The port the server most recently tried to listen on. A failed start leaves the **saved port** unchanged.
- **Unsubmitted port edit** — A change the **owner** has made to the port field in **Client Setup** and has yet to try with **Start Server** or **Retry**. The field can be empty or contain an incomplete number.
- **Readiness** — Teams MCP is ready when the MCP server is running and the **Teams session** is verified. The **owner** can have a **verified session** while the server is stopped.

### Conversations and activity

- **Conversation** — A Teams chat or channel. Personal notes and meeting chats count as chats.
- **Thread** — A channel post and the replies belonging to it. A channel can contain many threads.
- **Thread root** — The post that starts a **thread**. A reply has its own message ID and belongs to the original root, even when it quotes another reply.
- **Message address** — The **conversation** and message ID, plus the **thread root** for a channel message. When addressing the root itself, the two message IDs coincide.
- **Activity** — The signed-in user's notification feed. Access to conversation alerts follows the **conversation scope**, while general alerts require a separate opt-in.
- **Read horizon** — The point through which Teams considers a conversation read for a participant. Fetching messages leaves it unchanged.
- **Unread bookmark** — A personal marker that flags a chat as unread, optionally from a specific message. It can coexist with a later **read horizon**.
- **Saved message** — A private reference to a message in the signed-in user's saved list. Reading the list and changing it require separate permissions.
- **Pin** — A message highlighted for other participants in a **conversation**. In channels only a **thread root** can be pinned.
- **Thread follow** — The signed-in user's notification preference for a single **thread**, independent of the channel's notification settings.

### Writes and delivery

- **Operation** — One requested change in Teams, tracked under a single operation ID from request through outcome. An operation can involve several steps.
- **Proposal** — The action, destination and content presented to the **owner** for one decision, including any recipients the action explicitly names. A single **approval** covers all the steps shown together for that **operation**.
- **Preview** — The details of one **proposal** that the **owner** inspects before approving or declining it. A summary in the **review queue** helps the owner choose which preview to open.
- **Pending review** (`pending_review`) — The state of an **operation** awaiting the **owner**'s decision before it can proceed. Closing the preview or ending the requesting client's **MCP session** leaves the **proposal** and its **review deadline** unchanged.
- **Review queue** — The **proposals** awaiting the **owner**'s decision across all **MCP clients**, listed in order of arrival. The owner can decide on any proposal, which then leaves the queue even if delivery is still in progress.
- **Review decision** — The **owner**'s choice to approve or decline one **proposal**. An approved **operation** can still fail, expire or have an **unknown outcome**.
- **Approval** — The **owner**'s one-use consent to a particular **proposal**. The target and permissions must still be valid at dispatch.
- **Explicit request for review** — The user's instruction to require the **owner**'s **approval** for one chat message, channel post or reply even when its **action group** has a **review exception**. The request leaves the **sending policy** and **grants** unchanged.
- **Review feedback** — An optional private comment from the **owner** to the requesting assistant about a **review decision**. It stays out of the Teams conversation and carries no **grant** or **approval**.
- **Feedback key** — A private reference that lets the requesting assistant retrieve **review feedback** for one **operation** while it still has access. It cannot authorize a change or approve a **proposal**.
- **Feedback receipt** — The requesting assistant's explicit acknowledgement that it received the **review feedback** for one **operation**. It says nothing about delivery in Teams or whether the assistant acted on the comment.
- **Follow-up operation** — A new **operation** requested in response to **review feedback**, such as a shorter reply after a decline or a pin after a successful post. It has its own permission and **approval** requirements.
- **Queued** (`queued`) — An **operation** awaiting execution after **approval** or under a **review exception**. It can still expire before it starts.
- **Review deadline** — The time before which the **owner** must approve or decline a **proposal**. A proposal still awaiting a decision at that time expires.
- **Dispatch deadline** — The time before which a **queued** operation must start. A timely **approval** can allow a start after the **review deadline**.
- **Confirmation deadline** — The time when the assistant stops actively waiting for a verified outcome of an **operation**. The operation can continue and the assistant can check its outcome later using the same operation ID.
- **Action group** — One or more actions that share a single review choice. Creating, updating and cancelling a **scheduled message** belong to the same group even though cancellation has different access requirements.
- **Review exception** — The verified **owner**'s standing choice to skip individual **approval** for an **action group** across all **MCP clients** sharing a **profile**. Each action still requires its usual **grants**.
- **Inactive review exception** — A saved **review exception** for which the **profile** currently lacks the **grants** to perform any action in the group.
- **Global review exception** — The former choice to skip individual **approval** for all permitted writes. [Upgrading](crates/teams-mcp/README.md#upgrading-permissions) converts it to the original 18 **action groups**.
- **Idempotency key** — A client-supplied identifier for one intended write. During the deduplication period, identical retries refer to the same **operation** and different arguments with that key conflict.
- **Operation journal** — The local record of recent write attempts, targets, **review decisions** and outcomes used to recognize retries across restarts. It excludes **review feedback**, message bodies, attachments and credentials.
- **Unknown outcome** (`unknown`) — The server cannot tell whether Teams applied some or all of an **operation**. Check the existing operation before considering another write and never resend automatically.
- **Cache pending** (`cache_pending`) — A flag indicating that Teams acknowledged a write and a fresh read has yet to confirm it. The write's outcome is known.
- **Scheduled message** — A private draft accepted by Teams for later delivery. Acceptance confirms the schedule, while delivery can happen after the local server stops.

### Pull requests

- **Required CI** — The combined result of the portable code checks for a revision. **Native verification** covers the Mac separately.
- **PR validation** — The check that a pull request's description contains the information required for review. Editing the description can change this result while **Required CI** stays the same.
- **Closing reference** (`Resolves #123`) — A line in a commit message that tells GitHub to close the issue when the commit reaches the default branch.

### Release verification

- **Nightly** — A public experimental release built on demand, with at most one release per commit. Nightly builds share their own **profile**, separate from numbered releases.
- **Native verification** — A check of the server and menu app together on a Mac with Apple Silicon. A passing result applies to the revision tested.
- **Verified package** — The downloadable disk image whose copy of Teams MCP passed checks on Apple Silicon. Its checksum identifies the exact file that was tested.
- **Changelog base** — The most recent published Teams MCP version in the selected commit's history with a tag of the form `vX.Y.Z`. This includes 0.x versions marked as pre-releases and excludes release candidates and **nightlies**.
