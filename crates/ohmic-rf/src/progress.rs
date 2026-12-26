//! Progress of an analysis with several stages.

use ohmic_base::SimWarning;
use ohmic_results::{Observer, Progress};

/// Reports the progress of one stage as a part of the whole.
///
/// A settling transient, for example, counts from 0 to 1 by itself. Seen
/// through a stage from 0 to 0.5 it fills the first half.
pub struct Stage<'a> {
    observer: &'a mut dyn Observer,
    from: f64,
    to: f64,
}

impl<'a> Stage<'a> {
    /// The stage that covers `from` to `to` of what `observer` sees.
    pub fn new(observer: &'a mut dyn Observer, from: f64, to: f64) -> Self {
        Self { observer, from, to }
    }
}

impl Observer for Stage<'_> {
    fn progress(&mut self, progress: &Progress) {
        match progress {
            Progress::Fraction(share) => {
                let share = self.from + (self.to - self.from) * share;
                self.observer.progress(&Progress::Fraction(share));
            }
            // The analysis goes on after its first transient.
            Progress::Finished(_) => {}
            other => self.observer.progress(other),
        }
    }

    fn warning(&mut self, warning: &SimWarning) {
        self.observer.warning(warning);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Log(Vec<Progress>, Vec<SimWarning>);

    impl Observer for Log {
        fn progress(&mut self, progress: &Progress) {
            self.0.push(progress.clone());
        }

        fn warning(&mut self, warning: &SimWarning) {
            self.1.push(warning.clone());
        }
    }

    #[test]
    fn a_stage_scales_fractions_and_hides_its_end() {
        let mut log = Log(Vec::new(), Vec::new());
        let mut stage = Stage::new(&mut log, 0.5, 0.75);
        stage.progress(&Progress::Fraction(0.0));
        stage.progress(&Progress::Fallback("x"));
        stage.progress(&Progress::Finished(ohmic_results::Work::default()));
        stage.progress(&Progress::Fraction(1.0));
        let floating = SimWarning::floating(vec!["a".to_owned()]);
        stage.warning(&floating);
        let expected = [Progress::Fraction(0.5), Progress::Fallback("x"), Progress::Fraction(0.75)];
        assert_eq!(log.0, expected);
        assert_eq!(log.1, [floating]);
    }
}
