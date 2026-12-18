//! The sync job: at most one at a time, with a status anyone can read.
//!
//! The API starts a sync and returns at once; the shell's background worker
//! and the web client then poll the status. The last successful sync is kept
//! across failed ones, so "last synced" stays truthful after an error.

use std::future::Future;
use std::sync::{Arc, Mutex};

use serde::Serialize;

use crate::sync::{unix_now, Phase, SyncError, SyncReport};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Idle,
    Running,
    Succeeded,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LastSync {
    pub finished_unix: u64,
    pub report: SyncReport,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct JobStatus {
    pub state: JobState,
    /// While running: where it is.
    pub progress: Option<Phase>,
    pub started_unix: Option<u64>,
    pub finished_unix: Option<u64>,
    /// When the last run failed: why.
    pub error: Option<String>,
    /// The most recent successful run, whatever happened since.
    pub last_success: Option<LastSync>,
}

impl JobStatus {
    fn idle() -> JobStatus {
        JobStatus {
            state: JobState::Idle,
            progress: None,
            started_unix: None,
            finished_unix: None,
            error: None,
            last_success: None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct AlreadyRunning;

/// Hands a running sync a way to report where it is.
#[derive(Clone)]
pub struct Progress(Arc<Mutex<JobStatus>>);

impl Progress {
    pub fn report(&self, phase: Phase) {
        self.0.lock().unwrap().progress = Some(phase);
    }
}

#[derive(Clone)]
pub struct SyncJobs {
    status: Arc<Mutex<JobStatus>>,
}

impl Default for SyncJobs {
    fn default() -> Self {
        SyncJobs {
            status: Arc::new(Mutex::new(JobStatus::idle())),
        }
    }
}

impl SyncJobs {
    pub fn status(&self) -> JobStatus {
        self.status.lock().unwrap().clone()
    }

    /// Start `work` on the runtime, unless a sync is already running.
    pub fn start<F, Fut>(&self, work: F) -> Result<tokio::task::JoinHandle<()>, AlreadyRunning>
    where
        F: FnOnce(Progress) -> Fut,
        Fut: Future<Output = Result<SyncReport, SyncError>> + Send + 'static,
    {
        {
            let mut s = self.status.lock().unwrap();
            if s.state == JobState::Running {
                return Err(AlreadyRunning);
            }
            *s = JobStatus {
                state: JobState::Running,
                progress: None,
                started_unix: Some(unix_now()),
                finished_unix: None,
                error: None,
                last_success: s.last_success.take(),
            };
        }
        let fut = work(Progress(self.status.clone()));
        let status = self.status.clone();
        Ok(tokio::spawn(async move {
            // Run it as its own task so a panic is reported as a failure
            // instead of leaving the job "running" forever.
            let result = match tokio::spawn(fut).await {
                Ok(r) => r.map_err(|e| e.to_string()),
                Err(e) => Err(format!("sync stopped unexpectedly: {e}")),
            };
            let now = unix_now();
            let mut s = status.lock().unwrap();
            s.progress = None;
            s.finished_unix = Some(now);
            match result {
                Ok(report) => {
                    s.state = JobState::Succeeded;
                    s.last_success = Some(LastSync {
                        finished_unix: now,
                        report,
                    });
                }
                Err(e) => {
                    tracing::warn!("sync failed: {e}");
                    s.state = JobState::Failed;
                    s.error = Some(e);
                }
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> SyncReport {
        SyncReport {
            serial: "S".into(),
            events_synced: 1,
            inserted: 1,
            next_cursor: 2,
            battery_percent: None,
        }
    }

    #[tokio::test]
    async fn one_at_a_time_and_the_last_success_survives_a_failure() {
        let jobs = SyncJobs::default();
        assert_eq!(jobs.status().state, JobState::Idle);

        let (go, wait) = tokio::sync::oneshot::channel::<()>();
        let run = jobs
            .start(|p| async move {
                p.report(Phase::Connecting);
                wait.await.unwrap();
                Ok(report())
            })
            .unwrap();
        tokio::task::yield_now().await;
        assert_eq!(jobs.status().state, JobState::Running);
        assert!(jobs.start(|_| async { Ok(report()) }).is_err());
        go.send(()).unwrap();
        run.await.unwrap();
        let s = jobs.status();
        assert_eq!((s.state, s.progress), (JobState::Succeeded, None));
        assert_eq!(s.last_success.as_ref().unwrap().report, report());

        jobs.start(|_| async { Err(SyncError::NoKey) })
            .unwrap()
            .await
            .unwrap();
        let s = jobs.status();
        assert_eq!(s.state, JobState::Failed);
        assert_eq!(s.error.as_deref(), Some("no auth key for the ring yet"));
        assert!(s.last_success.is_some());
    }

    #[tokio::test]
    async fn a_panicking_sync_is_a_failure_not_a_stuck_job() {
        let jobs = SyncJobs::default();
        jobs.start(|_| async {
            if true {
                panic!("boom")
            }
            Ok(report())
        })
        .unwrap()
        .await
        .unwrap();
        assert_eq!(jobs.status().state, JobState::Failed);
        assert!(jobs.start(|_| async { Ok(report()) }).is_ok());
    }
}
