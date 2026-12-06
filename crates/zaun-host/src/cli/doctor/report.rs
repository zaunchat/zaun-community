//! The report: one [`Check`] per line, each at a [`Level`].

/// How one check came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Level {
    /// Nothing to do.
    Ok,
    /// Works, but the operator should look.
    Warn,
    /// `run` would refuse to start or would misbehave.
    Fail,
    /// Not checked, because an earlier check failed.
    Skip,
}

impl Level {
    pub(super) const fn tag(self) -> &'static str {
        match self {
            Self::Ok => "ok  ",
            Self::Warn => "warn",
            Self::Fail => "FAIL",
            Self::Skip => "skip",
        }
    }
}

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Check {
    /// What was checked.
    pub(crate) label: String,
    /// The outcome.
    pub(crate) level: Level,
    /// The reason, one line, without secrets.
    pub(crate) detail: String,
}

/// The checks so far.
#[derive(Debug, Default)]
pub(crate) struct Report(pub(crate) Vec<Check>);

impl Report {
    pub(super) fn push(
        &mut self,
        level: Level,
        label: impl Into<String>,
        detail: impl Into<String>,
    ) {
        self.0.push(Check {
            label: label.into(),
            level,
            detail: detail.into(),
        });
    }

    pub(crate) fn ok(&mut self, label: impl Into<String>, detail: impl Into<String>) {
        self.push(Level::Ok, label, detail);
    }

    pub(crate) fn warn(&mut self, label: impl Into<String>, detail: impl Into<String>) {
        self.push(Level::Warn, label, detail);
    }

    pub(crate) fn fail(&mut self, label: impl Into<String>, detail: impl Into<String>) {
        self.push(Level::Fail, label, detail);
    }

    pub(super) fn skip_all(&mut self, labels: &[&str], why: &str) {
        for label in labels {
            self.push(Level::Skip, *label, why);
        }
    }

    /// How many checks came out at `level`.
    pub(crate) fn count(&self, level: Level) -> usize {
        self.0.iter().filter(|c| c.level == level).count()
    }

    /// The check called `label`, if it ran (for tests).
    #[cfg(test)]
    pub(crate) fn get(&self, label: &str) -> Option<&Check> {
        self.0.iter().find(|c| c.label == label)
    }
}
