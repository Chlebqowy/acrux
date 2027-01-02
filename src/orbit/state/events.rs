//! Apply worker events to the tab, including peer history and permission state.
use super::*;

/// The note a turn the user stopped leaves as the last item.
pub(crate) const TURN_CANCELLED: &str = "Turn cancelled.";

impl AppState {
    pub fn handle_acp_event(&mut self, ev: AcpEvent) {
        match ev {
            AcpEvent::RawLog(entry) => {
                if self.acp_log.len() >= 400 {
                    self.acp_log.pop_front();
                }
                self.acp_log.push_back(entry.into());
            }
            AcpEvent::Connected {
                agent_name,
                agent_version,
            } => {
                self.connection = ConnectionState::Connected;
                self.agent_name = agent_name;
                self.agent_version = agent_version;
                self.error_banner = None;
            }
            AcpEvent::SessionReady {
                session_id,
                modes,
                current_mode,
                models,
                current_model,
            } => {
                if !cfg!(test) && self.opening_session_id.is_none() {
                    let key = format!("{}:{session_id}", self.backend.short_label());
                    if let Err(error) = acrux_core::register(&key, crate::orbit::visibility::viewer(), "") {
                        eprintln!("Cannot register session: {error}");
                    }
                }
                self.opening_session_id = None;
                self.session_id = Some(session_id.clone());
                self.connection = ConnectionState::Connected;
                self.error_banner = None;
                self.token_limit_error = None;
                if !modes.is_empty() {
                    self.modes = modes;
                }
                if let Some(m) = current_mode {
                    self.current_mode = m;
                }
                if !models.is_empty() {
                    self.models = models;
                }
                if let Some(m) = current_model {
                    self.current_model = m;
                }
                if !self.sessions.iter().any(|s| s.matches(self.backend, Some(&session_id))) {
                    self.sessions.insert(
                        0,
                        SessionSummary {
                            backend: self.backend,
                            updated_ms: chrono::Utc::now().timestamp_millis(),
                            id: session_id,
                            title: "Current session".to_string(),
                            cwd: self.cwd.clone(),
                            updated_at: "now".to_string(),
                            pinned: false,
                        },
                    );
                }
                self.order_sessions();
            }
            AcpEvent::SessionList(list) => {
                if !self.remote_peer {
                    self.update_saved_sessions(&list);
                }
            }
            AcpEvent::Peer(change) => self.apply_peer_change(*change),
            AcpEvent::PeerSessions(list) => {
                if self.remote_peer {
                    self.sessions = list;
                    self.order_sessions();
                }
            }
            AcpEvent::AgentMessageChunk(chunk) => {
                self.token_limit_error = None;
                self.measure_stream(&chunk);
                self.ensure_streaming_assistant();
                if let Some(StreamItem::Assistant { markdown, .. }) = self.items.last_mut() {
                    std::sync::Arc::make_mut(markdown).push_str(&chunk);
                    let delta = (chunk.len() as u64 / 4).max(1);
                    self.output_tokens = self.output_tokens.saturating_add(delta);
                    self.used_tokens = self.used_tokens.saturating_add(delta);
                }
                if self.turn_active && self.turn_started_at.is_some() {
                    self.thought_started_at = Some(Instant::now());
                }
            }
            AcpEvent::AgentThoughtChunk(chunk) => {
                self.measure_stream(&chunk);
                if let Some(StreamItem::Assistant { streaming, markdown, .. }) = self.items.last_mut()
                    && *streaming
                    && !markdown.trim_matches('\n').is_empty()
                {
                    *streaming = false;
                }
                self.ensure_streaming_assistant();
                if let Some(StreamItem::Assistant {
                    thought,
                    thought_seconds,
                    ..
                }) = self.items.last_mut()
                {
                    std::sync::Arc::make_mut(thought).push_str(&chunk);
                    if self.turn_active && self.turn_started_at.is_some() {
                        let start = *self.thought_started_at.get_or_insert_with(Instant::now);
                        *thought_seconds = Some(start.elapsed().as_secs_f32());
                    }
                }
            }
            AcpEvent::UserMessageChunk(chunk) => {
                if let Some(StreamItem::Assistant { streaming, .. }) = self.items.last_mut() {
                    *streaming = false;
                }
                self.items.push(StreamItem::User {
                    text: chunk,
                    timestamp: String::new(),
                    delivered: true,
                });
            }
            AcpEvent::ToolCall(payload) => {
                self.upsert_tool(payload, true);
            }
            AcpEvent::ToolCallUpdate(payload) => {
                self.upsert_tool(payload, false);
            }
            AcpEvent::SubagentMessage { parent_id, text } => {
                if let Some(t) = self.tools.iter_mut().rev().find(|t| t.id == parent_id) {
                    t.agent_text = Some(match t.agent_text.take() {
                        Some(prev) if !prev.is_empty() => format!("{prev}\n\n{text}"),
                        _ => text,
                    });
                }
            }
            AcpEvent::PlanUpdate(entries) => {
                self.plan = entries;
            }
            AcpEvent::ModeChanged(mode_id) => {
                let is_std = matches!(self.backend, BackendKind::Agy | BackendKind::Claude);
                if is_std
                    && mode_id.eq_ignore_ascii_case("default")
                    && matches!(self.current_mode.as_str(), "auto" | "manual")
                {
                    // Both `auto` and `manual` run `agy` / `claude` in `default`; Orbit's mode is the source of truth.
                } else {
                    self.current_mode = crate::orbit::modes::normalize_mode(self.backend, &mode_id).to_string();
                }
            }
            AcpEvent::ModelChanged(model_id) => {
                self.current_model = model_id;
            }
            AcpEvent::ModelsUpdated(models) => {
                if self.backend == BackendKind::Codex || !models.is_empty() {
                    self.models = models;
                }
            }
            AcpEvent::CommandsUpdated(cmds) => {
                if !cmds.is_empty() {
                    for c in cmds {
                        if !self.slash_commands.iter().any(|x| x.name == c.name) {
                            self.slash_commands.push(c);
                        }
                    }
                }
            }
            AcpEvent::UsageUpdated { used_tokens, max_tokens, turn_cost, tokens_per_sec } => {
                if used_tokens > 0 {
                    self.used_tokens = used_tokens;
                }
                if max_tokens > 0 {
                    self.max_tokens = max_tokens;
                    self.reported_window = Some((self.current_model.clone(), max_tokens));
                }
                if let Some(cost) = turn_cost {
                    // A message steered into the turn ends it with a second result.
                    let earlier = self.cost_usd.filter(|_| self.cost_reported).unwrap_or(0.0);
                    self.cost_usd = Some(earlier + cost);
                    self.cost_reported = true;
                }
                if tokens_per_sec.is_some() {
                    self.tokens_per_sec = tokens_per_sec;
                }
            }
            AcpEvent::SessionUsage { id, usage } => {
                if self.session_id.as_deref() == Some(id.as_str()) {
                    self.apply_usage(*usage);
                }
            }
            AcpEvent::ClaudeRateLimit(_) => {}
            AcpEvent::ShellFinished { id, markdown } => crate::orbit::shell_run::finish(self, id, markdown),
            AcpEvent::PermissionResolved(rpc_id) => self.drop_permission(&rpc_id),
            AcpEvent::PermissionRequested(req) => {
                if self.pending_permission.is_none() {
                    self.pending_permission = Some(req);
                } else {
                    self.permission_queue.push_back(req);
                }
            }
            AcpEvent::LocalStatus(msg) => {
                self.local_status = if msg.trim().is_empty() {
                    None
                } else {
                    Some(msg)
                };
            }
            AcpEvent::FilesChanged(files) => {
                let turn_key = self
                    .items
                    .iter()
                    .rposition(|i| matches!(i, StreamItem::User { .. }))
                    .unwrap_or(usize::MAX);
                let entry = self.turn_changed_files.entry(turn_key).or_default();
                for file in files {
                    if !entry.iter().any(|existing| existing.eq_ignore_ascii_case(&file)) {
                        entry.push(file);
                    }
                }
            }
            AcpEvent::PromptFinished { stop_reason } => {
                self.local_status = None;
                self.turn_active = false;
                self.thought_started_at = None;
                self.turn_started_wall = None;
                let elapsed = self.turn_started_at.map(|t| t.elapsed().as_secs_f32());
                for item in &mut self.items {
                    if let StreamItem::Assistant { streaming, .. } = item {
                        *streaming = false;
                    }
                }
                if let Some(StreamItem::Assistant {
                    elapsed_secs,
                    ..
                }) = self.items.last_mut()
                {
                    *elapsed_secs = elapsed;
                }
                if matches!(stop_reason.as_str(), "cancelled" | "error") {
                    for tool in &mut self.tools {
                        if tool.status.is_active() {
                            tool.status = ToolCallStatus::Failed;
                        }
                    }
                    for agent in &mut self.subagents {
                        if agent.status.is_active() {
                            agent.status = ToolCallStatus::Failed;
                        }
                    }
                }
                if stop_reason == "cancelled" {
                    self.items.push(StreamItem::SystemNote {
                        text: TURN_CANCELLED.to_string(),
                        is_error: false,
                    });
                }
            }
            AcpEvent::RpcError { context, message } => {
                if !is_auxiliary_rpc_error(&context) {
                    self.local_status = None;
                    self.turn_active = false;
                    self.thought_started_at = None;
                    for item in &mut self.items {
                        if let StreamItem::Assistant { streaming, .. } = item {
                            *streaming = false;
                        }
                    }
                    if matches!(self.items.last(), Some(StreamItem::User { .. })) {
                        self.mark_last_user_undelivered();
                    }
                }
                if is_token_limit_message(&message) {
                    self.token_limit_error = Some(message);
                } else {
                    self.error_banner = Some(format!("{context}: {message}"));
                }
                if matches!(context.as_str(), "session/new" | "session/load" | "initialize") {
                    self.opening_session_id = None;
                    self.connection = ConnectionState::Error;
                }
            }
            AcpEvent::Disconnected(reason) => {
                self.pending_permission = None;
                self.permission_queue.clear();
                self.background_tasks.clear();
                self.opening_session_id = None;
                self.local_status = None;
                self.turn_active = false;
                self.thought_started_at = None;
                self.connection = ConnectionState::Error;
                if matches!(self.items.last(), Some(StreamItem::User { .. })) {
                    self.mark_last_user_undelivered();
                }
                if is_token_limit_message(&reason) {
                    self.token_limit_error = Some(reason);
                } else {
                    self.error_banner = Some(reason);
                }
            }
            AcpEvent::BackgroundTask { id, running } => {
                if running {
                    self.background_tasks.insert(id);
                } else {
                    self.background_tasks.remove(&id);
                }
            }
            AcpEvent::PeerCreated(session) => {
                let pending = self.peer_pending_prompt.take();
                self.reset_conversation();
                self.peer_pending_prompt = pending;
                self.set_backend(session.backend);
                self.agent_name = session.backend.label().to_owned();
                self.session_id = Some(session.id.clone());
                self.cwd.clone_from(&session.cwd);
                self.sessions.retain(|s| !s.matches(session.backend, Some(&session.id)));
                self.sessions.insert(0, session);
                self.order_sessions();
                self.connection = ConnectionState::Connected;
                self.apply_peer_settings();
            }
            AcpEvent::PeerMoved { from, to } => {
                // Only a tab still showing the old conversation follows; its history is asked for already.
                if self.session_id.as_deref() == Some(from.as_str()) {
                    let pending = self.peer_pending_prompt.take();
                    self.reset_conversation();
                    self.peer_pending_prompt = pending;
                    self.session_id = Some(to);
                    self.connection = ConnectionState::Connected;
                    self.apply_peer_settings();
                }
            }
            AcpEvent::PeerHistory { id, events, streaming } => {
                if self.session_id.as_deref() == Some(&id) {
                    self.items.clear();
                    self.turn_changed_files.clear();
                    self.tools.clear();
                    self.turn_active = false;
                    self.thought_started_at = None;
                    for event in events {
                        self.handle_acp_event(event);
                    }
                    self.runtime_context_sent = !self.items.is_empty();
                    self.turn_active = streaming;
                    if !streaming {
                        for item in &mut self.items {
                            if let StreamItem::Assistant { streaming, .. } = item {
                                *streaming = false;
                            }
                        }
                    }
                }
            }
            AcpEvent::WorkerEvent { .. } | AcpEvent::PeerUpdate { .. } | AcpEvent::LocalHistory { .. }
            | AcpEvent::QueuedDelivered(_) => {}
        }
    }
}
