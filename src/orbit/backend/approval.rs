use super::*;

#[derive(Default)]
pub(super) struct Review(std::sync::Mutex<Option<(String, tokio::sync::oneshot::Sender<bool>)>>);
impl Review {
    pub(super) fn answer(&self, id: &Value, option: Option<&str>) {
        if let Ok(mut pending) = self.0.lock()
            && pending.as_ref().is_some_and(|(key, _)| Some(key.as_str()) == id.as_str())
            && let Some((_, reply)) = pending.take()
        {
            let _ = reply.send(option == Some("allow_once"));
        }
    }
    async fn ask(
        &self,
        tx: &mpsc::UnboundedSender<AcpEvent>,
        p: &Value,
        edit: bool,
    ) -> Result<bool> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let key = format!("codex-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        let (reply, rx) = tokio::sync::oneshot::channel();
        *self.0.lock().unwrap() = Some((key.clone(), reply));
        let option = |id: &str, name: &str| PermissionOption {
            option_id: id.into(),
            kind: id.into(),
            name: name.into(),
        };
        let raw_input = p.to_string();
        let req = PermissionRequest {
            card_id: PermissionRequest::next_card_id(),
            rpc_id: json!(key),
            session_id: p["threadId"].as_str().unwrap_or_default().into(),
            tool_call_id: p["itemId"].as_str().unwrap_or(&key).into(),
            title: if edit { "Edit files" } else { "Run command" }.into(),
            kind: if edit { ToolCallKind::Edit } else { ToolCallKind::Execute },
            summary: p["command"].as_str().unwrap_or(&raw_input).into(),
            raw_input,
            options: vec![option("allow_once", "Allow once"), option("reject_once", "Deny")],
        };
        anyhow::ensure!(tx.send(AcpEvent::PermissionRequested(req)).is_ok(), "Approval UI closed");
        Ok(rx.await.unwrap_or(false))
    }
}

pub(super) async fn run(
    mut cmd: Command,
    params: Value,
    input: Vec<Value>,
    review: Arc<Review>,
    tid: &Arc<Mutex<Option<String>>>,
    tx: &mpsc::UnboundedSender<AcpEvent>,
) -> Result<()> {
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true).spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut edits = std::collections::HashMap::<String, Value>::new();
    macro_rules! send {
        ($msg:tt) => {
            stdin.write_all(format!("{}\n", json!($msg)).as_bytes()).await?
        };
    }
    send!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"acrux","version":"1"}}});
    while let Some(line) = lines.next_line().await? {
        let m: Value = serde_json::from_str(&line)?;
        let p = &m["params"];
        let r = &m["result"];
        let id = &m["id"];
        if !m["error"].is_null() {
            anyhow::bail!("{}", m["error"]);
        }
        match m["method"].as_str() {
            Some(method) if !id.is_null() => {
                let edit = method == "item/fileChange/requestApproval";
                if edit || method == "item/commandExecution/requestApproval" {
                    let detail = edits.get(p["itemId"].as_str().unwrap_or_default()).unwrap_or(p);
                    let decision =
                        if review.ask(tx, detail, edit).await? { "accept" } else { "decline" };
                    send!({"id":id,"result":{"decision":decision}});
                } else {
                    send!({"id":id,"error":{"code":-32601,"message":"Unsupported request"}});
                }
            }
            None if id.as_u64() == Some(1) => {
                send!({"method":"initialized"});
                let method =
                    if params["threadId"].is_string() { "thread/resume" } else { "thread/start" };
                send!({"id":2,"method":method,"params":params});
            }
            None if id.as_u64() == Some(2) => {
                anyhow::ensure!(
                    r["sandbox"]["type"] == "readOnly"
                        && r["approvalPolicy"] == "untrusted"
                        && r["approvalsReviewer"] == "user",
                    "Codex did not confirm read-only access and user approvals"
                );
                let thread = r["thread"]["id"].as_str().context("Missing thread ID")?;
                dispatch_codex_event(&json!({"type":"thread.started","thread_id":thread}), tid, tx)
                    .await;
                send!({"id":3,"method":"turn/start","params":{"threadId":thread,"input":input}});
            }
            Some("turn/completed") => {
                anyhow::ensure!(
                    p["turn"]["status"] == "completed",
                    "Codex turn failed: {}",
                    p["turn"]["error"]
                );
                return Ok(());
            }
            Some(method @ ("item/started" | "item/completed")) => {
                let mut item = p["item"].clone();
                let kind = match item["type"].as_str() {
                    Some("agentMessage") => "agent_message",
                    Some("commandExecution") => "command_execution",
                    Some("fileChange") => {
                        edits.insert(item["id"].as_str().unwrap_or_default().into(), item.clone());
                        "file_change"
                    }
                    _ => continue,
                };
                item["type"] = json!(kind);
                item["aggregated_output"] = item["aggregatedOutput"].clone();
                item["exit_code"] = item["exitCode"].clone();
                dispatch_codex_event(&json!({"type":method.replace('/',"."),"item":item}), tid, tx)
                    .await;
            }
            _ => {}
        }
    }
    anyhow::bail!("Codex exited before completing the turn")
}
