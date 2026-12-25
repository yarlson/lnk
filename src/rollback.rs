use std::path::PathBuf;

use crate::{
    error::{LnkError, Result},
    fs::Moved,
};

/// Collects what an undo could not put right, so that the original error still reports it.
#[derive(Debug, Default)]
pub(crate) struct Rollback {
    failures: Vec<String>,
    leftovers: Vec<PathBuf>,
}

impl Rollback {
    /// Records a failed step. Returns whether it succeeded, for steps that depend on it.
    pub(crate) fn attempt(&mut self, step: Result<()>) -> bool {
        if let Err(err) = &step {
            self.failures.push(err.to_string());
        }
        step.is_ok()
    }

    pub(crate) fn attempt_move(&mut self, step: Result<Moved>) -> bool {
        let step = step.map(|moved| self.leftovers.extend(moved.leftover()));
        self.attempt(step)
    }

    /// Records old copies that a completed move could not delete.
    pub(crate) fn left_behind(&mut self, leftovers: impl IntoIterator<Item = PathBuf>) {
        self.leftovers.extend(leftovers);
    }

    pub(crate) fn merge(&mut self, other: Self) {
        self.failures.extend(other.failures);
        self.leftovers.extend(other.leftovers);
    }

    pub(crate) fn finish(self, cause: LnkError) -> LnkError {
        let mut err = cause;
        if !self.failures.is_empty() {
            err = err.add_note(format!("rollback incomplete: {}", self.failures.join("; ")));
        }
        for path in self.leftovers {
            err = err.add_note(format!("could not delete the old copy: {}", path.display()));
        }
        err
    }
}

#[cfg(test)]
mod tests {
    use super::Rollback;
    use crate::{error::LnkError, fs::Moved};

    #[test]
    fn reports_failed_steps_and_leftover_copies_with_the_cause() {
        let mut rollback = Rollback::default();
        assert!(rollback.attempt(Ok(())));
        assert!(!rollback.attempt(Err(LnkError::filesystem("step failed"))));
        assert!(rollback.attempt_move(Ok(Moved::LeftBehind("/old/copy".into()))));

        let err = rollback.finish(LnkError::git("commit failed").with_suggestion("hook"));

        assert_eq!(err.message(), "commit failed");
        assert_eq!(
            err.suggestion(),
            Some(
                "hook\nrollback incomplete: step failed\n\
                 could not delete the old copy: /old/copy"
            )
        );
    }

    #[test]
    fn a_clean_rollback_leaves_the_cause_unchanged() {
        let cause = LnkError::git("commit failed");

        assert_eq!(Rollback::default().finish(cause.clone()), cause);
    }
}
