//! Simulate only the browser boundary. Session, Graph, chat service, message
//! conversion, local profile and concurrency all run as in the actual server.
mod activity;
mod changes;
mod events;
mod history;
mod menu;
mod on_demand;
mod search;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::Access;
use serde_json::{Value, json};
use session::{App, BoxFuture, Diagnosis, OpenedTab, TabChannel, Transport};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::error::{Failure, Result};
use crate::manager::Manager;
use crate::profile::{OwnerCommand, Profile};
use crate::requests::{History, List, Read};
use crate::web::Host;

// Existing endpoint fixtures assert the sanitized code. Router tests also
// check the per-call session_lost field.
impl Manager {
    async fn read(self: &Arc<Self>, input: Read) -> Result<Value> {
        self.call_read(input).await.map_err(|error| error.code)
    }

    async fn wait(self: &Arc<Self>, input: crate::manager::WaitForEvent) -> Result<Value> {
        self.call_wait(input).await.map_err(|error| error.code)
    }

    async fn submit(self: &Arc<Self>, action: crate::operations::Intent) -> Result<Value> {
        self.call_submit(action).await.map_err(|error| error.code)
    }

    async fn operation(self: &Arc<Self>, id: &str) -> Result<Value> {
        self.call_operation(id, None, None)
            .await
            .map_err(|error| error.code)
    }

    async fn extra_read(
        self: &Arc<Self>,
        query: Option<String>,
        image: Option<crate::operations::Image>,
    ) -> Result<Value> {
        match (query, image) {
            (Some(q), None) => self.read(Read::People(q)).await,
            (None, Some(image)) => self.read(Read::Image(image)).await,
            _ => Err(Failure::InvalidRequest),
        }
    }
}

const CHAT: &str = "19:alpha@thread.v2";
const OTHER: &str = "19:other@thread.v2";

#[derive(Default)]
struct Script {
    launches: Vec<bool>,
    hidden: usize,
    stopped: usize,
    starts: usize,
    takes: usize,
    stops: usize,
    batches: std::collections::VecDeque<Value>,
    calls: Vec<String>,
    parallel_reads: Vec<usize>,
    search_pages: Vec<Value>,
    idle: Vec<bool>,
    waiting: bool,
    loading: bool,
    closed: bool,
    redirect: bool,
    changed_tenant: bool,
    changed_user: bool,
    switch_during_read: bool,
    hold_identity: Option<Arc<Notify>>,
    hold_freeze: Option<Arc<Notify>>,
    hold_upload: Option<Arc<Notify>>,
    hold_search: Option<Arc<Notify>>,
    hold_message: Option<Arc<Notify>>,
    hold_target: Option<Arc<Notify>>,
    after_message: Option<Box<dyn FnOnce() + Send>>,
    hold_send: Option<Arc<Notify>>,
    status: Option<u16>,
    answers: std::collections::VecDeque<(String, u16, Value)>,
    service: Option<changes::Service>,
}

impl Script {
    fn evaluate(&mut self, expression: &str) -> Value {
        if expression.contains("regionGtms.calling_trouterUrl") {
            return json!({});
        }
        if expression.contains("window.__chatsvcObserver.ensure(") {
            assert!(expression.contains("const LISTEN_ONLY = true;"));
            assert!(expression.contains("const RINGABLE = false;"));
            assert!(expression.contains("const FORWARD_CALLBACKS = false;"));
            self.starts += 1;
            return json!("connecting");
        }
        if expression.contains("window.__chatsvcObserver.takeChanges()") {
            self.takes += 1;
            return self.batches.pop_front().unwrap_or_else(|| json!([]));
        }
        if expression.contains("window.__chatsvcObserver.stop()") {
            self.stops += 1;
            return json!({"unregistered":200});
        }
        if expression.contains("freshResources") {
            if self.loading {
                return json!({"freshResources":[]});
            }
            if self.waiting {
                return json!({"asksForSignIn":true});
            }
            return json!({"freshResources":[session::IC3]});
        }
        if expression.contains("sharingMode: 'Inline'") {
            self.service.as_mut().unwrap().uploads += 1;
            return json!({"status":201,"body":{"id":"fixture-png"}});
        }
        if let Some((_, rest)) = expression.split_once("\nconst args = ")
            && let Some((args, _)) = rest.split_once(";\n")
            && let Ok(request) = serde_json::from_str::<Value>(args)
            && request["url"]
                .as_str()
                .is_some_and(|url| url.contains("/api/csa/"))
        {
            return self.request(&request)["results"][0].take();
        }
        let start = expression.rfind(")({").unwrap() + 2;
        let payload: Value =
            serde_json::from_str(&expression[start..expression.len() - 1]).unwrap();
        let requests = payload["requests"].as_array().unwrap();
        if requests.len() == 1 {
            return self.request(&requests[0]);
        }
        assert!((2..=6).contains(&requests.len()));
        assert!(requests.iter().all(|request| request["method"] == "GET"));
        self.parallel_reads.push(requests.len());
        let results: Vec<_> = requests
            .iter()
            .map(|request| self.request(request)["results"][0].take())
            .collect();
        json!({"results": results})
    }

