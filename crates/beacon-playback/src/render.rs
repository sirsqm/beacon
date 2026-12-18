//! Asynchronous preview compositor.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::thread::{self, JoinHandle};

use beacon_core::AssetId;
use beacon_media::{DecodedFrame, MediaBackend};
use beacon_render::{CpuCompositor, MediaFrameSource, RenderPlan, RenderRequest};
use thiserror::Error;

/// A preview render request.
#[derive(Clone, Debug)]
pub struct RenderJob {
    /// Project generation that produced the job.
    pub generation: u64,
    /// Requested frame and output format.
    pub request: RenderRequest,
    /// Layer plan for the frame.
    pub plan: RenderPlan,
    /// Current asset paths.
    pub paths: HashMap<AssetId, PathBuf>,
}

/// A completed preview render.
#[derive(Debug)]
pub struct RenderedFrame {
    /// Project generation that produced the result.
    pub generation: u64,
    /// Request that produced the result.
    pub request: RenderRequest,
    /// Composited RGBA frame or an error message.
    pub result: Result<DecodedFrame, String>,
}

/// Errors produced when submitting preview work.
#[derive(Debug, Error)]
pub enum RenderWorkerError {
    /// The single preview slot is occupied.
    #[error("preview renderer is busy")]
    Busy,
    /// The renderer thread has stopped.
    #[error("preview renderer is closed")]
    Closed,
}

/// A single background compositor thread.
pub struct RenderWorker {
    tx: Option<SyncSender<RenderJob>>,
    rx: Receiver<RenderedFrame>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl RenderWorker {
    /// Starts a preview renderer.
    #[must_use]
    pub fn new(backend: Arc<dyn MediaBackend>) -> Self {
        let (tx, job_rx) = mpsc::sync_channel::<RenderJob>(1);
        let (event_tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = thread::Builder::new()
            .name("beacon-preview".to_owned())
            .spawn(move || {
                let source = MediaFrameSource::new(backend, HashMap::new());
                let mut compositor = CpuCompositor::new(source);
                while let Ok(job) = job_rx.recv() {
                    if thread_stop.load(Ordering::Relaxed) {
                        break;
                    }
                    compositor.source_mut().set_paths(job.paths);
                    let result = compositor
                        .render(&job.request, &job.plan)
                        .map_err(|error| error.to_string());
                    if event_tx
                        .send(RenderedFrame {
                            generation: job.generation,
                            request: job.request,
                            result,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .ok();
        if handle.is_none() {
            stop.store(true, Ordering::Relaxed);
        }
        Self {
            tx: Some(tx),
            rx,
            stop,
            handle,
        }
    }

    /// Submits a render request without blocking.
    pub fn submit(&self, job: RenderJob) -> Result<(), RenderWorkerError> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(RenderWorkerError::Closed);
        }
        let Some(tx) = &self.tx else {
            return Err(RenderWorkerError::Closed);
        };
        tx.try_send(job).map_err(|error| match error {
            TrySendError::Full(_) => RenderWorkerError::Busy,
            TrySendError::Disconnected(_) => RenderWorkerError::Closed,
        })
    }

    /// Returns the next completed render, if one is ready.
    ///
    /// Returns [`RenderWorkerError::Closed`] when the worker thread has stopped.
    pub fn try_recv(&self) -> Result<Option<RenderedFrame>, RenderWorkerError> {
        match self.rx.try_recv() {
            Ok(frame) => Ok(Some(frame)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(RenderWorkerError::Closed),
        }
    }
}

impl Drop for RenderWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            drop(handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use beacon_core::{Frame, FrameRate, Resolution};
    use beacon_media::FfmpegSidecar;
    use beacon_render::PreviewQuality;

    use super::*;

    #[test]
    fn worker_renders_an_empty_plan_without_decoding_media() {
        let Ok(backend) = FfmpegSidecar::discover() else {
            return;
        };
        let worker = RenderWorker::new(Arc::new(backend));
        let resolution = Resolution::new(32, 18).expect("resolution");
        let request = RenderRequest {
            frame: Frame::ZERO,
            output: resolution,
            quality: PreviewQuality::Full,
            frame_rate: FrameRate::fps_30(),
        };
        worker
            .submit(RenderJob {
                generation: 1,
                request,
                plan: RenderPlan::default(),
                paths: HashMap::new(),
            })
            .expect("submit");
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(rendered) = worker.try_recv().expect("receive") {
                assert_eq!(rendered.generation, 1);
                assert_eq!(rendered.request, request);
                let frame = rendered.result.expect("composited frame");
                assert_eq!(frame.resolution(), resolution);
                assert_eq!(frame.rgba().len(), 32 * 18 * 4);
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "preview worker did not finish"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}
