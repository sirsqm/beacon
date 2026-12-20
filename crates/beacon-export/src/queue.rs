//! In-memory export queue.
//!
//! The queue owns ordered [`ExportJob`] records and permits one active job at a
//! time. Project snapshots and runner execution stay with the caller so this
//! module remains a deterministic, testable state machine.

use std::path::PathBuf;

use crate::{ExportError, ExportJob, ExportJobId, ExportSettings, ExportState};

/// Ordered export jobs with at most one active encoder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExportQueue {
    jobs: Vec<ExportJob>,
    active: Option<ExportJobId>,
}

impl ExportQueue {
    /// Creates an empty queue.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a validated job to the end of the queue.
    pub fn enqueue(
        &mut self,
        output: impl Into<PathBuf>,
        settings: ExportSettings,
    ) -> Result<ExportJobId, ExportError> {
        let job = ExportJob::new(output, settings)?;
        let id = job.id();
        self.jobs.push(job);
        Ok(id)
    }

    /// Returns every job in enqueue order, including history.
    #[must_use]
    pub fn jobs(&self) -> &[ExportJob] {
        &self.jobs
    }

    /// Returns a job by identifier.
    #[must_use]
    pub fn job(&self, id: ExportJobId) -> Option<&ExportJob> {
        self.jobs.iter().find(|job| job.id() == id)
    }

    /// Returns the active job.
    #[must_use]
    pub fn active(&self) -> Option<&ExportJob> {
        self.active.and_then(|id| self.job(id))
    }

    /// Returns the active job identifier.
    #[must_use]
    pub const fn active_id(&self) -> Option<ExportJobId> {
        self.active
    }

    /// Returns the first queued job when no job is active.
    #[must_use]
    pub fn next_queued(&self) -> Option<&ExportJob> {
        if self.active.is_some() {
            return None;
        }
        self.jobs
            .iter()
            .find(|job| matches!(job.state(), ExportState::Queued))
    }

    /// Starts the next queued job, if the queue is idle.
    pub fn start_next(&mut self) -> Result<Option<ExportJobId>, ExportError> {
        if self.active.is_some() {
            return Ok(None);
        }
        let Some(id) = self
            .jobs
            .iter()
            .find(|job| matches!(job.state(), ExportState::Queued))
            .map(ExportJob::id)
        else {
            return Ok(None);
        };
        self.start(id)?;
        Ok(Some(id))
    }

    /// Starts a queued job.
    pub fn start(&mut self, id: ExportJobId) -> Result<(), ExportError> {
        if let Some(active) = self.active {
            return Err(ExportError::JobActive(active));
        }
        self.job_mut(id)?.start()?;
        self.active = Some(id);
        Ok(())
    }

    /// Updates the progress of a running job.
    pub fn set_progress(&mut self, id: ExportJobId, progress: f32) -> Result<(), ExportError> {
        self.job_mut(id)?.set_progress(progress)
    }

    /// Marks a running job as completed.
    pub fn complete(&mut self, id: ExportJobId) -> Result<(), ExportError> {
        self.job_mut(id)?.complete()?;
        self.clear_active(id);
        Ok(())
    }

    /// Marks a job as failed.
    pub fn fail(&mut self, id: ExportJobId, message: impl Into<String>) -> Result<(), ExportError> {
        self.job_mut(id)?.fail(message)?;
        self.clear_active(id);
        Ok(())
    }

    /// Cancels a queued or running job.
    pub fn cancel(&mut self, id: ExportJobId) -> Result<(), ExportError> {
        self.job_mut(id)?.cancel()?;
        self.clear_active(id);
        Ok(())
    }

    /// Returns a failed or cancelled job to the queue.
    pub fn retry(&mut self, id: ExportJobId) -> Result<(), ExportError> {
        self.job_mut(id)?.retry()?;
        self.clear_active(id);
        Ok(())
    }

    /// Removes a non-active job.
    pub fn remove(&mut self, id: ExportJobId) -> Result<ExportJob, ExportError> {
        if self.active == Some(id) {
            return Err(ExportError::JobActive(id));
        }
        let index = self
            .jobs
            .iter()
            .position(|job| job.id() == id)
            .ok_or(ExportError::JobNotFound(id))?;
        Ok(self.jobs.remove(index))
    }

    /// Drops finished jobs while keeping queued and active jobs.
    ///
    /// Returns the identifiers that were removed.
    pub fn clear_finished(&mut self) -> Vec<ExportJobId> {
        let mut removed = Vec::new();
        self.jobs.retain(|job| {
            let keep = !job.state().is_finished() || self.active == Some(job.id());
            if !keep {
                removed.push(job.id());
            }
            keep
        });
        removed
    }