    fn request(&mut self, request: &Value) -> Value {
        let url = request["url"].as_str().unwrap();
        if let Some(service) = &mut self.service
            && let Some(reply) = service.handle(request)
        {
            self.calls.push(url.to_owned());
            return reply;
        }
        assert_eq!(
            request["method"],
            if url.ends_with("/searchservice/api/v2/query") {
                let mut body: Value =
                    serde_json::from_str(request["body"].as_str().unwrap()).unwrap();
                self.search_pages.push(body["EntityRequests"][0].take());
                "POST"
            } else {
                "GET"
            }
        );
        self.calls.push(url.to_owned());
        if self
            .answers
            .front()
            .is_some_and(|(path, _, _)| url.contains(path.as_str()))
        {
            let (_, status, body) = self.answers.pop_front().unwrap();
            return json!({"results":[{"status":status,"body":body,"retryAfter":"1"}]});
        }
        let user = if self.changed_user {
            "user-b"
        } else {
            "user-a"
        };
        let body = if url.starts_with("https://graph.microsoft.com/v1.0/me?") {
            json!({"id":user, "displayName":"Sample User"})
        } else if url.ends_with("/users/tenants") {
            let home = if self.changed_tenant {
                "tenant-b"
            } else {
                "tenant-a"
            };
            json!([{"tenantId":"guest", "tenantName":"Guest", "userType":"guest", "userId":"guest-id"},
                {"tenantId":home, "tenantName":"Sample", "userType":"member", "userId":user}])
        } else if url.contains("/me/joinedTeams?") {
            json!({"value":[{"id":"team","displayName":"Platform"},{"id":"other","displayName":"Denied team"}]})
        } else if url.contains("/teams/team/channels?") {
            json!({"value":[{"id":history::CHANNEL,"displayName":"General","membershipType":"standard"},
                    {"id":"19:hidden@thread.tacv2","displayName":"Denied channel"}]})
        } else if url.contains("/teams/other/channels?") {
            json!({"value":[{"id":"19:hidden@thread.tacv2","displayName":"Denied channel"}]})
        } else if url.contains("/messages?") {
            if let Some(status) = self.status {
                return json!({"results":[{"status":status,"body":{"error":{"message":"private response"}}}]});
            }
            if self.switch_during_read {
                self.changed_user = true;
            }
            json!({"messages":[
                {"id":"m2","messagetype":"Text","content":"Second","originalarrivaltime":"2026-01-02T00:00:00Z"},
                {"id":"m1","messagetype":"RichText/Html","content":"<p>First</p>","originalarrivaltime":"2026-01-01T00:00:00Z"}
            ]})
        } else if url.contains("/conversations?") {
            json!({"conversations":[
                {"id":CHAT,"threadProperties":{"productThreadType":"Chat","topic":"Allowed"}},
                {"id":OTHER,"threadProperties":{"productThreadType":"Chat","topic":"Forbidden"}},
                {"id":"48:notes"},
                {"id":"48:notifications"},
                {"id":"19:user-a_user-b@unq.gbl.spaces"},
                {"id":"19:channel@thread.tacv2","threadProperties":{"productThreadType":"Channel"}}
            ]})
        } else if url.contains("/conversations/19%3Aalpha%40thread.v2?") {
            json!({"id":CHAT,"threadProperties":{"productThreadType":"Chat"}})
        } else {
            panic!("unexpected endpoint in synthetic request: {url}");
        };
        json!({"results":[{"status":200,"body":body}]})
    }

