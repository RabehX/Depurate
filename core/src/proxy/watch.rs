//! Edits the page of a video while it is still arriving.
//!
//! YouTube sends the player first and the page around it after that, each part as a field of its own.
//! Every part goes on to the app as soon as it is edited, so the video does not wait for its page.

use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::channel::Sender;
use http_body_util::{BodyExt, Channel};
use hyper::body::Incoming;
use tokio::time::timeout;

use super::facts::{Facts, Votes};
use super::isolated;
use super::responses::edit_message;
use crate::compression::Unpacker;
use crate::daemon::DaemonState;
use crate::http_client::{BoxError, ProxyBody};
use crate::mutator::{describe_response, is_mix, ExternalEnrichment, Policy, VideoMeta};
use crate::proto::{find_path, first_field_size};

pub const GET_WATCH: &str = "/youtubei/v1/get_watch";
/// No real part comes close.
const MAX_PART: usize = 16 * 1024 * 1024;
const LONGEST_PAUSE: Duration = Duration::from_secs(25);

/// Returns the edited page, without compression. It can be read while the original is still arriving.
pub fn edit_while_arriving(
    original: Incoming,
    unpacker: Unpacker,
    policy: &Arc<Policy>,
    state: &Arc<DaemonState>,
) -> ProxyBody {
    let (mut app, body) = Channel::new(4);
    let look_up = Facts { policy: Arc::clone(policy), state: Arc::clone(state) };
    tokio::spawn(async move {
        if let Err(e) = WatchPage::new(look_up).pass_on(original, unpacker, &mut app).await {
            warn_rarely!("the page of a video was cut off: {e}");
            app.abort(e);
        }
    });
    body.boxed()
}

/// What is known so far about the page that is arriving.
pub struct WatchPage {
    pub look_up: Facts,
    video: VideoMeta,
    facts: ExternalEnrichment,
    pub votes: Votes,
    is_mix: bool,
    was_edited: bool,
}

impl WatchPage {
    pub fn new(look_up: Facts) -> Self {
        Self {
            look_up,
            video: VideoMeta::default(),
            facts: ExternalEnrichment::default(),
            votes: Votes::default(),
            is_mix: false,
            was_edited: false,
        }
    }

    async fn pass_on(
        mut self,
        mut original: Incoming,
        mut unpacker: Unpacker,
        app: &mut Sender<Bytes, BoxError>,
    ) -> Result<(), BoxError> {
        let mut arrived = Vec::new();
        let mut is_readable = true;
        while let Some(frame) = timeout(LONGEST_PAUSE, original.frame()).await? {
            let Ok(packed) = frame?.into_data() else { continue };
            unpacker.feed(&packed, &mut arrived)?;
            while is_readable && !arrived.is_empty() {
                match first_field_size(&arrived) {
                    Ok(Some(size)) => {
                        let rest = arrived.split_off(size);
                        let part = Bytes::from(std::mem::replace(&mut arrived, rest));
                        debug!("{} bytes of a video's page arrived", part.len());
                        let edited = self.edit(part.clone()).await.map_or(part, Bytes::from);
                        if app.send_data(edited).await.is_err() {
                            return Ok(()); // The app does not want it any more.
                        }
                    }
                    Ok(None) if arrived.len() < MAX_PART => break,
                    unreadable => {
                        warn_rarely!("cannot read the page of a video, so it is passed on unchanged: {unreadable:?}");
                        is_readable = false;
                    }
                }
            }
            if !is_readable && app.send_data(std::mem::take(&mut arrived).into()).await.is_err() {
                return Ok(());
            }
        }
        if !unpacker.is_complete() {
            return Err("truncated compressed stream".into());
        }
        if !arrived.is_empty() {
            let _ = app.send_data(arrived.into()).await;
        }
        Ok(())
    }

    /// Edits one part. Returns `None` to pass it on unchanged.
    pub async fn edit(&mut self, part: Bytes) -> Option<Vec<u8>> {
        let (policy, state) = (Arc::clone(&self.look_up.policy), Arc::clone(&self.look_up.state));
        let describe = {
            let (part, policy) = (part.clone(), Arc::clone(&policy));
            move || describe_response(GET_WATCH, &part, &policy.rules)
        };
        let (video, playlist) = isolated("reading a response", describe).await?;
        if let Some(id) = &video.video_id {
            self.facts = self.look_up.for_player(&video).await;
            if self.facts.daily_limit_blocked.is_none() {
                self.look_up.ask_votes(&mut self.votes, id, false);
            }
            self.video = video;
        } else if video.title.is_some() {
            self.facts.shown_title = video.title;
        }
        if find_path(&part, &[1, 3]).is_some() {
            self.add_page_facts(playlist.as_deref()).await;
        }

        let edited = edit_message(GET_WATCH, part, self.facts.clone(), &policy, &state).await;
        if edited.is_some() && !std::mem::replace(&mut self.was_edited, true) {
            state.stats.requests_mutated.fetch_add(1, Relaxed);
        }
        edited
    }

    async fn add_page_facts(&mut self, playlist: Option<&str>) {
        self.is_mix |= playlist.is_some_and(is_mix);
        if let (Some(id), None) = (&self.video.video_id, self.facts.daily_limit_blocked) {
            self.look_up.ask_votes(&mut self.votes, id, self.is_mix);
            self.look_up.add_votes(&mut self.facts, &mut self.votes, &self.video, self.is_mix).await;
        }
    }
}
