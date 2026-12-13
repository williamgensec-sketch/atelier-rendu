//! `look.apply`: develop photos towards the learnt look, each with settings of its own. The run
//! itself is [`crate::look_job`], which the app also runs off the UI thread.

use serde_json::Value;

use crate::{Result, Session};

pub(crate) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    crate::look_job::run_inline(s, p)
}