    fn pages(&self) -> usize {
        self.calls
            .iter()
            .filter(|url| url.contains("/messages?"))
            .count()
    }
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Script>>);

impl Fake {
    fn manager(&self, dir: &tempfile::TempDir) -> Arc<Manager> {
        let profile = Profile::at(dir.path().join("data")).unwrap();
        let fake = self.clone();
        Manager::new(
            profile,
            Arc::new(move |_, _, visible| {
                fake.0.lock().unwrap().launches.push(visible);
                Ok(Arc::new(fake.clone()))
            }),
        )
        .unwrap()
    }
}

impl Transport for Fake {
    fn check(&self) -> BoxFuture<'_, session::Result<()>> {
        Box::pin(async { Ok(()) })
    }
    fn open(&self, app: App, events: bool) -> BoxFuture<'_, session::Result<Option<OpenedTab>>> {
        Box::pin(async move {
            assert_eq!(app, App::Teams);
            assert!(!events);
            if self.0.lock().unwrap().closed {
                return Err(session::Error::NoBrowser {
                    endpoint: "fixture".into(),
                    reason: "closed".into(),
                });
            }
            if self.0.lock().unwrap().redirect {
                return Err(session::Error::NoAppTab);
            }
            let mut channel = TabChannel::new(false);
            let fake = self.clone();
            tokio::spawn(async move {
                while let Some(command) = channel.commands.recv().await {
                    assert_eq!(command.method, "Runtime.evaluate");
                    let expression = command.params["expression"].as_str().unwrap();
                    let (value, hold) = {
                        let mut script = fake.0.lock().unwrap();
                        let value = script.evaluate(expression);
                        let hold = if expression.contains("/v1.0/me?") {
                            script.hold_identity.take()
                        } else if value["results"][0]["body"]["uploadUrl"].is_string()
                            || expression.contains("sharingMode: 'Inline'")
                        {
                            script.hold_upload.take()
                        } else if expression.contains("/searchservice/api/v2/query") {
                            script.hold_search.take()
                        } else if value["results"][0]["body"]["messages"].is_array() {
                            script.hold_message.take()
                        } else if expression.contains("softDelete") {
                            script.hold_send.take()
                        } else if expression.contains("/messages/m1")
                            || expression.contains("/users/ME/drafts")
                        {
                            script.hold_target.take()
                        } else if expression.contains(r#""method":"POST""#)
                            && expression.contains("/messages")
                        {
                            // Pause after the send even when the acknowledgement is lost.
                            script.hold_send.take()
                        } else {
                            None
                        };
                        (value, hold)
                    };
                    if value == json!([])
                        && expression.contains("window.__chatsvcObserver.takeChanges()")
                    {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                    if let Some(hold) = hold {
                        hold.notified().await;
                    }
                    let after_message = if value["results"][0]["body"]["messages"].is_array() {
                        fake.0.lock().unwrap().after_message.take()
                    } else {
                        None
                    };
                    command.respond(Ok(json!({"result":{"value":value}})));
                    if let Some(after_message) = after_message {
                        after_message();
                    }
                }
            });
            Ok(Some((channel.control, None)))
        })
    }
    fn wake(&self, _: App) -> BoxFuture<'_, session::Result<()>> {
        Box::pin(async { Ok(()) })
    }
    fn diagnose(&self) -> BoxFuture<'_, session::Result<Diagnosis>> {
        Box::pin(async move {
            let pending = std::mem::take(&mut self.0.lock().unwrap().redirect);
            Ok(Diagnosis {
                app_tab_open: !pending,
                login_pending: pending,
            })
        })
    }
}

impl Host for Fake {
    fn hide(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async {
            self.0.lock().unwrap().hidden += 1;
            Ok(())
        })
    }
    fn idle(&self, idle: bool) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            let hold = {
                let mut script = self.0.lock().unwrap();
                script.idle.push(idle);
                if idle {
                    script.hold_freeze.take()
                } else {
                    None
                }
            };
            if let Some(hold) = hold {
                hold.notified().await;
                if self.0.lock().unwrap().closed {
                    return Err(Failure::BrowserClosed);
                }
            }
            Ok(())
        })
    }
    fn stop(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async {
            self.0.lock().unwrap().stopped += 1;
            Ok(())
        })
    }
}

fn login() -> OwnerCommand {
    OwnerCommand::Login { browser: None }
}

