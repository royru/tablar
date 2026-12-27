//! Records what commands change, to undo and redo it.

use anyhow::Result;

use super::Tablar;
use crate::model::Group;
use crate::undo::GroupChange;

/// The command that is running, for undo.
pub(super) struct Recording {
    what: &'static str,
    /// the groups that it touched, as they were before
    touched: Vec<(String, Option<Group>)>,
}

impl Tablar {
    /// Starts a change, unless the command is a part of another one.
    pub(super) fn record(&mut self, what: &'static str) {
        self.recording.get_or_insert(Recording {
            what,
            touched: Vec::new(),
        });
    }

    /// Makes everything since the last call one step for [`Self::undo`]. Call it after
    /// each command, also if it failed, because it may have changed something by then.
    pub fn finish_change(&mut self) {
        let Some(Recording { what, touched }) = self.recording.take() else {
            return;
        };
        let groups: Vec<GroupChange> = touched
            .into_iter()
            .map(|(id, before)| GroupChange {
                after: self.shelf.get(&id).cloned(),
                id,
                before,
            })
            .filter(|change| change.before != change.after)
            .collect();
        if !groups.is_empty() {
            self.undo.push(what, groups);
        }
    }

    /// Identifies the change that `undo` would take back.
    pub fn last_change(&self) -> Option<u64> {
        self.undo.undo.last().map(|change| change.id)
    }

    pub fn can_redo(&self) -> bool {
        !self.undo.redo.is_empty()
    }

    /// Takes back the last change. Returns what it was, or `None` if there is none.
    pub fn undo(&mut self) -> Result<Option<&'static str>> {
        self.finish_change();
        let Some(change) = self.undo.undo.pop() else {
            return Ok(None);
        };
        let result = change
            .groups
            .iter()
            .try_for_each(|g| self.restore(&g.id, g.before.as_ref()));
        let what = change.what;
        // after an error the user can try again
        match result {
            Ok(()) => self.undo.redo.push(change),
            Err(_) => self.undo.undo.push(change),
        }
        result.map(|()| Some(what))
    }

    /// Repeats the last change that was taken back.
    pub fn redo(&mut self) -> Result<Option<&'static str>> {
        self.finish_change();
        let Some(change) = self.undo.redo.pop() else {
            return Ok(None);
        };
        let result = change
            .groups
            .iter()
            .try_for_each(|g| self.restore(&g.id, g.after.as_ref()));
        let what = change.what;
        match result {
            Ok(()) => self.undo.undo.push(change),
            Err(_) => self.undo.redo.push(change),
        }
        result.map(|()| Some(what))
    }

    fn restore(&mut self, id: &str, group: Option<&Group>) -> Result<()> {
        match group {
            Some(group) => self.save(group.clone()),
            None => self.delete(id),
        }
    }

    /// Remembers a group as it is before the running command changes it.
    pub(super) fn touch(&mut self, id: &str) {
        if let Some(Recording { touched, .. }) = &mut self.recording
            && !touched.iter().any(|(touched, _)| touched == id)
        {
            touched.push((id.to_owned(), self.shelf.get(id).cloned()));
        }
    }
}