    /// Returns the number of queued jobs.
    #[must_use]
    pub fn queued_count(&self) -> usize {
        self.jobs
            .iter()
            .filter(|job| matches!(job.state(), ExportState::Queued))
            .count()
    }

    /// Returns the number of unfinished jobs, including the active job.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.jobs
            .iter()
            .filter(|job| !job.state().is_finished())
            .count()
    }

    /// Returns the number of finished jobs in history.
    #[must_use]
    pub fn finished_count(&self) -> usize {
        self.jobs
            .iter()
            .filter(|job| job.state().is_finished())
            .count()
    }

    fn job_mut(&mut self, id: ExportJobId) -> Result<&mut ExportJob, ExportError> {
        self.jobs
            .iter_mut()
            .find(|job| job.id() == id)
            .ok_or(ExportError::JobNotFound(id))
    }

    fn clear_active(&mut self, id: ExportJobId) {
        if self.active == Some(id) {
            self.active = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use beacon_core::{FrameRate, Resolution};

    use super::*;
    use crate::{Container, ExportSettings, VideoCodec, VideoSettings};

    fn settings() -> ExportSettings {
        ExportSettings {
            container: Container::Mp4,
            video: Some(
                VideoSettings::new(
                    VideoCodec::H264,
                    Resolution::hd_1080p(),
                    FrameRate::fps_30(),
                    1_000,
                    None,
                )
                .expect("video settings"),
            ),
            audio: None,
        }
    }

    #[test]
    fn runs_jobs_in_order_and_keeps_history() {
        let mut queue = ExportQueue::new();
        let first = queue.enqueue("first.mp4", settings()).expect("first");
        let second = queue.enqueue("second.mp4", settings()).expect("second");
        assert_eq!(queue.queued_count(), 2);
        assert_eq!(queue.next_queued().map(ExportJob::id), Some(first));

        assert_eq!(queue.start_next().expect("start"), Some(first));
        assert_eq!(queue.active_id(), Some(first));
        assert!(queue.next_queued().is_none());
        queue.set_progress(first, 0.5).expect("progress");
        assert_eq!(queue.active().expect("active").state().progress(), 0.5);
        queue.complete(first).expect("complete");
        assert!(queue.active_id().is_none());

        assert_eq!(queue.start_next().expect("start second"), Some(second));
        queue.cancel(second).expect("cancel");
        assert_eq!(queue.finished_count(), 2);
        assert_eq!(queue.queued_count(), 0);
    }

    #[test]
    fn retry_requeues_failed_and_cancelled_jobs() {
        let mut queue = ExportQueue::new();
        let failed = queue.enqueue("failed.mp4", settings()).expect("failed");
        queue.start(failed).expect("start");
        queue.fail(failed, "encoder error").expect("fail");
        queue.retry(failed).expect("retry failed");
        assert!(matches!(
            queue.job(failed).expect("job").state(),
            ExportState::Queued
        ));

        let cancelled = queue
            .enqueue("cancelled.mp4", settings())
            .expect("cancelled");
        queue.cancel(cancelled).expect("cancel queued");
        queue.retry(cancelled).expect("retry cancelled");
        assert_eq!(queue.queued_count(), 2);

        let completed = queue
            .enqueue("completed.mp4", settings())
            .expect("completed");
        queue.start(completed).expect("start completed");
        queue.complete(completed).expect("complete");
        assert!(queue.retry(completed).is_err());
    }

    #[test]
    fn one_active_job_blocks_start_and_remove() {
        let mut queue = ExportQueue::new();
        let first = queue.enqueue("first.mp4", settings()).expect("first");
        let second = queue.enqueue("second.mp4", settings()).expect("second");
        queue.start(first).expect("start first");
        assert!(queue.start(second).is_err());
        assert!(queue.remove(first).is_err());
        assert_eq!(queue.start_next().expect("idle start"), None);
    }

    #[test]
    fn clear_finished_keeps_queued_and_active_jobs() {
        let mut queue = ExportQueue::new();
        let active = queue.enqueue("active.mp4", settings()).expect("active");
        let queued = queue.enqueue("queued.mp4", settings()).expect("queued");
        let failed = queue.enqueue("failed.mp4", settings()).expect("failed");
        queue.start(active).expect("start active");
        queue.fail(failed, "failed").expect("fail queued job");
        assert_eq!(queue.finished_count(), 1);
        assert_eq!(queue.clear_finished(), vec![failed]);
        assert!(queue.job(failed).is_none());
        assert!(queue.job(active).is_some());
        assert!(queue.job(queued).is_some());
        assert_eq!(queue.pending_count(), 2);
    }
}
