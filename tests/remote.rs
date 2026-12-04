//! Phone linking end to end over real TLS sockets: the exchange Orbit's app does.

use std::time::Duration;

use acrux::orbit::remote::link::{self, PairLink};
use acrux::orbit::remote::{RemoteCommand, RemoteServer, RemoteSnapshot, ServerConfig, devices, tls};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

fn snapshot() -> RemoteSnapshot {
    RemoteSnapshot {
        backend: "claude".into(),
        title: "acrux".into(),
        ready: true,
        history: vec![json!({ "sessionUpdate": "user_message", "content": { "type": "text", "text": "hi" } })],
        ..RemoteSnapshot::default()
    }
}

struct Bed {
    server: RemoteServer,
    cmds: UnboundedReceiver<RemoteCommand>,
    dir: std::path::PathBuf,
}

async fn bed(name: &str) -> Bed {
    let dir = std::env::temp_dir().join(format!("acrux-remote-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (tx, cmds) = unbounded_channel();
    let config = ServerConfig { port: 0, dir: dir.clone(), token: String::new(), host: Some("127.0.0.1".into()) };
    let server = RemoteServer::start(config, snapshot(), tx).await.unwrap();
    Bed { server, cmds, dir }
}

async fn open(link: &PairLink, path: &str, token: Option<&str>) -> anyhow::Result<tls::Socket> {
    let mut request = format!("{}{path}", link.url.replace("https://", "wss://")).into_client_request()?;
    if let Some(token) = token {
        request.headers_mut().insert("Authorization", format!("Bearer {token}").parse()?);
    }
    tls::connect(request, Some(&link.fingerprint)).await
}

async fn next(socket: &mut tls::Socket) -> Value {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(5), socket.next()).await.unwrap().unwrap().unwrap();
        if let Message::Text(text) = message {
            return serde_json::from_str(&text).unwrap();
        }
    }
}

async fn until(socket: &mut tls::Socket, kind: &str) -> Value {
    loop {
        let message = next(socket).await;
        if message["type"] == kind {
            return message;
        }
    }
}

async fn command(bed: &mut Bed, wanted: impl Fn(&RemoteCommand) -> bool) -> RemoteCommand {
    loop {
        let cmd = tokio::time::timeout(Duration::from_secs(5), bed.cmds.recv()).await.unwrap().unwrap();
        if wanted(&cmd) {
            return cmd;
        }
    }
}

async fn say(socket: &mut tls::Socket, message: Value) {
    socket.send(Message::Text(message.to_string().into())).await.unwrap();
}

