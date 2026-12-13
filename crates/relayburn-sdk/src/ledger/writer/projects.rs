//! Reconcile project attribution independently of usage and request accounting.

use super::{params, touch_last_write, Result, TurnRecord, WriteOrigin};
use crate::ledger::Ledger;

impl Ledger {
    /// Apply the effective project of each selected turn, including a
    /// cleared key after switching to a scratch directory. The project
    /// is absent from the content fingerprint. Preserve historical spend.
    pub(crate) fn refresh_projects<'a>(
        &mut self,
        turns: impl Iterator<Item = &'a TurnRecord>,
    ) -> Result<()> {
        let mut candidates = turns.peekable();
        if candidates.peek().is_none() {
            return Ok(());
        }
        let tx = self
            .conns
            .burn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut changed = 0;
        {
            let mut update = tx.prepare(
                "UPDATE turns SET project = ?1, project_key = ?2,
                     record_json = json_patch(record_json, json_object('project', ?1, 'projectKey', ?2))
                 WHERE source = ?3 AND session_id = ?4 AND message_id = ?5
                   AND (project IS NOT ?1 OR project_key IS NOT ?2)",
            )?;
            for turn in candidates {
                changed += update.execute(params![
                    turn.project,
                    // Mapping has already resolved task-specific checkouts
                    // and inherited keys. Replay must retain that decision.
                    turn.project_key,
                    turn.source.wire_str(),
                    turn.session_id,
                    turn.message_id
                ])?;
            }
        }
        if changed > 0 {
            touch_last_write(&tx, WriteOrigin::Live)?;
        }
        tx.commit()?;
        Ok(())
    }
}
