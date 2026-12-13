//! Request-level usage for a selected task. Time bounds apply to the task
//! and must not truncate the request sequence of an included task.

use super::{Ledger, Result};
use crate::reader::{Inference, TurnRecord};

impl Ledger {
    pub(crate) fn task_requests(&self, turn: &TurnRecord) -> Result<Vec<Inference>> {
        // A session may contain thousands of tasks. Seek by turn rather
        // than rescanning the entire session for each candidate.
        let mut statement = self.conns.burn.prepare_cached(
            "SELECT record_json FROM inferences INDEXED BY idx_inferences_turn
             WHERE turn_id = ?1 AND session_id = ?2 AND source = ?3 ORDER BY rowid",
        )?;
        let mut rows = statement.query([
            turn.message_id.as_str(),
            turn.session_id.as_str(),
            turn.source.wire_str(),
        ])?;
        let mut requests = Vec::new();
        while let Some(row) = rows.next()? {
            let json: String = row.get(0)?;
            let Ok(request) = serde_json::from_str(&json) else {
                return Ok(Vec::new());
            };
            requests.push(request);
        }
        Ok(requests)
    }
}
