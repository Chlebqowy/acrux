//! Host-side commands, snapshots and notifications for connected Orbit clients.
use super::*;

pub(crate) async fn start_remote_server(
    bins: &BinPaths,
    state: &mut AppState,
    remote_srv: &mut Option<RemoteServer>,
    remote_tx: mpsc::UnboundedSender<RemoteEvent>,
) {
    let snap = build_remote_snapshot(state);
    let remote_bins = crate::orbit::remote::RemoteBins {
        agy: bins.agy.clone(),
        claude: bins.claude.clone(),
        codex: bins.codex.clone(),
        ..Default::default()
    };
    match RemoteServer::start(bins.remote_port, bins.remote_token.clone(), snap, remote_bins, remote_tx).await {
        Ok(srv) => {
            let url = srv.lan_url.clone();
            state.remote_url = Some(url.clone());
            state.remote_link = Some(srv.pairing_link());
            state.remote_clients = 0;
            *remote_srv = Some(srv);
            state.set_toast(format!("Remote control listening on {url}"));
        }
        Err(e) => {
            state.error_banner = Some(format!("Remote control failed: {e}"));
        }
    }
}

pub(crate) async fn stop_remote_server(state: &mut AppState, remote_srv: &mut Option<RemoteServer>) {
    if let Some(srv) = remote_srv.take() {
        srv.stop().await;
    }
    state.remote_url = None;
    state.remote_link = None;
    state.remote_pair_code = None;
    state.remote_clients = 0;
}

/// Revokes every linked device, sharing or not.
pub(crate) fn forget_devices(state: &mut AppState) {
    let forgotten = crate::config_dir()
        .ok_or_else(|| "Cannot locate the bridge configuration directory".to_owned())
        .and_then(|dir| crate::orbit::remote::devices::forget_all(&dir));
    #[cfg(target_os = "linux")]
    let forgotten = forgotten.and_then(|()| crate::orbit::remote::sandbox::forget());
    match forgotten {
        Ok(()) => state.set_toast("Forgot every linked device"),
        Err(error) => state.error_banner = Some(error),
    }
}

pub(crate) async fn toggle_remote_server(
    bins: &BinPaths,
    state: &mut AppState,
    remote_srv: &mut Option<RemoteServer>,
    remote_tx: mpsc::UnboundedSender<RemoteEvent>,
) {
    if remote_srv.is_some() {
        stop_remote_server(state, remote_srv).await;
        state.set_toast("Mobile remote control stopped");
    } else {
        start_remote_server(bins, state, remote_srv, remote_tx).await;
    }
}

pub(crate) fn build_remote_snapshot(state: &AppState) -> RemoteSnapshot {
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "orbit-host".to_string());
    let available_modes = state
        .modes
        .iter()
        .map(|m| json!({ "id": m.id, "name": m.name, "description": m.description }))
        .collect();
    let available_models = state
        .models
        .iter()
        .map(|m| json!({
            "modelId": m.id, "id": m.id, "name": m.name, "description": m.description,
            "efforts": m.efforts, "restricted": m.restricted, "images": m.images,
        }))
        .collect();
    let pending_permissions = state.pending_permission.iter().map(permission_json).collect();

    let session_title = state
        .session_id
        .as_deref()
        .and_then(|id| state.sessions.iter().find(|s| s.matches(state.backend, Some(id))))
        .map(|s| s.title.clone())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| state.workspace_short_name());

    let session_pinned = state
        .session_id
        .as_deref()
        .and_then(|id| state.sessions.iter().find(|s| s.matches(state.backend, Some(id))))
        .is_some_and(|s| s.pinned);

    RemoteSnapshot {
        host,
        cwd: state.cwd.clone(),
        session_id: state
            .session_id
            .clone()
            .unwrap_or_else(|| "live".to_string()),
        session_title,
        session_pinned,
        backend_name: state.backend.label().to_string(),
        backend_id: state.backend.short_label().to_string(),
        model_id: state.current_model.clone(),
        mode_id: state.current_mode.clone(),
        effort: state.current_effort().to_string(),
        acp_running: state.connection == ConnectionState::Connected,
        available_modes,
        available_models,
        pending_permissions,
        history_events: Vec::new(),
        queued_prompts: state.queued_prompts.iter().map(|q| q.text.clone()).collect(),
        queue_edit_ids: queue_edit_ids(state),
        limits: state.limits.clone(),
        available: [BackendKind::Agy, BackendKind::Claude, BackendKind::Codex, BackendKind::Kimi, BackendKind::Local]
            .into_iter()
            .filter(|_| !state.agent_registry.statuses.is_empty())
            .map(|kind| (kind, state.agent_registry.is_installed(kind)))
            .collect(),
        paused: state.paused,
    }
}

