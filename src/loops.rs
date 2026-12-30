//! Loop driver for For-Each nodes, Feedback and Compile blocks.
//!
//! A loop is a pure function of its key, its state signature, the iteration
//! count and an iteration body. In synchronous mode (tests, CLI, background
//! cooks) the driver runs every iteration in one call. In incremental mode
//! (the interactive app) it runs at most `per_call` iterations per evaluation
//! and keeps the partial state in the graph until the next call, so the status
//! bar can show progress and offer Cancel. Cancelling stops at the current
//! iteration and returns the partial result; changing any input, parameter or
//! the frame changes the signature and starts a fresh loop.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use crate::geometry::Geometry;

/// Progress of the loop that is cooking, read by the status bar.
#[derive(Clone, Debug, PartialEq)]
pub struct LoopProgress {
    pub title: String,
    pub done: usize,
    pub total: usize,
    /// True while the loop still has iterations to run on a later call.
    pub pending: bool,
    /// True when the user stopped the loop before it finished.
    pub cancelled: bool,
}

thread_local! {
    static PROGRESS: RefCell<Option<LoopProgress>> = const { RefCell::new(None) };
    // Cancel is per thread like the progress entry, so parallel test graphs
    // cannot clear each other's cancel request.
    static CANCEL: Cell<bool> = const { Cell::new(false) };
}

fn take_cancel() -> bool {
    CANCEL.with(|cancel| cancel.replace(false))
}

fn set_cancel(value: bool) {
    CANCEL.with(|cancel| cancel.set(value));
}

/// The loop cooking now, if any. Finished loops clear the entry.
pub fn progress() -> Option<LoopProgress> {
    PROGRESS.with(|progress| progress.borrow().clone())
}

/// True while a loop is paused between incremental batches or was cut short by
/// Cancel. The status bar keeps showing the entry in both cases.
pub fn pending() -> bool {
    PROGRESS.with(|progress| {
        progress
            .borrow()
            .as_ref()
            .is_some_and(|progress| progress.pending || progress.cancelled)
    })
}

/// Ask the running loop to stop after the current iteration.
pub fn cancel() {
    set_cancel(true);
}

/// Forget the last progress entry, for example when a scene is replaced.
pub fn clear_progress() {
    PROGRESS.with(|progress| *progress.borrow_mut() = None);
    set_cancel(false);
}

fn set_progress(value: Option<LoopProgress>) {
    PROGRESS.with(|progress| *progress.borrow_mut() = value);
}

/// Partial state of one loop between incremental calls.
#[derive(Clone)]
pub(crate) struct LoopState {
    signature: u64,
    total: usize,
    next: usize,
    merged: Geometry,
    last: Option<Geometry>,
}

pub(crate) enum LoopOutcome {
    Done(Option<Arc<Geometry>>),
    /// The loop ran its batch and waits for the next call.
    Pending,
}

/// Run, resume or finish a loop.
///
/// `iteration` receives the iteration index (0-based) and the previous
/// iteration's result (used by Feedback loops). It returns the body result.
/// `merge` appends every result into one geometry (Result gather); otherwise
/// the last result is the output.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_loop(
    states: &mut HashMap<u64, LoopState>,
    key: u64,
    signature: u64,
    title: &str,
    total: usize,
    merge: bool,
    incremental: bool,
    per_call: usize,
    mut iteration: impl FnMut(usize, Option<&Geometry>) -> Option<Geometry>,
) -> LoopOutcome {
    if total == 0 {
        states.remove(&key);
        set_progress(None);
        return LoopOutcome::Done(Some(Arc::new(Geometry::new())));
    }
    let fresh = states
        .get(&key)
        .is_none_or(|state| state.signature != signature || state.total != total);
    if fresh {
        states.insert(
            key,
            LoopState {
                signature,
                total,
                next: 0,
                merged: Geometry::new(),
                last: None,
            },
        );
        // A Cancel pressed while nothing was cooking must not stop the next loop.
        set_cancel(false);
    }
    let budget = if incremental {
        per_call.max(1)
    } else {
        usize::MAX
    };
    let mut ran = 0usize;
    let mut cancelled = false;
    loop {
        let (index, previous) = {
            let state = states.get_mut(&key).expect("loop state exists");
            if state.next >= total {
                break;
            }
            (state.next, state.last.clone())
        };
        if take_cancel() {
            cancelled = true;
            break;
        }
        let result = iteration(index, previous.as_ref());
        let state = states.get_mut(&key).expect("loop state exists");
        state.next += 1;
        if let Some(geometry) = result {
            if merge {
                state.merged.append(&geometry);
            }
            state.last = Some(geometry);
        }
        ran += 1;
        let done = state.next;
        if done >= total {
            set_progress(None);
            break;
        }
        if !incremental {
            set_progress(None);
            continue;
        }
        set_progress(Some(LoopProgress {
            title: title.to_string(),
            done,
            total,
            pending: true,
            cancelled: false,
        }));
        if ran >= budget {
            return LoopOutcome::Pending;
        }
    }
    let Some(state) = states.remove(&key) else {
        return LoopOutcome::Pending;
    };
    if cancelled && state.next < total {
        set_progress(Some(LoopProgress {
            title: title.to_string(),
            done: state.next,
            total,
            pending: false,
            cancelled: true,
        }));
    } else {
        set_progress(None);
    }
    if merge {
        LoopOutcome::Done(Some(Arc::new(state.merged)))
    } else {
        LoopOutcome::Done(state.last.map(Arc::new))
    }
}

