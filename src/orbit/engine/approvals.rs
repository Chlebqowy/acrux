//! Resolve exactly the displayed card. Backend RPC IDs are private to the worker.
use super::*;

pub(crate) enum Reply<'a> {
    Kinds(&'a [&'a str]),
    Option(&'a str),
    Answers(&'a question::Answers),
    Cancel,
}

/// Outer None is a rejected or undelivered reply. A successful cancellation has no option.
pub(crate) fn respond(
    state: &mut AppState,
    client: &Option<AgentClient>,
    id: u64,
    reply: Reply<'_>,
    demo: bool,
) -> Option<Option<String>> {
    let req = state.pending_permission.as_ref().filter(|r| r.card_id == id)?;
    let questions = question::questions(req);
    let mut input = std::borrow::Cow::Borrowed(req.raw_input.as_str());
    let chosen = match reply {
        Reply::Cancel => None,
        Reply::Answers(picks) => {
            if questions.is_empty() || picks.len() != questions.len() || !questions.iter().all(|q| {
                picks.iter().any(|(name, labels)| name == &q.question && !labels.is_empty()
                    && labels.iter().all(|l| !l.trim().is_empty()))
            }) {
                return None;
            }
            input = question::answered_input(&req.raw_input, picks).into();
            Some("allow_once")
        }
        other => {
            let option = match other {
                Reply::Kinds(kinds) => req.find_option(kinds),
                Reply::Option(id) => req.options.iter().find(|o| o.option_id == id),
                _ => unreachable!(),
            }?;
            if !questions.is_empty() && !option.kind.starts_with("reject") {
                state.set_toast("Pick an answer in the question card");
                return None;
            }
            Some(option.option_id.as_str())
        }
    };
    if !demo && !client.as_ref().is_some_and(|c| {
        c.respond_permission(req.rpc_id.clone(), chosen, &input).is_ok()
    }) {
        state.error_banner = Some("Could not send the response. Check the connection and retry.".into());
        return None;
    }
    let chosen = chosen.map(str::to_owned);
    state.advance_permission_queue();
    state.set_toast("Response sent");
    Some(chosen)
}