pub(crate) async fn mirror_event_to_remote(
    ev: &AcpEvent,
    state: &AppState,
    remote_srv: &Option<RemoteServer>,
) {
    let Some(srv) = remote_srv.as_ref() else {
        return;
    };
    let sid = state.session_id.as_deref().unwrap_or("live");
    match ev {
        AcpEvent::AgentMessageChunk(text) => {
            let upd = json!({
                "sessionUpdate": "agent_message_chunk",
                "content": { "type": "text", "text": text }
            });
            srv.push_history(upd.clone()).await;
            srv.broadcast_json(json!({ "type": "acp:update", "sessionId": sid, "update": upd }));
        }
        AcpEvent::AgentThoughtChunk(text) => {
            let upd = json!({
                "sessionUpdate": "agent_thought_chunk",
                "content": { "type": "text", "text": text }
            });
            srv.push_history(upd.clone()).await;
            srv.broadcast_json(json!({ "type": "acp:update", "sessionId": sid, "update": upd }));
        }
        AcpEvent::ToolCall(tc) => {
            let upd = json!({
                "sessionUpdate": "tool_call",
                "toolCallId": tc.tool_call_id,
                "title": tc.title.as_deref().unwrap_or("Tool"),
                "status": "in_progress"
            });
            srv.push_history(upd.clone()).await;
            srv.broadcast_json(json!({ "type": "acp:update", "sessionId": sid, "update": upd }));
        }
        AcpEvent::ToolCallUpdate(tc) => {
            let upd = json!({
                "sessionUpdate": "tool_call_update",
                "toolCallId": tc.tool_call_id,
                "status": tc.status.map(|s| s.label().to_ascii_lowercase()).unwrap_or_else(|| "completed".to_string()),
                "rawOutput": tc.raw_output
            });
            srv.push_history(upd.clone()).await;
            srv.broadcast_json(json!({ "type": "acp:update", "sessionId": sid, "update": upd }));
        }
        AcpEvent::PlanUpdate(entries) => {
            let upd = json!({
                "sessionUpdate": "plan",
                "entries": entries.iter().map(|e| json!({
                    "content": e.content,
                    "status": e.status.as_str(),
                })).collect::<Vec<_>>()
            });
            srv.push_history(upd.clone()).await;
            srv.broadcast_json(json!({ "type": "acp:update", "sessionId": sid, "update": upd }));
        }
        AcpEvent::FilesChanged(files) => {
            let upd = json!({ "sessionUpdate": "files_changed", "files": files });
            srv.push_history(upd.clone()).await;
            srv.broadcast_json(json!({ "type": "acp:update", "sessionId": sid, "update": upd }));
        }
        AcpEvent::PermissionRequested(req) => {
            srv.broadcast_json(json!({ "type": "acp:permission_request", "permission": permission_json(req) }));
        }
        AcpEvent::LocalStatus(status) if state.backend == BackendKind::Local => {
            if let Some(phase) = crate::orbit::remote::phase_event(sid, status) {
                srv.broadcast_json(phase);
            }
        }
        AcpEvent::PromptFinished { stop_reason } => {
            if state.used_tokens > 0 || state.tokens_per_sec.is_some() {
                srv.broadcast_json(json!({ "type": "session:usage", "sessionId": sid, "usage": {
                    "inputTokens": state.input_tokens,
                    "outputTokens": state.output_tokens,
                    "cacheReadTokens": state.cached_tokens,
                    "turns": state.turn_count,
                    "contextTokens": state.used_tokens,
                    "contextWindow": state.max_tokens,
                    "costUsd": state.cost_usd,
                    "tokensPerSec": state.tokens_per_sec,
                }}));
            }
            srv.broadcast_json(json!({
                "type": "acp:prompt_finished",
                "sessionId": sid,
                "stopReason": stop_reason
            }));
        }
        _ => {}
    }
}