/// What a For-Each node or a block pair runs: the iteration mode, the count,
/// the metadata prefix and how results are gathered.
#[derive(Clone, Debug)]
pub(crate) struct LoopSpec {
    pub title: String,
    /// 0 Points, 1 Primitives, 2 Connected Pieces, 3 Iterations, 4 Feedback.
    pub mode: usize,
    pub group: String,
    pub iterations: usize,
    pub start: usize,
    pub piece_attr: String,
    pub metadata: String,
    /// True gathers every result into one geometry (Merge Results); false
    /// keeps the last result, which is also the feedback state.
    pub merge: bool,
    pub compiled: bool,
}

impl LoopSpec {
    /// How many iterations this loop runs for `input`.
    pub(crate) fn total(&self, input: &Geometry) -> usize {
        match self.mode {
            3 | 4 => self.iterations,
            _ => crate::graph::foreach_pieces(input, self.mode, &self.group).len(),
        }
    }

    /// The Subnet Input geometry for one iteration. Piece modes take the
    /// matching slice of the input, Iterations repeats the whole input and
    /// Feedback chains the previous iteration's result (or the input first).
    pub(crate) fn iteration_input(
        &self,
        index: usize,
        input: &Arc<Geometry>,
        previous: Option<&Geometry>,
    ) -> Geometry {
        match self.mode {
            4 => previous.cloned().unwrap_or_else(|| (**input).clone()),
            3 => (**input).clone(),
            _ => crate::graph::foreach_pieces(input, self.mode, &self.group)
                .get(index)
                .cloned()
                .unwrap_or_else(|| (**input).clone()),
        }
    }
}