fn allow_chat(manager: &Manager) {
    menu::edit(
        manager,
        crate::PermissionChange {
            chats: Some(Access::Selected([CHAT.to_owned()].into())),
            ..Default::default()
        },
    );
}

fn page() -> Read {
    Read::Messages(History {
        conversation_id: CHAT.into(),
        limit: Some(30),
        ..Default::default()
    })
}

#[tokio::test(start_paused = true)]
async fn login_restart_policy_and_concurrent_reads_use_only_the_requested_page() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let first = fake.manager(&dir);
    assert_eq!(first.status()["state"], "login_required");
    assert_eq!(first.read(page()).await, Err(Failure::LoginRequired));
    assert!(fake.0.lock().unwrap().launches.is_empty());
    first
        .owner(login(), CancellationToken::new())
        .await
        .unwrap();
    allow_chat(&first);
    first.shutdown().await.unwrap();
    drop(first);
    let server = fake.manager(&dir);
    assert_eq!(server.status()["state"], "unverified");
    for id in [
        OTHER,
        "48:notifications",
        "19:c@thread.tacv2",
        "https://example.invalid",
        "../x",
    ] {
        assert_eq!(
            server
                .read(Read::Messages(History {
                    conversation_id: id.into(),
                    limit: Some(10),
                    ..Default::default()
                }))
                .await,
            Err(Failure::AccessDenied)
        );
    }
    assert_eq!(fake.0.lock().unwrap().launches, [true]);
    let (a, b) = tokio::join!(server.read(page()), server.read(page()));
    let data = a.unwrap();
    assert_eq!(data, b.unwrap());
    assert_eq!(data["messages"][0]["text"], "First");
    assert_eq!(data["messages"][1]["message_id"], "m2");
    assert_eq!(server.status()["state"], "ready");
    let list = server.read(Read::Chats(List::default())).await.unwrap();
    assert_eq!(list["chats"].as_array().unwrap().len(), 1);
    assert!(!list.to_string().contains("Forbidden"));
    let count = fake.0.lock().unwrap().calls.len();
    tokio::time::advance(Duration::from_secs(3600)).await;
    assert_eq!(fake.0.lock().unwrap().calls.len(), count);
    server.shutdown().await.unwrap();
    let script = fake.0.lock().unwrap();
    assert_eq!(script.launches, [true, false]);
    assert_eq!(script.pages(), 1);
    assert_eq!(script.stopped, 2);
    assert!(
        script
            .calls
            .iter()
            .any(|url| url.contains("messages?") && url.contains("pageSize=30"))
    );
    let stored = std::fs::read_to_string(server.profile.file("json")).unwrap();
    assert!(!stored.contains("First") && !stored.contains("Sample User"));
}

#[tokio::test(start_paused = true)]
async fn revocation_blocks_an_in_flight_page_even_if_the_same_grant_is_restored() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.manager(&dir);
    server
        .owner(login(), CancellationToken::new())
        .await
        .unwrap();
    allow_chat(&server);
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_message = Some(hold.clone());
    let read = tokio::spawn({
        let server = server.clone();
        async move { server.read(page()).await }
    });
    for _ in 0..100 {
        tokio::task::yield_now().await;
        if fake.0.lock().unwrap().pages() > 0 {
            break;
        }
    }
    assert_eq!(fake.0.lock().unwrap().pages(), 1);
    for chats in [Access::None, Access::Selected([CHAT.to_owned()].into())] {
        menu::edit(
            &server,
            crate::PermissionChange {
                chats: Some(chats),
                ..Default::default()
            },
        );
    }
    assert_eq!(read.await.unwrap(), Err(Failure::AccessDenied));
    hold.notify_one();
    server.read(page()).await.unwrap();
    assert_eq!(fake.0.lock().unwrap().pages(), 2);
}