/// A pending request as the phone link sends it.
fn permission_json(p: &PermissionRequest) -> Value {
    let mut value = json!({
        "rpcId": p.card_id,
        "sessionId": p.session_id,
        "toolCall": { "toolCallId": p.tool_call_id, "title": p.title, "kind": p.kind.label() },
        "options": p.options.iter().map(|o| json!({
            "optionId": o.option_id,
            "name": o.name,
            "kind": o.kind
        })).collect::<Vec<_>>()
    });
    question::describe(p, &mut value);
    value
}

pub(crate) async fn handle_remote_command(
    rcmd: RemoteCommand,
    state: &mut AppState,
    client: &mut Option<AgentClient>,
    remote_srv: &Option<RemoteServer>,
    bins: &BinPaths,
    acp_tx: &mpsc::UnboundedSender<AcpEvent>,
) {
    match rcmd {
        #[cfg(target_os = "linux")]
        RemoteCommand::SandboxStopped => (),
        RemoteCommand::PairRequest { code } => {
            state.set_toast(format!("A device wants to pair. Code {code}: check it in Settings > Bridges"));
            state.remote_pair_code = Some(code);
        }
        RemoteCommand::PairEnded { linked, link } => {
            #[cfg(target_os = "linux")]
            crate::orbit::remote::sandbox::PAIR_RESULT.store(linked, Ordering::Relaxed);
            state.remote_pair_code = None;
            state.remote_link = Some(link);
            state.set_toast(if linked { "Device paired" } else { "Pairing ended without linking" });
        }
        RemoteCommand::ClientCountChanged(n) => {
            state.remote_clients = n;
            if n > 0 {
                state.set_toast(format!("agy-pocket phone connected ({n})"));
            } else {
                state.set_toast("agy-pocket phone disconnected");
            }
        }
        // Or this tab's next save would undo what the phone just set.
        RemoteCommand::ReloadConfig => state.config = crate::orbit::config::AppConfig::load(),
        RemoteCommand::Prompt { text, auto_title, title_prompt, overlay } => {
            state.overlay_override = overlay;
            state.title_override = auto_title.map(|enabled| (enabled, title_prompt));
            send_prompt_to_active_backend(text, state, client, remote_srv).await;
            state.overlay_override = None;
        }
        RemoteCommand::EditQueued { session_id, id, text, result } => {
            let outcome = if session_id == state.session_id.as_deref().unwrap_or("live") {
                edit_queued_prompt(&id, text, state, remote_srv).await
            } else {
                Err("Message is no longer editable")
            };
            let _ = result.send(outcome);
        }
        RemoteCommand::NewSession { cwd, backend, mode, model, effort } => {
            if let Some(dir) = cwd
                && std::path::Path::new(&dir).is_dir() {
                    state.cwd = dir;
                }
            crate::orbit::session_journal::reset(state);
            state.reset_conversation();
            let changed = backend.is_some_and(|target| target != state.backend);
            if let Some(target) = backend {
                state.set_backend(target);
            }
            if !effort.is_empty() {
                state.set_effort(&effort);
            }
            if !model.is_empty() || !mode.is_empty() {
                let mode = if mode.is_empty() { modes::default_mode_for(state.backend).to_owned() } else { mode };
                state.new_session_settings = Some((model, mode));
            }
            state.session_id = None;
            state.reset_usage();
            match client.as_ref() {
                Some(c @ AgentClient::Agy(_)) if !changed => {
                    let _ = c.session_new(&state.cwd).await;
                }
                _ => switch_backend(state.backend, &ResumeMode::Fresh, state, client, bins, acp_tx).await,
            }
        }
        RemoteCommand::Flow { action, session_id, result } => {
            let outcome = super::flow::run(action, &session_id, state, client, remote_srv, bins, acp_tx).await;
            let _ = result.send(outcome);
        }
        RemoteCommand::Cancel => {
            if let (Some(c), Some(sid)) = (client.as_ref(), state.session_id.as_deref()) {
                let _ = c.session_cancel(sid);
            }
            cancel_permissions(&mut state.pending_permission, &mut state.permission_queue, client);
            // A cancelled turn can still emit PromptFinished and trigger queued work.
            state.rollover = RolloverPhase::Idle;
            clear_queued_prompts(state, client, remote_srv).await;
        }
        RemoteCommand::SetMode { mode_id } => {
            apply_mode_selection(&mode_id, &mode_id, state, client, bins, acp_tx).await;
        }
        RemoteCommand::SetModel { model_id } => {
            apply_model_selection(&model_id, &model_id, state, client).await;
            sync_remote_sessions(state, remote_srv).await;
        }
        RemoteCommand::SetEffort { effort } => {
            let changed = !state.current_effort().eq_ignore_ascii_case(&effort);
            if state.set_effort(&effort) && changed && state.backend == BackendKind::Claude && !state.turn_active {
                restart_claude_worker(state, client, bins, acp_tx).await;
            }
            sync_remote_sessions(state, remote_srv).await;
        }
        RemoteCommand::RenameSession { session_id, title, result } => {
            let clean = session_meta::clean_title(&title);
            let outcome = if clean.is_empty() {
                Err("Session title cannot be empty".to_owned())
            } else {
                let active_id = state.session_id.clone().unwrap_or_else(|| "live".to_owned());
                let target_backend = state
                    .sessions
                    .iter()
                    .find(|s| s.id == session_id)
                    .map(|s| s.backend)
                    .or_else(|| (session_id == active_id).then_some(state.backend));
                if let Some(backend) = target_backend {
                    if let Some(renamed) = rename_session(state, client, true, backend, &session_id, &clean) {
                        bins.sessions.send_modify(|saved| {
                            if let Some(row) = saved.iter_mut().find(|s| s.matches(backend, Some(&session_id))) {
                                row.title = renamed.clone();
                            }
                        });
                        let snap = build_remote_snapshot(state);
                        let mut session = crate::orbit::remote::session_json(&snap);
                        if session_id != active_id {
                            session["id"] = json!(session_id);
                            session["title"] = json!(renamed);
                        }
                        if let Some(srv) = remote_srv.as_ref() {
                            srv.update_snapshot(snap).await;
                            srv.broadcast_json(json!({ "type": "sessions:list", "sessions": [session.clone()] }));
                        }
                        Ok(session)
                    } else {
                        Err("Could not rename session".to_owned())
                    }
                } else {
                    Err(format!("Session '{session_id}' not found"))
                }
            };
            let _ = result.send(outcome);
        }
        RemoteCommand::PinSession { session_id, pinned, result } => {
            let active_id = state.session_id.clone().unwrap_or_else(|| "live".to_owned());
            let target_backend = state
                .sessions
                .iter()
                .find(|s| s.id == session_id)
                .map(|s| s.backend)
                .or_else(|| (session_id == active_id).then_some(state.backend));
            let outcome = if let Some(backend) = target_backend {
                if super::pin_session(state, client, true, backend, &session_id, pinned) {
                    bins.sessions.send_modify(|saved| {
                        if let Some(row) = saved.iter_mut().find(|s| s.matches(backend, Some(&session_id))) {
                            row.pinned = pinned;
                        }
                        saved.sort_by_key(|s| (std::cmp::Reverse(s.pinned), std::cmp::Reverse(s.updated_ms)));
                    });
                    let snap = build_remote_snapshot(state);
                    let mut session = crate::orbit::remote::session_json(&snap);
                    if session_id != active_id {
                        session["id"] = json!(session_id);
                        session["pinned"] = json!(pinned);
                    }
                    if let Some(srv) = remote_srv.as_ref() {
                        srv.update_snapshot(snap).await;
                        srv.broadcast_json(json!({ "type": "sessions:list", "sessions": [session.clone()] }));
                    }
                    Ok(session)
                } else {
                    Err("Could not update session pin".to_owned())
                }
            } else {
                Err(format!("Session '{session_id}' not found"))
            };
            let _ = result.send(outcome);
        }
        RemoteCommand::DeleteSessions { session_ids, result } => {
            let mut deleted = Vec::new();
            for id in session_ids {
                if id.is_empty() {
                    continue;
                }
                let active_id = state.session_id.as_deref().unwrap_or("live");
                let backend = state
                    .sessions
                    .iter()
                    .find(|s| s.id == id)
                    .map(|s| s.backend)
                    .unwrap_or(state.backend);
                if id == active_id {
                    if let (Some(c), Some(sid)) = (client.as_ref(), state.session_id.as_deref()) {
                        let _ = c.session_cancel(sid);
                    }
                    state.pending_permission = None;
                    state.permission_queue.clear();
                }
                if delete_session(state, client, true, backend, &id) {
                    bins.sessions.send_modify(|saved| saved.retain(|row| !row.matches(backend, Some(&id))));
                }
                deleted.push(id);
            }
            sync_remote_sessions(state, remote_srv).await;
            let _ = result.send(Ok(deleted));
        }
        RemoteCommand::SetCwd { session_id: _, cwd, create_new, result } => {
            if !std::path::Path::new(&cwd).is_dir() {
                let _ = result.send(Err(format!("Directory not found: {cwd}")));
            } else {
                state.cwd = cwd.clone();
                state.config.push_workspace(&cwd);
                state.config.save();
                if !state.workspaces.iter().any(|w| w.eq_ignore_ascii_case(&cwd)) {
                    state.workspaces.insert(0, cwd.clone());
                }
                if create_new {
                    crate::orbit::session_journal::reset(state);
                    state.reset_conversation();
                    if state.backend == BackendKind::Agy {
                        if let Some(c) = client.as_ref() {
                            let _ = c.session_new(&cwd).await;
                            let _ = c.session_list(&cwd).await;
                        }
                    } else {
                        switch_backend(state.backend, &ResumeMode::Fresh, state, client, bins, acp_tx).await;
                    }
                } else if state.backend == BackendKind::Claude && !state.turn_active {
                    restart_claude_worker(state, client, bins, acp_tx).await;
                }
                let snap = build_remote_snapshot(state);
                let session = crate::orbit::remote::session_json(&snap);
                if let Some(srv) = remote_srv.as_ref() {
                    srv.update_snapshot(snap).await;
                    srv.broadcast_json(json!({ "type": "sessions:list", "sessions": [session.clone()] }));
                }
                let _ = result.send(Ok((session, cwd)));
            }
        }
        RemoteCommand::RefreshUsage { result } => {
            let _ = result.send(state.limits.clone());
        }
        RemoteCommand::PermissionRespond {
            rpc_id,
            option_id,
            cancelled,
            answers,
            result,
        } => {
            let response = match (cancelled, answers.as_ref(), option_id.as_deref()) {
                (true, _, _) => Some(Reply::Cancel),
                (false, Some(picks), Some("answer")) => Some(Reply::Answers(picks)),
                (false, None, Some(id)) => Some(Reply::Option(id)),
                _ => None,
            };
            let sent = rpc_id.as_u64().zip(response).and_then(|(id, reply)| {
                respond(state, client, id, reply, false)
            });
            let _ = result.send(sent.is_some());
            if let (Some(chosen), Some(srv)) = (sent, remote_srv.as_ref()) {
                srv.broadcast_json(json!({
                    "type": "acp:permission_resolved",
                    "rpcId": rpc_id,
                    "outcome": if cancelled { json!({"outcome":"cancelled"}) } else { json!({"outcome":"selected","optionId": chosen}) }
                }));
            }
        }
    }
}

pub(crate) async fn sync_remote_sessions(state: &AppState, remote_srv: &Option<RemoteServer>) {
    if let Some(srv) = remote_srv.as_ref() {
        let snap = build_remote_snapshot(state);
        let session = crate::orbit::remote::session_json(&snap);
        srv.update_snapshot(snap).await;
        srv.broadcast_json(json!({ "type": "sessions:list", "sessions": [session] }));
    }
}
