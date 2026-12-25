use super::*;
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequestParams, ClientConfig},
    service::{Peer, RunningService},
};

type Client = RunningService<RoleClient, ClientConfig>;

pub(in crate::browser_session) async fn connect(manager: &Arc<Manager>) -> Client {
    let (client, server) = tokio::io::duplex(128 * 1024);
    let router = crate::tools::LiveTools::new(manager.clone(), CancellationToken::new());
    tokio::spawn(async move {
        router.serve(server).await.unwrap().waiting().await.unwrap();
    });
    ClientConfig::default().serve(client).await.unwrap()
}

pub(in crate::browser_session) async fn call(
    client: &Peer<RoleClient>,
    name: &'static str,
    args: Value,
) -> Value {
    let request =
        CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone());
    let reply = client.call_tool(request).await.unwrap();
    let data = reply.structured_content.unwrap();
    if reply.is_error == Some(true) {
        assert!(data["session_lost"].is_boolean(), "{name}: {data}");
        assert!(!data.to_string().contains("private"));
    }
    data
}

pub(in crate::browser_session) async fn start_call(
    client: &Peer<RoleClient>,
    name: &'static str,
    args: Value,
) -> rmcp::service::RequestHandle<RoleClient> {
    use rmcp::model::{ClientRequest, Request};
    let params = CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone());
    client
        .send_cancellable_request(
            ClientRequest::CallToolRequest(Request::new(params)),
            Default::default(),
        )
        .await
        .unwrap()
}

pub(in crate::browser_session) async fn answer(
    handle: rmcp::service::RequestHandle<RoleClient>,
) -> Value {
    let rmcp::model::ServerResult::CallToolResult(result) = handle.await_response().await.unwrap()
    else {
        panic!("expected tool response")
    };
    result.structured_content.unwrap()
}

pub(in crate::browser_session) fn http_server(
    manager: &Arc<Manager>,
) -> (u16, String, tokio::task::JoinHandle<Result<()>>) {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let server = crate::http::Server::bind(&manager.profile, port.try_into().unwrap()).unwrap();
    let secret = crate::http::http_token(&manager.profile, false).unwrap();
    (port, secret, tokio::spawn(server.serve(manager.clone())))
}

pub(in crate::browser_session) async fn http_clients(
    manager: &Arc<Manager>,
) -> (Client, Client, tokio::task::JoinHandle<Result<()>>) {
    let (port, secret, task) = http_server(manager);
    let (one, two) = tokio::join!(menu::connect(port, &secret), menu::connect(port, &secret));
    (one, two, task)
}
