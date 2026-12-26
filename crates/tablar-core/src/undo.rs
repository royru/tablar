use crate::model::Group;

/// How many changes can be undone.
const LIMIT: usize = 200;

/// Everything that one command changed.
pub struct Change {
    pub id: u64,
    /// What the user did, e.g. "remove group".
    pub what: &'static str,
    pub groups: Vec<GroupChange>,
}

/// A group before and after a change; `None` if it did not exist.
pub struct GroupChange {
    pub id: String,
    pub before: Option<Group>,
    pub after: Option<Group>,
}

/// The changes since the app started. They cover groups, not titles, visits or browser tabs.
#[derive(Default)]
pub struct UndoStack {
    pub undo: Vec<Change>,
    pub redo: Vec<Change>,
    last_id: u64,
}

impl UndoStack {
    pub fn push(&mut self, what: &'static str, groups: Vec<GroupChange>) {
        self.last_id += 1;
        self.redo.clear();
        self.undo.push(Change {
            id: self.last_id,
            what,
            groups,
        });
        if self.undo.len() > LIMIT {
            self.undo.remove(0);
        }
    }
}