#[tokio::test]
async fn pairing_needs_both_sides_and_then_the_phone_can_chat() {
    let mut bed = bed("pair").await;
    let link = link::parse(&bed.server.invitation()).unwrap();
    assert!(link.url.starts_with("https://") && link.token.is_empty() && link.invite.len() == 64);

    // No token, a wrong invitation or a wrong certificate: nothing.
    assert!(open(&link, "/ws", None).await.is_err());
    assert!(open(&link, "/pair?invite=00", None).await.is_err());
    let wrong = PairLink { fingerprint: "00".repeat(32), ..link.clone() };
    assert!(open(&wrong, &format!("/pair?invite={}", link.invite), None).await.is_err());

    let path = format!("/pair?invite={}", link.invite);
    let mut pairing = open(&link, &path, None).await.unwrap();
    let code = next(&mut pairing).await["code"].as_str().unwrap().to_owned();
    assert_eq!(command(&mut bed, |c| matches!(c, RemoteCommand::PairRequest { .. })).await, RemoteCommand::PairRequest { code });
    pairing.send(Message::Text("confirm".into())).await.unwrap();
    bed.server.decide_pairing(true);
    let token = next(&mut pairing).await["token"].as_str().unwrap().to_owned();
    command(&mut bed, |c| *c == RemoteCommand::PairEnded { linked: true }).await;
    assert!(open(&link, &path, None).await.is_err(), "an invitation works once");

    let mut chat = open(&link, "/ws", Some(&token)).await.unwrap();
    let hello = next(&mut chat).await;
    assert_eq!((&hello["type"], &hello["claudeAvailable"], &hello["agyAvailable"]), (&json!("bridge:hello"), &json!(true), &json!(false)));
    assert_eq!(hello["peerCompat"], json!(acrux::PEER_COMPAT));
    let session = hello["sessions"][0]["id"].as_str().unwrap().to_owned();

    say(&mut chat, json!({ "type": "session:history", "sessionId": session, "reqId": "r-1" })).await;
    let history = until(&mut chat, "session:history").await;
    assert_eq!((&history["reqId"], history["events"].as_array().unwrap().len()), (&json!("r-1"), 1));

    say(&mut chat, json!({ "type": "session:prompt", "sessionId": "gone", "text": "no" })).await;
    until(&mut chat, "bridge:error").await;
    say(&mut chat, json!({ "type": "session:prompt", "sessionId": session, "text": "yes" })).await;
    let prompt = command(&mut bed, |c| matches!(c, RemoteCommand::Prompt { .. })).await;
    assert_eq!(prompt, RemoteCommand::Prompt { text: "yes".into() });

    // A permission raised here shows up there, and goes away when answered here.
    let mut asking = snapshot();
    asking.permissions = vec![json!({ "rpcId": 7 })];
    bed.server.update(asking);
    assert_eq!(until(&mut chat, "acp:permission_request").await["permission"]["sessionId"], json!(session));
    bed.server.update(snapshot());
    assert_eq!(until(&mut chat, "acp:permission_resolved").await["rpcId"], json!(7));

    // "New chat" answers once the tab has a new conversation.
    say(&mut chat, json!({ "type": "session:new", "backend": "claude", "reqId": "r-2" })).await;
    command(&mut bed, |c| matches!(c, RemoteCommand::NewSession { .. })).await;
    bed.server.update(RemoteSnapshot { history: Vec::new(), ..snapshot() });
    let created = until(&mut chat, "session:created").await;
    assert!(created["reqId"] == "r-2" && created["session"]["id"] != json!(session));

    // Stopping drops the phone.
    bed.server.stop();
    let end = tokio::time::timeout(Duration::from_secs(5), async { while let Some(Ok(_)) = chat.next().await {} }).await;
    assert!(end.is_ok());
    assert!(devices::knows(&bed.dir, &token));
    devices::forget_all(&bed.dir).unwrap();
    assert!(!devices::knows(&bed.dir, &token));
    let _ = std::fs::remove_dir_all(&bed.dir);
}

#[tokio::test]
async fn a_rejected_phone_gets_no_token() {
    let mut bed = bed("reject").await;
    let link = link::parse(&bed.server.invitation()).unwrap();
    let mut pairing = open(&link, &format!("/pair?invite={}", link.invite), None).await.unwrap();
    next(&mut pairing).await;
    pairing.send(Message::Text("confirm".into())).await.unwrap();
    command(&mut bed, |c| matches!(c, RemoteCommand::PairRequest { .. })).await;
    bed.server.decide_pairing(false);
    assert_eq!(next(&mut pairing).await["type"], "pair:error");
    command(&mut bed, |c| *c == RemoteCommand::PairEnded { linked: false }).await;
    assert_eq!(devices::count(&bed.dir), 0);
    assert_ne!(link::parse(&bed.server.invitation()).unwrap().invite, link.invite);
    let _ = std::fs::remove_dir_all(&bed.dir);
}

#[tokio::test]
async fn acrux_can_drive_another_bridge_over_the_pinned_link() {
    use acrux::orbit::acp::AcpEvent;
    use acrux::orbit::remote::PeerClient;

    let mut bed = bed("peer").await;
    let invite = link::parse(&bed.server.invitation()).unwrap();
    let token = devices::add(&bed.dir).unwrap();
    let (events, mut seen) = unbounded_channel();
    assert!(PeerClient::connect(&invite, "claude", events.clone()).await.is_err(), "an invitation is not a token");
    let peer = PeerClient::connect(&PairLink { token, invite: String::new(), ..invite }, "claude", events).await.unwrap();
    let session = loop {
        let event = tokio::time::timeout(Duration::from_secs(5), seen.recv()).await.unwrap().unwrap();
        if let AcpEvent::SessionReady { session_id, .. } = event {
            break session_id;
        }
    };
    peer.session_prompt(&session, "from the other side").unwrap();
    command(&mut bed, |c| matches!(c, RemoteCommand::Prompt { .. })).await;
    let _ = std::fs::remove_dir_all(&bed.dir);
}
