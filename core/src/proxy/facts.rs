//! What the counters and other services know about the video a response is for.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tokio::task::JoinHandle;
use tokio::time::{timeout_at, Instant};

use crate::daemon::DaemonState;
use crate::integrations::{RydVotes, SkipSegment};
use crate::media::Track;
use crate::mutator::{ExternalEnrichment, Policy, VideoMeta};

/// A page is not held back any longer than this for its dislike count.
const VOTES_WAIT: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub struct Facts {
    pub policy: Arc<Policy>,
    pub state: Arc<DaemonState>,
}

impl Facts {
    /// What the player needs. Also tells the rest of the daemon that this video is about to play.
    pub async fn for_player(&self, video: &VideoMeta) -> ExternalEnrichment {
        let (cfg, state) = (&self.policy.cfg, &self.state);
        let mut facts = ExternalEnrichment { shown_title: video.title.clone(), ..Default::default() };
        let Some(id) = &video.video_id else { return facts };
        state.session.set_video_id(id);
        self.tell_media_controller(id, video);
        let limit = cfg.feed.daily_video_limit;
        facts.daily_limit_blocked = state.daily.check_and_record(id, limit).map(|watched| (watched, limit));
        if facts.daily_limit_blocked.is_some() {
            return facts;
        }
        self.fetch_segments(id);

        let on = &cfg.integrations;
        let dearrow_timeout = Duration::from_millis(on.dearrow_timeout_ms);
        (facts.dearrow_title, facts.original_title) = tokio::join!(
            when(on.dearrow, state.integrations.dearrow_title(id, dearrow_timeout)),
            when(
                on.restore_original_titles && !on.dearrow,
                state.metadata.original_title(id, Duration::from_millis(800))
            ),
        );
        facts
    }

    /// Asks for the votes on a video, when the page shows them or a mix depends on them.
    pub fn ask_votes(&self, votes: &mut Votes, id: &str, is_mix: bool) {
        let on = &self.policy.cfg.integrations;
        if on.ryd || (on.queue_likes_min > 0 && is_mix) {
            let (id, state) = (id.to_owned(), Arc::clone(&self.state));
            votes.ask(async move { state.integrations.votes(&id).await });
        }
    }

    /// Adds the votes, and moves a mix on to its next video when this one has too few likes.
    pub async fn add_votes(&self, facts: &mut ExternalEnrichment, votes: &mut Votes, video: &VideoMeta, is_mix: bool) {
        let Some(votes) = votes.get().await else { return };
        (facts.ryd_likes, facts.ryd_dislikes) = (votes.likes, votes.dislikes);
        let is_unpopular = votes.likes.is_some_and(|likes| likes < self.policy.cfg.integrations.queue_likes_min);
        let end_ms = video.duration_ms.filter(|&duration| duration > 2000);
        if let (true, Some(id), Some(end_ms)) = (is_mix && is_unpopular, &video.video_id, end_ms) {
            let whole = SkipSegment { start_ms: 0, end_ms, category: "low_likes".into() };
            self.state.media.set_segments(id.clone(), vec![whole]);
        }
    }

    fn tell_media_controller(&self, id: &str, video: &VideoMeta) {
        let VideoMeta { title, author, duration_ms, is_live, .. } = video;
        self.state.media.set_track(Track {
            video_id: id.to_owned(),
            title: title.clone().unwrap_or_default(),
            artist: author.clone().unwrap_or_default(),
            duration_ms: duration_ms.unwrap_or(0),
            is_live: *is_live,
        });
    }

    fn fetch_segments(&self, id: &str) {
        let on = &self.policy.cfg.integrations;
        if !on.sponsorblock && !on.sponsorblock_jump_highlight {
            return;
        }
        let (id, facts) = (id.to_owned(), self.clone());
        tokio::spawn(async move {
            let segments = facts.state.integrations.segments(&id, &facts.policy.cfg.integrations).await;
            facts.state.media.set_segments(id, segments);
        });
    }
}

/// The votes on one video. They are asked for once, while other work goes on.
#[derive(Default)]
pub enum Votes {
    #[default]
    NotAsked,
    Asked {
        answer: JoinHandle<Option<RydVotes>>,
        wait_until: Instant,
    },
    Known(Option<RydVotes>),
}

impl Votes {
    pub fn ask(&mut self, answer: impl Future<Output = Option<RydVotes>> + Send + 'static) {
        if matches!(self, Self::NotAsked) {
            *self = Self::Asked { answer: tokio::spawn(answer), wait_until: Instant::now() + VOTES_WAIT };
        }
    }

    /// Waits for the answer, but not for long. A late answer is still kept for the next time.
    async fn get(&mut self) -> Option<RydVotes> {
        if let Self::Asked { answer, wait_until } = self {
            let answer = timeout_at(*wait_until, answer).await.ok()?;
            *self = Self::Known(answer.ok().flatten());
        }
        match self {
            Self::Known(votes) => *votes,
            _ => None,
        }
    }
}

async fn when<T>(wanted: bool, lookup: impl Future<Output = Option<T>>) -> Option<T> {
    if wanted {
        lookup.await
    } else {
        None
    }
}