#[tokio::test(start_paused = true)]
async fn notes_and_unnamed_chats_are_distinct_from_channels_and_service_streams() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.manager(&dir);
    server
        .owner(login(), CancellationToken::new())
        .await
        .unwrap();
    menu::edit(
        &server,
        crate::PermissionChange {
            chats: Some(Access::All),
            ..Default::default()
        },
    );
    let data = server.read(Read::Chats(List::default())).await.unwrap();
    let chats = data["chats"].as_array().unwrap();
    assert_eq!(chats.len(), 4);
    assert_eq!(chats[0]["title"], "Allowed");
    assert_eq!(chats[2]["id"], "48:notes");
    assert!(chats[3]["title"].is_null());
    assert_eq!(
        server
            .read(Read::Messages(History {
                conversation_id: "48:notifications".into(),
                limit: Some(1),
                ..Default::default()
            }))
            .await,
        Err(Failure::AccessDenied)
    );
    assert_eq!(
        server
            .read(Read::Messages(History {
                conversation_id: "19:channel@thread.tacv2".into(),
                limit: Some(1),
                ..Default::default()
            }))
            .await,
        Err(Failure::AccessDenied)
    );
    let notes = server
        .read(Read::Messages(History {
            conversation_id: "48:notes".into(),
            limit: Some(1),
            ..Default::default()
        }))
        .await
        .unwrap();
    assert_eq!(notes["messages"].as_array().unwrap().len(), 1);
    assert_eq!(notes["partial"], true);
    assert_eq!(fake.0.lock().unwrap().pages(), 1);
}

#[tokio::test(start_paused = true)]
async fn expired_session_needs_owner_login_in_the_same_server() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let first = fake.manager(&dir);
    first
        .owner(login(), CancellationToken::new())
        .await
        .unwrap();
    allow_chat(&first);
    first.shutdown().await.unwrap();
    let server = fake.manager(&dir);
    fake.0.lock().unwrap().waiting = true;
    assert_eq!(server.read(page()).await, Err(Failure::LoginRequired));
    assert_eq!(server.read(page()).await, Err(Failure::LoginRequired));
    assert_eq!(fake.0.lock().unwrap().launches, [true, false]);
    fake.0.lock().unwrap().waiting = false;
    server
        .owner(login(), CancellationToken::new())
        .await
        .unwrap();
    server.read(page()).await.unwrap();
    server.shutdown().await.unwrap();
    let script = fake.0.lock().unwrap();
    assert_eq!(script.launches, [true, false, true]);
    assert_eq!(script.hidden, 2);
    assert_eq!(script.idle, [true, true, false, true]);
}

#[tokio::test(start_paused = true)]
async fn interactive_login_waits_through_a_redirect_without_opening_a_second_browser() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    fake.0.lock().unwrap().redirect = true;
    let server = fake.manager(&dir);
    server
        .owner(login(), CancellationToken::new())
        .await
        .unwrap();
    allow_chat(&server);
    assert_eq!(server.status()["state"], "ready");
    assert_eq!(fake.0.lock().unwrap().launches, [true]);
    assert_eq!(
        Failure::from(session::Error::NoAppTab),
        Failure::BrowserTabUnavailable
    );
    server.shutdown().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn mfa_wait_is_cancellable_and_does_not_block_status() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.manager(&dir);
    fake.0.lock().unwrap().waiting = true;
    let cancel = CancellationToken::new();
    let attempt = tokio::spawn({
        let server = server.clone();
        let cancel = cancel.clone();
        async move { server.owner(login(), cancel).await }
    });
    tokio::task::yield_now().await;
    assert_eq!(server.status()["state"], "authenticating");
    assert_eq!(server.read(page()).await, Err(Failure::LoginInProgress));
    assert_eq!(
        server.owner(login(), CancellationToken::new()).await,
        Err(Failure::LoginInProgress)
    );
    cancel.cancel();
    assert_eq!(attempt.await.unwrap(), Err(Failure::LoginCancelled));
    assert_eq!(
        server.owner(login(), CancellationToken::new()).await,
        Err(Failure::LoginTimeout)
    );
    fake.0.lock().unwrap().closed = true;
    assert_eq!(
        server.owner(login(), CancellationToken::new()).await,
        Err(Failure::BrowserClosed)
    );
    assert_eq!(fake.0.lock().unwrap().stopped, 3);
}

#[tokio::test(start_paused = true)]
async fn identity_change_discards_the_response_and_revokes_access_across_restarts() {
    for during in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let server = fake.manager(&dir);
        server
            .owner(login(), CancellationToken::new())
            .await
            .unwrap();
        allow_chat(&server);
        if during {
            fake.0.lock().unwrap().switch_during_read = true;
        } else {
            fake.0.lock().unwrap().changed_tenant = true;
        }
        assert_eq!(server.read(page()).await, Err(Failure::IdentityMismatch));
        assert_eq!(server.status()["chat_access"], "none");
        let next = fake.manager(&dir);
        assert_eq!(next.status()["state"], "identity_mismatch");
        assert_eq!(next.read(page()).await, Err(Failure::IdentityMismatch));
        assert_eq!(fake.0.lock().unwrap().pages(), usize::from(during));
    }
}