/// Write one iteration's metadata on every point of a geometry. An empty
/// prefix uses `iteration` / `iteration_count`; a prefix `outer` writes
/// `outer_iteration` / `outer_iteration_count`, which is how nested blocks keep
/// each level's counters apart. `piece` (or the chosen piece attribute) always
/// holds the iteration number.
pub(crate) fn stamp_metadata(
    geometry: &mut Geometry,
    prefix: &str,
    index: usize,
    count: usize,
    piece_attr: &str,
) {
    let points = geometry.point_count();
    if points == 0 {
        return;
    }
    let indices: Vec<u32> = (0..points as u32).collect();
    let prefix = prefix.trim();
    let (iteration_name, count_name) = if prefix.is_empty() {
        ("iteration".to_string(), "iteration_count".to_string())
    } else {
        (
            format!("{prefix}_iteration"),
            format!("{prefix}_iteration_count"),
        )
    };
    geometry
        .attributes
        .set_float(&iteration_name, points, &indices, index as f32);
    geometry
        .attributes
        .set_float(&count_name, points, &indices, count as f32);
    let piece_name = match piece_attr.trim() {
        "" => "piece",
        name => name,
    };
    if piece_name != iteration_name && piece_name != count_name {
        geometry
            .attributes
            .set_float(piece_name, points, &indices, index as f32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> HashMap<u64, LoopState> {
        HashMap::new()
    }

    #[test]
    fn synchronous_loop_runs_every_iteration_in_one_call() {
        clear_progress();
        let mut states = state();
        let mut seen = Vec::new();
        let outcome = run_loop(&mut states, 1, 7, "loop", 5, true, false, 2, |index, _| {
            seen.push(index);
            let mut geometry = Geometry::new();
            geometry
                .positions
                .push(glam::Vec3::new(index as f32, 0.0, 0.0));
            Some(geometry)
        });
        match outcome {
            LoopOutcome::Done(Some(geometry)) => {
                assert_eq!(geometry.point_count(), 5);
                assert_eq!(geometry.positions[4].x, 4.0);
            }
            _ => panic!("synchronous loop finishes"),
        }
        assert_eq!(seen, vec![0, 1, 2, 3, 4]);
        assert!(states.is_empty());
        assert!(progress().is_none());
    }

    #[test]
    fn incremental_loop_pauses_and_resumes_until_done() {
        clear_progress();
        let mut states = state();
        let mut seen = Vec::new();
        let first = run_loop(
            &mut states,
            1,
            7,
            "For-Each",
            5,
            false,
            true,
            2,
            |index, _| {
                seen.push(index);
                let mut geometry = Geometry::new();
                geometry
                    .positions
                    .push(glam::Vec3::new(index as f32, 0.0, 0.0));
                Some(geometry)
            },
        );
        assert!(matches!(first, LoopOutcome::Pending));
        assert_eq!(seen, vec![0, 1]);
        let shown = progress().expect("progress while pending");
        assert!(shown.pending);
        assert_eq!((shown.done, shown.total), (2, 5));
        let second = run_loop(
            &mut states,
            1,
            7,
            "For-Each",
            5,
            false,
            true,
            2,
            |index, _| {
                seen.push(index);
                let mut geometry = Geometry::new();
                geometry
                    .positions
                    .push(glam::Vec3::new(index as f32, 0.0, 0.0));
                Some(geometry)
            },
        );
        assert!(matches!(second, LoopOutcome::Pending));
        assert_eq!(progress().unwrap().done, 4);
        let third = run_loop(
            &mut states,
            1,
            7,
            "For-Each",
            5,
            false,
            true,
            2,
            |index, _| {
                seen.push(index);
                let mut geometry = Geometry::new();
                geometry
                    .positions
                    .push(glam::Vec3::new(index as f32, 0.0, 0.0));
                Some(geometry)
            },
        );
        match third {
            LoopOutcome::Done(Some(geometry)) => assert_eq!(geometry.positions[0].x, 4.0),
            _ => panic!("third call finishes the loop"),
        }
        assert_eq!(seen, vec![0, 1, 2, 3, 4]);
        assert!(progress().is_none());
        assert!(states.is_empty());
    }

    #[test]
    fn feedback_chains_the_previous_result_and_cancel_stops_early() {
        clear_progress();
        let mut states = state();
        let outcome = run_loop(
            &mut states,
            2,
            3,
            "Feedback",
            4,
            false,
            false,
            8,
            |_index, previous| {
                let mut geometry = Geometry::new();
                let start = previous.map_or(0.0, |geometry| geometry.positions[0].x);
                geometry
                    .positions
                    .push(glam::Vec3::new(start + 1.0, 0.0, 0.0));
                Some(geometry)
            },
        );
        match outcome {
            LoopOutcome::Done(Some(geometry)) => assert_eq!(geometry.positions[0].x, 4.0),
            _ => panic!("feedback finishes"),
        }
        clear_progress();
        let mut states = state();
        let first = run_loop(
            &mut states,
            3,
            3,
            "For-Each",
            10,
            false,
            true,
            3,
            |index, _| {
                let mut geometry = Geometry::new();
                geometry
                    .positions
                    .push(glam::Vec3::new(index as f32, 0.0, 0.0));
                Some(geometry)
            },
        );
        assert!(matches!(first, LoopOutcome::Pending));
        cancel();
        let second = run_loop(
            &mut states,
            3,
            3,
            "For-Each",
            10,
            false,
            true,
            3,
            |index, _| {
                let mut geometry = Geometry::new();
                geometry
                    .positions
                    .push(glam::Vec3::new(index as f32, 0.0, 0.0));
                Some(geometry)
            },
        );
        match second {
            LoopOutcome::Done(Some(geometry)) => assert_eq!(geometry.positions[0].x, 2.0),
            _ => panic!("cancel returns the partial result"),
        }
        let shown = progress().expect("cancel note stays visible");
        assert!(shown.cancelled && !shown.pending);
        assert_eq!(shown.done, 3);
        // The flag is consumed: the next loop runs normally.
        clear_progress();
        let mut states = state();
        let outcome = run_loop(&mut states, 4, 3, "Next", 2, true, false, 8, |index, _| {
            let mut geometry = Geometry::new();
            geometry
                .positions
                .push(glam::Vec3::new(index as f32, 0.0, 0.0));
            Some(geometry)
        });
        assert!(matches!(outcome, LoopOutcome::Done(Some(g)) if g.point_count() == 2));
    }

    #[test]
    fn stamp_metadata_uses_prefix_and_piece_attribute() {
        let mut geometry = Geometry::new();
        geometry.positions = vec![glam::Vec3::ZERO; 3];
        stamp_metadata(&mut geometry, "", 2, 5, "");
        assert_eq!(geometry.attributes.floats["iteration"], vec![2.0; 3]);
        assert_eq!(geometry.attributes.floats["iteration_count"], vec![5.0; 3]);
        assert_eq!(geometry.attributes.floats["piece"], vec![2.0; 3]);
        stamp_metadata(&mut geometry, "outer", 1, 4, "outer_piece");
        assert_eq!(geometry.attributes.floats["outer_iteration"], vec![1.0; 3]);
        assert_eq!(
            geometry.attributes.floats["outer_iteration_count"],
            vec![4.0; 3]
        );
        assert_eq!(geometry.attributes.floats["outer_piece"], vec![1.0; 3]);
        assert_eq!(geometry.attributes.floats["iteration"], vec![2.0; 3]);
    }
}
