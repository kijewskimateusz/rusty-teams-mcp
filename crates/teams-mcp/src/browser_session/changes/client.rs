use super::*;
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequestParams, ClientConfig},
    service::{Peer, RunningService},
};

type Client = RunningService<RoleClient, ClientConfig>;

pub(super) async fn connect(manager: &Arc<Manager>) -> Client {
    let (client, server) = tokio::io::duplex(128 * 1024);
    let (input, output) = tokio::io::split(server);
    tokio::spawn(crate::tools::LiveTools::run(manager.clone(), input, output));
    ClientConfig::default().serve(client).await.unwrap()
}

pub(super) async fn call(client: &Peer<RoleClient>, name: &'static str, args: Value) -> Value {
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

pub(super) async fn start_call(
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

pub(super) async fn answer(handle: rmcp::service::RequestHandle<RoleClient>) -> Value {
    let rmcp::model::ServerResult::CallToolResult(result) = handle.await_response().await.unwrap()
    else {
        panic!("expected tool response")
    };
    result.structured_content.unwrap()
}

pub(super) async fn http_clients(
    manager: &Arc<Manager>,
) -> (Client, Client, tokio::task::JoinHandle<Result<()>>) {
    use rmcp::transport::{
        StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig,
    };
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let server =
        crate::http::Server::bind(&manager.profile, std::num::NonZeroU16::new(port)).unwrap();
    let saved: Value =
        serde_json::from_slice(&std::fs::read(manager.profile.file("http.json")).unwrap()).unwrap();
    let task = tokio::spawn(server.serve(manager.clone()));
    let client = || async {
        let transport = StreamableHttpClientTransport::with_client(
            reqwest::Client::builder().no_proxy().build().unwrap(),
            StreamableHttpClientTransportConfig::with_uri(format!("http://127.0.0.1:{port}/mcp"))
                .auth_header(saved["token"].as_str().unwrap().to_owned()),
        );
        ClientConfig::default().serve(transport).await.unwrap()
    };
    let (one, two) = tokio::join!(client(), client());
    (one, two, task)
}