#[tokio::test(start_paused = true)]
async fn denials_and_service_errors_are_sanitized_without_an_api_fallback() {
    for (status, error) in [
        (403, Failure::AccessDenied),
        (429, Failure::RateLimited),
        (401, Failure::LoginRequired),
        (503, Failure::Offline),
        (400, Failure::CapabilityUnavailable),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let server = fake.manager(&dir);
        server
            .owner(login(), CancellationToken::new())
            .await
            .unwrap();
        allow_chat(&server);
        fake.0.lock().unwrap().status = Some(status);
        assert_eq!(server.read(page()).await, Err(error));
        assert!(!server.status().to_string().contains("private response"));
        let script = fake.0.lock().unwrap();
        assert_eq!(script.launches, [true]);
        assert_eq!(
            script.pages(),
            if matches!(status, 401 | 429) { 2 } else { 1 }
        );
    }
}

#[tokio::test]
async fn menu_verification_checks_identity_only_on_request_and_exposes_no_account_data() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.manager(&dir);
    let lock = manager.profile.try_lock().unwrap().unwrap();
    manager.standalone(login()).await.unwrap();
    manager.shutdown().await.unwrap();
    drop(lock);
    let local =
        serde_json::to_value(crate::control::probe(&manager.profile).await.unwrap()).unwrap();
    assert_eq!(local["server"], "inactive");
    assert_eq!(local["state"], "unverified");
    assert!(local["last_verified_at"].is_i64());
    assert_eq!(local.as_object().unwrap().len(), 3);
    let idle = fake.manager(&dir);
    idle.standalone(OwnerCommand::Verify).await.unwrap();
    assert_eq!(idle.status()["state"], "ready");
    let checked = idle.session_status().last_verified_at.unwrap();
    idle.shutdown().await.unwrap();
    assert_eq!(fake.0.lock().unwrap().launches, [true, false]);
    let manager = fake.manager(&dir);
    let listener = tokio::spawn(crate::control::serve(manager.clone()));
    tokio::task::yield_now().await;
    let before = fake.0.lock().unwrap().calls.len();
    let snapshot = || async {
        serde_json::to_value(crate::control::probe(&manager.profile).await.unwrap()).unwrap()
    };
    assert_eq!(
        snapshot().await,
        json!({"server":"active","owner_only":true,"state":"unverified","last_verified_at":checked})
    );
    assert!(manager.status()["last_verified_at"].is_string());
    assert_eq!(fake.0.lock().unwrap().calls.len(), before);
    crate::control::forward(&manager.profile, OwnerCommand::Verify)
        .await
        .unwrap();
    let ready = snapshot().await;
    assert_eq!(ready["state"], "ready");
    assert!(ready["last_verified_at"].is_i64());
    assert_eq!(ready["verified"], true);
    assert_eq!(ready.as_object().unwrap().len(), 5);
    assert_eq!(fake.0.lock().unwrap().calls.len(), before + 2);
    fake.0.lock().unwrap().changed_user = true;
    assert_eq!(
        crate::control::forward(&manager.profile, OwnerCommand::Verify).await,
        Err(Failure::IdentityMismatch)
    );
    assert_eq!(snapshot().await["state"], "identity_mismatch");
    assert!(snapshot().await["last_verified_at"].is_null());
    assert!(!manager.profile.file("verified").exists());
    assert_eq!(manager.status()["chat_access"], "none");
    listener.abort();
    manager.shutdown().await.unwrap();
}

