//! Cook status: the last error each node reported during its cook.
//!
//! The evaluator clears a node's error before every cook that runs it and the
//! operator reports a readable message when an input is missing, a file cannot
//! be read or a parameter is out of range. The Parameters pane shows the
//! message under the operator's parameters, so an empty viewport always has a
//! reason beside it.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

thread_local! {
    static ERRORS: RefCell<BTreeMap<String, String>> = RefCell::new(BTreeMap::new());
    static WARNINGS: RefCell<BTreeMap<String, Vec<String>>> = RefCell::new(BTreeMap::new());
    static CURRENT: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static FRAME: Cell<f32> = const { Cell::new(0.0) };
}

/// The scene frame of the cook in progress. Operators that follow the timeline
/// on their own (per-frame caches, clip readers) call this instead of taking a
/// Frame parameter.
pub fn frame() -> f32 {
    FRAME.with(|frame| frame.get())
}

/// Set the scene frame for the current cook and return the previous value.
pub fn set_frame(frame: f32) -> f32 {
    FRAME.with(|slot| slot.replace(frame))
}

/// Start cooking `title`: forget its previous error and warnings and make it
/// the current node for [`report_current`] and [`warn_current`].
pub fn begin(title: &str) {
    ERRORS.with(|errors| {
        errors.borrow_mut().remove(title);
    });
    WARNINGS.with(|warnings| {
        warnings.borrow_mut().remove(title);
    });
    CURRENT.with(|current| current.borrow_mut().push(title.to_string()));
}

/// Finish a cook begun by [`begin`].
pub fn end() {
    CURRENT.with(|current| {
        current.borrow_mut().pop();
    });
}

/// Record an error for one node by title.
pub fn report(title: &str, message: impl Into<String>) {
    let message = message.into();
    ERRORS.with(|errors| {
        errors.borrow_mut().insert(title.to_string(), message);
    });
}

/// Record an error for the node that is cooking right now. Operators call this
/// from the shared evaluator, where the graph already knows the node title.
pub fn report_current(message: impl Into<String>) {
    let title = CURRENT.with(|current| current.borrow().last().cloned());
    if let Some(title) = title {
        report(&title, message);
    }
}

/// Record a non-fatal warning for the node that is cooking right now. The
/// Parameters pane lists warnings under the operator beside the cook error and
/// the next cook of the node clears them. Duplicate messages are kept once.
pub fn warn_current(message: impl Into<String>) {
    let title = CURRENT.with(|current| current.borrow().last().cloned());
    if let Some(title) = title {
        let message = message.into();
        WARNINGS.with(|warnings| {
            let mut warnings = warnings.borrow_mut();
            let list = warnings.entry(title).or_default();
            if list.len() < 16 && !list.contains(&message) {
                list.push(message);
            }
        });
    }
}

/// The error the node reported on its last cook, if any.
pub fn error_for(title: &str) -> Option<String> {
    ERRORS.with(|errors| errors.borrow().get(title).cloned())
}

/// The warnings the node reported on its last cook, in reporting order.
pub fn warnings_for(title: &str) -> Vec<String> {
    WARNINGS.with(|warnings| warnings.borrow().get(title).cloned().unwrap_or_default())
}

/// Remove a node's error and warnings, for example when it is deleted or
/// bypassed.
pub fn clear(title: &str) {
    ERRORS.with(|errors| {
        errors.borrow_mut().remove(title);
    });
    WARNINGS.with(|warnings| {
        warnings.borrow_mut().remove(title);
    });
}

/// Remove every recorded error and warning, used when a scene is replaced.
pub fn clear_all() {
    ERRORS.with(|errors| errors.borrow_mut().clear());
    WARNINGS.with(|warnings| warnings.borrow_mut().clear());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_belongs_to_one_node_and_clears_on_the_next_cook() {
        clear_all();
        begin("merge1");
        report_current("Merge: connect at least one input.");
        end();
        assert_eq!(
            error_for("merge1").as_deref(),
            Some("Merge: connect at least one input.")
        );
        assert!(error_for("box1").is_none());
        begin("merge1");
        end();
        assert!(error_for("merge1").is_none());
    }

    #[test]
    fn a_warning_belongs_to_one_node_and_clears_on_the_next_cook() {
        clear_all();
        begin("cast1");
        warn_current("attribute `weights`: array truncated");
        warn_current("attribute `weights`: array truncated");
        end();
        assert_eq!(
            warnings_for("cast1"),
            vec!["attribute `weights`: array truncated".to_string()]
        );
        assert!(warnings_for("other").is_empty());
        begin("cast1");
        end();
        assert!(warnings_for("cast1").is_empty());
        assert!(error_for("cast1").is_none());
    }
}
