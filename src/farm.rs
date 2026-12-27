//! Local render farm queue: a shared job queue with chunks, priorities,
//! dependencies, pause/resume/cancel/retry, an HTTP JSON server over TCP,
//! `stream worker` clients and the Queue pane state.
//!
//! The queue data model is plain Rust so the browser build can show and edit a
//! local queue in the Queue pane. The TCP server, HTTP client and worker are
//! desktop-only because the browser has no sockets.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const DEFAULT_SERVER: &str = "127.0.0.1:8765";
pub const DEFAULT_PORT: u16 = 8765;
pub const DEFAULT_OUTPUT: &str = "renders/farm.$F4.png";

fn default_start() -> i32 {
    1
}
fn default_end() -> i32 {
    1
}
fn default_step() -> i32 {
    1
}
fn default_chunk_size() -> i32 {
    1
}
fn default_output() -> String {
    DEFAULT_OUTPUT.to_string()
}
fn default_format() -> String {
    "png".to_string()
}
fn default_width() -> u32 {
    640
}
fn default_height() -> u32 {
    360
}
fn default_samples() -> u32 {
    2
}
fn default_bounces() -> u32 {
    3
}
fn default_true() -> bool {
    true
}

/// What a client submits to the farm queue. `scene` is the full scene JSON
/// text, so workers do not need a shared file system for the scene. `output`
/// is the frame pattern used by the workers' renderer (`$F` / `$F4` expand to
/// the frame number).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobRequest {
    pub scene: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_start")]
    pub start: i32,
    #[serde(default = "default_end")]
    pub end: i32,
    #[serde(default = "default_step")]
    pub step: i32,
    #[serde(default = "default_chunk_size")]
    pub chunk_size: i32,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub depends_on: Vec<u64>,
    #[serde(default = "default_output")]
    pub output: String,
    #[serde(default = "default_format")]
    pub format: String,
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default = "default_height")]
    pub height: u32,
    #[serde(default = "default_samples")]
    pub samples: u32,
    #[serde(default = "default_bounces")]
    pub bounces: u32,
    #[serde(default)]
    pub path_trace: bool,
    #[serde(default = "default_true")]
    pub exr_half: bool,
    #[serde(default)]
    pub aovs: Vec<String>,
    #[serde(default = "default_true")]
    pub aov_layers: bool,
    #[serde(default)]
    pub overwrite: bool,
}

impl JobRequest {
    pub fn new(scene: impl Into<String>) -> Self {
        Self {
            scene: scene.into(),
            name: String::new(),
            start: 1,
            end: 1,
            step: 1,
            chunk_size: 1,
            priority: 0,
            depends_on: Vec::new(),
            output: DEFAULT_OUTPUT.to_string(),
            format: "png".to_string(),
            width: 640,
            height: 360,
            samples: 2,
            bounces: 3,
            path_trace: false,
            exr_half: true,
            aovs: Vec::new(),
            aov_layers: true,
            overwrite: false,
        }
    }