#[tokio::test]
async fn menu_history_is_scoped_to_the_account_and_cleared_on_logout_or_failed_check() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.manager(&dir);
    manager.standalone(login()).await.unwrap();
    manager.shutdown().await.unwrap();
    let profile = &manager.profile;
    let mut settings = profile.read_settings().unwrap();
    let path = profile.file("verified");
    let cache = std::fs::read_to_string(&path).unwrap();
    assert!(!cache.contains("tenant-a") && !cache.contains("user-a"));
    settings.identity.as_mut().unwrap().tenant_id = "tenant-b".into();
    assert!(profile.last_verification(&settings).is_none());
    let failed = fake.manager(&dir);
    fake.0.lock().unwrap().closed = true;
    assert!(failed.standalone(OwnerCommand::Verify).await.is_err());
    failed.shutdown().await.unwrap();
    assert!(
        fake.manager(&dir)
            .session_status()
            .last_verified_at
            .is_none()
    );
    assert!(!path.exists());
    std::fs::write(&path, "broken").unwrap();
    assert!(
        fake.manager(&dir)
            .session_status()
            .last_verified_at
            .is_none()
    );
    std::fs::write(&path, cache).unwrap();
    let next = fake.manager(&dir);
    assert!(next.session_status().last_verified_at.is_some());
    next.standalone(OwnerCommand::Logout).await.unwrap();
    next.shutdown().await.unwrap();
    assert!(!path.exists());
    assert!(
        fake.manager(&dir)
            .session_status()
            .last_verified_at
            .is_none()
    );
}

#[tokio::test]
async fn owner_socket_keeps_the_same_browser_for_session_only_login() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.manager(&dir);
    let listener = tokio::spawn(crate::control::serve(manager.clone()));
    tokio::task::yield_now().await;
    crate::control::forward(&manager.profile, login())
        .await
        .unwrap();
    assert_eq!(manager.status()["state"], "ready");
    allow_chat(&manager);
    manager.read(page()).await.unwrap();
    let finish = async {
        let reply = listener.await.unwrap().unwrap();
        assert!(reply.logout);
        reply
            .finish(manager.standalone(OwnerCommand::Logout).await)
            .await;
    };
    let (result, ()) = tokio::join!(
        crate::control::forward(&manager.profile, OwnerCommand::Logout),
        finish
    );
    result.unwrap();
    assert_eq!(manager.read(page()).await, Err(Failure::LoginRequired));
    assert_eq!(manager.status()["chat_access"], "none");
    assert!(!manager.profile.file("browser").exists());
    let script = fake.0.lock().unwrap();
    assert_eq!(script.launches, [true]);
    assert_eq!(script.stopped, 1);
}

#[tokio::test]
async fn logout_cancels_an_active_login_and_removes_pending_data() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    fake.0.lock().unwrap().waiting = true;
    let manager = fake.manager(&dir);
    let running = tokio::spawn({
        let manager = manager.clone();
        async move { manager.owner(login(), CancellationToken::new()).await }
    });
    tokio::task::yield_now().await;
    assert_eq!(manager.status()["state"], "authenticating");
    manager
        .owner(OwnerCommand::Logout, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(running.await.unwrap(), Err(Failure::LoginCancelled));
    assert_eq!(manager.status()["state"], "login_required");
    assert!(!manager.profile.file("json").exists());
}

#[tokio::test]
async fn standalone_sign_in_has_no_implicit_chat_grant() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.manager(&dir);
    manager.standalone(login()).await.unwrap();
    manager.shutdown().await.unwrap();
    let next = fake.manager(&dir);
    assert_eq!(next.read(page()).await, Err(Failure::AccessDenied));
    assert_eq!(fake.0.lock().unwrap().launches, [true]);
    assert_eq!(fake.0.lock().unwrap().hidden, 0);
    let identity = next.read(Read::Me).await.unwrap();
    assert_eq!(identity["user_id"], "user-a");
    assert_eq!(identity["tenant_id"], "tenant-a");
    next.shutdown().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn history_outage_keeps_the_verified_browser_until_verification_fails() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.manager(&dir);
    server
        .owner(login(), CancellationToken::new())
        .await
        .unwrap();
    allow_chat(&server);
    fake.0.lock().unwrap().status = Some(503);
    assert_eq!(server.read(page()).await, Err(Failure::Offline));
    assert_eq!(server.status()["state"], "degraded");
    assert_eq!(fake.0.lock().unwrap().stopped, 0);
    fake.0
        .lock()
        .unwrap()
        .answers
        .push_back(("/me?".into(), 503, json!({})));
    assert_eq!(server.read(page()).await, Err(Failure::Offline));
    assert_eq!(server.status()["state"], "offline");
    assert_eq!(fake.0.lock().unwrap().stopped, 1);
}
