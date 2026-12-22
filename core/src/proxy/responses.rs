//! Edits one API response: read it, look up what the edit needs, edit, and note what was missing.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use tokio::task::JoinSet;
use tokio::time::timeout;

use super::facts::{Facts, Votes};
use super::isolated;
use crate::compression::decompress_body;
use crate::daemon::DaemonState;
use crate::mutator::{describe_response, is_mix, mutate_response, ExternalEnrichment, Lookups, Policy};
use crate::proto::validate;

const COMMENTS: &str = "/youtubei/v1/next";
/// Comments are not held back any longer than this for the names of their authors.
const NAMES_WAIT: Duration = Duration::from_secs(1);

/// Returns the edited body without compression, or `None` to pass the original on.
pub async fn edit_response(
    path: &str,
    encoding: &str,
    packed: Bytes,
    policy: &Arc<Policy>,
    state: &Arc<DaemonState>,
) -> Option<Vec<u8>> {
    let read = {
        let (path, encoding, policy) = (path.to_owned(), encoding.to_owned(), Arc::clone(policy));
        move || -> Result<_, String> {
            let body = decompress_body(&encoding, &packed)?;
            validate(&body).map_err(|e| e.to_string())?;
            let about = describe_response(&path, &body, &policy.rules);
            Ok((body, about))
        }
    };
    let (body, (mut video, playlist)) = match isolated("reading a response", read).await? {
        Ok(read) => read,
        Err(e) => {
            warn_rarely!("cannot read {path} ({encoding}): {e}");
            return None;
        }
    };

    let look_up = Facts { policy: Arc::clone(policy), state: Arc::clone(state) };
    let facts = match path {
        "/youtubei/v1/player" => look_up.for_player(&video).await,
        "/youtubei/v1/next" => {
            let is_mix = playlist.as_deref().is_some_and(is_mix);
            let mut facts = ExternalEnrichment::default();
            // This page does not always say which video it is for.
            video.video_id = video.video_id.or_else(|| state.session.video_id());
            if let Some(id) = &video.video_id {
                state.session.set_video_id(id);
                let mut votes = Votes::default();
                look_up.ask_votes(&mut votes, id, is_mix);
                look_up.add_votes(&mut facts, &mut votes, &video, is_mix).await;
            }
            facts
        }
        _ => ExternalEnrichment::default(),
    };
    edit_message(path, body, facts, policy, state).await
}

/// Edits a message that can be read, counts what was done, and looks up names that were missing.
pub async fn edit_message(
    path: &str,
    body: Bytes,
    facts: ExternalEnrichment,
    policy: &Arc<Policy>,
    state: &Arc<DaemonState>,
) -> Option<Vec<u8>> {
    let facts = Arc::new(facts);
    let edit = || {
        let (path, body, facts) = (path.to_owned(), body.clone(), Arc::clone(&facts));
        let (policy, state) = (Arc::clone(policy), Arc::clone(state));
        isolated("editing a response", move || {
            let lists = (Some(&state.aislist), Some(&state.ai_artists), Some(&state.metadata));
            let lookups = Lookups { aislist: lists.0, ai_artists: lists.1, metadata: lists.2 };
            mutate_response(&path, &body, &policy, &facts, lookups)
        })
    };
    let (mut edited, mut outcome) = edit().await?;
    if path == COMMENTS && !outcome.uncached.handles.is_empty() {
        look_up_names(&outcome.uncached.handles, state).await;
        (edited, outcome) = edit().await?;
    }
    debug!("edited {path}: {outcome:?}");
    if edited.is_some() {
        state.stats.record_outcome(&outcome);
    }
    if let Some(wanted) = outcome.wanted {
        state.wanted_formats.insert(&wanted.stream.clone(), Arc::new(wanted));
    }
    let uncached = outcome.uncached;
    if !uncached.handles.is_empty() || !uncached.video_ids.is_empty() {
        let state = Arc::clone(state);
        tokio::spawn(async move {
            state.metadata.prefetch(&uncached.handles, &uncached.video_ids).await;
        });
    }
    edited
}

/// Asks for all of these names at once. Those that take too long are there for the next page.
async fn look_up_names(handles: &[String], state: &Arc<DaemonState>) {
    let mut lookups = JoinSet::new();
    for handle in handles {
        let (handle, state) = (handle.clone(), Arc::clone(state));
        lookups.spawn(async move { state.metadata.look_up_name(&handle).await });
    }
    let _ = timeout(NAMES_WAIT, async { while lookups.join_next().await.is_some() {} }).await;
    lookups.detach_all();
}