    /// Validate and fill defaults. `output` wins over `format` when it names a
    /// known extension.
    pub fn normalize(&mut self) -> Result<(), String> {
        if self.scene.trim().is_empty() {
            return Err("scene is empty".to_string());
        }
        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            self.name = "job".to_string();
        }
        if self.step == 0 {
            self.step = 1;
        }
        if self.step < 0 {
            self.step = -self.step;
        }
        if self.chunk_size < 1 {
            self.chunk_size = 1;
        }
        if self.start > self.end && self.step <= 0 {
            self.step = 1;
        }
        if self.output.trim().is_empty() {
            self.output = DEFAULT_OUTPUT.to_string();
        }
        self.output = self.output.trim().to_string();
        self.format = self.format.trim().to_ascii_lowercase();
        let lower = self.output.to_ascii_lowercase();
        if self.format.is_empty() {
            self.format = if lower.ends_with(".exr") {
                "exr".to_string()
            } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
                "jpg".to_string()
            } else {
                "png".to_string()
            };
        }
        if self.format == "jpeg" {
            self.format = "jpg".to_string();
        }
        if !matches!(self.format.as_str(), "png" | "exr" | "jpg") {
            return Err(format!(
                "unsupported output format '{}' (use png, exr or jpg)",
                self.format
            ));
        }
        self.width = self.width.clamp(16, 4096);
        self.height = self.height.clamp(16, 4096);
        self.samples = self.samples.clamp(1, 64);
        self.bounces = self.bounces.clamp(1, 16);
        let mut depends = Vec::new();
        for id in &self.depends_on {
            if !depends.contains(id) {
                depends.push(*id);
            }
        }
        self.depends_on = depends;
        Ok(())
    }

    /// Every frame in the job, in render order.
    pub fn frames(&self) -> Vec<i32> {
        let step = self.step.abs().max(1);
        let mut frames = Vec::new();
        if self.start <= self.end {
            let mut frame = self.start;
            while frame <= self.end {
                frames.push(frame);
                frame += step;
            }
        } else {
            let mut frame = self.start;
            while frame >= self.end {
                frames.push(frame);
                frame -= step;
            }
        }
        frames
    }

    /// Inclusive `(start, end)` frame ranges, one per chunk.
    pub fn chunk_ranges(&self) -> Vec<(i32, i32)> {
        let frames = self.frames();
        let size = self.chunk_size.max(1) as usize;
        frames
            .chunks(size)
            .map(|chunk| (chunk[0], *chunk.last().unwrap_or(&chunk[0])))
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChunkState {
    Pending,
    Running,
    Done,
    Failed,
    Cancelled,
}

impl ChunkState {
    pub fn label(self) -> &'static str {
        match self {
            ChunkState::Pending => "pending",
            ChunkState::Running => "running",
            ChunkState::Done => "done",
            ChunkState::Failed => "failed",
            ChunkState::Cancelled => "cancelled",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Blocked,
    Running,
    Paused,
    Done,
    Failed,
    Cancelled,
}

impl JobState {
    pub fn label(self) -> &'static str {
        match self {
            JobState::Queued => "queued",
            JobState::Blocked => "blocked",
            JobState::Running => "running",
            JobState::Paused => "paused",
            JobState::Done => "done",
            JobState::Failed => "failed",
            JobState::Cancelled => "cancelled",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChunkView {
    pub job: u64,
    pub index: usize,
    pub frame_start: i32,
    pub frame_end: i32,
    pub state: ChunkState,
    pub attempts: u32,
    pub worker: Option<String>,
    pub error: Option<String>,
    pub files: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobView {
    pub id: u64,
    pub name: String,
    pub state: JobState,
    pub priority: i32,
    pub depends_on: Vec<u64>,
    pub paused: bool,
    pub cancelled: bool,
    pub start: i32,
    pub end: i32,
    pub step: i32,
    pub chunk_size: i32,
    pub output: String,
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub chunks_total: usize,
    pub chunks_done: usize,
    pub chunks_failed: usize,
    pub chunks_running: usize,
    pub chunks_pending: usize,
    pub chunks_cancelled: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobDetail {
    pub job: JobView,
    pub chunks: Vec<ChunkView>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WorkerView {
    pub name: String,
    pub chunks_done: u32,
    pub chunks_failed: u32,
    pub current_job: Option<u64>,
    pub current_chunk: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FarmSnapshot {
    pub jobs: Vec<JobView>,
    pub chunks: Vec<ChunkView>,
    pub workers: Vec<WorkerView>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClaimedChunk {
    pub job: u64,
    pub index: usize,
    pub frame_start: i32,
    pub frame_end: i32,
    pub step: i32,
    pub attempts: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClaimJob {
    pub id: u64,
    pub name: String,
    pub scene: String,
    pub output: String,
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub bounces: u32,
    pub path_trace: bool,
    pub exr_half: bool,
    pub aovs: Vec<String>,
    pub aov_layers: bool,
    pub overwrite: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ClaimResponse {
    #[serde(default)]
    pub chunk: Option<ClaimedChunk>,
    #[serde(default)]
    pub job: Option<ClaimJob>,
}

#[derive(Clone, Debug)]
struct Chunk {
    frame_start: i32,
    frame_end: i32,
    state: ChunkState,
    attempts: u32,
    worker: Option<String>,
    error: Option<String>,
    files: Vec<String>,
}

#[derive(Clone, Debug)]
struct Job {
    id: u64,
    seq: u64,
    spec: JobRequest,
    paused: bool,
    cancelled: bool,
    chunks: Vec<Chunk>,
}

/// The whole queue. Every operation is deterministic: priority is highest
/// first, then submission order, then job id.
#[derive(Clone, Debug)]
pub struct FarmQueue {
    jobs: Vec<Job>,
    next_id: u64,
    next_seq: u64,
    workers: BTreeMap<String, WorkerView>,
}

impl Default for FarmQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl FarmQueue {
    pub fn new() -> Self {
        Self {
            jobs: Vec::new(),
            next_id: 1,
            next_seq: 1,
            workers: BTreeMap::new(),
        }
    }

    fn deps_done(&self, job: &Job) -> bool {
        job.spec.depends_on.iter().all(|id| {
            self.jobs
                .iter()
                .find(|other| other.id == *id)
                .is_some_and(|other| {
                    !other.cancelled
                        && !other
                            .chunks
                            .iter()
                            .any(|chunk| chunk.state != ChunkState::Done)
                })
        })
    }

    fn state_of(&self, job: &Job) -> JobState {
        if job.cancelled {
            return JobState::Cancelled;
        }
        if job.paused {
            return JobState::Paused;
        }
        if job
            .chunks
            .iter()
            .any(|chunk| chunk.state == ChunkState::Failed)
        {
            return JobState::Failed;
        }
        if !job.chunks.is_empty()
            && job
                .chunks
                .iter()
                .all(|chunk| chunk.state == ChunkState::Done)
        {
            return JobState::Done;
        }
        if !self.deps_done(job) {
            return JobState::Blocked;
        }
        if job
            .chunks
            .iter()
            .any(|chunk| chunk.state == ChunkState::Running)
        {
            return JobState::Running;
        }
        JobState::Queued
    }

    fn view(&self, job: &Job) -> JobView {
        let count = |state: ChunkState| {
            job.chunks
                .iter()
                .filter(|chunk| chunk.state == state)
                .count()
        };
        JobView {
            id: job.id,
            name: job.spec.name.clone(),
            state: self.state_of(job),
            priority: job.spec.priority,
            depends_on: job.spec.depends_on.clone(),
            paused: job.paused,
            cancelled: job.cancelled,
            start: job.spec.start,
            end: job.spec.end,
            step: job.spec.step,
            chunk_size: job.spec.chunk_size,
            output: job.spec.output.clone(),
            format: job.spec.format.clone(),
            width: job.spec.width,
            height: job.spec.height,
            samples: job.spec.samples,
            chunks_total: job.chunks.len(),
            chunks_done: count(ChunkState::Done),
            chunks_failed: count(ChunkState::Failed),
            chunks_running: count(ChunkState::Running),
            chunks_pending: count(ChunkState::Pending),
            chunks_cancelled: count(ChunkState::Cancelled),
        }
    }

    fn chunks(&self, job: &Job) -> Vec<ChunkView> {
        job.chunks
            .iter()
            .enumerate()
            .map(|(index, chunk)| ChunkView {
                job: job.id,
                index,
                frame_start: chunk.frame_start,
                frame_end: chunk.frame_end,
                state: chunk.state,
                attempts: chunk.attempts,
                worker: chunk.worker.clone(),
                error: chunk.error.clone(),
                files: chunk.files.clone(),
            })
            .collect()
    }

    pub fn snapshot(&self) -> FarmSnapshot {
        let mut chunks = Vec::new();
        for job in &self.jobs {
            chunks.extend(self.chunks(job));
        }
        FarmSnapshot {
            jobs: self.jobs.iter().map(|job| self.view(job)).collect(),
            chunks,
            workers: self.workers.values().cloned().collect(),
        }
    }

    pub fn job(&self, id: u64) -> Option<JobDetail> {
        let job = self.jobs.iter().find(|job| job.id == id)?;
        Some(JobDetail {
            job: self.view(job),
            chunks: self.chunks(job),
        })
    }

    pub fn submit(&mut self, mut request: JobRequest) -> Result<JobDetail, String> {
        request.normalize()?;
        for dep in &request.depends_on {
            if !self.jobs.iter().any(|job| job.id == *dep) {
                return Err(format!("dependency job {dep} does not exist"));
            }
        }
        let id = self.next_id;
        let seq = self.next_seq;
        let chunks = request
            .chunk_ranges()
            .into_iter()
            .map(|(frame_start, frame_end)| Chunk {
                frame_start,
                frame_end,
                state: ChunkState::Pending,
                attempts: 0,
                worker: None,
                error: None,
                files: Vec::new(),
            })
            .collect();
        self.next_id += 1;
        self.next_seq += 1;
        self.jobs.push(Job {
            id,
            seq,
            spec: request,
            paused: false,
            cancelled: false,
            chunks,
        });
        self.job(id)
            .ok_or_else(|| "job vanished after submit".to_string())
    }

    fn job_mut(&mut self, id: u64) -> Result<&mut Job, String> {
        self.jobs
            .iter_mut()
            .find(|job| job.id == id)
            .ok_or_else(|| format!("job {id} not found"))
    }

    pub fn pause(&mut self, id: u64) -> Result<JobDetail, String> {
        {
            let job = self.job_mut(id)?;
            if job.cancelled {
                return Err(format!("job {id} is cancelled"));
            }
            if !job.chunks.is_empty()
                && job
                    .chunks
                    .iter()
                    .all(|chunk| chunk.state == ChunkState::Done)
            {
                return Err(format!("job {id} is already done"));
            }
            job.paused = true;
        }
        self.job(id).ok_or_else(|| format!("job {id} not found"))
    }

    pub fn resume(&mut self, id: u64) -> Result<JobDetail, String> {
        {
            let job = self.job_mut(id)?;
            if job.cancelled {
                return Err(format!("job {id} is cancelled; retry it first"));
            }
            job.paused = false;
        }
        self.job(id).ok_or_else(|| format!("job {id} not found"))
    }

    pub fn cancel(&mut self, id: u64) -> Result<JobDetail, String> {
        {
            let job = self.job_mut(id)?;
            job.cancelled = true;
            for chunk in &mut job.chunks {
                if chunk.state == ChunkState::Pending {
                    chunk.state = ChunkState::Cancelled;
                }
            }
        }
        self.job(id).ok_or_else(|| format!("job {id} not found"))
    }

    /// Reopen a failed or cancelled job: failed and cancelled chunks become
    /// pending, pause and cancel flags clear, completed chunks stay done.
    pub fn retry(&mut self, id: u64) -> Result<JobDetail, String> {
        {
            let job = self.job_mut(id)?;
            job.paused = false;
            job.cancelled = false;
            for chunk in &mut job.chunks {
                if matches!(chunk.state, ChunkState::Failed | ChunkState::Cancelled) {
                    chunk.state = ChunkState::Pending;
                    chunk.worker = None;
                    chunk.error = None;
                    chunk.files.clear();
                }
            }
        }
        self.job(id).ok_or_else(|| format!("job {id} not found"))
    }

    fn worker_mut(&mut self, name: &str) -> &mut WorkerView {
        self.workers
            .entry(name.to_string())
            .or_insert_with(|| WorkerView {
                name: name.to_string(),
                ..WorkerView::default()
            })
    }

    /// Give a worker the next runnable chunk: highest priority first, then
    /// submission order. Returns `None` when nothing can run right now.
    pub fn claim(&mut self, worker: &str) -> ClaimResponse {
        let worker = worker.trim();
        let worker_name = if worker.is_empty() { "worker" } else { worker };
        self.worker_mut(worker_name);
        let mut order: Vec<(i32, u64, usize)> = self
            .jobs
            .iter()
            .enumerate()
            .filter(|(_, job)| {
                !job.cancelled
                    && !job.paused
                    && self.deps_done(job)
                    && !job
                        .chunks
                        .iter()
                        .any(|chunk| chunk.state == ChunkState::Failed)
                    && job
                        .chunks
                        .iter()
                        .any(|chunk| chunk.state == ChunkState::Pending)
            })
            .map(|(index, job)| (job.spec.priority, job.seq, index))
            .collect();
        order.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(a.1.cmp(&b.1))
                .then(self.jobs[a.2].id.cmp(&self.jobs[b.2].id))
        });
        let Some((_, _, job_index)) = order.first().copied() else {
            return ClaimResponse::default();
        };
        let job = &mut self.jobs[job_index];
        let Some(chunk_index) = job
            .chunks
            .iter()
            .position(|chunk| chunk.state == ChunkState::Pending)
        else {
            return ClaimResponse::default();
        };
        let chunk = &mut job.chunks[chunk_index];
        chunk.state = ChunkState::Running;
        chunk.attempts += 1;
        chunk.worker = Some(worker_name.to_string());
        chunk.error = None;
        let claimed = ClaimedChunk {
            job: job.id,
            index: chunk_index,
            frame_start: chunk.frame_start,
            frame_end: chunk.frame_end,
            step: job.spec.step,
            attempts: chunk.attempts,
        };
        let spec = job.spec.clone();
        let claim_job = ClaimJob {
            id: job.id,
            name: spec.name,
            scene: spec.scene,
            output: spec.output,
            format: spec.format,
            width: spec.width,
            height: spec.height,
            samples: spec.samples,
            bounces: spec.bounces,
            path_trace: spec.path_trace,
            exr_half: spec.exr_half,
            aovs: spec.aovs,
            aov_layers: spec.aov_layers,
            overwrite: spec.overwrite,
        };
        let worker_entry = self.worker_mut(worker_name);
        worker_entry.current_job = Some(claimed.job);
        worker_entry.current_chunk = Some(claimed.index);
        ClaimResponse {
            chunk: Some(claimed),
            job: Some(claim_job),
        }
    }

    fn finish_worker_chunk(&mut self, worker: &str, job: u64, index: usize, failed: bool) {
        let worker = worker.trim();
        let worker_name = if worker.is_empty() { "worker" } else { worker };
        let entry = self.worker_mut(worker_name);
        if failed {
            entry.chunks_failed += 1;
        } else {
            entry.chunks_done += 1;
        }
        if entry.current_job == Some(job) && entry.current_chunk == Some(index) {
            entry.current_job = None;
            entry.current_chunk = None;
        }
    }

    fn check_owner(chunk: &Chunk, worker: &str, job: u64, index: usize) -> Result<(), String> {
        if chunk.state != ChunkState::Running {
            return Err(format!(
                "chunk {job}/{index} is {} not running",
                chunk.state.label()
            ));
        }
        if let Some(owner) = &chunk.worker
            && owner != worker.trim()
            && !worker.trim().is_empty()
        {
            return Err(format!(
                "chunk {job}/{index} belongs to worker {owner}, not {}",
                worker.trim()
            ));
        }
        Ok(())
    }

    pub fn complete(
        &mut self,
        job: u64,
        index: usize,
        worker: &str,
        files: Vec<String>,
    ) -> Result<JobDetail, String> {
        {
            let entry = self.job_mut(job)?;
            let chunk = entry
                .chunks
                .get_mut(index)
                .ok_or_else(|| format!("chunk {job}/{index} not found"))?;
            Self::check_owner(chunk, worker, job, index)?;
            chunk.state = ChunkState::Done;
            chunk.error = None;
            chunk.files = files;
        }
        self.finish_worker_chunk(worker, job, index, false);
        self.job(job).ok_or_else(|| format!("job {job} not found"))
    }

    pub fn fail(
        &mut self,
        job: u64,
        index: usize,
        worker: &str,
        error: impl Into<String>,
    ) -> Result<JobDetail, String> {
        {
            let entry = self.job_mut(job)?;
            let chunk = entry
                .chunks
                .get_mut(index)
                .ok_or_else(|| format!("chunk {job}/{index} not found"))?;
            Self::check_owner(chunk, worker, job, index)?;
            chunk.state = ChunkState::Failed;
            chunk.error = Some(error.into());
            chunk.files.clear();
        }
        self.finish_worker_chunk(worker, job, index, true);
        self.job(job).ok_or_else(|| format!("job {job} not found"))
    }
}

/// Parse `A-B[:step]` or `N` frame syntax shared by the CLI and MCP tools.
pub fn parse_frames(text: &str) -> Result<(i32, i32, i32), String> {
    let text = text.trim();
    let (range, step) = if let Some((left, right)) = text.split_once(':') {
        let step = right
            .trim()
            .parse::<i32>()
            .map_err(|_| format!("farm: bad frame step in '{text}'"))?;
        (left, step.max(1))
    } else {
        (text, 1)
    };
    if let Some((start, end)) = range.split_once('-') {
        let start = start
            .trim()
            .parse::<i32>()
            .map_err(|_| format!("farm: bad frame range '{text}'"))?;
        let end = end
            .trim()
            .parse::<i32>()
            .map_err(|_| format!("farm: bad frame range '{text}'"))?;
        Ok((start, end, step))
    } else {
        let frame = range
            .trim()
            .parse::<i32>()
            .map_err(|_| format!("farm: bad frame '{text}'"))?;
        Ok((frame, frame, step))
    }
}

/// Format a job as a one-line list entry used by `stream farm list`.
pub fn job_line(job: &JobView) -> String {
    format!(
        "{:>3}  {:<9}  prio {:>3}  chunks {}/{}  {}",
        job.id,
        job.state.label(),
        job.priority,
        job.chunks_done,
        job.chunks_total,
        job.name
    )
}

/// Human-readable status text for `stream farm status` and logs.
pub fn job_status_text(detail: &JobDetail) -> String {
    let job = &detail.job;
    let mut out = String::new();
    out.push_str(&format!("job {}: {}\n", job.id, job.name));
    out.push_str(&format!("state: {}\n", job.state.label()));
    out.push_str(&format!(
        "priority: {}  paused: {}  cancelled: {}\n",
        job.priority, job.paused, job.cancelled
    ));
    out.push_str(&format!(
        "frames: {}-{} step {}  chunk size {}\n",
        job.start, job.end, job.step, job.chunk_size
    ));
    out.push_str(&format!(
        "output: {} ({}x{}, {} samples, {})\n",
        job.output, job.width, job.height, job.samples, job.format
    ));
    if job.depends_on.is_empty() {
        out.push_str("depends: none\n");
    } else {
        let deps: Vec<String> = job.depends_on.iter().map(|id| id.to_string()).collect();
        out.push_str(&format!("depends: {}\n", deps.join(", ")));
    }
    out.push_str(&format!(
        "chunks: {} done, {} running, {} pending, {} failed, {} cancelled ({} total)\n",
        job.chunks_done,
        job.chunks_running,
        job.chunks_pending,
        job.chunks_failed,
        job.chunks_cancelled,
        job.chunks_total
    ));
    for chunk in &detail.chunks {
        let frames = if chunk.frame_start == chunk.frame_end {
            format!("{}", chunk.frame_start)
        } else {
            format!("{}-{}", chunk.frame_start, chunk.frame_end)
        };
        let mut line = format!(
            "  chunk {}  frames {}  {}  attempts {}",
            chunk.index,
            frames,
            chunk.state.label(),
            chunk.attempts
        );
        if let Some(worker) = &chunk.worker {
            line.push_str(&format!("  worker {}", worker));
        }
        if let Some(error) = &chunk.error {
            line.push_str(&format!("  error: {error}"));
        }
        if !chunk.files.is_empty() {
            line.push_str(&format!("  files: {}", chunk.files.join(", ")));
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// A deterministic snapshot used by the Queue pane docs shot and tests.
/// It shows every state: done, running, paused, failed and blocked.
pub fn preview_snapshot() -> FarmSnapshot {
    let mut queue = FarmQueue::new();
    let make = |name: &str,
                start: i32,
                end: i32,
                chunk_size: i32,
                priority: i32,
                depends_on: Vec<u64>,
                output: &str,
                width: u32,
                height: u32,
                samples: u32| {
        let mut request = JobRequest::new("{}");
        request.name = name.to_string();
        request.start = start;
        request.end = end;
        request.chunk_size = chunk_size;
        request.priority = priority;
        request.depends_on = depends_on;
        request.output = output.to_string();
        request.format = "png".to_string();
        request.width = width;
        request.height = height;
        request.samples = samples;
        request
    };
    let _ = queue.submit(make(
        "hero_beauty",
        1,
        8,
        2,
        8,
        Vec::new(),
        "renders/hero.$F4.png",
        1280,
        720,
        32,
    ));
    let _ = queue.submit(make(
        "smoke_grid",
        1,
        6,
        3,
        3,
        vec![1],
        "renders/smoke.$F4.png",
        960,
        540,
        16,
    ));
    let _ = queue.submit(make(
        "turntable",
        1,
        4,
        1,
        5,
        Vec::new(),
        "renders/turntable.$F4.png",
        640,
        360,
        8,
    ));
    let _ = queue.submit(make(
        "lookdev",
        1,
        4,
        1,
        1,
        Vec::new(),
        "renders/lookdev.$F4.png",
        960,
        540,
        8,
    ));
    let _ = queue.submit(make(
        "comp",
        1,
        2,
        1,
        2,
        vec![4],
        "renders/comp.$F4.png",
        960,
        540,
        8,
    ));
    // Complete job 1 across two workers.
    let mut round = 0;
    while let Some(chunk) = queue
        .claim(if round % 2 == 0 {
            "render-01"
        } else {
            "render-02"
        })
        .chunk
    {
        if chunk.job != 1 {
            // Put this chunk back by failing? It is never reached because job 1
            // has the highest priority until it is done.
            break;
        }
        let worker = if round % 2 == 0 {
            "render-01"
        } else {
            "render-02"
        };
        let _ = queue.complete(
            1,
            chunk.index,
            worker,
            vec![format!("renders/hero.{:04}.png", chunk.frame_start)],
        );
        round += 1;
    }
    // Job 3 (priority 5): finish one chunk, then pause.
    if let Some(chunk) = queue.claim("render-01").chunk {
        let _ = queue.complete(
            chunk.job,
            chunk.index,
            "render-01",
            vec![format!("renders/turntable.{:04}.png", chunk.frame_start)],
        );
    }
    let _ = queue.pause(3);
    // Job 2: one chunk done, the next chunk stays running on render-01.
    if let Some(chunk) = queue.claim("render-01").chunk {
        let _ = queue.complete(
            chunk.job,
            chunk.index,
            "render-01",
            vec!["renders/smoke.0001.png".to_string()],
        );
    }
    let _ = queue.claim("render-01");
    // Job 4: two chunks done, one failed, one pending.
    for frame in 1..=2 {
        if let Some(chunk) = queue.claim("render-02").chunk {
            let _ = queue.complete(
                chunk.job,
                chunk.index,
                "render-02",
                vec![format!("renders/lookdev.{frame:04}.png")],
            );
        }
    }
    if let Some(chunk) = queue.claim("render-02").chunk {
        let _ = queue.fail(
            chunk.job,
            chunk.index,
            "render-02",
            "frame 2: the display operator produced no geometry",
        );
    }
    queue.snapshot()
}

// ---- Queue pane state -------------------------------------------------------

pub struct FarmPaneState {
    pub server: String,
    pub snapshot: Option<FarmSnapshot>,
    pub selected: Option<u64>,
    pub message: String,
    pub start: i32,
    pub end: i32,
    pub step: i32,
    pub chunk_size: i32,
    pub priority: i32,
    pub depends: String,
    pub output: String,
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub auto_refresh: bool,
    pub last_poll: f64,
    /// The in-browser queue used by the wasm build.
    pub local: FarmQueue,
}

impl Default for FarmPaneState {
    fn default() -> Self {
        Self {
            server: DEFAULT_SERVER.to_string(),
            snapshot: None,
            selected: None,
            message: String::new(),
            start: 1,
            end: 4,
            step: 1,
            chunk_size: 2,
            priority: 0,
            depends: String::new(),
            output: DEFAULT_OUTPUT.to_string(),
            width: 640,
            height: 360,
            samples: 4,
            auto_refresh: true,
            last_poll: -10.0,
            local: FarmQueue::new(),
        }
    }
}

impl FarmPaneState {
    fn parse_depends(&self) -> Result<Vec<u64>, String> {
        let mut out = Vec::new();
        for part in self.depends.split([',', ' ']) {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let id = part
                .parse::<u64>()
                .map_err(|_| format!("depends: '{}' is not a job id", part))?;
            if !out.contains(&id) {
                out.push(id);
            }
        }
        Ok(out)
    }

    fn request(&self, scene_json: &str, name: &str) -> Result<JobRequest, String> {
        let mut request = JobRequest::new(scene_json);
        request.name = name.to_string();
        request.start = self.start;
        request.end = self.end;
        request.step = self.step.max(1);
        request.chunk_size = self.chunk_size.max(1);
        request.priority = self.priority;
        request.depends_on = self.parse_depends()?;
        request.output = self.output.trim().to_string();
        request.format = String::new();
        request.width = self.width.clamp(16, 4096);
        request.height = self.height.clamp(16, 4096);
        request.samples = self.samples.clamp(1, 64);
        request.normalize()?;
        Ok(request)
    }

    fn set_snapshot(&mut self, snapshot: FarmSnapshot) {
        if let Some(selected) = self.selected
            && !snapshot.jobs.iter().any(|job| job.id == selected)
        {
            self.selected = None;
        }
        if self.selected.is_none() {
            self.selected = snapshot.jobs.first().map(|job| job.id);
        }
        self.snapshot = Some(snapshot);
    }

    /// Refresh from the server (desktop) or the local browser queue (wasm).
    pub fn refresh(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        match client_snapshot(&self.server) {
            Ok(snapshot) => {
                let count = snapshot.jobs.len();
                let workers = snapshot.workers.len();
                self.set_snapshot(snapshot);
                self.message = format!(
                    "connected to {} · {} job(s) · {} worker(s)",
                    self.server.trim(),
                    count,
                    workers
                );
            }
            Err(error) => {
                self.message = error;
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let snapshot = self.local.snapshot();
            let count = snapshot.jobs.len();
            self.set_snapshot(snapshot);
            self.message = format!(
                "local browser queue · {} job(s) · server and workers run in the desktop build",
                count
            );
        }
    }

    pub fn poll_if_due(&mut self, now: f64) {
        if !self.auto_refresh || now - self.last_poll < 0.75 {
            return;
        }
        self.last_poll = now;
        #[cfg(not(target_arch = "wasm32"))]
        match client_snapshot(&self.server) {
            Ok(snapshot) => {
                self.set_snapshot(snapshot);
                if self.message.starts_with("farm server") || self.message.starts_with("could not")
                {
                    self.message.clear();
                }
            }
            Err(error) => {
                if self.snapshot.is_none() || !self.message.contains("connected") {
                    self.message = error;
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let snapshot = self.local.snapshot();
            self.set_snapshot(snapshot);
        }
    }

    pub fn submit_current(&mut self, scene_json: &str, name: &str) -> bool {
        let request = match self.request(scene_json, name) {
            Ok(request) => request,
            Err(error) => {
                self.message = format!("Submit failed: {error}");
                return false;
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        match client_submit(&self.server, &request) {
            Ok(detail) => {
                let id = detail.job.id;
                let summary = format!(
                    "job {} submitted · {} chunk(s) · priority {}",
                    id, detail.job.chunks_total, detail.job.priority
                );
                if let Ok(snapshot) = client_snapshot(&self.server) {
                    self.set_snapshot(snapshot);
                }
                self.selected = Some(id);
                self.message = summary;
                true
            }
            Err(error) => {
                self.message = format!("Submit failed: {error}");
                false
            }
        }
        #[cfg(target_arch = "wasm32")]
        match self.local.submit(request) {
            Ok(detail) => {
                let id = detail.job.id;
                let summary = format!(
                    "job {} queued in the browser · {} chunk(s) · priority {}",
                    id, detail.job.chunks_total, detail.job.priority
                );
                self.set_snapshot(self.local.snapshot());
                self.selected = Some(id);
                self.message = summary;
                true
            }
            Err(error) => {
                self.message = format!("Submit failed: {error}");
                false
            }
        }
    }

    pub fn action(&mut self, id: u64, action: &str) {
        #[cfg(not(target_arch = "wasm32"))]
        match client_action(&self.server, id, action) {
            Ok(detail) => {
                let summary = format!("job {} {} · now {}", id, action, detail.job.state.label());
                if let Ok(snapshot) = client_snapshot(&self.server) {
                    self.set_snapshot(snapshot);
                }
                self.selected = Some(id);
                self.message = summary;
            }
            Err(error) => {
                self.message = format!("{} failed: {error}", action);
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let result = match action {
                "pause" => self.local.pause(id),
                "resume" => self.local.resume(id),
                "cancel" => self.local.cancel(id),
                "retry" => self.local.retry(id),
                other => Err(format!("unknown action {other}")),
            };
            match result {
                Ok(detail) => {
                    let summary =
                        format!("job {} {} · now {}", id, action, detail.job.state.label());
                    self.set_snapshot(self.local.snapshot());
                    self.selected = Some(id);
                    self.message = summary;
                }
                Err(error) => {
                    self.message = format!("{} failed: {}", action, error);
                }
            }
        }
    }
}

// ---- HTTP JSON client and server (desktop only) -----------------------------

#[cfg(not(target_arch = "wasm32"))]
mod net {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    fn normalize_server(server: &str) -> String {
        let text = server.trim();
        let text = text.strip_prefix("http://").unwrap_or(text);
        text.trim_end_matches('/').to_string()
    }

    fn connect(server: &str, timeout_ms: u64) -> Result<TcpStream, String> {
        let address = normalize_server(server);
        if address.is_empty() {
            return Err("farm server address is empty".to_string());
        }
        let mut addrs = address
            .to_socket_addrs()
            .map_err(|error| format!("farm server '{address}': {error}"))?;
        let addr = addrs
            .next()
            .ok_or_else(|| format!("farm server '{address}' did not resolve"))?;
        let stream = TcpStream::connect_timeout(&addr, Duration::from_millis(timeout_ms))
            .map_err(|error| {
                format!(
                    "could not reach farm server {address}: {error} (start one with: stream farm serve --port {})",
                    addr.port()
                )
            })?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(timeout_ms.max(5000))));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(timeout_ms.max(5000))));
        Ok(stream)
    }

    fn http_json(
        server: &str,
        method: &str,
        path: &str,
        body: Option<&serde_json::Value>,
        timeout_ms: u64,
    ) -> Result<serde_json::Value, String> {
        let mut stream = connect(server, timeout_ms)?;
        let address = normalize_server(server);
        let body_text = match body {
            Some(value) => value.to_string(),
            None => String::new(),
        };
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body_text.len(),
            body_text
        );
        stream
            .write_all(request.as_bytes())
            .map_err(|error| format!("farm server {address}: send failed: {error}"))?;
        let _ = stream.flush();
        let mut response = Vec::new();
        stream
            .read_to_end(&mut response)
            .map_err(|error| format!("farm server {address}: read failed: {error}"))?;
        let head_end = response
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .ok_or_else(|| format!("farm server {address}: malformed HTTP response"))?;
        let head = String::from_utf8_lossy(&response[..head_end]);
        let status = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .unwrap_or(0);
        let payload = String::from_utf8_lossy(&response[head_end + 4..]).to_string();
        if status >= 400 {
            let message = serde_json::from_str::<serde_json::Value>(&payload)
                .ok()
                .and_then(|value| {
                    value
                        .get("error")
                        .and_then(|error| error.as_str())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| payload.trim().to_string());
            return Err(if message.is_empty() {
                format!("farm server returned HTTP {status}")
            } else {
                message
            });
        }
        if payload.trim().is_empty() {
            return Ok(serde_json::Value::Null);
        }
        serde_json::from_str(&payload)
            .map_err(|error| format!("farm server {address}: bad JSON: {error}"))
    }

    fn from_value<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<T, String> {
        serde_json::from_value(value).map_err(|error| format!("farm server response: {error}"))
    }

    pub fn client_submit(server: &str, request: &JobRequest) -> Result<JobDetail, String> {
        let body = serde_json::to_value(request).map_err(|error| error.to_string())?;
        let value = http_json(server, "POST", "/jobs", Some(&body), 1500)?;
        from_value(value)
    }

    pub fn client_snapshot(server: &str) -> Result<FarmSnapshot, String> {
        let value = http_json(server, "GET", "/queue", None, 350)?;
        from_value(value)
    }

    pub fn client_job(server: &str, id: u64) -> Result<JobDetail, String> {
        let value = http_json(server, "GET", &format!("/jobs/{id}"), None, 1500)?;
        from_value(value)
    }

    pub fn client_action(server: &str, id: u64, action: &str) -> Result<JobDetail, String> {
        let value = http_json(server, "POST", &format!("/jobs/{id}/{action}"), None, 1500)?;
        from_value(value)
    }

    pub fn client_claim(server: &str, worker: &str) -> Result<ClaimResponse, String> {
        let body = serde_json::json!({ "worker": worker });
        let value = http_json(server, "POST", "/worker/claim", Some(&body), 5000)?;
        from_value(value)
    }

    pub fn client_complete(
        server: &str,
        job: u64,
        index: usize,
        worker: &str,
        files: Vec<String>,
    ) -> Result<JobDetail, String> {
        let body = serde_json::json!({ "worker": worker, "files": files });
        let value = http_json(
            server,
            "POST",
            &format!("/chunks/{job}/{index}/complete"),
            Some(&body),
            1500,
        )?;
        from_value(value)
    }

    pub fn client_fail(
        server: &str,
        job: u64,
        index: usize,
        worker: &str,
        error: &str,
    ) -> Result<JobDetail, String> {
        let body = serde_json::json!({ "worker": worker, "error": error });
        let value = http_json(
            server,
            "POST",
            &format!("/chunks/{job}/{index}/fail"),
            Some(&body),
            1500,
        )?;
        from_value(value)
    }

    // ---- HTTP server -------------------------------------------------------

    struct HttpRequest {
        method: String,
        path: String,
        body: String,
    }

    fn read_request(stream: &mut TcpStream) -> Result<HttpRequest, String> {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(5000)));
        let mut buffer = Vec::new();
        let mut temp = [0u8; 8192];
        let header_end = loop {
            let count = stream
                .read(&mut temp)
                .map_err(|error| format!("read request: {error}"))?;
            if count == 0 {
                return Err("connection closed before headers".to_string());
            }
            buffer.extend_from_slice(&temp[..count]);
            if let Some(index) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                break index;
            }
            if buffer.len() > 1 << 20 {
                return Err("request headers too large".to_string());
            }
        };
        let head = String::from_utf8_lossy(&buffer[..header_end]).to_string();
        let mut lines = head.lines();
        let request_line = lines.next().unwrap_or("");
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or("").to_ascii_uppercase();
        let path = parts.next().unwrap_or("/").to_string();
        let content_length = lines
            .filter_map(|line| {
                let (name, value) = line.split_once(':')?;
                if name.trim().eq_ignore_ascii_case("content-length") {
                    value.trim().parse::<usize>().ok()
                } else {
                    None
                }
            })
            .next()
            .unwrap_or(0);
        if content_length > 64 << 20 {
            return Err("request body too large".to_string());
        }
        let body_start = header_end + 4;
        while buffer.len() < body_start + content_length {
            let count = stream
                .read(&mut temp)
                .map_err(|error| format!("read body: {error}"))?;
            if count == 0 {
                break;
            }
            buffer.extend_from_slice(&temp[..count]);
        }
        let body_end = (body_start + content_length).min(buffer.len());
        let body = String::from_utf8_lossy(&buffer[body_start..body_end]).to_string();
        Ok(HttpRequest { method, path, body })
    }

    fn write_response(stream: &mut TcpStream, status: u16, body: &str) {
        let reason = match status {
            200 => "OK",
            204 => "No Content",
            400 => "Bad Request",
            404 => "Not Found",
            405 => "Method Not Allowed",
            500 => "Internal Server Error",
            _ => "OK",
        };
        let response = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: content-type\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    }

    fn json_error(message: impl Into<String>) -> (u16, String) {
        (
            400,
            serde_json::json!({ "error": message.into() }).to_string(),
        )
    }

    fn route(
        queue: &Arc<Mutex<FarmQueue>>,
        request: &HttpRequest,
    ) -> Result<(u16, String), (u16, String)> {
        let method = request.method.as_str();
        if method == "OPTIONS" {
            return Ok((204, String::new()));
        }
        let path = request
            .path
            .split('?')
            .next()
            .unwrap_or("/")
            .trim_end_matches('/');
        let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let body_json = || -> Result<serde_json::Value, (u16, String)> {
            if request.body.trim().is_empty() {
                Ok(serde_json::json!({}))
            } else {
                serde_json::from_str(&request.body)
                    .map_err(|error| json_error(format!("bad JSON body: {error}")))
            }
        };
        let parse_id = |text: &str| -> Result<u64, (u16, String)> {
            text.parse::<u64>()
                .map_err(|_| json_error(format!("bad job id '{text}'")))
        };
        let parse_index = |text: &str| -> Result<usize, (u16, String)> {
            text.parse::<usize>()
                .map_err(|_| json_error(format!("bad chunk index '{text}'")))
        };
        let ok = |value: serde_json::Value| -> Result<(u16, String), (u16, String)> {
            serde_json::to_string(&value)
                .map(|text| (200, text))
                .map_err(|error| json_error(error.to_string()))
        };
        match (method, segments.as_slice()) {
            ("GET", ["health"]) => {
                let queue = queue
                    .lock()
                    .map_err(|_| json_error("queue lock poisoned"))?;
                ok(serde_json::json!({
                    "ok": true,
                    "jobs": queue.jobs.len(),
                    "workers": queue.workers.len(),
                }))
            }
            ("GET", ["queue"]) => {
                let queue = queue
                    .lock()
                    .map_err(|_| json_error("queue lock poisoned"))?;
                ok(serde_json::to_value(queue.snapshot())
                    .map_err(|error| json_error(error.to_string()))?)
            }
            ("GET", ["jobs", id]) => {
                let id = parse_id(id)?;
                let queue = queue
                    .lock()
                    .map_err(|_| json_error("queue lock poisoned"))?;
                match queue.job(id) {
                    Some(detail) => ok(serde_json::to_value(detail)
                        .map_err(|error| json_error(error.to_string()))?),
                    None => Err((
                        404,
                        serde_json::json!({ "error": format!("job {id} not found") }).to_string(),
                    )),
                }
            }
            ("POST", ["jobs"]) => {
                let value = body_json()?;
                let request: JobRequest = serde_json::from_value(value)
                    .map_err(|error| json_error(format!("bad job request: {error}")))?;
                let mut queue = queue
                    .lock()
                    .map_err(|_| json_error("queue lock poisoned"))?;
                match queue.submit(request) {
                    Ok(detail) => ok(serde_json::to_value(detail)
                        .map_err(|error| json_error(error.to_string()))?),
                    Err(error) => Err(json_error(error)),
                }
            }
            ("POST", ["jobs", id, action])
                if matches!(*action, "pause" | "resume" | "cancel" | "retry") =>
            {
                let id = parse_id(id)?;
                let mut queue = queue
                    .lock()
                    .map_err(|_| json_error("queue lock poisoned"))?;
                let result = match *action {
                    "pause" => queue.pause(id),
                    "resume" => queue.resume(id),
                    "cancel" => queue.cancel(id),
                    _ => queue.retry(id),
                };
                match result {
                    Ok(detail) => ok(serde_json::to_value(detail)
                        .map_err(|error| json_error(error.to_string()))?),
                    Err(error) => Err(json_error(error)),
                }
            }
            ("POST", ["worker", "claim"]) => {
                let value = body_json()?;
                let worker = value
                    .get("worker")
                    .and_then(|name| name.as_str())
                    .unwrap_or("worker");
                let mut queue = queue
                    .lock()
                    .map_err(|_| json_error("queue lock poisoned"))?;
                let claim = queue.claim(worker);
                ok(serde_json::to_value(claim).map_err(|error| json_error(error.to_string()))?)
            }
            ("POST", ["chunks", job, index, action]) if matches!(*action, "complete" | "fail") => {
                let job = parse_id(job)?;
                let index = parse_index(index)?;
                let value = body_json()?;
                let worker = value
                    .get("worker")
                    .and_then(|name| name.as_str())
                    .unwrap_or("worker");
                let mut queue = queue
                    .lock()
                    .map_err(|_| json_error("queue lock poisoned"))?;
                let result = if *action == "complete" {
                    let files = value
                        .get("files")
                        .and_then(|files| files.as_array())
                        .map(|files| {
                            files
                                .iter()
                                .filter_map(|file| file.as_str().map(str::to_string))
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    queue.complete(job, index, worker, files)
                } else {
                    let error = value
                        .get("error")
                        .and_then(|error| error.as_str())
                        .unwrap_or("render failed");
                    queue.fail(job, index, worker, error)
                };
                match result {
                    Ok(detail) => ok(serde_json::to_value(detail)
                        .map_err(|error| json_error(error.to_string()))?),
                    Err(error) => Err(json_error(error)),
                }
            }
            _ => {
                if method == "POST" || method == "GET" {
                    Err((404, serde_json::json!({ "error": format!("unknown endpoint {method} {}", request.path) }).to_string()))
                } else {
                    Err((
                        405,
                        serde_json::json!({ "error": "method not allowed" }).to_string(),
                    ))
                }
            }
        }
    }

    fn handle_connection(stream: &mut TcpStream, queue: &Arc<Mutex<FarmQueue>>) {
        let response = match read_request(stream) {
            Ok(request) => match route(queue, &request) {
                Ok((status, body)) => (status, body),
                Err((status, body)) => (status, body),
            },
            Err(error) => json_error(error),
        };
        write_response(stream, response.0, &response.1);
    }

    /// Run the HTTP JSON farm server over TCP. `ready` gets the bound address,
    /// which lets `--port 0` tests read the port the OS chose.
    pub fn serve(bind: &str, port: u16, ready: impl FnOnce(SocketAddr)) -> Result<(), String> {
        let listener = TcpListener::bind((bind, port))
            .map_err(|error| format!("farm server could not bind {bind}:{port}: {error}"))?;
        let address = listener
            .local_addr()
            .map_err(|error| format!("farm server address: {error}"))?;
        ready(address);
        let queue = Arc::new(Mutex::new(FarmQueue::new()));
        for stream in listener.incoming() {
            match stream {
                Ok(mut stream) => {
                    let queue = Arc::clone(&queue);
                    std::thread::spawn(move || handle_connection(&mut stream, &queue));
                }
                Err(error) => eprintln!("farm server accept failed: {error}"),
            }
        }
        Ok(())
    }

    /// Worker options for `stream worker`.
    pub struct WorkerOptions {
        pub server: String,
        pub name: String,
        pub max_chunks: usize,
        pub idle_exit_ms: u64,
        pub poll_ms: u64,
    }

    impl Default for WorkerOptions {
        fn default() -> Self {
            Self {
                server: DEFAULT_SERVER.to_string(),
                name: String::new(),
                max_chunks: 0,
                idle_exit_ms: 0,
                poll_ms: 80,
            }
        }
    }

    pub struct WorkerSummary {
        pub name: String,
        pub chunks_done: usize,
        pub chunks_failed: usize,
        pub idle_exit: bool,
    }

    fn safe_name(name: &str) -> String {
        name.chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || character == '-' || character == '_' {
                    character
                } else {
                    '_'
                }
            })
            .collect()
    }

    fn chunk_files(output: &str, start: i32, end: i32, step: i32) -> Vec<String> {
        let step = step.abs().max(1);
        let path = std::path::Path::new(output);
        let mut files = Vec::new();
        let mut frame = start;
        if start <= end {
            while frame <= end {
                files.push(
                    crate::headless::frame_path(path, frame as f32)
                        .display()
                        .to_string(),
                );
                frame += step;
            }
        } else {
            while frame >= end {
                files.push(
                    crate::headless::frame_path(path, frame as f32)
                        .display()
                        .to_string(),
                );
                frame -= step;
            }
        }
        files
    }

    /// Run one worker: claim chunks, render their frames with the headless CPU
    /// renderer, report complete or fail, and keep polling until the chunk
    /// limit, the idle timeout or an error ends the loop.
    pub fn run_worker(options: &WorkerOptions) -> Result<WorkerSummary, String> {
        let name = if options.name.trim().is_empty() {
            format!("worker-{}", std::process::id())
        } else {
            options.name.trim().to_string()
        };
        let mut summary = WorkerSummary {
            name: name.clone(),
            chunks_done: 0,
            chunks_failed: 0,
            idle_exit: false,
        };
        let mut claimed_count = 0usize;
        let mut idle_since: Option<Instant> = None;
        loop {
            if options.max_chunks > 0 && claimed_count >= options.max_chunks {
                break;
            }
            let claim = client_claim(&options.server, &name)?;
            let (Some(chunk), Some(job)) = (claim.chunk, claim.job) else {
                if options.idle_exit_ms > 0 {
                    let since = *idle_since.get_or_insert_with(Instant::now);
                    if since.elapsed() >= Duration::from_millis(options.idle_exit_ms) {
                        summary.idle_exit = true;
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(options.poll_ms.max(10)));
                continue;
            };
            idle_since = None;
            claimed_count += 1;
            println!(
                "worker {}: claimed job {} chunk {} frames {}-{}",
                name, chunk.job, chunk.index, chunk.frame_start, chunk.frame_end
            );
            let temp = std::env::temp_dir().join(format!(
                "stream-farm-{}-{}-{}-{}.json",
                std::process::id(),
                safe_name(&name),
                chunk.job,
                chunk.index
            ));
            if let Err(error) = std::fs::write(&temp, &job.scene) {
                let message = format!("could not write scene for job {}: {error}", chunk.job);
                let _ = client_fail(&options.server, chunk.job, chunk.index, &name, &message);
                summary.chunks_failed += 1;
                println!(
                    "worker {}: job {} chunk {} failed: {}",
                    name, chunk.job, chunk.index, message
                );
                continue;
            }
            let mut request = crate::headless::StillRequest::default();
            request.path = std::path::PathBuf::from(&job.output);
            request.frames = Some((chunk.frame_start, chunk.frame_end, chunk.step));
            request.format = job.format.clone();
            request.width = job.width;
            request.height = job.height;
            request.samples = job.samples;
            request.bounces = job.bounces;
            request.path_trace = job.path_trace;
            request.exr_half = job.exr_half;
            request.aovs = job.aovs.clone();
            request.aov_layers = job.aov_layers;
            request.overwrite = job.overwrite;
            let result = crate::headless::render_scene(&temp, &request);
            let _ = std::fs::remove_file(&temp);
            match result {
                Ok(()) => {
                    let files =
                        chunk_files(&job.output, chunk.frame_start, chunk.frame_end, chunk.step);
                    match client_complete(
                        &options.server,
                        chunk.job,
                        chunk.index,
                        &name,
                        files.clone(),
                    ) {
                        Ok(_) => {
                            summary.chunks_done += 1;
                            println!(
                                "worker {}: completed job {} chunk {} ({} file{})",
                                name,
                                chunk.job,
                                chunk.index,
                                files.len(),
                                if files.len() == 1 { "" } else { "s" }
                            );
                        }
                        Err(error) => {
                            return Err(format!(
                                "worker {name}: could not report completion of job {} chunk {}: {error}",
                                chunk.job, chunk.index
                            ));
                        }
                    }
                }
                Err(error) => {
                    summary.chunks_failed += 1;
                    println!(
                        "worker {}: job {} chunk {} failed: {}",
                        name, chunk.job, chunk.index, error
                    );
                    if let Err(report) =
                        client_fail(&options.server, chunk.job, chunk.index, &name, &error)
                    {
                        return Err(format!(
                            "worker {name}: could not report failure of job {} chunk {}: {report}",
                            chunk.job, chunk.index
                        ));
                    }
                }
            }
        }
        Ok(summary)
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use net::{
    WorkerOptions, WorkerSummary, client_action, client_claim, client_complete, client_fail,
    client_job, client_snapshot, client_submit, run_worker, serve,
};

// ---- tests -----------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn job(name: &str, start: i32, end: i32, chunk_size: i32, priority: i32) -> JobRequest {
        let mut request = JobRequest::new("{}");
        request.name = name.to_string();
        request.start = start;
        request.end = end;
        request.chunk_size = chunk_size;
        request.priority = priority;
        request
    }

    #[test]
    fn chunks_follow_the_frame_range_and_size() {
        let mut request = job("range", 1, 7, 2, 0);
        request.normalize().unwrap();
        assert_eq!(request.chunk_ranges(), vec![(1, 2), (3, 4), (5, 6), (7, 7)]);
        let mut stepped = job("step", 2, 10, 2, 0);
        stepped.step = 2;
        stepped.normalize().unwrap();
        assert_eq!(stepped.frames(), vec![2, 4, 6, 8, 10]);
        assert_eq!(stepped.chunk_ranges(), vec![(2, 4), (6, 8), (10, 10)]);
        let single = job("one", 5, 5, 4, 0);
        assert_eq!(single.chunk_ranges(), vec![(5, 5)]);
    }

    #[test]
    fn priority_then_submission_order_decides_claims() {
        let mut queue = FarmQueue::new();
        let low = queue.submit(job("low", 1, 1, 1, 1)).unwrap().job.id;
        let high = queue.submit(job("high", 1, 2, 1, 9)).unwrap().job.id;
        let mid = queue.submit(job("mid", 1, 1, 1, 4)).unwrap().job.id;
        let first = queue.claim("w1").chunk.unwrap();
        assert_eq!(first.job, high);
        assert_eq!(first.index, 0);
        let second = queue.claim("w2").chunk.unwrap();
        assert_eq!(second.job, high);
        assert_eq!(second.index, 1);
        let third = queue.claim("w1").chunk.unwrap();
        assert_eq!(third.job, mid);
        let fourth = queue.claim("w2").chunk.unwrap();
        assert_eq!(fourth.job, low);
        assert!(queue.claim("w1").chunk.is_none());
    }

    #[test]
    fn dependencies_block_until_the_required_job_is_done() {
        let mut queue = FarmQueue::new();
        let first = queue.submit(job("base", 1, 2, 1, 0)).unwrap().job.id;
        let mut dependent = job("shot", 1, 1, 1, 9);
        dependent.depends_on = vec![first];
        let second = queue.submit(dependent).unwrap().job.id;
        assert_eq!(queue.job(second).unwrap().job.state, JobState::Blocked);
        let chunk = queue.claim("w1").chunk.unwrap();
        assert_eq!(chunk.job, first);
        queue
            .complete(first, chunk.index, "w1", Vec::new())
            .unwrap();
        assert_eq!(queue.job(second).unwrap().job.state, JobState::Blocked);
        let chunk = queue.claim("w1").chunk.unwrap();
        assert_eq!(chunk.job, first);
        queue
            .complete(first, chunk.index, "w1", Vec::new())
            .unwrap();
        assert_eq!(queue.job(first).unwrap().job.state, JobState::Done);
        assert_eq!(queue.job(second).unwrap().job.state, JobState::Queued);
        let chunk = queue.claim("w1").chunk.unwrap();
        assert_eq!(chunk.job, second);
        // A missing dependency is rejected on submit.
        let mut bad = job("bad", 1, 1, 1, 0);
        bad.depends_on = vec![99];
        assert!(queue.submit(bad).is_err());
    }

    #[test]
    fn pause_resume_cancel_retry_and_fail_work() {
        let mut queue = FarmQueue::new();
        let id = queue.submit(job("job", 1, 4, 1, 0)).unwrap().job.id;
        queue.pause(id).unwrap();
        assert_eq!(queue.job(id).unwrap().job.state, JobState::Paused);
        assert!(queue.claim("w1").chunk.is_none());
        queue.resume(id).unwrap();
        let chunk = queue.claim("w1").chunk.unwrap();
        queue.fail(id, chunk.index, "w1", "boom").unwrap();
        let detail = queue.job(id).unwrap();
        assert_eq!(detail.job.state, JobState::Failed);
        assert_eq!(detail.chunks[0].state, ChunkState::Failed);
        assert_eq!(detail.chunks[0].error.as_deref(), Some("boom"));
        // A failed job stops handing out its remaining chunks until retry.
        assert!(queue.claim("w1").chunk.is_none());
        let retried = queue.retry(id).unwrap();
        assert_eq!(retried.job.state, JobState::Queued);
        assert_eq!(retried.chunks[0].state, ChunkState::Pending);
        let chunk = queue.claim("w1").chunk.unwrap();
        assert_eq!(chunk.attempts, 2);
        queue
            .complete(id, chunk.index, "w1", vec!["out.png".to_string()])
            .unwrap();
        // Cancel remaining pending chunks, then retry reopens only those.
        queue.cancel(id).unwrap();
        let detail = queue.job(id).unwrap();
        assert_eq!(detail.job.state, JobState::Cancelled);
        assert_eq!(detail.chunks[0].state, ChunkState::Done);
        assert!(
            detail.chunks[1..]
                .iter()
                .all(|chunk| chunk.state == ChunkState::Cancelled)
        );
        let retried = queue.retry(id).unwrap();
        assert_eq!(retried.job.state, JobState::Queued);
        assert_eq!(retried.chunks[0].state, ChunkState::Done);
        assert_eq!(retried.chunks[1].state, ChunkState::Pending);
        // Worker ownership is checked.
        let chunk = queue.claim("w2").chunk.unwrap();
        assert!(queue.complete(id, chunk.index, "w1", Vec::new()).is_err());
        queue.complete(id, chunk.index, "w2", Vec::new()).unwrap();
    }

    #[test]
    fn preview_shows_every_queue_state_and_two_workers() {
        let snapshot = preview_snapshot();
        let states: Vec<JobState> = snapshot.jobs.iter().map(|job| job.state).collect();
        assert_eq!(
            states,
            vec![
                JobState::Done,
                JobState::Running,
                JobState::Paused,
                JobState::Failed,
                JobState::Blocked,
            ]
        );
        assert_eq!(snapshot.workers.len(), 2);
        assert!(snapshot.jobs[0].chunks_done == snapshot.jobs[0].chunks_total);
        assert_eq!(snapshot.jobs[1].chunks_done, 1);
        assert_eq!(snapshot.jobs[1].chunks_running, 1);
        assert_eq!(snapshot.jobs[2].chunks_done, 1);
        assert_eq!(snapshot.jobs[3].chunks_done, 2);
        assert_eq!(snapshot.jobs[3].chunks_failed, 1);
        assert_eq!(snapshot.jobs[4].chunks_pending, 2);
    }

    #[test]
    fn status_text_lists_counts_chunks_and_dependencies() {
        let mut queue = FarmQueue::new();
        let id = queue.submit(job("hero", 1, 2, 1, 0)).unwrap().job.id;
        let chunk = queue.claim("w1").chunk.unwrap();
        queue
            .complete(id, chunk.index, "w1", vec!["out.0001.png".to_string()])
            .unwrap();
        queue.claim("w2");
        let text = job_status_text(&queue.job(id).unwrap());
        assert!(text.contains("job 1: hero"));
        assert!(text.contains("state: running"));
        assert!(text.contains("chunk 0  frames 1  done  attempts 1  worker w1"));
        assert!(text.contains("out.0001.png"));
    }
}
