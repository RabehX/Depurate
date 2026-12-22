//! Counts the different videos watched today, for the daily limit.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::clock::local_date;
use crate::config::data_dir;
use crate::files::save_private;
use crate::sync::lock;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Usage {
    date: String,
    videos: BTreeSet<String>,
}

pub struct DailyTracker {
    path: PathBuf,
    usage: Mutex<Usage>,
}

impl DailyTracker {
    pub fn load() -> Self {
        Self::load_from(data_dir().join("daily_usage.json"))
    }

    pub fn load_from(path: PathBuf) -> Self {
        let saved = fs::read(&path).ok().and_then(|raw| serde_json::from_slice(&raw).ok());
        Self { path, usage: Mutex::new(saved.unwrap_or_default()) }
    }

    /// Counts a video, unless it is over the limit. Then this returns how many were watched. Videos
    /// that were already watched today stay allowed.
    pub fn check_and_record(&self, video_id: &str, limit: u32) -> Option<u32> {
        if limit == 0 {
            return None;
        }
        let mut usage = self.today();
        let watched = usage.videos.len() as u32;
        if usage.videos.contains(video_id) {
            return None;
        }
        if watched >= limit {
            return Some(watched);
        }
        usage.videos.insert(video_id.to_owned());
        if let Err(e) = self.save(&usage) {
            eprintln!("[depurate] {e}");
        }
        None
    }

    pub fn count_today(&self) -> u32 {
        self.today().videos.len() as u32
    }

    pub fn reset_today(&self) -> Result<(), String> {
        let mut usage = self.today();
        usage.videos.clear();
        self.save(&usage)
    }

    /// Today's list. It starts empty after midnight.
    fn today(&self) -> MutexGuard<'_, Usage> {
        let mut usage = lock(&self.usage);
        let today = local_date();
        if usage.date != today {
            *usage = Usage { date: today, videos: BTreeSet::new() };
        }
        usage
    }

    fn save(&self, usage: &Usage) -> Result<(), String> {
        let body = serde_json::to_vec(usage).map_err(|e| format!("serialize daily usage: {e}"))?;
        save_private(&self.path, &body)
    }
}
