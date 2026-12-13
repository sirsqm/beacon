//! Bounded background worker for media inspection and analysis.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use beacon_core::{AssetId, Frame};

use crate::{MediaBackend, MediaError, MediaInfo, Thumbnail, WaveformPeaks};

/// Identity of a preview frame request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PreviewFrameRequest {
    /// Asset being sampled.
    pub asset_id: AssetId,
    /// Source frame to sample.
    pub source_frame: Frame,
    /// Maximum decoded width in pixels.
    pub max_width: u32,
}

/// Work submitted to the media worker.
#[derive(Clone, Debug)]
pub enum MediaJob {
    /// Probe a file and return its metadata.
    Probe {
        /// Asset that will own the metadata.
        asset_id: AssetId,
        /// File to inspect.
        path: PathBuf,
    },
    /// Decode a thumbnail.
    Thumbnail {
        /// Asset that owns the thumbnail.
        asset_id: AssetId,
        /// File to decode.
        path: PathBuf,
        /// Source position in seconds.
        at_seconds: f64,
        /// Maximum thumbnail width in pixels.
        max_width: u32,
    },
    /// Decode a preview frame for the timeline.
    PreviewFrame {
        /// Request identity used by the caller's cache.
        request: PreviewFrameRequest,
        /// File to decode.
        path: PathBuf,
        /// Source position in seconds.
        at_seconds: f64,
    },
    /// Extract waveform peaks.
    Waveform {
        /// Asset that owns the waveform.
        asset_id: AssetId,
        /// File to inspect.
        path: PathBuf,
        /// Number of peak buckets.
        buckets: usize,
    },
}

/// A completed media job.
#[derive(Debug)]
pub enum MediaEvent {
    /// Probing finished.
    Probed {
        /// Asset the result belongs to.
        asset_id: AssetId,
        /// Probed metadata or error.
        result: Result<MediaInfo, MediaError>,
    },
    /// Thumbnail decoding finished.
    ThumbnailReady {
        /// Asset the result belongs to.
        asset_id: AssetId,
        /// Decoded thumbnail or error.
        result: Result<Thumbnail, MediaError>,
    },
    /// Preview frame decoding finished.
    PreviewFrameReady {
        /// Request that produced the result.
        request: PreviewFrameRequest,
        /// Decoded preview image or error.
        result: Result<Thumbnail, MediaError>,
    },
    /// Waveform extraction finished.
    WaveformReady {
        /// Asset the result belongs to.
        asset_id: AssetId,
        /// Extracted peaks or error.
        result: Result<WaveformPeaks, MediaError>,
    },
}

/// A bounded pool of media worker threads.
pub struct MediaWorker {
    tx: Option<SyncSender<MediaJob>>,
    rx: Receiver<MediaEvent>,
    cancel: Arc<AtomicBool>,
    handles: Vec<JoinHandle<()>>,
}

impl MediaWorker {
    /// Creates a worker pool. At least one worker and one queue slot are used.
    #[must_use]
    pub fn new(backend: Arc<dyn MediaBackend>, workers: usize, queue_capacity: usize) -> Self {
        let workers = workers.max(1);
        let (tx, job_rx) = mpsc::sync_channel(queue_capacity.max(1));
        let (event_tx, rx) = mpsc::channel();
        let job_rx = Arc::new(Mutex::new(job_rx));
        let cancel = Arc::new(AtomicBool::new(false));
        let mut handles = Vec::with_capacity(workers);

        for index in 0..workers {
            let backend = Arc::clone(&backend);
            let job_rx = Arc::clone(&job_rx);
            let event_tx = event_tx.clone();
            let cancel = Arc::clone(&cancel);
            let handle = thread::Builder::new()
                .name(format!("beacon-media-{index}"))
                .spawn(move || worker_loop(&*backend, &job_rx, &event_tx, &cancel));
            match handle {
                Ok(handle) => handles.push(handle),
                Err(error) => {
                    eprintln!("failed to start media worker: {error}");
                },
            }
        }

        Self {
            tx: Some(tx),
            rx,
            cancel,
            handles,
        }
    }

    /// Submits a job without blocking.
    pub fn submit(&self, job: MediaJob) -> Result<(), MediaError> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(MediaError::WorkerClosed);
        }
        let Some(tx) = &self.tx else {
            return Err(MediaError::WorkerClosed);
        };
        tx.try_send(job).map_err(|error| match error {
            TrySendError::Full(_) => MediaError::WorkerBusy,
            TrySendError::Disconnected(_) => MediaError::WorkerClosed,
        })
    }

    /// Returns the next completed event, if one is ready.
    #[must_use]
    pub fn try_recv(&self) -> Option<MediaEvent> {
        self.rx.try_recv().ok()
    }
}

impl Drop for MediaWorker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.tx.take();
        // Do not join: a sidecar process may still be decoding a large file, and
        // closing the editor must not wait for it. Threads observe `cancel` and
        // exit after their current job; process exit tears down any remainder.
        for handle in self.handles.drain(..) {
            drop(handle);
        }
    }
}

fn worker_loop(
    backend: &dyn MediaBackend,
    job_rx: &Mutex<Receiver<MediaJob>>,
    event_tx: &mpsc::Sender<MediaEvent>,
    cancel: &AtomicBool,
) {
    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let job = match job_rx.lock() {
            Ok(receiver) => receiver.recv(),
            Err(poisoned) => poisoned.into_inner().recv(),
        };
        let Ok(job) = job else {
            break;
        };
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let event = match job {
            MediaJob::Probe { asset_id, path } => MediaEvent::Probed {
                asset_id,
                result: backend.probe(&path),
            },
            MediaJob::Thumbnail {
                asset_id,
                path,
                at_seconds,
                max_width,
            } => MediaEvent::ThumbnailReady {
                asset_id,
                result: backend.thumbnail(&path, at_seconds, max_width),
            },
            MediaJob::PreviewFrame {
                request,
                path,
                at_seconds,
            } => MediaEvent::PreviewFrameReady {
                request,
                result: backend.thumbnail(&path, at_seconds, request.max_width),
            },
            MediaJob::Waveform {
                asset_id,
                path,
                buckets,
            } => MediaEvent::WaveformReady {
                asset_id,
                result: backend.waveform(&path, buckets),
            },
        };
        if event_tx.send(event).is_err() {
            break;
        }
    }
}
