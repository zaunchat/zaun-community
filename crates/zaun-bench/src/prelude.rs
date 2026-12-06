//! The items nearly every scenario and measurement needs: `use crate::prelude::*;`.

pub(crate) use crate::Result;
pub(crate) use crate::measure::report::{Report, kib, mib, per, secs, us};
pub(crate) use crate::measure::stats::Samples;
pub(crate) use crate::measure::timer::Stopwatch;
pub(crate) use crate::simulation::harness::Sim;
pub(crate) use crate::simulation::node::Node;
